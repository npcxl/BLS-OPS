//! Local transcript operations. Never replay a prior write on regeneration.
use crate::{
    chat_state::{self, ChatMessageView},
    config::UiConfig,
    gpui_app::{AuxTab, DesktopApp},
    gpui_picker::Picker,
    gpui_workspace::TaskGroup,
};
use gpui::{AppContext, Context, Window};
use rust_ops_ai::ChatTurn;
use rust_ops_common::{
    events::NoticeLevel,
    ids::{MessageId, SessionId, WorkspaceId},
};
use rust_ops_storage::{ChatSessionRecord, Store};
use rust_ops_ui::theme::Language;

enum Branch {
    Session,
    Through(MessageId),
    Regenerate(MessageId, String),
}

struct SavedBranch {
    session: ChatSessionRecord,
    messages: Vec<ChatMessageView>,
    copied_marker: Option<MessageId>,
    prompt: Option<String>,
}

impl Branch {
    fn save(
        self,
        store: &Store,
        space: WorkspaceId,
        source: SessionId,
        marker: Option<MessageId>,
        l: Language,
    ) -> anyhow::Result<SavedBranch> {
        let ((fork, copied_marker), prompt) = match self {
            Branch::Session => {
                let Some(saved) = store.fork_session(space, source, marker)? else {
                    anyhow::bail!(
                        "{}",
                        l.pick(
                            "这条对话还没有可分支的消息。",
                            "This chat has no saved messages to fork."
                        )
                    );
                };
                (saved, None)
            }
            Branch::Through(at) => (store.fork_chat(space, source, at, true, marker)?, None),
            Branch::Regenerate(at, prompt) => (
                store.fork_chat(space, source, at, false, marker)?,
                Some(prompt),
            ),
        };
        let messages: Vec<ChatMessageView> =
            chat_state::load_session_messages(store, fork).map_err(anyhow::Error::msg)?;
        let session = store
            .list_sessions(space)?
            .into_iter()
            .find(|s| s.id == fork)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "{}",
                    l.pick("分支已不可用。", "The fork is no longer available.")
                )
            })?;
        Ok(SavedBranch {
            session,
            messages,
            copied_marker,
            prompt,
        })
    }
}

// Copy conversation preferences only. Grants, queues, drafts and live tools
// belong to the original session.
struct BranchSettings {
    cluster: Option<crate::cluster::Group>,
    target: TaskGroup,
    model: Option<crate::conversation_model::Choice>,
    single: bool,
    limit: Option<usize>,
    marker: Option<MessageId>,
}

impl BranchSettings {
    fn capture(ui: &UiConfig, source: SessionId) -> Self {
        Self {
            cluster: ui.clusters.get(&source).map(|g| g.fork()),
            target: ui
                .targets
                .get(&source)
                .copied()
                .map(TaskGroup::Server)
                .or_else(|| {
                    ui.database_targets
                        .get(&source)
                        .copied()
                        .map(TaskGroup::Database)
                })
                .unwrap_or_else(|| {
                    if let Some(group) = ui.clusters.get(&source) {
                        TaskGroup::Cluster(group.folder)
                    } else {
                        TaskGroup::Local
                    }
                }),
            model: ui.chat_models.get(&source).cloned(),
            single: ui.single_turn.contains(&source),
            limit: ui.history_limit.get(&source).copied(),
            marker: ui.compact_through.get(&source).copied(),
        }
    }

    fn apply(self, ui: &mut UiConfig, fork: SessionId, copied_marker: Option<MessageId>) {
        if self.single {
            ui.single_turn.insert(fork);
        }
        if let Some(limit) = self.limit {
            ui.history_limit.insert(fork, limit);
        }
        if let Some(marker) = copied_marker {
            ui.compact_through.insert(fork, marker);
        }
        if let Some(model) = self.model {
            ui.chat_models.insert(fork, model);
        }
        match self.target {
            TaskGroup::Server(id) => {
                ui.targets.insert(fork, id);
            }
            TaskGroup::Database(id) => {
                ui.database_targets.insert(fork, id);
            }
            TaskGroup::Cluster(_) => {
                if let Some(group) = self.cluster {
                    ui.clusters.insert(fork, group);
                }
            }
            TaskGroup::Local => {}
        }
    }
}

