//! UI-side chat state: sessions, visible messages, per-session streaming
//! replies and conversion into model request turns.
//!
//! Replies are tracked per session, so switching sessions never cancels or
//! mixes background streams. Deltas are applied at most once per event
//! sequence, and a lost completion event is surfaced honestly instead of
//! leaving a message spinning forever.

use std::collections::{HashMap, HashSet};

use rust_ops_ai::ChatTurn;
use rust_ops_common::events::{AgentToolStep, AppEvent, ChatOutcome, EventEnvelope};
use rust_ops_common::ids::{MessageId, SessionId, TaskId, WorkspaceId};
use rust_ops_storage::{ChatMessageRecord, ChatSessionRecord, Store};

use crate::scheduler::TaskSnapshot;

mod recent_work;

/// Maximum number of previous messages sent to the model in this slice.
pub const MAX_PROMPT_MESSAGES: usize = 24;

/// One message rendered in the chat panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessageView {
    /// Message identifier.
    pub id: MessageId,
    /// `user` or `assistant`.
    pub role: String,
    /// Message text (may grow while streaming).
    pub content: String,
    /// Model label for assistant messages.
    pub model: String,
    /// Creation timestamp in milliseconds.
    pub created_at: i64,
    /// Whether deltas are still arriving.
    pub streaming: bool,
    /// Whether the reply was cancelled. Unfinished text stays in memory.
    pub cancelled: bool,
    /// Failure summary for the inline error card.
    pub error: Option<String>,
    /// Visible tool execution steps for this reply.
    pub steps: Vec<AgentToolStep>,
    pub(crate) sent_access: Option<rust_ops_agent::PermissionMode>,
    pub(crate) previews: crate::attachments::sent::Snapshot,
    pub(crate) history_layout: std::sync::Arc<crate::legacy::cards::Layout>,
}

impl From<ChatMessageRecord> for ChatMessageView {
    fn from(record: ChatMessageRecord) -> Self {
        let stopped = record.role == "work_stopped";
        let failed = record.role == "work_failed";
        let checkpoint = stopped || failed;
        Self {
            id: record.id,
            role: if checkpoint {
                "assistant".into()
            } else {
                record.role
            },
            error: failed.then(|| record.content.clone()),
            content: if checkpoint {
                String::new()
            } else {
                record.content
            },
            model: record.model,
            created_at: record.created_at,
            streaming: false,
            cancelled: stopped,
            steps: Vec::new(),
            sent_access: None,
            previews: Default::default(),
            history_layout: Default::default(),
        }
    }
}

/// One running assistant reply bound to a session and scheduler task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveReply {
    /// Scheduler task id used to cancel the request.
    pub task_id: TaskId,
    /// Session that owns the streaming message.
    pub session_id: SessionId,
    /// Assistant message id.
    pub message_id: MessageId,
}

/// Chat sessions and message list for the active workspace.
#[derive(Debug, Default)]
pub struct ChatState {
    /// Active workspace.
    pub workspace_id: Option<WorkspaceId>,
    /// Active workspace display name.
    pub workspace_name: String,
    /// Sessions in the workspace, most recently active first.
    pub sessions: Vec<ChatSessionRecord>,
    /// Selected session.
    pub current_session: Option<SessionId>,
    /// Title of the selected session.
    pub current_title: String,
    /// Messages of the selected session.
    pub messages: Vec<ChatMessageView>,
    /// Last load error, if any.
    pub load_error: Option<String>,
    /// Running replies keyed by owning session.
    active_replies: HashMap<SessionId, ActiveReply>,
    /// In-memory message drafts (streaming) keyed by `(session, message)` so
    /// switching sessions preserves them.
    drafts: HashMap<(SessionId, MessageId), ChatMessageView>,
    /// Finished replies kept in memory for session switching (`cancelled`,
    /// `failed` or completed-before-persist messages).
    ephemeral: HashMap<(SessionId, MessageId), ChatMessageView>,
    /// A load started before the current reply was saved may return a stale snapshot.
    loading_messages: Option<SessionId>,
    /// Last applied chat event sequence, guarding against duplicate delivery.
    last_chat_seq: u64,
}

