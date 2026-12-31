//! A queued message is bound to the active response and its execution scope.
//! Nothing is replayed after an interruption, target change, or restart.
use super::*;
mod bubbles;
pub(crate) use bubbles::applied as applied_supplement;
use gpui::Window;
use rust_ops_agent::PermissionMode;
use rust_ops_common::events::ChatOutcome;
use rust_ops_common::ids::{ProviderId, ServerId, SessionId};

#[derive(PartialEq, Clone)]
pub(crate) struct Scope {
    targets: Vec<crate::approval::TargetPolicy>,
    server: Option<(ServerId, String, u16, String)>,
    cluster: Option<crate::cluster::Group>,
    model: Option<(ProviderId, String, String, i64)>,
    mode: PermissionMode,
    database: Option<Uuid>,
    database_access: Option<crate::data_tools::db_chat::Access>,
    single: bool,
    history: Option<usize>,
}
use super::steering::Mailbox;
use rust_ops_ui::text_area::{Draft, TextArea};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Pause {
    StopRequested,
    Interrupted,
    Failed,
    Background,
    Review,
    MissingReceipt,
    NotSaved,
}
impl Pause {
    fn label(self, l: Language) -> &'static str {
        match self {
            Self::StopRequested => l.pick("已请求停止，队列暂停", "Stop requested, queue paused"),
            Self::Interrupted => l.pick("上一轮已停止", "Previous turn stopped"),
            Self::Failed => l.pick("上一轮失败", "Previous turn failed"),
            Self::Background => l.pick("上一轮在其他会话中结束", "Turn finished in the background"),
            Self::Review => l.pick("请先核对上一轮", "Review previous turn"),
            Self::NotSaved => l.pick("未保存 · 移回输入框后重发", "Not saved · Restore to resend"),
            Self::MissingReceipt => l.pick(
                "未收到结束回执，请核对结果",
                "Missing receipt, check the result",
            ),
        }
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum State {
    Waiting,
    Ready,
    Scheduled,
    Paused(Pause),
    Expired,
}
pub(crate) struct Pending {
    id: Uuid,
    after: MessageId,
    draft: Draft,
    preview: SharedString,
    requests_plan: bool,
    message_file: bool,
    files: Option<crate::attachments::Files>,
    scope: Scope,
    state: State,
    offered: Option<(Mailbox, Instant)>,
    editor: Option<gpui::Entity<TextArea>>,
}
// Keep layout work bounded even when a queued draft includes large pasted blocks.
fn preview(text: &str) -> SharedString {
    let mut chars = text
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c });
    let mut short = chars.by_ref().take(120).collect::<String>();
    if chars.next().is_some() {
        short.push('…');
    }
    short.into()
}
// A new inventory request needs its own answer. Ordinary steering stays in
// this turn. An explicit choice in either direction wins over the default.
fn queue_selected(choice: Option<bool>, text: &str) -> bool {
    choice.unwrap_or_else(|| super::presentation::independent_query(text))
}

fn should_append(queue_selected: bool, force_append: bool, files: bool, plan: bool) -> bool {
    !files && !plan && (force_append || !queue_selected)
}

impl Pending {
    fn new(
        after: MessageId,
        scope: Scope,
        draft: Draft,
        files: Option<crate::attachments::Files>,
    ) -> Self {
        let text = draft.text();
        Self {
            id: Uuid::new_v4(),
            after,
            scope,
            preview: preview(&crate::attachments::sent::clean_text(&text)),
            requests_plan: crate::workflow::requests_plan(&text),
            message_file: rust_ops_ai::message_file::over_limit(&text),
            draft,
            files,
            state: State::Waiting,
            offered: None,
            editor: None,
        }
    }
    /// Failed persistence never creates a sendable queue item. Restoring it
    /// goes through the normal target, attachment and permission checks again.
    pub(crate) fn unsaved(
        after: MessageId,
        scope: Scope,
        draft: Draft,
        files: Option<crate::attachments::Files>,
    ) -> Self {
        let mut item = Self::new(after, scope, draft, files);
        item.state = State::Paused(Pause::NotSaved);
        item
    }

    pub(super) fn needs_review(&self) -> bool {
        self.offered.is_none() && matches!(self.state, State::Paused(_) | State::Expired)
    }

