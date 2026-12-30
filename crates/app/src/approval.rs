//! One-shot requests scoped to a task and the exact server selected at send time.
use crate::gpui_app::DesktopApp;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_agent::{PermissionMode, ToolInvocation};
use rust_ops_common::ids::{MessageId, ToolCallId};
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    theme::mono_font,
    widgets::{button, ButtonKind},
};
use std::{collections::HashMap, time::Duration};
use tokio::sync::oneshot;

mod card;
mod preferences;
mod revocation;
pub(crate) use revocation::TargetPolicy;
mod review;
pub(crate) use preferences::AccessPreferences;
pub(crate) use review::{Applied, FilePreview};
use review::{Response, Review, Selections};
struct Request {
    id: ToolCallId,
    expires: std::time::Instant,
    session: SessionId,
    server: ServerId,
    run: MessageId,
    group: Vec<(ToolCallId, String)>,
    command: String,
    reason: String,
    review: Review,
    reply: oneshot::Sender<Response>,
}
impl Request {
    fn live(&self) -> bool {
        !self.reply.is_closed() && self.expires > std::time::Instant::now()
    }

    fn countdown(&self) -> Option<u64> {
        let left = self
            .expires
            .checked_duration_since(std::time::Instant::now())?;
        (left <= Duration::from_secs(60)).then(|| left.as_millis().div_ceil(1000) as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    pub(crate) browser: Option<crate::browser::Access>,
    tx: async_channel::Sender<Request>,
    applied: async_channel::Sender<Applied>,
    session: SessionId,
    server: ServerId,
    run: MessageId,
}
impl Gate {
    pub(crate) fn with_browser(mut self, browser: Option<crate::browser::Access>) -> Self {
        self.browser = browser;
        self
    }

    pub async fn ask(
        &self,
        id: ToolCallId,
        invocation: &ToolInvocation,
        reason: String,
        remaining: Vec<(ToolCallId, ToolInvocation)>,
        reusable: bool,
    ) -> bool {
        let command = match invocation {
            ToolInvocation::RunCommand { command, .. } => command.clone(),
            ToolInvocation::UseTool {
                connection,
                tool,
                arguments,
                ..
            } => format!("MCP · {connection} · {tool}\n{arguments}"),
            ToolInvocation::ReadFile { path } => format!("读取文件 · {path}"),
            ToolInvocation::Grep { path, query, .. } => format!("搜索文件 · {path} · {query}"),
            ToolInvocation::ListDir { path } => format!("列出目录 · {path}"),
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
            .take(if reusable { 15 } else { 0 })
            .filter_map(|(id, op)| match op {
                ToolInvocation::RunCommand { command, .. } => Some((id, command)),
                _ => None,
            })
            .collect();
        self.submit(id, command, reason, group, Review::Command { reusable })
            .await
            .is_some()
    }

    async fn submit(
        &self,
        id: ToolCallId,
        command: String,
        reason: String,
        group: Vec<(ToolCallId, String)>,
        review: Review,
    ) -> Option<Response> {
        let (reply, receive) = oneshot::channel();
        let request = Request {
            review,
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
        self.tx.try_send(request).ok()?;
        tokio::time::timeout(Duration::from_secs(300), receive)
            .await
            .ok()?
            .ok()
            .filter(|answer| answer.accepted)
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
    authorities: HashMap<MessageId, revocation::Authority>,
    edits: HashMap<ToolCallId, Selections>,
    grants: HashMap<(SessionId, ServerId, MessageId), Consent>,
    tx: async_channel::Sender<Request>,
    applied: async_channel::Sender<Applied>,
    pending: Vec<Request>,
    receipt: Option<(SessionId, ServerId, ToolCallId, Decision)>,
}
impl Inbox {
    pub fn new(cx: &mut Context<DesktopApp>) -> Self {
        let (tx, rx) = async_channel::bounded::<Request>(16);
        let (applied, committed) = async_channel::bounded::<Applied>(16);
        cx.spawn(async move |weak, cx| {
            while let Ok(edit) = committed.recv().await {
                if weak
                    .update(cx, |a, cx| a.capture_agent_edit(edit, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            while let Ok(request) = rx.recv().await {
                if weak
                    .update(cx, |app, cx| {
                        if !request.live()
                            || app.workspace.stopping.contains(&request.run)
                            || !app.approval_is_current(&request)
                        {
                            return;
                        }
                        if !app
                            .chat
                            .active_for(request.session)
                            .is_some_and(|m| m.message_id == request.run)
                        {
                            return;
                        }
                        // A steer may have arrived between the runner's last
                        // check and the approval reaching the UI thread.
                        if matches!(&request.review, Review::Command { .. })
                            && app
                                .workspace
                                .steering
                                .get(&request.run)
                                .is_some_and(|(mailbox, _)| mailbox.ready())
                        {
                            return;
                        }
                        let inbox = &mut app.workspace.native.approvals;
                        if matches!(&request.review, Review::Command { reusable: true })
                            && inbox
                                .grants
                                .get_mut(&(request.session, request.server, request.run))
                                .is_some_and(|grant| grant.take(request.id, &request.command))
                        {
                            let _ = request.reply.send(Response::approved());
                            return;
                        }
                        inbox.reap();
                        let id = request.id;
                        let (session, run) = (request.session, request.run);
                        inbox.pending.push(request);
                        cx.spawn(async move |weak, cx| loop {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            let active = weak.update(cx, |app, cx| {
                                let inbox = &mut app.workspace.native.approvals;
                                let count = inbox.pending.len();
                                inbox.reap();
                                let pending = inbox.pending.iter().find(|r| r.id == id);
                                let ticking = app.chat.current_session == Some(session)
                                    && pending.is_some_and(|r| r.countdown().is_some());
                                if count != inbox.pending.len() || ticking {
                                    cx.notify();
                                }
                                pending.is_some()
                            });
                            if !matches!(active, Ok(true)) {
                                break;
                            }
                        })
                        .detach();
                        app.sync_approval_rows(session, run);
                        app.notify_review(session, run, id);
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
            authorities: HashMap::new(),
            tx,
            applied,
            edits: Default::default(),
            grants: HashMap::new(),
            pending: vec![],
            receipt: None,
        }
    }
    pub(crate) fn can_steer(&self, run: MessageId) -> bool {
        !self.pending.iter().any(|r| r.run == run && r.live())
    }
    // A new instruction invalidates reusable consent, never a pending decision.
    pub(crate) fn clear_grants_for_update(&mut self, run: MessageId) {
        self.grants.retain(|(_, _, id), _| *id != run);
    }
    pub fn finish(&mut self, run: MessageId) {
        self.authorities.remove(&run);
        self.grants.retain(|(_, _, m), _| *m != run);
        self.pending.retain(|r| r.run != run);
        self.reap();
    }
    #[cfg(windows)]
    pub(crate) fn pending_reviews(
        &self,
    ) -> impl Iterator<Item = (SessionId, MessageId, ToolCallId)> + '_ {
        self.pending
            .iter()
            .filter(|r| r.live())
            .map(|r| (r.session, r.run, r.id))
    }

    // Point the card at a live request only. Navigation cannot decide or renew it.
    pub(crate) fn focus_request(
        &mut self,
        session: SessionId,
        turn: MessageId,
        id: ToolCallId,
    ) -> bool {
        let Some(index) = self
            .pending
            .iter()
            .position(|r| r.id == id && r.session == session && r.run == turn && r.live())
        else {
            return false;
        };
        self.pending[..=index].rotate_right(1);
        true
    }

    pub fn gate(&self, session: SessionId, server: ServerId, run: MessageId) -> Gate {
        Gate {
            browser: None,
            run,
            tx: self.tx.clone(),
            applied: self.applied.clone(),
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
        self.reap();
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccessTarget {
    Chat(SessionId),
    Single(SessionId, ServerId),
}

impl DesktopApp {
    pub(crate) fn access_target(&self) -> Option<AccessTarget> {
        let session = self.chat.current_session?;
        if self.cluster().is_some() {
            Some(AccessTarget::Chat(session))
        } else {
            Some(AccessTarget::Single(session, self.selected_server?))
        }
    }
    pub fn access(&self) -> PermissionMode {
        self.cluster()
            .map(|g| g.access())
            .unwrap_or_else(|| self.access_for(self.selected_server))
    }
    pub fn access_label(&self) -> &'static str {
        if let Some(access) = self.database_access() {
            return match access {
                crate::data_tools::db_chat::Access::Off => self.lang().pick("仅对话", "Chat only"),
                crate::data_tools::db_chat::Access::On(_) => {
                    self.lang().pick("只读查询", "DB read")
                }
            };
        }
        match self.access() {
            PermissionMode::ReadOnly => self.lang().pick("只读", "Read only"),
            PermissionMode::Ask => self.lang().pick("按需确认", "Ask"),
            PermissionMode::Full => self.lang().pick("完全访问", "Full access"),
        }
    }
    pub(crate) fn choose_access(
        &mut self,
        target: AccessTarget,
        value: PermissionMode,
        cx: &mut Context<Self>,
    ) {
        if self.offline() || self.access_target() != Some(target) {
            return;
        }
        let current = self.access();
        if current == value {
            return;
        }
        if self.chat.active_in_current()
            && !matches!(
                (current, value),
                (
                    PermissionMode::Full,
                    PermissionMode::Ask | PermissionMode::ReadOnly
                ) | (PermissionMode::Ask, PermissionMode::ReadOnly)
            )
        {
            self.notify_error(self.lang().pick(
                "请先停止当前任务再提高权限",
                "Stop the current task before increasing access",
            ));
            return;
        }
        match target {
            AccessTarget::Chat(id) => {
                if let Some(group) = self.config.ui.clusters.get_mut(&id) {
                    group.set_access(value);
                    self.persist_config();
                }
            }
            AccessTarget::Single(session, server) => self.save_task_access(session, server, value),
        }
        self.retire_stale_turns(cx);
        if value == PermissionMode::Full && self.requires_review() {
            self.runtime.events().notify(
                rust_ops_common::events::NoticeLevel::Info,
                self.lang().pick(
                    "已切到完全访问。当前规则要求先审阅计划与写入。",
                    "Full access selected. Rules still require review of plans and writes.",
                ),
            );
        }
        cx.notify()
    }
    pub(crate) fn render_access(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        if let Some((session, profile)) = self.chat.current_session.zip(self.bound_database()) {
            let enabled = matches!(
                self.database_access(),
                Some(crate::data_tools::db_chat::Access::On(_))
            );
            return div().flex().flex_col()
                .child(profile.display_name())
                .child(crate::gpui_management::switch(
                    &p,
                    "chat-database-access",
                    l.pick("只读查询", "Read-only queries"),
                    l.pick("仅本对话可按需读取已绑定数据库的结构、键类型和统计，不读取业务行或键值。", "This chat may inspect the bound database’s schema, key types and statistics. No row data or key values."),
                    enabled,
                ).on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    a.choose_database_access(session, &profile, !enabled, cx);
                })))
                .into_any_element();
        }
        let mode = self.access();
        let cluster_session = self.cluster().is_some();
        let bound = self.chat.current_session.zip(self.selected_server);
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(l.pick("当前对话的执行权限", "Access for this chat"));
        let Some(target) = self.access_target() else {
            return col
                .child(l.pick(
                    "请先选择服务器或数据库对话",
                    "Select a server or database chat first",
                ))
                .into_any_element();
        };
        if self.offline() {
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
                "连接后会核对服务器身份，再恢复已保存的权限。",
                "Connect to verify the server identity and restore saved access.",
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
        col = col.child(crate::gpui_management::note(&p, if cluster_session {
            l.pick("整个集群共用此对话的权限，不修改单机设置。","One access mode for the entire cluster. Individual server settings stay unchanged.")
        } else {l.pick(
            "三种模式均允许只读检查。发送时打开的当前网页可按需向模型提供脱敏摘要，切换页面后失效。",
            "All modes allow inspection. The page visible at send time can provide a redacted excerpt to the model on demand. Switching pages ends access.",
        )}));
        for (value, title, help) in [
            (
                PermissionMode::ReadOnly,
                l.pick("只读", "Read only"),
                l.pick(
                    "仅允许查看和诊断检查，拒绝一切修改操作。",
                    "Inspection only. All writes and edits are blocked.",
                ),
            ),
            (
                PermissionMode::Ask,
                l.pick("按需确认", "Ask before writes"),
                l.pick(
                    "查看和诊断直接执行，写入或更改配置前确认。",
                    "Read-only checks run directly; writes ask before running.",
                ),
            ),
            (
                PermissionMode::Full,
                l.pick("完全访问", "Full access"),
                l.pick(
                    "Git、构建、发布和日常重启直接执行。停止服务、破坏性操作等仍需确认。",
                    "Runs commands, edits, and deployments automatically; confirms only high-risk actions.",
                ),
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
                        a.choose_access(target, value, cx)
                    })),
            )
        }
        if let Some((session, server)) = bound {
            col = col.child(self.server_access_controls(session, server, cx));
        }
        col = col.child(
            div()
                .mt(px(4.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(p.fg.opacity(0.03))
                .border_1()
                .border_color(p.hairline)
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(p.text(11.5))
                .text_color(p.fg_muted)
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.fg)
                        .child(l.pick("完全访问下的高危保护范围", "High-risk guardrails in Full access")),
                )
                .child(l.pick(
                    "即使处于「完全访问」，遇到停止服务、系统重启、格式化、破坏性删除、修改 SSH/防火墙/系统关键目录、管道执行远端脚本、未知程序、未标注只读的第三方 MCP 写入或自定义规则时，仍会暂停并请求一次确认。",
                    "Even in Full access, stopping services, destructive deletes/reboots/disk formatting, SSH/firewall/system path changes, piped remote scripts, unrecognized programs, unreviewed third-party MCP writes, and custom Rules still confirm first.",
                )),
        );
        col.into_any_element()
    }
    fn review_target(&self) -> Option<(SessionId, ServerId)> {
        let session = self.chat.current_session?;
        let Some(group) = self.cluster() else {
            return self.selected_server.map(|id| (session, id));
        };
        let run = self.chat.current_active()?.message_id;
        self.workspace
            .native
            .approvals
            .pending
            .iter()
            .find(|r| r.session == session && r.run == run && group.contains(r.server) && r.live())
            .map(|r| (session, r.server))
    }
    pub(crate) fn pending_approval(&self) -> bool {
        self.review_target().is_some_and(|key| {
            self.workspace
                .native
                .approvals
                .pending
                .iter()
                .any(|r| (r.session, r.server) == key && r.live())
        })
    }
    pub(crate) fn approval_for(&self, step: ToolCallId) -> bool {
        self.review_target().is_some_and(|key| {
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
        if a.review_target() != Some(key) || !a.decision_keys_enabled() {
            return;
        }
        a.retire_stale_turns(cx);
        let still_active = a.chat.messages.last().is_some_and(|m| {
            a.chat
                .current_active()
                .is_some_and(|active| active.message_id == m.id)
                && m.streaming
                && m.steps.iter().any(|s| {
                    s.step_id == id
                        && s.status == rust_ops_common::events::AgentToolStatus::Running
                        && (a.cluster().is_none()
                            || s.context
                                .as_ref()
                                .is_some_and(|target| target.server == key.1))
                })
        }) && a.review_target() == Some(key);
        let stopping = a.stopping_reply();
        let response = if choice == Decision::Declined {
            Response::default()
        } else {
            match a.workspace.native.approvals.response(id, cx) {
                Ok(value) => value,
                Err(why) => {
                    a.notify_error(why);
                    return;
                }
            }
        };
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
            a.workspace.native.approvals.edits.remove(&id);
            if item
                .reply
                .send(if result == Decision::Approved {
                    response
                } else {
                    Response::default()
                })
                .is_ok()
            {
                if matches!(item.review, Review::Command { reusable: true })
                    && matches!(receipt, Decision::Batch | Decision::Git)
                {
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
                a.sync_approval_rows(key.0, item.run);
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
    async fn a_supplement_cannot_replace_or_approve_a_waiting_command() {
        let (tx, rx) = async_channel::bounded(1);
        let mut inbox = Inbox {
            authorities: Default::default(),
            tx,
            applied: async_channel::bounded(1).0,
            edits: Default::default(),
            grants: Default::default(),
            pending: vec![],
            receipt: None,
        };
        let run = MessageId::new();
        let gate = inbox.gate(SessionId::new(), ServerId::new(), run);
        let cmd = ToolInvocation::RunCommand {
            command: "systemctl stop site".into(),
            timeout_seconds: 30,
        };
        let step = ToolCallId::new();
        let steer = async {
            inbox.pending.push(rx.recv().await.unwrap());
            #[cfg(windows)]
            assert_eq!(
                inbox.pending_reviews().collect::<Vec<_>>(),
                vec![(gate.session, run, step)]
            );
            assert!(inbox.can_steer(MessageId::new()));
            assert!(!inbox.can_steer(run));
            inbox.clear_grants_for_update(run);
            assert!(inbox.waiting(gate.session));
            assert_eq!(inbox.pending[0].id, step);
            inbox.finish(run);
            assert!(!inbox.waiting(gate.session));
            #[cfg(windows)]
            assert!(inbox.pending_reviews().next().is_none());
        };
        let (approved, _) = tokio::join!(gate.ask(step, &cmd, String::new(), vec![], false), steer);
        assert!(!approved);
    }
    #[tokio::test]
    async fn approval_is_scoped_and_consumed() {
        let (tx, rx) = async_channel::bounded(1);
        let gate = Gate {
            browser: None,
            tx,
            applied: async_channel::bounded(1).0,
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
            r.reply.send(Response::approved()).unwrap()
        };
        let (accepted, _) = tokio::join!(
            gate.ask(ToolCallId::new(), &call, String::new(), vec![], false),
            answer
        );
        assert!(accepted);
        drop(rx);
        assert!(
            !gate
                .ask(ToolCallId::new(), &call, String::new(), vec![], false)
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
