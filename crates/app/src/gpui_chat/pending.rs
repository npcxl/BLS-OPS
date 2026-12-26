//! A queued message is bound to the active response and its execution scope.
//! Nothing is replayed after an interruption, target change, or restart.
use super::*;
use gpui::{Div, Window};
use rust_ops_agent::PermissionMode;
use rust_ops_common::ids::{ProviderId, ServerId, SessionId};

#[derive(PartialEq, Clone)]
pub(crate) struct Scope {
    server: Option<(ServerId, String, u16, String)>,
    model: Option<(ProviderId, String, String, i64)>,
    mode: PermissionMode,
}
#[derive(Clone)]
pub(crate) struct Pending {
    after: MessageId,
    text: String,
    scope: Scope,
    ready: bool,
}
fn pauses_queue(s: &rust_ops_common::events::AgentToolStep) -> bool {
    use rust_ops_common::events::AgentToolStatus;
    s.tool == rust_ops_agent::question::NAME
        || matches!(
            s.status,
            AgentToolStatus::Unapproved | AgentToolStatus::Blocked
        )
}
impl DesktopApp {
    pub(crate) fn send_scope(&self) -> Scope {
        Scope {
            server: self
                .servers
                .iter()
                .find(|s| Some(s.id) == self.selected_server)
                .map(|s| (s.id, s.host.clone(), s.port, s.username.clone())),
            model: self
                .chat_provider()
                .as_ref()
                .map(|m| (m.id, m.model.clone(), m.base_url.clone(), m.updated_at)),
            mode: self.access(),
        }
    }
    pub(crate) fn queue_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.chat.current_active() else {
            return;
        };
        let id = active.session_id;
        let text = self.composer.read(cx).text();
        if text.trim().is_empty() {
            return;
        }
        if self.workspace.pending.contains_key(&id) {
            self.notify_error("已有一条排队消息，请先编辑或取消。");
            return;
        }
        if self.workspace.attachments.contains_key(&id) {
            self.notify_error("附件需要手动发送，已保留草稿。");
            return;
        }
        self.workspace.pending.insert(
            id,
            Pending {
                after: active.message_id,
                text,
                ready: false,
                scope: self.send_scope(),
            },
        );
        self.composer.update(cx, |input, cx| input.clear(w, cx));
        cx.notify();
    }
    pub(crate) fn release_queue(&mut self, session: SessionId, after: MessageId, success: bool) {
        if let Some(p) = self
            .workspace
            .pending
            .get_mut(&session)
            .filter(|p| p.after == after)
        {
            p.ready = success
                && Some(session) == self.chat.current_session
                && self
                    .chat
                    .messages
                    .last()
                    .is_some_and(|m| m.id == after && !m.steps.iter().any(pauses_queue));
        }
    }
    pub(crate) fn sync_pending(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(session) = self.chat.current_session else {
            return;
        };
        if self.chat.active_in_current() {
            return;
        }
        let Some(p) = self.workspace.pending.get_mut(&session).filter(|p| p.ready) else {
            return;
        };
        p.ready = false;
        let after = p.after;
        cx.defer_in(w, move |a, w, cx| {
            let Some(p) = a.workspace.pending.get(&session) else {
                return;
            };
            if !can_advance(p, after, &a.send_scope())
                || a.chat.current_session != Some(session)
                || a.chat.active_in_current()
                || a.connecting()
                || a.workspace.native.page.is_some()
                || !a.composer.read(cx).is_empty()
                || a.workspace.attachments.contains_key(&session)
                || a.chat.messages.last().is_none_or(|m| {
                    m.id != after
                        || m.streaming
                        || m.cancelled
                        || m.error.is_some()
                        || m.steps.iter().any(pauses_queue)
                })
                || a.selected_server.is_some_and(|id| {
                    !matches!(
                        a.server_states.get(&id),
                        Some(ServerConnectionState::Connected { .. })
                    )
                })
            {
                cx.notify();
                return;
            }
            a.take_pending(session, w, cx);
            a.send_message(w, cx)
        })
    }
    fn take_pending(&mut self, id: SessionId, w: &mut Window, cx: &mut Context<Self>) {
        if self.chat.current_session != Some(id) {
            return;
        }
        if !self.composer.read(cx).is_empty() {
            self.notify_error("请先处理输入框中的草稿。");
            return;
        }
        if let Some(p) = self.workspace.pending.remove(&id) {
            self.composer
                .update(cx, |input, cx| input.set_text(p.text, w, cx));
            self.focus_composer(w, cx);
            cx.notify();
        }
    }
    pub(super) fn pending_bar(&self, p: &OpsPalette, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.chat.current_session?;
        let entry = self.workspace.pending.get(&id)?;
        let l = self.lang();
        let active = self
            .chat
            .current_active()
            .is_some_and(|m| m.message_id == entry.after);
        Some(
            div()
                .flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .py(px(5.))
                .px(px(10.))
                .mb(px(6.))
                .bg(p.surface1)
                .rounded(px(10.))
                .border_1()
                .border_color(p.hairline)
                .text_color(p.fg_muted)
                .text_size(p.text(12.))
                .child(Icon::History.tinted(13., p.fg_muted))
                .child(if active {
                    l.pick("排队中", "Queued")
                } else {
                    l.pick("待重新确认", "Review draft")
                })
                .child(
                    div()
                        .min_w(px(0.))
                        .flex_1()
                        .truncate()
                        .text_color(p.fg)
                        .child(entry.text.clone()),
                )
                .child(
                    button(p, ButtonKind::Ghost)
                        .id("edit-queued")
                        .child(l.pick("编辑", "Edit"))
                        .on_click(
                            cx.listener(move |a, _: &ClickEvent, w, cx| a.take_pending(id, w, cx)),
                        ),
                )
                .child(
                    button(p, ButtonKind::Ghost)
                        .id("drop-queued")
                        .child(l.pick("取消", "Cancel"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.workspace.pending.remove(&id);
                            cx.notify()
                        })),
                ),
        )
    }
}
fn can_advance(p: &Pending, after: MessageId, scope: &Scope) -> bool {
    p.after == after && p.scope == *scope && scope.model.is_some()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_input_cannot_follow_a_different_task_or_authority() {
        let after = MessageId::new();
        let mut scope = Scope {
            server: None,
            model: Some((ProviderId::new(), "a".into(), "test".into(), 1)),
            mode: PermissionMode::ReadOnly,
        };
        let p = Pending {
            after,
            text: "test".into(),
            scope: scope.clone(),
            ready: true,
        };
        assert!(can_advance(&p, after, &scope));
        assert!(!can_advance(&p, MessageId::new(), &scope));
        scope.server = Some((ServerId::new(), "other".into(), 22, "ops".into()));
        assert!(!can_advance(&p, after, &scope));
    }
}