    fn can_append(&self) -> bool {
        self.state != State::Paused(Pause::NotSaved)
            && !self.message_file
            && self.files.is_none()
            && self.offered.is_none()
            && !self.requests_plan
    }

    fn set_draft(&mut self, draft: Draft) {
        let text = draft.text();
        self.message_file = rust_ops_ai::message_file::over_limit(&text);
        self.requests_plan = crate::workflow::requests_plan(&text);
        self.preview = preview(&crate::attachments::sent::clean_text(&text));
        self.draft = draft;
    }

    fn offer(&mut self, b: &Mailbox) {
        // A steering message cannot add a review gate to an already running task.
        if self.can_append() {
            b.offer(self.id, self.draft.text());
            self.offered = Some((b.clone(), Instant::now()));
        }
    }
    // Expired supplements are never replayed automatically. Explicitly
    // requeue through the normal send path with its second scope check.
    fn requeue_supplement(&mut self) -> bool {
        if self.offered.is_some() || self.editor.is_some() || !matches!(self.state, State::Expired)
        {
            return false;
        }
        self.state = State::Ready;
        true
    }
    // The runner and the cancel button compete for the same mailbox packet.
    // Only a successful withdrawal guarantees the task did not take it.
    fn cancel(&self) -> bool {
        self.offered
            .as_ref()
            .is_none_or(|(b, _)| b.withdraw(self.id))
    }
    fn settle(&mut self, finish: bool) -> bool {
        let Some((b, start)) = &self.offered else {
            return true;
        };
        if !b.pending(self.id) {
            return false;
        }
        if finish || start.elapsed() >= Duration::from_secs(60) {
            if !b.withdraw(self.id) {
                return false;
            }
            let expired = start.elapsed() >= Duration::from_secs(60);
            self.offered = None;
            // Only successful withdrawal proves that the runner never took it.
            // A late supplement becomes a normal queued turn on clean completion.
            self.state = if expired {
                State::Expired
            } else {
                State::Waiting
            };
        }
        true
    }
}
fn release(entries: &mut VecDeque<Pending>, after: MessageId, pause: Option<Pause>) {
    entries.retain_mut(|p| {
        if p.after != after {
            return true;
        }
        if !p.settle(true) {
            return false;
        }
        if p.state == State::Waiting {
            p.state = pause.map_or(State::Ready, State::Paused);
        } else if p.state == State::Paused(Pause::StopRequested)
            && pause != Some(Pause::StopRequested)
        {
            // Even a late success must not send a message after the user stopped.
            p.state = State::Paused(match pause {
                Some(Pause::Failed) => Pause::Failed,
                Some(Pause::MissingReceipt) => Pause::MissingReceipt,
                _ => Pause::Interrupted,
            });
        }
        true
    });
}
fn pause_dispatch(entries: &mut VecDeque<Pending>) {
    for item in entries
        .iter_mut()
        .filter(|p| matches!(p.state, State::Ready | State::Scheduled))
    {
        item.state = State::Paused(Pause::StopRequested);
    }
}
fn advance(entries: &mut VecDeque<Pending>, after: MessageId, next: MessageId) {
    for p in entries
        .iter_mut()
        .filter(|p| p.after == after && p.state == State::Ready)
    {
        p.after = next;
        p.state = State::Waiting;
    }
}
fn pauses_queue(steps: &[AgentToolStep]) -> bool {
    steps
        .iter()
        .any(|s| s.tool == rust_ops_agent::question::NAME)
        || progress::Finish::from_raw(steps) != progress::Finish::Reply
}
impl DesktopApp {
    pub(crate) fn stopping_reply(&self) -> bool {
        self.chat
            .current_active()
            .is_some_and(|r| self.workspace.stopping.contains(&r.message_id))
    }

    // Cancellation can race with an already emitted successful completion.
    // Pause before requesting the stop, so that receipt cannot start another turn.
    pub(crate) fn pause_chat_queue(&mut self, task: Option<rust_ops_common::ids::TaskId>) {
        for reply in self
            .chat
            .running_replies()
            .filter(|r| task.is_none_or(|id| id == r.task_id))
        {
            self.workspace.stopping.insert(reply.message_id);
            self.workspace.native.approvals.finish(reply.message_id);
            self.workspace.steering.remove(&reply.message_id);
            if let Some(q) = self.workspace.pending.get_mut(&reply.session_id) {
                release(q, reply.message_id, Some(Pause::StopRequested));
            }
        }
        if task.is_none() {
            self.workspace.native.health.cancel_send();
            if let Some(session) = self.chat.current_session {
                self.cancel_send_intent(session);
            }
            for q in self.workspace.pending.values_mut() {
                pause_dispatch(q);
            }
        }
    }

