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
    /// Last applied chat event sequence, guarding against duplicate delivery.
    last_chat_seq: u64,
}

impl ChatState {
    /// Loads sessions for `workspace_id`, creates a first session when the
    /// workspace is empty, and selects the most recent session.
    pub fn load(store: &Store, workspace_id: WorkspaceId) -> Self {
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
                if let Some(first) = state.sessions.first().map(|session| session.id) {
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
                if self
                    .active_replies
                    .get(session_id)
                    .is_some_and(|reply| reply.message_id == *message_id)
                {
                    self.active_replies.remove(session_id);
                }
                let draft = self.drafts.remove(&key);
                let created_at = draft
                    .as_ref()
                    .map_or_else(Store::now, |view| view.created_at);
                let model = draft
                    .as_ref()
                    .map(|view| view.model.clone())
                    .unwrap_or_default();

                let final_view = match outcome {
                    ChatOutcome::Completed { content, model } => {
                        let mut view = draft.unwrap_or(ChatMessageView {
                            id: *message_id,
                            role: "assistant".to_owned(),
                            content: String::new(),
                            model: model.clone(),
                            created_at,
                            streaming: false,
                            cancelled: false,
                            error: None,
                            steps: Vec::new(),
                            sent_access: None,
                            previews: Default::default(),
                            history_layout: Default::default(),
                        });
                        view.content = content.clone();
                        if !model.is_empty() {
                            view.model = model.clone();
                        }
                        view.streaming = false;
                        view.cancelled = false;
                        view.error = None;
                        view
                    }
                    ChatOutcome::Cancelled { partial } => {
                        let mut view = draft.unwrap_or(ChatMessageView {
                            id: *message_id,
                            role: "assistant".to_owned(),
                            content: String::new(),
                            model,
                            created_at,
                            streaming: false,
                            cancelled: true,
                            error: None,
                            steps: Vec::new(),
                            sent_access: None,
                            previews: Default::default(),
                            history_layout: Default::default(),
                        });
                        if !partial.is_empty() {
                            view.content.clone_from(partial);
                        }
                        view.streaming = false;
                        view.cancelled = true;
                        view.error = None;
                        view
                    }
                    ChatOutcome::Failed { message } => {
                        let mut view = draft.unwrap_or(ChatMessageView {
                            id: *message_id,
                            role: "assistant".to_owned(),
                            content: String::new(),
                            model,
                            created_at,
                            streaming: false,
                            cancelled: false,
                            error: None,
                            steps: Vec::new(),
                            sent_access: None,
                            previews: Default::default(),
                            history_layout: Default::default(),
                        });
                        // The error has its own card. Keep any streamed explanation
                        // and the original offsets of the operations above it.
                        view.streaming = false;
                        view.cancelled = false;
                        view.error = Some(message.clone());
                        view
                    }
                };

                self.ephemeral.insert(key, final_view.clone());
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
                    merge_step(&mut draft.steps, step);
                    if self.current_session == Some(*session_id) {
                        if let Some(message) = self
                            .messages
                            .iter_mut()
                            .rev()
                            .find(|item| item.id == *message_id)
                        {
                            message.steps = draft.steps.clone();
                        }
                    }
                } else if self.current_session == Some(*session_id) {
                    if let Some(message) = self
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|item| item.id == *message_id)
                    {
                        merge_step(&mut message.steps, step);
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub(crate) fn reply_requests_input(&self, session: SessionId, turn: MessageId) -> bool {
        self.drafts.get(&(session, turn)).is_some_and(|draft| {
            rust_ops_agent::question::Question::from_steps(&draft.steps).is_some()
        })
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

    /// Reconciles running replies after an event-lag resync. A reply whose task
    /// is no longer active but never produced `ChatCompleted` must not stay in
    /// the streaming state forever.
    /// Returns only the replies retired by this snapshot, so their queues can
    /// stop waiting without guessing whether the missing completion succeeded.
    pub fn reconcile_with_snapshot(
        &mut self,
        snapshot: &TaskSnapshot,
        store: &Store,
    ) -> Vec<ActiveReply> {
        let active_tasks: HashSet<TaskId> = snapshot.active.iter().map(|info| info.id).collect();
        let orphaned: Vec<ActiveReply> = self
            .active_replies
            .values()
            .filter(|reply| !active_tasks.contains(&reply.task_id))
            .cloned()
            .collect();
        for reply in &orphaned {
            if self
                .active_replies
                .get(&reply.session_id)
                .is_some_and(|current| current.message_id == reply.message_id)
            {
                self.active_replies.remove(&reply.session_id);
            }
            let draft = self.drafts.remove(&(reply.session_id, reply.message_id));
            let persisted = load_session_messages(store, reply.session_id).unwrap_or_default();
            let persisted_has = persisted
                .iter()
                .any(|message| message.id == reply.message_id);
            let mut unknown = draft.unwrap_or(ChatMessageView {
                id: reply.message_id,
                role: "assistant".to_owned(),
                content: String::new(),
                model: String::new(),
                created_at: Store::now(),
                streaming: false,
                cancelled: false,
                error: None,
                steps: Vec::new(),
                sent_access: None,
                previews: Default::default(),
                history_layout: Default::default(),
            });
            if !persisted_has {
                unknown.streaming = false;
                unknown.error = Some(
                    "回复状态未知：任务已结束但未收到完成事件，请检查会话记录后重试".to_owned(),
                );
                self.ephemeral
                    .insert((reply.session_id, reply.message_id), unknown.clone());
            }
            if self.current_session == Some(reply.session_id) {
                self.messages = persisted;
                self.overlay_messages(reply.session_id);
                if !persisted_has
                    && !self
                        .messages
                        .iter()
                        .any(|message| message.id == reply.message_id)
                {
                    self.messages.push(unknown);
                }
            }
        }
        orphaned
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

pub(crate) fn load_session_messages(
    store: &Store,
    session_id: SessionId,
) -> Result<Vec<ChatMessageView>, String> {
    let records = store
        .list_messages(session_id)
        .map_err(|error| format!("加载消息失败：{error}"))?;
    let steps = store.list_message_steps(session_id).unwrap_or_default();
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
            if let Some(stored) = steps.get(&view.id) {
                view.steps = stored.clone();
            }
            view
        })
        .collect())
}

fn merge_step(steps: &mut Vec<AgentToolStep>, step: &AgentToolStep) {
    if let Some(existing) = steps.iter_mut().find(|item| item.step_id == step.step_id) {
        *existing = step.clone();
    } else {
        steps.push(step.clone());
    }
}

#[cfg(test)]
#[path = "chat_state_tests.rs"]
mod tests;
