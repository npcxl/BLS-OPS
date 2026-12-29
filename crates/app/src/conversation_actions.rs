//! Local transcript operations. Never replay a prior write on regeneration.
use crate::{
    chat_state::{self, ChatMessageView},
    gpui_app::DesktopApp,
    gpui_picker::Picker,
};
use gpui::{AppContext, Context, Window};
use rust_ops_ai::ChatTurn;
use rust_ops_common::{events::NoticeLevel, ids::MessageId};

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
    pub(crate) fn branch_at(
        &mut self,
        id: MessageId,
        retry: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(space), Some(source)) = (self.chat.workspace_id, self.chat.current_session)
        else {
            return;
        };
        if self.workspace.loading.is_some()
            || self.chat.active_in_current()
            || self.workspace.spaces.branching
        {
            self.notify_error("请等本轮结束后再创建分支。");
            return;
        }
        let Some(index) = self.chat.messages.iter().position(|m| m.id == id) else {
            return;
        };
        let msg = &self.chat.messages[index];
        let (at, prompt) = if retry {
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
            (original.id, Some(original.content.clone()))
        } else {
            if msg.cancelled || msg.error.is_some() {
                self.notify_error("请从已保存的正常消息创建分支。");
                return;
            }
            (msg.id, None)
        };
        let store = self.store.clone();
        let handle = w.window_handle();
        let model = self.config.ui.chat_models.get(&source).cloned();
        let server = self.config.ui.targets.get(&source).copied();
        let database = self.config.ui.database_targets.get(&source).cloned();
        let last = self.chat.messages.last().map(|m| m.id);
        let marker = self.config.ui.compact_through.get(&source).copied();
        self.workspace.spaces.branching = true;
        let task = cx.background_spawn(async move {
            let (fork, copied_marker) = store.fork_chat(space, source, at, !retry, marker)?;
            let messages: Vec<ChatMessageView> =
                chat_state::load_session_messages(&store, fork).map_err(anyhow::Error::msg)?;
            Ok::<_, anyhow::Error>((fork, store.list_sessions(space)?, messages, copied_marker))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |a, _| a.workspace.spaces.branching = false);
            let _ = handle.update(cx, |_, w, cx| {
                let _ = weak.update(cx, |a, cx| {
                    let (fork, sessions, messages, copied_marker) = match result {
                        Ok(v) => v,
                        Err(e) => return a.notify_error(format!("未能创建对话分支 · {e}")),
                    };
                    // Respect the source history boundary before any automatic text regeneration.
                    if a.config.ui.single_turn.contains(&source) {
                        a.config.ui.single_turn.insert(fork);
                    }
                    if let Some(limit) = a.config.ui.history_limit.get(&source).copied() {
                        a.config.ui.history_limit.insert(fork, limit);
                    }
                    if let Some(marker) = copied_marker {
                        a.config.ui.compact_through.insert(fork, marker);
                    }
                    if let Some(model) = model {
                        a.config.ui.chat_models.insert(fork, model);
                    }
                    if let Some(server) = server {
                        a.config.ui.targets.insert(fork, server);
                    }
                    if let Some(database) = database {
                        a.config.ui.database_targets.insert(fork, database);
                    }
                    a.persist_config();
                    if a.chat.workspace_id != Some(space) {
                        return;
                    }
                    a.chat.apply_sessions(sessions);
                    if a.chat.current_session != Some(source)
                        || a.chat.active_in_current()
                        || a.chat.messages.last().map(|m| m.id) != last
                        || a.settings_open
                        || a.workspace.picker.is_some()
                        || a.workspace.native.page.is_some()
                    {
                        a.runtime.events().notify(
                            NoticeLevel::Info,
                            "新分支已保存，当前视图已变化，未自动发送。",
                        );
                        cx.notify();
                        return;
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