    pub(crate) fn send_scope(&self) -> Scope {
        Scope {
            targets: match self.cluster() {
                Some(group) => group.node_ids().map(|id| self.target_policy(id)).collect(),
                None => self
                    .selected_server
                    .into_iter()
                    .map(|id| self.target_policy(id))
                    .collect(),
            },
            cluster: self.cluster().cloned(),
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
            database_access: self.database_access(),
            database: self
                .chat
                .current_session
                .and_then(|id| self.config.ui.database_targets.get(&id).copied()),
            single: self
                .chat
                .current_session
                .is_some_and(|id| self.config.ui.single_turn.contains(&id)),
            history: self
                .chat
                .current_session
                .and_then(|id| self.config.ui.history_limit.get(&id).copied()),
        }
    }

    fn steer_target(&self) -> Option<Mailbox> {
        let active = self.chat.current_active()?;
        let (b, scope) = self.workspace.steering.get(&active.message_id)?;
        // A command proposal is a user decision too. Neither normal text nor
        // Alt+Enter should cause the runner to withdraw a visible proposal.
        (self.workspace.native.approvals.can_steer(active.message_id)
            && scope == &self.send_scope()
            && !self.connecting()
            && self.chat.messages.last().is_some_and(|m| {
                m.id == active.message_id
                    && !m
                        .steps
                        .iter()
                        .any(|s| s.tool == rust_ops_agent::question::NAME)
            }))
        .then(|| b.clone())
    }
    pub(crate) fn queue_chat(&mut self, steer: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.queue_chat_prepared(steer, cx);
        self.focus_composer(w, cx)
    }
    pub(crate) fn queue_chat_prepared(&mut self, steer: bool, cx: &mut Context<Self>) {
        if self.open_policy_trial(cx) {
            return;
        }
        if self.protect_composer(None, Some(steer), cx) {
            return;
        }
        if self.stopping_reply() {
            self.notify_error(self.lang().pick(
                "正在停止任务，草稿已保留。",
                "Task is stopping. Your draft is safe.",
            ));
            return;
        }
        let Some(active) = self.chat.current_active() else {
            return;
        };
        let (session, after) = (active.session_id, active.message_id);
        let draft = self.composer.read(cx).draft();
        let text = draft.text();
        if self.connecting() || (text.trim().is_empty() && !self.has_files()) {
            return;
        }
        if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
            self.notify_error("私钥请通过设置添加。");
            return;
        }
        if self
            .workspace
            .attachments
            .get(&session)
            .is_some_and(|f| !f.ready())
        {
            self.notify_error(self.lang().pick(
                "等待附件就绪后再排队，草稿已保留。",
                "Finish preparing attachments before queuing.",
            ));
            return;
        }
        let files = self.workspace.attachments.remove(&session);
        let queue = queue_selected(self.workspace.prefer_queue.get(&session).copied(), &text);
        let mut item = Pending::new(after, self.send_scope(), draft, files);
        if should_append(
            queue,
            steer,
            item.files.is_some() || item.message_file,
            item.requests_plan,
        ) {
            if let Some(b) = self.steer_target() {
                item.offer(&b);
                if item.offered.is_some() {
                    self.workspace
                        .native
                        .approvals
                        .clear_grants_for_update(after);
                }
            }
        }
        self.workspace
            .pending
            .entry(session)
            .or_default()
            .push_back(item);
        self.composer.update(cx, |i, cx| i.reset_text(cx));
        cx.notify();
    }
    pub(crate) fn release_queue(
        &mut self,
        session: SessionId,
        after: MessageId,
        outcome: Option<&ChatOutcome>,
    ) {
        self.workspace.stopping.remove(&after);
        self.workspace.steering.remove(&after);
        let pause = match outcome {
            None => Some(Pause::MissingReceipt),
            Some(ChatOutcome::Cancelled { .. }) => Some(Pause::Interrupted),
            Some(ChatOutcome::Failed { .. }) => Some(Pause::Failed),
            Some(ChatOutcome::Completed { .. }) if self.chat.current_session != Some(session) => {
                Some(Pause::Background)
            }
            Some(ChatOutcome::Completed { .. })
                if self
                    .chat
                    .current_active()
                    .is_some_and(|m| m.message_id == after)
                    && self
                        .chat
                        .messages
                        .last()
                        .is_some_and(|m| m.id == after && !pauses_queue(&m.steps)) =>
            {
                None
            }
            _ => Some(Pause::Review),
        };
        if let Some(q) = self.workspace.pending.get_mut(&session) {
            release(q, after, pause);
        }
    }

    fn hold(&self, session: SessionId, p: &Pending) -> Option<&'static str> {
        let l = self.lang();
        if self.chat.current_session != Some(session)
            || p.scope != self.send_scope()
            || p.scope.model.is_none()
        {
            Some(l.pick("目标、模型或权限已变化", "Target, model or access changed"))
        } else if self.chat.load_error.is_some() {
            Some(l.pick("请先重新加载对话", "Reload this conversation first"))
        } else if self.chat.active_in_current()
            || self.workspace.loading.is_some()
            || self.workspace.native.page.is_some()
            || self.settings_open
            || self.workspace.picker.is_some()
            || self.workspace.menu.is_some()
            || self.palette_open
            || self.file_dialog_open()
            || self.server_form_visible
            || self.connecting()
        {
            Some(l.pick("等待当前操作结束", "Waiting for current action"))
        } else if !self.composer_available(session) {
            Some(l.pick("请先处理输入框草稿", "Finish your draft first"))
        } else if !self.cluster_ready() {
            Some(l.pick("等待集群连接", "Waiting for cluster connections"))
        } else if self.selected_server.is_some()
            && self.file_target().is_none()
            && !p
                .files
                .as_ref()
                .map_or(p.message_file, |files| files.chat_only())
        {
            Some(l.pick("等待重新连接", "Waiting for connection"))
        } else if self.chat.messages.last().is_none_or(|m| {
            m.id != p.after
                || m.streaming
                || m.cancelled
                || m.error.is_some()
                || pauses_queue(&m.steps)
        }) {
            Some(l.pick("上一轮需核对", "Review previous turn"))
        } else {
            None
        }
    }
    fn composer_available(&self, session: SessionId) -> bool {
        !self.workspace.has_draft
            && !self.workspace.attachments.contains_key(&session)
            && self.workspace.replying_to.is_none()
    }
    pub(crate) fn sync_pending(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(session) = self.chat.current_session else {
            return;
        };
        let Some(q) = self.workspace.pending.get_mut(&session) else {
            return;
        };
        q.retain_mut(|item| item.settle(false));
        let Some(q) = self.workspace.pending.get(&session) else {
            return;
        };
        if q.iter().any(|p| p.editor.is_some()) {
            return;
        }
        let Some(p) = q.front().filter(|p| p.state == State::Ready) else {
            return;
        };
        if self.hold(session, p).is_some() || !self.composer.read(cx).is_empty() {
            return;
        }
        let id = p.id;
        self.workspace.pending.get_mut(&session).unwrap()[0].state = State::Scheduled;
        cx.defer_in(w, move |a, w, cx| {
            let Some(q) = a.workspace.pending.get(&session) else {
                return;
            };
            let Some(i) = q
                .iter()
                .position(|p| p.id == id && p.state == State::Scheduled)
            else {
                return;
            };
            if i != 0
                || q.iter().any(|p| p.editor.is_some())
                || a.hold(session, &q[i]).is_some()
                || !a.composer.read(cx).is_empty()
            {
                if let Some(p) = a
                    .workspace
                    .pending
                    .get_mut(&session)
                    .and_then(|q| q.get_mut(i))
                {
                    p.state = State::Ready;
                }
                cx.notify();
                return;
            }
            let p = a
                .workspace
                .pending
                .get_mut(&session)
                .unwrap()
                .pop_front()
                .unwrap();
            let after = p.after;
            a.load_pending(session, p, w, cx);
            a.send_message(w, cx);
            if let Some(next) = a.chat.current_active().map(|r| r.message_id) {
                if let Some(q) = a.workspace.pending.get_mut(&session) {
                    advance(q, after, next);
                }
            } else if let Some(q) = a.workspace.pending.get_mut(&session) {
                for p in q
                    .iter_mut()
                    .filter(|p| p.after == after && p.state == State::Ready)
                {
                    p.state = State::Paused(Pause::Review);
                }
            }
            cx.notify();
        })
    }
    fn load_pending(
        &mut self,
        id: SessionId,
        item: Pending,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(files) = item.files {
            self.workspace.attachments.insert(id, files);
        }
        self.composer
            .update(cx, |i, cx| i.load_draft(item.draft, cx));
        self.focus_composer(w, cx);
    }
    pub(super) fn send_policy(
        &self,
        p: &OpsPalette,
        compact: bool,
        side: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let l = self.lang();
        let Some(id) = self.chat.current_session else {
            return div().into_any_element();
        };
        let text = self.composer.read(cx).text();
        let plan = crate::workflow::requests_plan(&text);
        let files = self.has_files() || rust_ops_ai::message_file::over_limit(&text);
        let enabled = !files && !plan && self.steer_target().is_some();
        let choice = self.workspace.prefer_queue.get(&id).copied();
        let steer = enabled && !queue_selected(choice, &text);
        let label = if steer {
            l.pick("追加消息", "Append")
        } else {
            l.pick("排队发送", "Queue")
        };
        let hint = if self.workspace.native.approvals.waiting(id) {
            l.pick(
                "请先处理审批，消息会保留在队列中",
                "Review the pending action first. Your message stays queued.",
            )
        } else if files {
            l.pick(
                "附件或长文本将在本轮正常结束后发送",
                "Files and long text are queued for the next turn.",
            )
        } else if !enabled {
            l.pick(
                "当前任务暂不能接收追加消息，将排队发送",
                "Cannot append right now. This message will be queued.",
            )
        } else if steer {
            l.pick(
                "追加到当前任务。本轮正常结束时若未接收，将排队发送。点击切换为排队",
                "Steer this turn. Unread, unexpired messages queue after a clean finish. Click to queue.",
            )
        } else if choice.is_none() {
            l.pick(
                "独立查询将在本轮返回结果后发送。点击或按 Alt+Enter 追加到本轮",
                "Send this query after the current result. Click or press Alt+Enter to append.",
            )
        } else {
            l.pick(
                "本轮完成后发送。点击切换为追加消息 · Alt+Enter",
                "Send after completion. Click to steer · Alt+Enter",
            )
        };
        div()
            .id("queue-policy")
            .aria_label(label)
            .flex_none()
            .whitespace_nowrap()
            .h(px(side))
            .rounded_full()
            .justify_center()
            .flex()
            .items_center()
            .gap(px(4.))
            .when(compact, |d| d.w(px(side)))
            .when(!compact, |d| d.px(px(7.)))
            .text_size(p.text(12.))
            .bg(p.fg.opacity(0.055))
            .tooltip(crate::gpui_chrome::hint(p, hint))
            .child(if steer { Icon::Forward } else { Icon::Clock }.tinted(13., p.fg_muted))
            .when(!compact, |d| d.child(label))
            .when(enabled, |b| {
                b.cursor_pointer()
                    .hover(move |h| h.bg(p.hover))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.workspace.prefer_queue.insert(id, steer);
                        cx.notify();
                    }))
            })
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum Action {
    Cancel,
    Earlier,
    Edit,
    Save,
    Discard,
    Restore,
    SendNext,
    Steer,
}

