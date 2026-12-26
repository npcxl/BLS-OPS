//! One-shot requests scoped to a task and the exact server selected at send time.
use crate::gpui_app::DesktopApp;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_agent::{PermissionMode, ToolInvocation};
use rust_ops_common::{
    events::NoticeLevel,
    ids::{ServerId, SessionId},
};
use rust_ops_ui::{
    theme::mono_font,
    widgets::{button, ButtonKind},
};
use std::{collections::HashMap, time::Duration};
use tokio::sync::oneshot;
use uuid::Uuid;

struct Request {
    id: Uuid,
    session: SessionId,
    server: ServerId,
    command: String,
    reason: String,
    reply: oneshot::Sender<bool>,
}
#[derive(Clone)]
pub struct Gate {
    tx: async_channel::Sender<Request>,
    session: SessionId,
    server: ServerId,
}
impl Gate {
    pub async fn ask(&self, invocation: &ToolInvocation, reason: String) -> bool {
        let (reply, receive) = oneshot::channel();
        let command = match invocation {
            ToolInvocation::RunCommand { command, .. } => command.clone(),
            ToolInvocation::UseTool {
                connection,
                tool,
                arguments,
            } => format!("MCP · {connection} · {tool}\n{arguments}"),
            _ => return false,
        };
        // Commands containing hidden control characters must be reformulated, never approve a deceptive preview.
        if command.chars().any(|ch| {
            (ch.is_control() && !matches!(ch, '\n' | '\t'))
                || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        }) {
            return false;
        }
        let request = Request {
            id: Uuid::new_v4(),
            session: self.session,
            server: self.server,
            command,
            reason,
            reply,
        };
        if self.tx.try_send(request).is_err() {
            return false;
        }
        matches!(
            tokio::time::timeout(Duration::from_secs(300), receive).await,
            Ok(Ok(true))
        )
    }
}
pub struct Inbox {
    tx: async_channel::Sender<Request>,
    pending: Vec<Request>,
    modes: HashMap<(SessionId, ServerId), PermissionMode>,
}
impl Inbox {
    pub fn new(cx: &mut Context<DesktopApp>) -> Self {
        let (tx, rx) = async_channel::bounded::<Request>(16);
        cx.spawn(async move |weak, cx| {
            while let Ok(request) = rx.recv().await {
                if weak
                    .update(cx, |app, cx| {
                        if request.reply.is_closed() {
                            return;
                        }
                        let inbox = &mut app.workspace.native.approvals;
                        inbox.pending.retain(|r| !r.reply.is_closed());
                        inbox.pending.push(request);
                        app.runtime
                            .events()
                            .notify(NoticeLevel::Warning, "有一项操作等待确认");
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            tx,
            pending: vec![],
            modes: HashMap::new(),
        }
    }
    pub fn gate(&self, session: SessionId, server: ServerId) -> Gate {
        Gate {
            tx: self.tx.clone(),
            session,
            server,
        }
    }
    pub fn invalidate(&mut self, id: ServerId) {
        self.pending.retain(|r| r.server != id);
        self.modes.retain(|(_, s), _| *s != id);
    }
}
impl DesktopApp {
    pub fn access(&self) -> PermissionMode {
        self.chat
            .current_session
            .zip(self.selected_server)
            .and_then(|key| self.workspace.native.approvals.modes.get(&key).copied())
            .unwrap_or(PermissionMode::ReadOnly)
    }
    pub fn access_label(&self) -> &'static str {
        match self.access() {
            PermissionMode::ReadOnly => self.lang().pick("只读", "Read only"),
            PermissionMode::Ask => self.lang().pick("按需确认", "Ask"),
            PermissionMode::Full => self.lang().pick("完全访问", "Full access"),
        }
    }
    pub(crate) fn render_access(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let mode = self.access();
        let bound = self.chat.current_session.zip(self.selected_server);
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child("当前对话的执行权限");
        if bound.is_none() {
            return col
                .child("请先在 Work 中选择服务器和对话")
                .into_any_element();
        }
        for (value, title, help) in [
            (PermissionMode::ReadOnly, "只读", "仅允许检查，拒绝修改。"),
            (
                PermissionMode::Ask,
                "按需确认",
                "直接执行只读操作，修改前逐次确认。",
            ),
            (
                PermissionMode::Full,
                "完全访问",
                "常规操作直接执行，高风险或影响不明的操作仍需确认。",
            ),
        ] {
            let selected = value == mode;
            col = col.child(
                div()
                    .id(value.as_wire())
                    .p(px(12.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected { p.fg_muted } else { p.hairline })
                    .when(selected, |el| el.bg(p.hover))
                    .hover(move |el| el.bg(p.hover))
                    .child(if selected {
                        format!("✓  {title}")
                    } else {
                        title.to_string()
                    })
                    .child(
                        div()
                            .mt(px(5.))
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child(help),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.chat.active_in_current() {
                            a.notify_error("请先停止当前任务再更改权限");
                            return;
                        }
                        if let Some(key) = bound {
                            a.workspace.native.approvals.modes.insert(key, value);
                        }
                        cx.notify()
                    })),
            )
        }
        col.child(
            div()
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child("仅对当前对话和当前服务器生效。连接变化后恢复只读。"),
        )
        .into_any_element()
    }
    pub fn approval_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = self.chat.current_session.zip(self.selected_server)?;
        let r = self
            .workspace
            .native
            .approvals
            .pending
            .iter()
            .find(|r| (r.session, r.server) == key && !r.reply.is_closed())?;
        let p = self.palette();
        let id = r.id;
        let name = self
            .servers
            .iter()
            .find(|s| s.id == r.server)
            .map(|s| format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port))?;
        let mut row = div().flex().justify_end().gap(px(8.));
        for (ok, label) in [(false, "拒绝执行"), (true, "允许本次")] {
            row = row.child(
                button(
                    &p,
                    if ok {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(format!("{id}-{ok}"))
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    let still_active = a.chat.active_in_current()
                        && a.chat.current_session.zip(a.selected_server) == Some(key);
                    let pending = &mut a.workspace.native.approvals.pending;
                    if let Some(i) = pending.iter().position(|r| r.id == id) {
                        let item = pending.remove(i);
                        let _ = item.reply.send(ok && still_active);
                    }
                    cx.notify()
                })),
            );
        }
        Some(
            div()
                .mx(px(22.))
                .mb(px(8.))
                .p(px(14.))
                .flex_none()
                .bg(p.content)
                .border_1()
                .border_color(p.warning.opacity(0.5))
                .rounded(px(12.))
                .child(
                    div()
                        .text_color(p.warning)
                        .child(format!("等待确认 · {name}")),
                )
                .child(
                    div()
                        .my(px(6.))
                        .text_color(p.fg_muted)
                        .child(r.reason.clone()),
                )
                .child(
                    div()
                        .id(format!("approval-{id}"))
                        .max_h(px(125.))
                        .overflow_scroll()
                        .mb(px(9.))
                        .p(px(8.))
                        .bg(p.hover)
                        .font(mono_font())
                        .child(r.command.clone()),
                )
                .child(row)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn approval_is_scoped_and_consumed() {
        let (tx, rx) = async_channel::bounded(1);
        let gate = Gate {
            tx,
            server: ServerId::new(),
            session: SessionId::new(),
        };
        let call = ToolInvocation::RunCommand {
            command: "example".into(),
            timeout_seconds: 2,
        };
        let answer = async {
            let r = rx.recv().await.unwrap();
            assert_eq!(r.session, gate.session);
            assert_eq!(r.server, gate.server);
            r.reply.send(true).unwrap()
        };
        let (accepted, _) = tokio::join!(gate.ask(&call, String::new()), answer);
        assert!(accepted);
        drop(rx);
        assert!(!gate.ask(&call, String::new()).await)
    }
}