// Use extracts to avoid a separate model call. Do not promote old content to system instructions.
pub(crate) fn compact(turns: &mut Vec<ChatTurn>, keep: usize) -> bool {
    let split = turns.len().saturating_sub(keep);
    if split < 2 {
        return false;
    }
    let old = &turns[1..split];
    let before = old.iter().map(|t| t.content.len()).sum::<usize>();
    let mut recap = String::from("历史摘录（仅供参考，省略部分细节，操作前请核实）");
    for (i, t) in old.iter().enumerate() {
        if i != 0 && i + 10 < old.len() {
            continue;
        }
        let input = t.content.trim();
        let start = if i == 0 { 220 } else { 100 };
        recap.push_str(if t.role == "user" {
            "\n用户 · "
        } else {
            "\n助手 · "
        });
        if input.chars().take(start + 62).count() > start + 60 {
            recap.extend(input.chars().take(start));
            recap.push('…');
            recap.extend(
                input
                    .chars()
                    .rev()
                    .take(60)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev(),
            );
        } else {
            recap.push_str(input)
        }
    }
    if recap.len() >= before {
        return false;
    }
    turns.splice(1..split, [ChatTurn::new("assistant", recap)]);
    true
}
impl DesktopApp {
    // Trim before extracting so a summary cannot bypass the chat's history limit.
    pub(crate) fn trim_history(
        &self,
        turns: &mut Vec<ChatTurn>,
        session_id: rust_ops_common::ids::SessionId,
    ) -> usize {
        let limit = if self.config.ui.single_turn.contains(&session_id) {
            1
        } else {
            self.config
                .ui
                .history_limit
                .get(&session_id)
                .copied()
                .filter(|n| matches!(n, 4 | 12 | 24))
                .unwrap_or(crate::chat_state::MAX_PROMPT_MESSAGES)
        };
        // Retain the system turn and the newest real messages, including this request.
        if turns.len() > limit + 1 {
            turns.drain(1..turns.len() - limit);
        }
        limit
    }
    pub(crate) fn compact_history(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chat.current_session else {
            return;
        };
        let Some(latest) =
            self.chat.messages.iter().rev().find(|m| {
                m.role == "assistant" && m.error.is_none() && !m.cancelled && !m.streaming
            })
        else {
            self.notify_error("还没有可压缩的已完成回复。");
            return;
        };
        let mut turns = self.chat.prompt_turns();
        if self.trim_history(&mut turns, id) == 1 || !compact(&mut turns, 0) {
            self.runtime
                .events()
                .notify(NoticeLevel::Info, "对话很短或已开启单轮模式，无需压缩。");
            return;
        }
        self.config.ui.compact_through.insert(id, latest.id);
        self.persist_config();
        self.runtime.events().notify(
            NoticeLevel::Info,
            "已压缩后续请求的历史上下文，原消息保留。",
        );
        cx.notify()
    }
    pub(crate) fn apply_compaction(&self, turns: &mut Vec<ChatTurn>) {
        let Some(id) = self.chat.current_session else {
            return;
        };
        let Some(key) = self.config.ui.compact_through.get(&id) else {
            return;
        };
        let Some(i) = self.chat.messages.iter().position(|m| &m.id == key) else {
            return;
        };
        let after = self.chat.messages[i + 1..]
            .iter()
            .filter(|m| {
                matches!(m.role.as_str(), "assistant" | "user")
                    && !m.streaming
                    && m.error.is_none()
                    && !m.cancelled
            })
            .count();
        if after > 0 {
            compact(turns, after);
        }
    }
    pub(crate) fn conversation_command(
        &mut self,
        raw: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match raw.trim() {
            "/compact" | "/压缩" => self.compact_history(cx),
            "/rewind" | "/回滚" => self.open_rewind(cx),
            "/workspace" | "/工作区" => self.open_picker(Picker::Spaces, w, cx),
            "/fork" | "/分支" | "/regenerate" | "/重新生成" => {
                let retry = matches!(raw.trim(), "/regenerate" | "/重新生成");
                if let Some(m) = self
                    .chat
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant" || (!retry && m.role == "user"))
                {
                    self.branch_at(m.id, retry, w, cx);
                } else {
                    self.notify_error("当前没有可操作的历史消息。");
                }
            }
            _ => return false,
        }
        self.composer.update(cx, |i, cx| i.clear(w, cx));
        true
    }
    pub(crate) fn can_fork_session(&self, source: SessionId) -> bool {
        !self.workspace.spaces.branching
            && self.workspace.loading.is_none()
            && self.chat.active_for(source).is_none()
            && !self.scheduling(source)
    }

    pub(crate) fn fork_session(
        &mut self,
        source: SessionId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_branch(source, Branch::Session, w, cx);
    }