impl ChatState {
    /// Loads sessions for `workspace_id`, creates a first session when the
    /// workspace is empty, and selects the most recent session.
    pub fn load(store: &Store, workspace_id: WorkspaceId) -> Self {
        Self::load_preferred(store, workspace_id, None)
    }

    pub(crate) fn load_preferred(
        store: &Store,
        workspace_id: WorkspaceId,
        preferred: Option<SessionId>,
    ) -> Self {
        let mut state = Self {
            workspace_id: Some(workspace_id),
            ..Self::default()
        };
        match store.list_sessions(workspace_id) {
            Ok(mut sessions) => {
                if sessions.is_empty() {
                    match store.create_session(workspace_id, None) {
                        Ok(session) => sessions.push(session),
                        Err(error) => {
                            state.load_error = Some(format!("创建默认会话失败：{error}"));
                        }
                    }
                }
                state.sessions = sessions;
                if let Some(first) = preferred
                    .filter(|id| state.sessions.iter().any(|s| s.id == *id))
                    .or_else(|| state.sessions.first().map(|session| session.id))
                {
                    state.select_session(store, first);
                }
            }
            Err(error) => {
                state.load_error = Some(format!("加载会话列表失败：{error}"));
            }
        }
        state
    }

    /// Selects a session and loads its persisted messages plus any in-memory
    /// streaming or ephemeral replies belonging to it.
    pub fn select_session(&mut self, store: &Store, id: SessionId) {
        self.loading_messages = None;
        self.current_session = Some(id);
        self.current_title = self
            .sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| session.title.clone())
            .unwrap_or_default();
        match load_session_messages(store, id) {
            Ok(messages) => {
                self.messages = messages;
                self.overlay_messages(id);
                self.load_error = None;
            }
            Err(error) => {
                self.messages.clear();
                self.overlay_messages(id);
                self.load_error = Some(format!("加载消息失败：{error}"));
            }
        }
    }

    fn overlay_messages(&mut self, session_id: SessionId) {
        // A completion can race an older history read. Keep the overlay until
        // SQLite actually returns the same reply AND its tool receipts. Missing
        // steps and interrupted replies still need the in-memory fallback.
        if !self.ephemeral.is_empty() {
            for saved in &self.messages {
                let key = (session_id, saved.id);
                if self.ephemeral.get(&key).is_some_and(|live| {
                    !live.cancelled
                        && live.error.is_none()
                        && !saved.cancelled
                        && saved.error.is_none()
                        && saved.content == live.content
                        && saved.model == live.model
                        && saved.steps == live.steps
                }) {
                    self.ephemeral.remove(&key);
                }
            }
        }
        let mut overlays: Vec<(i64, ChatMessageView)> = Vec::new();
        for ((_, _), view) in self
            .drafts
            .iter()
            .filter(|((sid, _), _)| *sid == session_id)
            .chain(
                self.ephemeral
                    .iter()
                    .filter(|((sid, _), _)| *sid == session_id),
            )
        {
            if let Some(existing) = self.messages.iter_mut().find(|item| item.id == view.id) {
                if existing.cancelled || existing.error.is_some() {
                    *existing = view.clone();
                    continue;
                }
                // Persisted messages keep their authoritative content but pick
                // up in-memory tool steps when the database copy has none.
                if existing.steps.is_empty() && !view.steps.is_empty() {
                    existing.steps = view.steps.clone();
                }
            } else {
                overlays.push((view.created_at, view.clone()));
            }
        }
        overlays.sort_by_key(|(created_at, _)| *created_at);
        self.messages
            .extend(overlays.into_iter().map(|(_, view)| view));
        self.messages.sort_by_key(|v| v.created_at);
    }

    /// Reloads session metadata from the database.
    pub fn refresh_sessions(&mut self, store: &Store) {
        let Some(workspace_id) = self.workspace_id else {
            return;
        };
        match store.list_sessions(workspace_id) {
            Ok(sessions) => {
                self.sessions = sessions;
                if let Some(current) = self.current_session {
                    if let Some(session) = self.sessions.iter().find(|item| item.id == current) {
                        self.current_title = session.title.clone();
                    }
                }
            }
            Err(error) => {
                self.load_error = Some(format!("刷新会话列表失败：{error}"));
            }
        }
    }

    /// Creates and selects a new empty session.
    pub fn new_session(&mut self, store: &Store) -> Result<SessionId, String> {
        let Some(workspace_id) = self.workspace_id else {
            return Err("没有活动工作区".to_owned());
        };
        let session = store
            .create_session(workspace_id, None)
            .map_err(|error| format!("创建会话失败：{error}"))?;
        let id = session.id;
        self.refresh_sessions(store);
        self.select_session(store, id);
        Ok(id)
    }

    /// Deletes a session and selects a fallback session when the current one
    /// was removed.
    pub fn delete_session(&mut self, store: &Store, id: SessionId) -> Result<(), String> {
        store
            .delete_session(id)
            .map_err(|error| format!("删除会话失败：{error}"))?;
        self.active_replies.remove(&id);
        self.drafts.retain(|(session, _), _| *session != id);
        self.ephemeral.retain(|(session, _), _| *session != id);
        if self.current_session == Some(id) {
            self.current_session = None;
            self.messages.clear();
        }
        self.refresh_sessions(store);
        if self.current_session.is_none() {
            if let Some(next) = self.sessions.first().map(|session| session.id) {
                self.select_session(store, next);
            } else {
                let _ = self.new_session(store)?;
            }
        }
        Ok(())
    }

    /// Renames a session.
    pub fn rename_session(
        &mut self,
        store: &Store,
        id: SessionId,
        title: &str,
    ) -> Result<(), String> {
        store
            .rename_session(id, title)
            .map_err(|error| format!("重命名失败：{error}"))?;
        self.refresh_sessions(store);
        if self.current_session == Some(id) {
            self.current_title = title.trim().to_owned();
        }
        Ok(())
    }

    /// Appends a user message to the visible list immediately without touching
    /// SQLite; the caller persists it on a background thread.
    pub(crate) fn stage_user_message(
        &mut self,
        content: &str,
    ) -> Result<ChatMessageRecord, String> {
        let Some(session_id) = self.current_session else {
            return Err("没有选中的会话".to_owned());
        };
        let record = ChatMessageRecord {
            id: MessageId::new(),
            session_id,
            role: "user".to_owned(),
            content: rust_ops_common::opskey::mask(content),
            model: String::new(),
            created_at: Store::now(),
        };
        self.messages.push(record.clone().into());
        Ok(record)
    }

    /// Switches the visible session selection immediately (messages load in
    /// the background).
    pub(crate) fn begin_select_session(&mut self, id: SessionId) {
        self.loading_messages = Some(id);
        self.current_session = Some(id);
        self.current_title = self
            .sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| session.title.clone())
            .unwrap_or_default();
        self.messages.clear();
        self.load_error = None;
    }

    /// Applies asynchronously loaded persisted messages plus in-memory drafts.
    pub(crate) fn apply_loaded_messages(
        &mut self,
        id: SessionId,
        result: Result<Vec<ChatMessageView>, String>,
    ) {
        if self.current_session != Some(id) {
            return;
        }
        self.loading_messages = None;
        match result {
            Ok(messages) => {
                self.messages = messages;
                self.overlay_messages(id);
                self.load_error = None;
            }
            Err(error) => {
                self.messages.clear();
                self.overlay_messages(id);
                self.load_error = Some(error);
            }
        }
    }

    /// Removes a session from visible state immediately; SQLite deletion runs
    /// on a background thread.
    pub(crate) fn remove_session_local(&mut self, id: SessionId) {
        self.sessions.retain(|session| session.id != id);
        self.active_replies.remove(&id);
        self.drafts.retain(|(session, _), _| *session != id);
        self.ephemeral.retain(|(session, _), _| *session != id);
        if self.current_session == Some(id) {
            self.current_session = None;
            self.current_title.clear();
            self.messages.clear();
        }
    }

    /// Updates the visible session list and current title after background DB
    /// work.
    pub(crate) fn apply_sessions(&mut self, sessions: Vec<ChatSessionRecord>) {
        self.sessions = sessions;
        if let Some(current) = self.current_session {
            if let Some(session) = self.sessions.iter().find(|item| item.id == current) {
                self.current_title = session.title.clone();
            }
        }
    }

    /// Persists a user message into the current session and appends it to the
    /// visible list.
    pub fn append_user_message(
        &mut self,
        store: &Store,
        content: &str,
    ) -> Result<ChatMessageRecord, String> {
        let Some(session_id) = self.current_session else {
            return Err("没有选中的会话".to_owned());
        };
        let record = store
            .append_message(
                session_id,
                "user",
                &rust_ops_common::opskey::mask(content),
                "",
            )
            .map_err(|error| format!("保存消息失败：{error}"))?;
        self.messages.push(record.clone().into());
        self.refresh_sessions(store);
        Ok(record)
    }

    /// Adds a streaming placeholder assistant message and returns its id and
    /// owning session.
    pub fn begin_assistant_message(&mut self, model: String) -> Option<(MessageId, SessionId)> {
        let session_id = self.current_session?;
        let id = MessageId::new();
        let view = ChatMessageView {
            id,
            role: "assistant".to_owned(),
            content: String::new(),
            model,
            created_at: Store::now(),
            streaming: true,
            cancelled: false,
            error: None,
            steps: Vec::new(),
            sent_access: None,
            previews: Default::default(),
            history_layout: Default::default(),
        };
        self.drafts.insert((session_id, id), view.clone());
        self.messages.push(view);
        Some((id, session_id))
    }

    /// Adds an assistant placeholder for a known session (used by tests and
    /// background task startup paths).
    pub fn push_assistant_placeholder(
        &mut self,
        id: MessageId,
        session_id: SessionId,
        model: String,
    ) {
        let view = ChatMessageView {
            id,
            role: "assistant".to_owned(),
            content: String::new(),
            model,
            created_at: Store::now(),
            streaming: true,
            cancelled: false,
            error: None,
            steps: Vec::new(),
            sent_access: None,
            previews: Default::default(),
            history_layout: Default::default(),
        };
        self.drafts.insert((session_id, id), view.clone());
        if self.current_session == Some(session_id)
            && !self.messages.iter().any(|item| item.id == id)
        {
            self.messages.push(view);
        }
    }

    /// Binds a freshly spawned task to an assistant message.
    pub fn register_reply(
        &mut self,
        task_id: TaskId,
        session_id: SessionId,
        message_id: MessageId,
    ) {
        if !self.drafts.contains_key(&(session_id, message_id)) {
            self.push_assistant_placeholder(message_id, session_id, String::new());
        }
        self.active_replies.insert(
            session_id,
            ActiveReply {
                task_id,
                session_id,
                message_id,
            },
        );
    }

    /// Removes a placeholder when task startup fails or the session is deleted.
    pub fn discard_reply(&mut self, session_id: SessionId, message_id: MessageId) {
        self.drafts.remove(&(session_id, message_id));
        if self
            .active_replies
            .get(&session_id)
            .is_some_and(|reply| reply.message_id == message_id)
        {
            self.active_replies.remove(&session_id);
        }
        if self.current_session == Some(session_id) {
            self.messages.retain(|message| message.id != message_id);
        }
    }

    /// Applies chat events from the bus. Returns `true` when consumed.
    pub fn apply_event(&mut self, envelope: &EventEnvelope, _store: &Store) -> bool {
        let is_chat = matches!(
            envelope.event,
            AppEvent::ChatDelta { .. }
                | AppEvent::ChatCompleted { .. }
                | AppEvent::AgentStep { .. }
        );
        if !is_chat {
            return false;
        }
        if envelope.seq <= self.last_chat_seq {
            return true;
        }
        self.last_chat_seq = envelope.seq;

        match &envelope.event {
            AppEvent::ChatDelta {
                session_id,
                message_id,
                delta,
            } => {
                let key = (*session_id, *message_id);
                let Some(draft) = self.drafts.get_mut(&key) else {
                    return true;
                };
                if !draft.streaming {
                    return true;
                }
                draft.content.push_str(delta);
                if self.current_session == Some(*session_id) {
                    if let Some(message) = self
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|item| item.id == *message_id)
                    {
                        if message.streaming
                            && message.content.len() + delta.len() == draft.content.len()
                        {
                            message.content.push_str(delta);
                        } else {
                            message.content.clone_from(&draft.content);
                        }
                        message.streaming = true;
                    }
                }
                true
            }
            AppEvent::ChatCompleted {
                session_id,
                message_id,
                outcome,
            } => {
                let key = (*session_id, *message_id);
                // A receipt can be delivered after resync, cancellation, or deletion.
                // Only the matching live draft owns this completion.
                let Some(mut final_view) = self.drafts.remove(&key) else {
                    return true;
                };
                if self
                    .active_for(*session_id)
                    .is_some_and(|r| r.message_id == *message_id)
                {
                    self.active_replies.remove(session_id);
                }
                final_view.streaming = false;
                final_view.cancelled = matches!(outcome, ChatOutcome::Cancelled { .. });
                final_view.error = None;
                match outcome {
                    ChatOutcome::Completed { content, model, .. } => {
                        final_view.content.clone_from(content);
                        if !model.is_empty() {
                            final_view.model.clone_from(model);
                        }
                    }
                    ChatOutcome::Cancelled { partial } => {
                        if !partial.is_empty() {
                            final_view.content.clone_from(partial);
                        }
                    }
                    ChatOutcome::Failed { message } => {
                        // Keep the explanation and original offsets of the operations.
                        final_view.error = Some(message.clone());
                    }
                }
                if self.loading_messages == Some(*session_id)
                    || !matches!(
                        outcome,
                        ChatOutcome::Completed {
                            persisted: true,
                            ..
                        }
                    )
                {
                    self.ephemeral.insert(key, final_view.clone());
                } else {
                    self.ephemeral.remove(&key);
                }
                if self.current_session == Some(*session_id) {
                    if let Some(entry) = self
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|item| item.id == *message_id)
                    {
                        *entry = final_view;
                    } else {
                        self.messages.push(final_view);
                    }
                }
                true
            }
            AppEvent::AgentStep {
                session_id,
                message_id,
                step,
            } => {
                let key = (*session_id, *message_id);
                if let Some(draft) = self.drafts.get_mut(&key) {
                    let index = merge_step(&mut draft.steps, step);
                    if self.current_session == Some(*session_id) {
                        if let Some(message) =
                            self.messages.iter_mut().rev().find(|m| m.id == *message_id)
                        {
                            if index == message.steps.len() && draft.steps.len() == index + 1 {
                                message.steps.push(step.clone());
                            } else if message.steps.len() == draft.steps.len()
                                && message
                                    .steps
                                    .get(index)
                                    .is_some_and(|old| old.step_id == step.step_id)
                            {
                                message.steps[index].clone_from(step);
                            } else {
                                message.steps.clone_from(&draft.steps);
                            }
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn reply_steps(
        &self,
        session: SessionId,
        turn: MessageId,
    ) -> Option<&[AgentToolStep]> {
        self.drafts
            .get(&(session, turn))
            .map(|draft| draft.steps.as_slice())
    }

    /// Running reply for a specific session.
    pub fn active_for(&self, session_id: SessionId) -> Option<&ActiveReply> {
        self.active_replies.get(&session_id)
    }

    pub(crate) fn running_replies(&self) -> impl Iterator<Item = &ActiveReply> {
        self.active_replies.values()
    }

    /// Running reply of the currently selected session.
    pub fn current_active(&self) -> Option<&ActiveReply> {
        self.current_session
            .and_then(|session_id| self.active_replies.get(&session_id))
    }

    /// Whether the selected session currently has a streaming reply.
    pub fn active_in_current(&self) -> bool {
        self.current_active().is_some()
    }

    /// Whether any session has a running reply.
    pub fn any_active(&self) -> bool {
        !self.active_replies.is_empty()
    }

    /// Task id of the selected session's active streaming reply.
    pub fn active_task_id(&self) -> Option<TaskId> {
        self.current_active().map(|active| active.task_id)
    }

    /// Whether some other session has a running reply.
    pub fn active_in_other_session(&self) -> bool {
        self.active_replies
            .keys()
            .any(|session| Some(*session) != self.current_session)
    }

    /// Snapshot only the identities. SQLite lookup runs on the background executor.
    pub(crate) fn missing_receipts(&self, snapshot: &TaskSnapshot) -> Vec<ActiveReply> {
        let active: HashSet<_> = snapshot.active.iter().map(|t| t.id).collect();
        self.active_replies
            .values()
            .filter(|r| !active.contains(&r.task_id))
            .cloned()
            .collect()
    }

    /// A late completion, deletion or replacement can win while the lookup is
    /// running. Reconcile just that one turn, never replace a session's history.
    pub(crate) fn reconcile_receipt(
        &mut self,
        reply: &ActiveReply,
        saved: Option<ChatMessageView>,
    ) -> bool {
        let key = (reply.session_id, reply.message_id);
        if self.active_replies.get(&reply.session_id) != Some(reply) {
            return false;
        }
        self.active_replies.remove(&reply.session_id);
        let mut draft = self.drafts.remove(&key);
        let mut recovered = saved.filter(|m| m.id == reply.message_id);
        if let Some(view) = &mut recovered {
            if let Some(live) = draft.take() {
                if view.steps.is_empty() {
                    view.steps = live.steps;
                }
                if view.error.is_some() || view.cancelled {
                    view.content = live.content;
                }
            }
        } else if let Some(mut view) = draft {
            view.streaming = false;
            view.error =
                Some("回复状态未知：任务已结束但未收到完成事件，请检查会话记录后重试".into());
            recovered = Some(view);
        }
        if let Some(view) = recovered {
            if self.current_session == Some(reply.session_id) {
                if let Some(current) = self
                    .messages
                    .iter_mut()
                    .rev()
                    .find(|m| m.id == reply.message_id)
                {
                    *current = view.clone();
                } else {
                    self.messages.push(view.clone());
                }
            }
            self.ephemeral.insert(key, view);
        }
        true
    }
    /// Builds request turns from persisted/visible history, excluding streaming
    /// placeholders and cancelled in-memory fragments.
    pub fn prompt_turns(&self) -> Vec<ChatTurn> {
        let mut turns = vec![ChatTurn::new(
            "system",
            "你是 Airlock 超能模式的运维助手。回答要简洁、诚实；只根据已经观察到的证据下结论，不要编造未执行的命令结果。",
        )];
        let history: Vec<&ChatMessageView> = self
            .messages
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                !(m.role == "user"
                    && self
                        .messages
                        .get(i + 1)
                        .is_some_and(|next| next.role == "user"))
            })
            .map(|(_, m)| m)
            .filter(|message| !message.streaming && !message.cancelled && message.error.is_none())
            .filter(|message| message.role == "user" || message.role == "assistant")
            .collect();
        let start = history.len().saturating_sub(MAX_PROMPT_MESSAGES);
        for message in &history[start..] {
            Self::append_updates(&mut turns, &message.steps);
            turns.push(ChatTurn::new(message.role.clone(), message.content.clone()));
        }
        turns
    }

    fn append_updates(turns: &mut Vec<ChatTurn>, steps: &[AgentToolStep]) {
        for update in steps
            .iter()
            .filter(|s| crate::gpui_chat::steering::is_receipt(s))
        {
            turns.push(ChatTurn::new("user", update.output.clone()));
        }
    }

    /// Prompt turns for a specific session using its persisted history.
    pub fn prompt_turns_for(store: &Store, session_id: SessionId) -> Vec<ChatTurn> {
        let mut turns = vec![ChatTurn::new(
            "system",
            "你是 Airlock 超能模式的运维助手。回答要简洁、诚实；只根据已经观察到的证据下结论，不要编造未执行的命令结果。",
        )];
        let records = store.list_messages(session_id).unwrap_or_default();
        let history: Vec<_> = records
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                !(m.role == "user" && records.get(i + 1).is_some_and(|next| next.role == "user"))
            })
            .map(|(_, m)| m)
            .filter(|message| {
                (message.role == "user" || message.role == "assistant")
                    && !message.content.trim().is_empty()
            })
            .collect();
        let start = history.len().saturating_sub(MAX_PROMPT_MESSAGES);
        let receipts = store.list_message_steps(session_id).unwrap_or_default();
        for message in &history[start..] {
            if let Some(steps) = receipts.get(&message.id) {
                Self::append_updates(&mut turns, steps);
            }
            turns.push(ChatTurn::new(message.role.clone(), message.content.clone()));
        }
        turns
    }
}

