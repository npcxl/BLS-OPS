//! One-shot requests scoped to a task and the exact server selected at send time.
use crate::gpui_app::DesktopApp;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_agent::{PermissionMode, ToolInvocation};
use rust_ops_common::ids::{MessageId, ToolCallId};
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

struct Request {
    id: ToolCallId,
    expires: std::time::Instant,
    session: SessionId,
    server: ServerId,
    run: MessageId,
    group: Vec<(ToolCallId, String)>,
    command: String,
    reason: String,
    reply: oneshot::Sender<bool>,
}
impl Request {
    fn live(&self) -> bool {
        !self.reply.is_closed() && self.expires > std::time::Instant::now()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Approved,
    Batch,
    Git,
    Declined,
    Stale,
}
fn decision(approve: bool, active: bool, stopping: bool, live: bool) -> Decision {
    if !active || stopping || !live {
        Decision::Stale
    } else if approve {
        Decision::Approved
    } else {
        Decision::Declined
    }
}

#[derive(Clone)]
pub struct Gate {
    tx: async_channel::Sender<Request>,
    session: SessionId,
    server: ServerId,
    run: MessageId,
}
impl Gate {
    pub async fn ask(
        &self,
        id: ToolCallId,
        invocation: &ToolInvocation,
        reason: String,
        remaining: Vec<(ToolCallId, ToolInvocation)>,
    ) -> bool {
        let (reply, receive) = oneshot::channel();
        let command = match invocation {
            ToolInvocation::RunCommand { command, .. } => command.clone(),
            ToolInvocation::UseTool {
                connection,
                tool,
                arguments,
                ..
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
        let group = remaining
            .into_iter()
            .filter_map(|(id, op)| match op {
                ToolInvocation::RunCommand { command, .. } => Some((id, command)),
                _ => None,
            })
            .collect();
        let request = Request {
            group,
            run: self.run,
            id,
            expires: std::time::Instant::now() + Duration::from_secs(300),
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
// Only simple, read-oriented Git queries against the same explicitly named checkout.
// Keep arbitrary programs, config overrides, alternate remotes and shell syntax out.
fn git_checkout(command: &str) -> Option<&str> {
    if !command
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" ./_-=:".contains(&b))
    {
        return None;
    }
    let mut words = command.split_ascii_whitespace().peekable();
    if words.peek() == Some(&"GIT_TERMINAL_PROMPT=0") {
        words.next();
    }
    if words.next() != Some("git") || words.next() != Some("-C") {
        return None;
    }
    let path = words.next()?;
    if !path.starts_with('/') || path.split('/').any(|s| s == "..") {
        return None;
    }
    let verb = words.next()?;
    let args = words.collect::<Vec<_>>();
    let ok = match verb {
        "status" => args
            .iter()
            .all(|a| matches!(*a, "--porcelain" | "--short" | "-sb" | "--branch" | "-s")),
        "rev-parse" => matches!(
            &args[..],
            ["HEAD"] | ["--abbrev-ref", "HEAD"] | ["--show-toplevel"]
        ),
        "branch" => args == ["--show-current"],
        "remote" => matches!(&args[..], ["-v"] | ["get-url", "origin"]),
        "ls-remote" => {
            let mut args = args
                .iter()
                .copied()
                .skip_while(|a| matches!(*a, "--heads" | "--exit-code" | "--tags" | "--refs"));
            args.next() == Some("origin")
                && args.all(|s| {
                    s == "HEAD" || s.starts_with("refs/heads/") || s.starts_with("refs/tags/")
                })
        }
        _ => false,
    };
    ok.then_some(path)
}

#[derive(Default)]
struct Consent {
    calls: HashMap<ToolCallId, String>,
    checkout: Option<String>,
}
impl Consent {
    fn take(&mut self, id: ToolCallId, cmd: &str) -> bool {
        self.calls.remove(&id).as_deref() == Some(cmd)
            || self
                .checkout
                .as_deref()
                .is_some_and(|p| git_checkout(cmd) == Some(p))
    }
}

pub struct Inbox {
    grants: HashMap<(SessionId, ServerId, MessageId), Consent>,
    tx: async_channel::Sender<Request>,
    pending: Vec<Request>,
    receipt: Option<(SessionId, ServerId, ToolCallId, Decision)>,
    modes: HashMap<(SessionId, ServerId), PermissionMode>,
}
impl Inbox {
    pub fn new(cx: &mut Context<DesktopApp>) -> Self {
        let (tx, rx) = async_channel::bounded::<Request>(16);
        cx.spawn(async move |weak, cx| {
            while let Ok(request) = rx.recv().await {
                if weak
                    .update(cx, |app, cx| {
                        if !request.live() {
                            return;
                        }
                        if !app
                            .chat
                            .active_for(request.session)
                            .is_some_and(|m| m.message_id == request.run)
                        {
                            return;
                        }
                        let inbox = &mut app.workspace.native.approvals;
                        if inbox
                            .grants
                            .get_mut(&(request.session, request.server, request.run))
                            .is_some_and(|grant| grant.take(request.id, &request.command))
                        {
                            let _ = request.reply.send(true);
                            return;
                        }
                        inbox.pending.retain(Request::live);
                        let id = request.id;
                        inbox.pending.push(request);
                        cx.spawn(async move |weak, cx| loop {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            let active = weak.update(cx, |app, cx| {
                                let inbox = &mut app.workspace.native.approvals;
                                inbox.pending.retain(|r| r.live());
                                let pending = inbox.pending.iter().any(|r| r.id == id);
                                cx.notify();
                                pending
                            });
                            if !matches!(active, Ok(true)) {
                                break;
                            }
                        })
                        .detach();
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
            grants: HashMap::new(),
            pending: vec![],
            receipt: None,
            modes: HashMap::new(),
        }
    }
    pub fn finish(&mut self, run: MessageId) {
        self.grants.retain(|(_, _, m), _| *m != run);
        self.pending.retain(|r| r.run != run);
    }
    pub fn gate(&self, session: SessionId, server: ServerId, run: MessageId) -> Gate {
        Gate {
            run,
            tx: self.tx.clone(),
            session,
            server,
        }
    }
    pub fn waiting(&self, id: SessionId) -> bool {
        self.pending.iter().any(|r| r.session == id && r.live())
    }
    pub fn invalidate(&mut self, id: ServerId) {
        self.grants.retain(|(_, s, _), _| *s != id);
        self.pending.retain(|r| r.server != id);
        self.modes.retain(|(_, s), _| *s != id);
    }
}
impl DesktopApp {
    pub fn access(&self) -> PermissionMode {
        self.access_for(self.selected_server)
    }
    pub(crate) fn access_for(&self, server: Option<ServerId>) -> PermissionMode {
        self.chat
            .current_session
            .zip(server)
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
    pub(crate) fn choose_access(
        &mut self,
        bound: Option<(SessionId, ServerId)>,
        value: PermissionMode,
        cx: &mut Context<Self>,
    ) {
        if self.offline() || self.chat.current_session.zip(self.selected_server) != bound {
            return;
        }
        if self.chat.active_in_current() {
            self.notify_error(self.lang().pick(
                "请先停止当前任务再更改权限",
                "Stop the current task before changing access",
            ));
            return;
        }
        if let Some(key) = bound {
            self.workspace.native.approvals.modes.insert(key, value);
        }
        cx.notify()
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
        if self.offline() {
            let l = self.lang();
            let Some((_, server)) = bound else {
                return col.into_any_element();
            };
            let review = matches!(
                self.server_states.get(&server),
                Some(
                    rust_ops_common::events::ServerConnectionState::HostKeyUnknown { .. }
                        | rust_ops_common::events::ServerConnectionState::HostKeyChanged { .. }
                )
            );
            col = col.child(div().p(px(12.)).text_color(p.fg_muted).child(l.pick(
                "连接后可以为本次会话设置权限。重新连接后恢复只读。",
                "Connect before choosing access. Reconnecting resets access to read only.",
            )));
            if self.connecting() {
                return col
                    .child(l.pick("正在连接…", "Connecting…"))
                    .into_any_element();
            }
            return col
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("connect-access")
                        .child(if review {
                            l.pick("查看指纹", "Review host key")
                        } else {
                            l.pick("连接服务器", "Connect")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, window, cx| {
                            if a.chat.current_session.zip(a.selected_server) != bound
                                || !a.offline()
                                || a.connecting()
                            {
                                return;
                            }
                            if review {
                                if a.settings_open {
                                    a.close_settings(window, cx);
                                }
                                a.show_inspector(crate::gpui_app::AuxTab::Server, cx)
                            } else {
                                a.spawn_connect_server(server, cx)
                            }
                        })),
                )
                .into_any_element();
        }
        for (value, title, help) in [
            (PermissionMode::ReadOnly, "只读", "仅允许检查，拒绝修改。"),
            (
                PermissionMode::Ask,
                "按需确认",
                "只读检查直接执行，常规修改可按批确认。",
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
                        a.choose_access(bound, value, cx)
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
    pub(crate) fn pending_approval(&self) -> bool {
        self.chat
            .current_session
            .zip(self.selected_server)
            .is_some_and(|key| {
                self.workspace
                    .native
                    .approvals
                    .pending
                    .iter()
                    .any(|r| (r.session, r.server) == key && r.live())
            })
    }
    pub(crate) fn approval_for(&self, step: ToolCallId) -> bool {
        self.chat
            .current_session
            .zip(self.selected_server)
            .is_some_and(|key| {
                self.workspace
                    .native
                    .approvals
                    .pending
                    .iter()
                    .any(|r| r.id == step && (r.session, r.server) == key && r.live())
            })
    }

    fn decide_once(
        &mut self,
        key: (SessionId, ServerId),
        id: ToolCallId,
        choice: Decision,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let a = self;
        if a.chat.current_session.zip(a.selected_server) != Some(key) || !a.decision_keys_enabled()
        {
            return;
        }
        let still_active = a.chat.messages.last().is_some_and(|m| {
            a.chat
                .current_active()
                .is_some_and(|active| active.message_id == m.id)
                && m.streaming
                && m.steps.iter().any(|s| {
                    s.step_id == id && s.status == rust_ops_common::events::AgentToolStatus::Running
                })
        }) && a.chat.current_session.zip(a.selected_server) == Some(key);
        let stopping = a.stopping_reply();
        let pending = &mut a.workspace.native.approvals.pending;
        if let Some(i) = pending
            .iter()
            .position(|r| r.id == id && (r.session, r.server) == key)
        {
            let item = pending.remove(i);
            let result = decision(
                choice != Decision::Declined,
                still_active
                    && a.chat
                        .current_active()
                        .is_some_and(|m| m.message_id == item.run),
                stopping,
                item.live(),
            );
            let receipt = if result == Decision::Approved {
                choice
            } else {
                result
            };
            if item.reply.send(result == Decision::Approved).is_ok() {
                if matches!(receipt, Decision::Batch | Decision::Git) {
                    let grant = a
                        .workspace
                        .native
                        .approvals
                        .grants
                        .entry((key.0, key.1, item.run))
                        .or_default();
                    if receipt == Decision::Batch {
                        grant.calls.extend(item.group)
                    } else {
                        grant.checkout = git_checkout(&item.command).map(str::to_owned)
                    }
                }
                a.focus_composer(w, cx);
                a.workspace.native.approvals.receipt = Some((key.0, key.1, id, receipt));
                cx.spawn(async move |weak, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(720))
                        .await;
                    let _ = weak.update(cx, |a, cx| {
                        let inbox = &mut a.workspace.native.approvals;
                        if inbox.receipt.is_some_and(|(_, _, seen, _)| seen == id) {
                            inbox.receipt = None;
                            cx.notify()
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify()
    }

    pub fn approval_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use gpui::{Animation, AnimationExt, FontWeight};
        use rust_ops_ui::icons::Icon;
        if self.stopping_reply() {
            return None;
        }
        let key = self.chat.current_session.zip(self.selected_server)?;
        let l = self.lang();
        let p = self.palette();
        let inbox = &self.workspace.native.approvals;
        if let Some((session, server, id, receipt)) = inbox
            .receipt
            .filter(|(s, v, _, _)| (*s, *v) == key && !self.pending_approval())
        {
            let _ = (session, server);
            let ok = matches!(
                receipt,
                Decision::Approved | Decision::Batch | Decision::Git
            );
            let color = if ok { p.success } else { p.fg_muted };
            let note = div()
                .flex()
                .w_full()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .text_size(p.text(12.))
                .text_color(color)
                .child(if ok { Icon::Shield } else { Icon::Close }.tinted(14., color))
                .child(match receipt {
                    Decision::Batch => l.pick("已允许本组操作", "Batch approved"),
                    Decision::Git => l.pick(
                        "本次任务已允许该仓库的 Git 查询",
                        "Git checks allowed for this run",
                    ),
                    Decision::Approved => l.pick("已允许本次操作", "Approved once"),
                    Decision::Declined => l.pick("已拒绝执行", "Declined"),
                    Decision::Stale => l.pick("确认请求已失效", "Request no longer active"),
                });
            if cx.reduce_motion() {
                return Some(note.into_any_element());
            }
            return Some(
                note.with_animation(
                    format!("reviewed-{id}"),
                    Animation::new(Duration::from_millis(700)),
                    move |el, t| {
                        let offset = if ok { (1. - t) * (1. - t) * 15. } else { 0. };
                        let shake = if ok {
                            0.
                        } else {
                            (t * std::f32::consts::TAU * 3.).sin() * (1. - t) * 5.
                        };
                        el.relative()
                            .top(px(offset))
                            .left(px(shake))
                            .opacity(((1. - t) * 2.5).min(1.))
                    },
                )
                .into_any_element(),
            );
        }
        let r = self
            .workspace
            .native
            .approvals
            .pending
            .iter()
            .find(|r| (r.session, r.server) == key && r.live())?;
        let seconds = r
            .expires
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        let id = r.id;
        let name = self
            .servers
            .iter()
            .find(|s| s.id == r.server)
            .map(|s| format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port))?;
        let mut row = div()
            .tab_group()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(6.));
        let mut actions = vec![
            (
                Decision::Declined,
                l.pick("拒绝执行", "Decline").to_string(),
            ),
            (
                Decision::Approved,
                l.pick("允许本次", "Allow once").to_string(),
            ),
        ];
        let mut preview = r.command.clone();
        if !r.group.is_empty() {
            let n = r.group.len() + 1;
            preview = format!("1. {preview}");
            for (i, (_, cmd)) in r.group.iter().enumerate() {
                preview.push_str(&format!("\n{}. {}", i + 2, cmd));
            }
            actions.push((
                Decision::Batch,
                format!(
                    "{} {n} {}",
                    l.pick("全部允许", "Allow all"),
                    l.pick("项", "actions")
                ),
            ));
        }
        if git_checkout(&r.command).is_some() {
            actions.push((
                Decision::Git,
                l.pick("本任务允许该仓库 Git 查询", "Allow repo checks this run")
                    .to_string(),
            ));
        }
        let count = actions.len();
        for (pos, (choice, label)) in actions.into_iter().enumerate() {
            let ok = choice == Decision::Approved;
            row = row.child(
                button(
                    &p,
                    if ok {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(format!("{id}-{pos}"))
                .tab_index(pos as isize)
                .border_1()
                .border_color(p.content.opacity(0.))
                .focus(|s| s.border_color(p.warning))
                .on_key_down(cx.listener(move |a, e: &gpui::KeyDownEvent, w, cx| {
                    if !a.decision_keys_enabled() || e.keystroke.modifiers.modified() {
                        return;
                    }
                    match e.keystroke.key.as_str() {
                        "left" if pos > 0 => w.focus_prev(cx),
                        "right" if pos + 1 < count => w.focus_next(cx),
                        "escape" => a.focus_composer(w, cx),
                        "enter" if !e.is_held => a.decide_once(key, id, choice, w, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                    a.decide_once(key, id, choice, w, cx);
                })),
            );
        }
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(p.text(12.))
            .child(Icon::Shield.tinted(15., p.warning))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l.pick("等待你的确认", "Approval required")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_color(p.fg_muted)
                    .child(name),
            )
            .child(div().flex_none().text_color(p.fg_subtle).child(format!(
                "{} {}:{:02}",
                l.pick("剩余", "Left"),
                seconds / 60,
                seconds % 60
            )));
        let card = div()
            .w_full()
            .max_w(px(self.workspace.reading.max))
            .rounded(px(13.))
            .border_1()
            .border_color(p.warning.opacity(0.37))
            .bg(p.content)
            .flex()
            .flex_col()
            .gap(px(9.))
            .p(px(13.))
            .text_size(p.text(13.))
            .child(header)
            .child(div().text_color(p.fg_muted).child(r.reason.clone()))
            .child(
                div()
                    .id(format!("approval-{id}"))
                    .max_h(px(120.))
                    .overflow_scroll()
                    .p(px(9.))
                    .rounded_md()
                    .bg(p.hover)
                    .font(mono_font())
                    .child(rust_ops_common::redact::redact_str(&preview)),
            )
            .child(row);
        Some(
            div()
                .flex()
                .w_full()
                .justify_center()
                .flex_none()
                .min_w(px(0.))
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_or_stopping_requests_cannot_be_approved_or_shown_as_declined() {
        assert!(decision(true, true, false, true) == Decision::Approved);
        assert!(decision(false, true, false, true) == Decision::Declined);
        for (active, stopping, live) in [
            (false, false, true),
            (true, true, true),
            (true, false, false),
        ] {
            for approve in [true, false] {
                assert!(decision(approve, active, stopping, live) == Decision::Stale);
            }
        }
    }
    #[tokio::test]
    async fn approval_is_scoped_and_consumed() {
        let (tx, rx) = async_channel::bounded(1);
        let gate = Gate {
            tx,
            run: MessageId::new(),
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
        let (accepted, _) = tokio::join!(
            gate.ask(ToolCallId::new(), &call, String::new(), vec![]),
            answer
        );
        assert!(accepted);
        drop(rx);
        assert!(
            !gate
                .ask(ToolCallId::new(), &call, String::new(), vec![])
                .await
        )
    }
}

#[test]
fn grouped_grants_are_exact_and_limited_to_git_checks() {
    let id = ToolCallId::new();
    let mut grant = Consent::default();
    grant.calls.insert(id, "git fetch".into());
    assert!(!grant.take(ToolCallId::new(), "git fetch"));
    assert!(grant.take(id, "git fetch"));
    assert!(!grant.take(id, "git fetch"));
    grant.checkout = Some("/opt/ops".into());
    assert!(grant.take(
        id,
        "GIT_TERMINAL_PROMPT=0 git -C /opt/ops ls-remote --exit-code origin refs/heads/main"
    ));
    for cmd in [
        "git -C /tmp status",
        "git -C /opt/ops pull",
        "git -C /opt/ops status; reboot",
        "git -C /opt/ops ls-remote --upload-pack=foo origin",
        "git -C /opt/ops ls-remote other",
        "git -C /opt/ops remote remove origin",
    ] {
        assert!(!grant.take(id, cmd));
    }
}