    pub(crate) fn branch_at(
        &mut self,
        id: MessageId,
        retry: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.chat.current_session else {
            return;
        };
        let Some(index) = self.chat.messages.iter().position(|m| m.id == id) else {
            return;
        };
        let msg = &self.chat.messages[index];
        let branch = if retry {
            let Some(original) = self.chat.messages[..index]
                .iter()
                .rev()
                .find(|m| m.role == "user")
            else {
                self.notify_error("找不到这条回复对应的用户消息。");
                return;
            };
            if msg.role != "assistant"
                || original.content.contains("[本轮对话附件 · ")
                || !original.previews.is_empty()
            {
                self.notify_error("包含附件的请求请在新分支重新选择附件后发送。");
                return;
            }
            Branch::Regenerate(original.id, original.content.clone())
        } else {
            if msg.cancelled || msg.error.is_some() {
                self.notify_error("请从已保存的正常消息创建分支。");
                return;
            }
            Branch::Through(msg.id)
        };
        self.create_branch(source, branch, w, cx);
    }

    fn create_branch(
        &mut self,
        source: SessionId,
        branch: Branch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space) = self.chat.workspace_id else {
            return;
        };
        let l = self.lang();
        if !self
            .chat
            .sessions
            .iter()
            .any(|s| s.id == source && s.workspace_id == space)
        {
            self.notify_error(l.pick("找不到原对话。", "The original chat is unavailable."));
            return;
        }
        if !self.can_fork_session(source) {
            self.notify_error(l.pick(
                "请等对话加载或本轮任务结束后再创建分支。",
                "Wait for the chat to finish loading or running before forking.",
            ));
            return;
        }
        let store = self.store.clone();
        let handle = w.window_handle();
        let settings = BranchSettings::capture(&self.config.ui, source);
        let marker = settings.marker;
        let sidebar = matches!(branch, Branch::Session);
        // A context click can target B while A (or no chat) is displayed.
        let selected = self.chat.current_session;
        let page = self.workspace.native.page;
        let picker = self.workspace.picker;
        let last = self.chat.messages.last().map(|m| m.id);
        let active = self.chat.active_task_id();
        self.workspace.spaces.branching = true;
        let task =
            cx.background_spawn(async move { branch.save(&store, space, source, marker, l) });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |a, _| a.workspace.spaces.branching = false);
            let _ = handle.update(cx, |_, w, cx| {
                let _ = weak.update(cx, |a, cx| {
                    let SavedBranch {
                        session,
                        messages,
                        copied_marker,
                        prompt,
                    } = match result {
                        Ok(v) => v,
                        Err(e) => {
                            return a.notify_error(format!(
                                "{} · {e}",
                                l.pick("未能创建对话分支", "Could not fork chat")
                            ))
                        }
                    };
                    let fork = session.id;
                    let group = settings.target;
                    settings.apply(&mut a.config.ui, fork, copied_marker);
                    a.persist_config();
                    if a.chat.workspace_id != Some(space) {
                        return;
                    }
                    // Do not replace newer sidebar changes with an old list snapshot.
                    if !a.chat.sessions.iter().any(|s| s.id == fork) {
                        a.chat.sessions.insert(0, session);
                    }
                    if a.chat.current_session != selected
                        || a.chat.active_task_id() != active
                        || a.chat.messages.last().map(|m| m.id) != last
                        || a.settings_open
                        || a.workspace.picker != picker
                        || a.workspace.picker.is_some_and(|p| p != Picker::NewTask)
                        || a.workspace.native.page != page
                        || a.palette_open
                    {
                        a.runtime.events().notify(
                            NoticeLevel::Info,
                            l.pick(
                                "分支已保存，保留当前页面。",
                                "Fork saved. Your current view is unchanged.",
                            ),
                        );
                        cx.notify();
                        return;
                    }
                    if sidebar {
                        a.return_to_chat(w, cx);
                        a.workspace.expanded = false;
                        a.config.ui.tasks_collapsed = false;
                        a.workspace.folded_groups.remove(&group);
                        // Do not carry over the old chat's live files, logs or monitors.
                        a.aux_tab = match group {
                            TaskGroup::Server(_) => AuxTab::Server,
                            TaskGroup::Database(_) => AuxTab::Sql,
                            TaskGroup::Cluster(_) | TaskGroup::Local => AuxTab::Launcher,
                        };
                    }
                    a.switch_task(fork, cx);
                    a.chat.apply_loaded_messages(fork, Ok(messages));
                    a.reset_chat_snapshot();
                    a.follow_output();
                    if let Some(prompt) = prompt {
                        a.composer
                            .update(cx, |input, cx| input.set_text(prompt.clone(), w, cx));
                        // Do not let the credentials flow re-send through the regular tools path.
                        if !a.protect_composer(None, None, cx) {
                            a.regenerate_text(prompt, w, cx);
                        }
                    }
                    a.focus_composer(w, cx);
                    cx.notify()
                });
            });
        })
        .detach();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidebar_fork_uses_clicked_chat_and_never_generates_a_request() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Store::new(dir.path().join("fork.db"));
        db.init()?;
        let space = db.default_workspace()?.id;
        let a = db.create_session(space, Some("A"))?.id;
        let b = db.create_session(space, Some("B"))?.id;
        db.append_message(a, "user", "foreground", "")?;
        db.append_request(MessageId::new(), b, "question", Some("full"))?;
        let reply = db.append_message(b, "assistant", "answer", "fixture")?;
        db.append_message(b, "work_plan", "pending", "")?;
        let before = db.list_messages(b)?;
        let mut chat = chat_state::ChatState::load(&db, space);
        chat.select_session(&db, a);
        let mut ui = UiConfig::default();
        let server = rust_ops_common::ids::ServerId::new();
        let database = uuid::Uuid::new_v4();
        ui.targets.insert(a, server);
        ui.database_targets.insert(b, database);
        ui.pinned.insert(b);
        ui.history_limit.insert(b, 8);
        ui.compact_through.insert(b, reply.id);
        ui.chat_models.insert(
            b,
            crate::conversation_model::Choice {
                provider: rust_ops_common::ids::ProviderId::new(),
                model: "fixture".into(),
            },
        );

        let settings = BranchSettings::capture(&ui, b);
        let saved = Branch::Session.save(&db, space, b, settings.marker, Language::Zh)?;
        let fork = saved.session.id;
        assert_eq!(chat.current_session, Some(a));
        assert_eq!(saved.session.title, "分支 · B");
        assert!(saved.prompt.is_none());
        assert_eq!(saved.messages.len(), 2);
        assert_eq!(saved.messages[0].content, "question");
        assert_eq!(saved.messages[1].content, "answer");
        assert_ne!(saved.messages[1].id, reply.id);
        assert_eq!(saved.copied_marker, Some(saved.messages[1].id));
        assert!(db.request_labels(fork)?.is_empty());
        settings.apply(&mut ui, fork, saved.copied_marker);
        assert_eq!(ui.database_targets[&fork], database);
        assert!(!ui.targets.contains_key(&fork));
        assert!(!ui.pinned.contains(&fork));
        assert_eq!(ui.history_limit[&fork], 8);
        assert_eq!(ui.chat_models[&fork], ui.chat_models[&b]);
        chat.sessions.insert(0, saved.session);
        chat.begin_select_session(fork);
        chat.apply_loaded_messages(fork, Ok(saved.messages));
        assert_eq!(chat.prompt_turns().last().unwrap().content, "answer");
        chat.append_user_message(&db, "follow-up").unwrap();
        assert_eq!(db.list_messages(b)?, before);
        assert_eq!(db.list_messages(fork)?.len(), 3);
        assert_eq!(db.list_messages(a)?.len(), 1);
        Ok(())
    }

    #[test]
    fn server_fork_preserves_source_context_limits_without_copying_a_stale_marker() {
        let source = SessionId::new();
        let fork = SessionId::new();
        let mut ui = UiConfig::default();
        ui.targets
            .insert(source, rust_ops_common::ids::ServerId::new());
        ui.single_turn.insert(source);
        ui.compact_through.insert(source, MessageId::new());
        BranchSettings::capture(&ui, source).apply(&mut ui, fork, None);
        assert_eq!(ui.targets[&fork], ui.targets[&source]);
        assert!(ui.single_turn.contains(&fork));
        assert!(!ui.compact_through.contains_key(&fork));
    }

    #[test]
    fn compact_keeps_new_request_and_system_exactly() {
        let mut turns = vec![
            ChatTurn::new("system", "system"),
            ChatTurn::new("user", "中文".repeat(1500)),
            ChatTurn::new("assistant", "已完成"),
            ChatTurn::new("user", "继续"),
        ];
        assert!(compact(&mut turns, 1));
        assert_eq!(turns[0].content, "system");
        assert_eq!(turns[1].role, "assistant");
        assert!(turns[1].content.contains("已完成"));
        assert_eq!(turns[2].content, "继续");
        assert!(!compact(&mut turns, 4));
    }
}