pub(crate) fn load_receipt(store: &Store, reply: &ActiveReply) -> Option<ChatMessageView> {
    match store.reply_receipt(reply.session_id, reply.message_id) {
        Ok(Some((record, steps))) => {
            let mut view = ChatMessageView::from(record);
            view.steps = steps;
            Some(view)
        }
        Ok(None) => None,
        Err(_) => {
            log::warn!("无法恢复本轮记录 {}", reply.message_id);
            None
        }
    }
}

pub(crate) fn load_session_messages(
    store: &Store,
    session_id: SessionId,
) -> Result<Vec<ChatMessageView>, String> {
    let records = store
        .list_messages(session_id)
        .map_err(|error| format!("加载消息失败：{error}"))?;
    let mut steps = store.list_message_steps(session_id).unwrap_or_default();
    let labels = store.request_labels(session_id).unwrap_or_default();
    let mut previews = store.previews(session_id).unwrap_or_default();
    let mut history = crate::legacy::cards::for_session(store, session_id).unwrap_or_default();
    Ok(records
        .into_iter()
        .map(|record| {
            let mut view = ChatMessageView::from(record);
            if let Some(items) = previews.remove(&view.id) {
                view.previews = crate::attachments::sent::snapshot(&items);
            }
            view.sent_access = labels
                .get(&view.id)
                .map(|s| rust_ops_agent::PermissionMode::from_wire(s));
            if let Some(cards) = history.remove(&view.id) {
                view.history_layout = cards;
            }
            if let Some(stored) = steps.remove(&view.id) {
                view.steps = stored;
            }
            view
        })
        .collect())
}

fn merge_step(steps: &mut Vec<AgentToolStep>, step: &AgentToolStep) -> usize {
    if let Some(i) = steps.iter().rposition(|s| s.step_id == step.step_id) {
        steps[i].clone_from(step);
        i
    } else {
        steps.push(step.clone());
        steps.len() - 1
    }
}
#[cfg(test)]
#[path = "chat_state_tests.rs"]
mod tests;
