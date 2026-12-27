//! Local message search supplements the synchronous title-bar results. Keep the
//! keyboard selection stable even when the database finishes between keystrokes.
use gpui::{px, AppContext, Context, Window};
use rust_ops_common::ids::{MessageId, SessionId};
use rust_ops_storage::chat::MessageHit;
use rust_ops_ui::theme::Language;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use uuid::Uuid;

use crate::{
    gpui_app::DesktopApp,
    gpui_commands::{filter_commands, CommandAction, CommandEntry},
};

#[derive(Default)]
pub(crate) struct MessageSearch {
    ticket: Option<Uuid>,
    hits: Vec<MessageHit>,
    failed: bool,
    jump: Option<(SessionId, MessageId)>,
    marker: Option<(MessageId, Uuid)>,
}

impl MessageSearch {
    pub(super) fn clear_query(&mut self) {
        self.ticket = None;
        self.hits.clear();
        self.failed = false;
    }

    pub(crate) fn clear_jump(&mut self) {
        self.jump = None;
        self.marker = None;
    }

    pub(crate) fn highlighted(&self, id: MessageId) -> bool {
        self.marker.is_some_and(|(hit, _)| hit == id)
    }

    pub(super) fn status(&self, l: Language) -> Option<&'static str> {
        if self.ticket.is_some() {
            Some(l.pick("正在搜索消息…", "Searching messages…"))
        } else if self.failed {
            Some(l.pick("消息搜索失败，请重试", "Message search failed. Try again."))
        } else {
            None
        }
    }
}

impl DesktopApp {
    pub(crate) fn search_messages(&mut self, cx: &mut Context<Self>) {
        self.message_search.clear_query();
        let Some(workspace) = self.chat.workspace_id else {
            return;
        };
        let query = self.palette_query.trim();
        if !self.palette_open || query.is_empty() {
            return;
        }
        let ticket = Uuid::new_v4();
        self.message_search.ticket = Some(ticket);
        let query = query.to_owned();
        let delay = cx.background_executor().timer(Duration::from_millis(180));
        let store = self.store.clone();
        cx.spawn(async move |owner, cx| {
            delay.await;
            if !owner
                .update(cx, |a, _| a.message_search.ticket == Some(ticket))
                .unwrap_or(false)
            {
                return;
            }
            let found = cx
                .background_spawn(async move { store.search_chat_messages(workspace, &query) })
                .await;
            let _ = owner.update(cx, |a, cx| {
                if a.message_search.ticket != Some(ticket) || a.chat.workspace_id != Some(workspace)
                {
                    return;
                }
                a.message_search.ticket = None;
                match found {
                    Ok(hits) => a.message_search.hits = hits,
                    Err(_) => a.message_search.failed = true,
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn palette_matches(&self) -> (Vec<CommandEntry>, Vec<usize>) {
        let mut commands = self.palette_commands();
        if !self.palette_query.trim().is_empty() {
            let servers: HashMap<_, _> = self.servers.iter().map(|s| (s.id, s)).collect();
            for command in &mut commands {
                if let CommandAction::SelectSession(id) = command.action {
                    if let Some(server) = self
                        .config
                        .ui
                        .targets
                        .get(&id)
                        .and_then(|id| servers.get(id))
                    {
                        command.subtitle = format!("{} · {}", server.name, server.host);
                    }
                }
            }
        }
        let mut matches = filter_commands(&commands, &self.palette_query);
        merge_hits(
            &mut commands,
            &mut matches,
            &self.message_search.hits,
            self.lang(),
        );
        (commands, matches)
    }

    pub(crate) fn open_message_hit(
        &mut self,
        id: SessionId,
        hit: MessageId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_session(id, w, cx);
        if self.chat.current_session != Some(id) {
            return;
        }
        self.message_search.jump = Some((id, hit));
        if self.workspace.loading.is_none() {
            self.finish_message_jump(cx);
        }
    }

    pub(crate) fn finish_message_jump(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((session, hit)) = self.message_search.jump.take() else {
            return false;
        };
        if self.chat.current_session != Some(session) {
            return false;
        }
        let Some(index) = self.chat.messages.iter().position(|m| m.id == hit) else {
            self.notify_error(self.lang().pick(
                "消息已变更，请重新搜索。",
                "Message unavailable. Search again.",
            ));
            return false;
        };
        if self.chat.messages[index].role == "user" {
            self.workspace.expanded_text.insert(hit);
        }
        self.jump_to_message(index, px(0.));
        let mark = Some((hit, Uuid::new_v4()));
        self.message_search.marker = mark;
        let delay = cx.background_executor().timer(Duration::from_millis(2400));
        cx.spawn(async move |owner, cx| {
            delay.await;
            let _ = owner.update(cx, |a, cx| {
                if a.message_search.marker == mark {
                    a.message_search.marker = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
        true
    }
}

// Existing title or host hits keep their position. Only append new rows for
// matching conversations that are still present in the active workspace.
fn merge_hits(
    entries: &mut [CommandEntry],
    order: &mut Vec<usize>,
    hits: &[MessageHit],
    lang: Language,
) {
    if hits.is_empty() {
        return;
    }
    let mut slots: HashMap<_, _> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, cmd)| match cmd.action {
            CommandAction::SelectSession(id) => Some((id, i)),
            _ => None,
        })
        .collect();
    let ranked: HashSet<_> = order.iter().copied().collect();
    for hit in hits {
        let Some(index) = slots.remove(&hit.session) else {
            continue;
        };
        let item = &mut entries[index];
        item.action = CommandAction::SelectMessage(hit.session, hit.message);
        item.category = lang.pick("消息", "Message").into();
        item.subtitle = hit.excerpt.clone();
        if !ranked.contains(&index) {
            order.push(index)
        }
    }
}

#[test]
fn late_results_keep_keyboard_order_and_ignore_deleted_or_duplicate_sessions() {
    let a = SessionId::new();
    let b = SessionId::new();
    let mut entries = [a, b].map(|id| CommandEntry {
        action: CommandAction::SelectSession(id),
        title: String::new(),
        subtitle: String::new(),
        category: String::new(),
        keywords: String::new(),
        shortcut: None,
    });
    let hits = [a, b, a, SessionId::new()].map(|session| MessageHit {
        session,
        message: MessageId::new(),
        excerpt: "配置已更改".into(),
    });
    let mut indices = vec![1];
    merge_hits(&mut entries, &mut indices, &hits, Language::Zh);
    assert_eq!(indices, vec![1, 0]);
    assert_eq!(
        entries[0].action,
        CommandAction::SelectMessage(a, hits[0].message)
    );
    assert_eq!(entries[1].subtitle, "配置已更改");
}