impl DesktopApp {
    fn queue_action(
        &mut self,
        session: SessionId,
        id: Uuid,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.current_session != Some(session) {
            return;
        }
        if matches!(action, Action::SendNext) {
            let Some(p) = self
                .workspace
                .pending
                .get(&session)
                .and_then(|q| q.front())
                .filter(|p| p.id == id)
            else {
                return;
            };
            if let Some(reason) = self.hold(session, p) {
                self.notify_error(reason);
                return;
            }
            if self.composer.read(cx).is_empty() {
                if let Some(p) = self
                    .workspace
                    .pending
                    .get_mut(&session)
                    .and_then(|q| q.front_mut())
                {
                    p.requeue_supplement();
                    cx.notify();
                }
            }
            return;
        }
        let mailbox = self.steer_target();
        let can_restore = self.composer_available(session) && self.composer.read(cx).is_empty();
        let active = self.chat.current_active().map(|m| m.message_id);
        let current_scope = self.send_scope();
        let p = self.palette();
        if matches!(action, Action::Save) {
            if let Some(input) = self
                .workspace
                .pending
                .get(&session)
                .and_then(|q| q.iter().find(|p| p.id == id))
                .and_then(|p| p.editor.clone())
            {
                let text = input.read(cx).text();
                let original = text.clone();
                if self.protect_input(&text, cx, move |a, clean, cx| {
                    if let Some(item) = a.workspace.pending.get_mut(&session).and_then(|q| {
                        q.iter_mut().find(|p| {
                            p.id == id && p.offered.is_none() && p.editor.as_ref() == Some(&input)
                        })
                    }) {
                        if input.read(cx).text() == original {
                            input.update(cx, |i, cx| {
                                i.reset_text(cx);
                                i.restore_draft(clean, cx)
                            });
                            item.set_draft(input.read(cx).draft());
                            item.editor = None;
                        }
                    }
                }) {
                    return;
                }
            }
        }
        let Some(q) = self.workspace.pending.get_mut(&session) else {
            return;
        };
        let Some(i) = q.iter().position(|item| item.id == id) else {
            return;
        };
        if q[i].offered.is_some() && !matches!(action, Action::Cancel) {
            return;
        }
        match action {
            Action::Cancel => {
                let withdrawn = q[i].cancel();
                q.remove(i);
                if !withdrawn {
                    self.runtime.events().notify(
                        rust_ops_common::events::NoticeLevel::Info,
                        self.lang().pick(
                            "任务已接收这条消息，无法撤回。",
                            "The task already received this message. It cannot be withdrawn.",
                        ),
                    );
                }
            }
            Action::Earlier
                if i > 0 && q[i - 1].offered.is_none() && q[i - 1].after == q[i].after =>
            {
                q.swap(i - 1, i);
            }
            Action::Edit => {
                // Keep folded quotes, pasted blocks and newlines attached to this row while editing.
                let input = cx.new(|cx| TextArea::new("", p.fg.into(), p.text(13.), cx));
                input.update(cx, |input, cx| input.load_draft(q[i].draft.clone(), cx));
                w.focus(&input.read(cx).focus_handle_clone(), cx);
                q[i].editor = Some(input);
            }
            Action::Save => {
                let Some(input) = &q[i].editor else {
                    return;
                };
                let draft = input.read(cx).draft();
                let text = draft.text();
                if text.trim().is_empty() && q[i].files.is_none() {
                    self.notify_error(self.lang().pick(
                        "请输入内容或取消这条消息。",
                        "Enter a message or cancel this item.",
                    ));
                    return;
                }
                if text.contains("PRIVATE KEY-----") {
                    self.notify_error(
                        self.lang()
                            .pick("请在设置中添加私钥。", "Add private keys in Settings."),
                    );
                    return;
                }
                q[i].set_draft(draft);
                q[i].editor = None;
                self.focus_composer(w, cx);
            }
            Action::Discard => {
                q[i].editor = None;
                self.focus_composer(w, cx);
            }
            Action::Restore => {
                if !can_restore {
                    self.notify_error(
                        self.lang()
                            .pick("请先处理输入框中的草稿", "Finish the current draft first"),
                    );
                    return;
                }
                if let Some(item) = q.remove(i) {
                    self.load_pending(session, item, w, cx);
                }
            }
            Action::Steer if active == Some(q[i].after) && q[i].scope == current_scope => {
                if let Some(b) = mailbox {
                    q[i].offer(&b);
                    if q[i].offered.is_some() {
                        self.workspace
                            .native
                            .approvals
                            .clear_grants_for_update(q[i].after);
                    }
                }
            }
            _ => {}
        }
        cx.notify()
    }

    pub(crate) fn wrap_queue_editors(&self, width: f32, cx: &mut Context<Self>) {
        let Some(items) = self
            .chat
            .current_session
            .and_then(|id| self.workspace.pending.get(&id))
        else {
            return;
        };
        for input in items.iter().filter_map(|p| p.editor.as_ref()) {
            input.update(cx, |i, cx| {
                i.set_wrap_width(px((width - 160.).max(60.)), cx)
            });
        }
    }
}
#[cfg(test)]
mod tests;
