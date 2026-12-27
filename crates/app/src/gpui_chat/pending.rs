//! A queued message is bound to the active response and its execution scope.
//! Nothing is replayed after an interruption, target change, or restart.
use super::*;
use gpui::{Div, Window};
use rust_ops_agent::PermissionMode;
use rust_ops_common::events::ChatOutcome;
use rust_ops_common::ids::{ProviderId, ServerId, SessionId};

#[derive(PartialEq, Clone)]
pub(crate) struct Scope {
    server: Option<(ServerId, String, u16, String)>,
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
}
impl Pause {
    fn label(self, l: Language) -> &'static str {
        match self {
            Self::StopRequested => l.pick("已请求停止，队列暂停", "Stop requested, queue paused"),
            Self::Interrupted => l.pick("上一轮已停止", "Previous turn stopped"),
            Self::Failed => l.pick("上一轮失败", "Previous turn failed"),
            Self::Background => l.pick("上一轮在其他会话中结束", "Turn finished in the background"),
            Self::Review => l.pick("请先核对上一轮", "Review previous turn"),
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
impl Pending {
    fn new(
        after: MessageId,
        scope: Scope,
        draft: Draft,
        files: Option<crate::attachments::Files>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            after,
            scope,
            preview: preview(&draft.text()),
            draft,
            files,
            state: State::Waiting,
            offered: None,
            editor: None,
        }
    }
    pub(super) fn needs_review(&self) -> bool {
        self.offered.is_none() && matches!(self.state, State::Paused(_) | State::Expired)
    }

    fn offer(&mut self, b: &Mailbox) {
        if self.files.is_none() && self.offered.is_none() {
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
fn pauses_queue(s: &rust_ops_common::events::AgentToolStep) -> bool {
    use rust_ops_common::events::AgentToolStatus;
    s.tool == rust_ops_agent::question::NAME
        || matches!(
            s.status,
            AgentToolStatus::Unapproved | AgentToolStatus::Blocked
        )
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
        let mut consumed = false;
        for reply in self
            .chat
            .running_replies()
            .filter(|r| task.is_none_or(|id| id == r.task_id))
        {
            self.workspace.stopping.insert(reply.message_id);
            self.workspace.steering.remove(&reply.message_id);
            if let Some(q) = self.workspace.pending.get_mut(&reply.session_id) {
                let before = q.len();
                release(q, reply.message_id, Some(Pause::StopRequested));
                consumed |=
                    before != q.len() && self.chat.current_session == Some(reply.session_id);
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
        if consumed {
            self.notify_supplement();
        }
    }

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
        (scope == &self.send_scope()
            && !self.pending_approval()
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
        let mut item = Pending::new(after, self.send_scope(), draft, files);
        if steer || self.workspace.prefer_steer.contains(&session) {
            if let Some(b) = self.steer_target() {
                item.offer(&b);
            }
        }
        self.workspace
            .pending
            .entry(session)
            .or_default()
            .push_back(item);
        self.workspace
            .dock
            .insert(session, (super::Dock::Queue, true));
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
                        .is_some_and(|m| m.id == after && !m.steps.iter().any(pauses_queue)) =>
            {
                None
            }
            _ => Some(Pause::Review),
        };
        if let Some(q) = self.workspace.pending.get_mut(&session) {
            let before = q.len();
            release(q, after, pause);
            if before != q.len() && self.chat.current_session == Some(session) {
                self.notify_supplement();
            }
        }
    }
    fn notify_supplement(&self) {
        self.runtime.events().notify(
            rust_ops_common::events::NoticeLevel::Info,
            self.lang().pick(
                "当前任务已接收补充",
                "Supplement received by the active run",
            ),
        );
    }

    fn hold(&self, session: SessionId, p: &Pending) -> Option<&'static str> {
        let l = self.lang();
        if self.chat.current_session != Some(session)
            || p.scope != self.send_scope()
            || p.scope.model.is_none()
        {
            Some(l.pick("目标、模型或权限已变化", "Target, model or access changed"))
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
        } else if self.selected_server.is_some() && self.file_target().is_none() {
            Some(l.pick("等待重新连接", "Waiting for connection"))
        } else if self.chat.messages.last().is_none_or(|m| {
            m.id != p.after
                || m.streaming
                || m.cancelled
                || m.error.is_some()
                || m.steps.iter().any(pauses_queue)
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
        let old = q.len();
        q.retain_mut(|item| item.settle(false));
        if old != q.len() {
            self.notify_supplement();
        }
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
    pub(super) fn send_policy(&self, p: &OpsPalette, cx: &Context<Self>) -> AnyElement {
        let l = self.lang();
        let Some(id) = self.chat.current_session else {
            return div().into_any_element();
        };
        let enabled = !self.has_files() && self.steer_target().is_some();
        let steer = enabled && self.workspace.prefer_steer.contains(&id);
        let label = if steer {
            l.pick("补充", "Steer")
        } else {
            l.pick("排队", "Queue")
        };
        let hint = if !enabled {
            l.pick(
                "附件或待确认操作只能排队",
                "Attachments and pending decisions require queueing",
            )
        } else if steer {
            l.pick(
                "优先补充本轮，正常结束时未接收则排队发送。点击切换为排队",
                "Steer this turn. Unread, unexpired messages queue after a clean finish. Click to queue.",
            )
        } else {
            l.pick(
                "完成后发送，点击切换为补充给当前任务 · Alt+Enter",
                "Send after completion. Click to steer · Alt+Enter",
            )
        };
        div()
            .id("queue-policy")
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(7.))
            .py(px(4.))
            .text_size(p.text(12.))
            .bg(p.hover)
            .tooltip(crate::gpui_chrome::hint(p, hint))
            .child(label)
            .when(enabled, |b| {
                b.cursor_pointer()
                    .child(Icon::Down.tinted(11., p.fg_muted))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if !a.workspace.prefer_steer.remove(&id) {
                            a.workspace.prefer_steer.insert(id);
                        }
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
                            "任务已接收这条补充，无法撤回。",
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
                q[i].preview = preview(&text);
                q[i].draft = draft;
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

    pub(super) fn pending_bar(
        &self,
        p: &OpsPalette,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let session = self.chat.current_session?;
        let queue = self
            .workspace
            .pending
            .get(&session)
            .filter(|q| !q.is_empty())?;
        let l = self.lang();
        let mut list = div()
            .id("queue-rows")
            .max_h(px(156.))
            .overflow_y_scroll()
            .pb(px(5.));
        let active = self.chat.current_active().map(|m| m.message_id);
        let can_steer = self.steer_target().is_some();
        let scope = self.send_scope();
        for (index, item) in queue.iter().enumerate() {
            let id = item.id;
            let control = |label: &'static str, action: Action| {
                button(p, ButtonKind::Ghost)
                    .id(format!("q-{id}-{label}"))
                    .px(px(5.))
                    .py(px(3.))
                    .text_size(p.text(12.))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.queue_action(session, id, action, w, cx)
                    }))
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(7.))
                .px(px(10.))
                .py(px(6.))
                .when(index > 0, |d| d.border_t_1().border_color(p.hairline))
                .w_full()
                .min_w(px(0.))
                .child(
                    div()
                        .min_w(px(16.))
                        .text_size(p.text(11.5))
                        .text_color(p.fg_subtle)
                        .child(format!("{}.", index + 1)),
                );
            if let Some(input) = item.editor.as_ref() {
                let material_count = input.read(cx).materials().len();
                row = row
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .overflow_hidden()
                            .bg(p.content)
                            .px(px(5.))
                            .when(material_count > 0, |d| {
                                d.child(div().text_size(p.text(11.)).text_color(p.fg_muted).child(
                                    format!(
                                        "{} · {material_count}",
                                        l.pick("保留引用和粘贴文本", "Kept quotes and pasted text")
                                    ),
                                ))
                            })
                            .child(input.clone()),
                    )
                    .child(control("save", Action::Save).child(l.pick("保存", "Save")))
                    .child(control("discard", Action::Discard).child(l.pick("取消", "Cancel")));
            } else {
                let offered = item.offered.is_some();
                let note = if offered {
                    l.pick("等待本轮任务接收", "Waiting for the current task")
                } else if item.state == State::Expired {
                    l.pick("60 秒内未接收，已撤回", "Withdrawn after 60s")
                } else if let State::Paused(reason) = item.state {
                    reason.label(l)
                } else if item.scope != scope {
                    l.pick("目标、模型或权限已变化", "Target, model or access changed")
                } else if index > 0 {
                    l.pick("等待前面的消息", "Waiting in queue")
                } else if queue.iter().any(|e| e.editor.is_some()) {
                    l.pick("等待编辑完成", "Waiting for edits")
                } else if active.is_some() {
                    l.pick("本轮正常结束后发送", "Send after this turn completes")
                } else {
                    self.hold(session, item)
                        .unwrap_or(l.pick("准备发送", "Ready to send"))
                };
                let summary =
                    div()
                        .min_w(px(0.))
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().truncate().text_color(p.fg).child(
                            if item.preview.is_empty() {
                                SharedString::from(l.pick("附件", "Attachments"))
                            } else {
                                item.preview.clone()
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .when(item.files.is_some(), |d| {
                                    d.child(Icon::Paperclip.tinted(12., p.fg_muted))
                                })
                                .child(
                                    div()
                                        .id(format!("queue-status-{id}"))
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(p.text(11.5))
                                        .text_color(if item.needs_review() || item.scope != scope {
                                            p.warning
                                        } else {
                                            p.fg_muted
                                        })
                                        .tooltip(crate::gpui_chrome::hint(p, note))
                                        .child(note),
                                ),
                        );
                let actions = div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(3.))
                    .when(!offered, |r| {
                        r.when(
                            index > 0
                                && queue[index - 1].offered.is_none()
                                && queue[index - 1].after == item.after,
                            |r| {
                                r.child(
                                    control("earlier", Action::Earlier)
                                        .tooltip(crate::gpui_chrome::hint(
                                            p,
                                            l.pick("上移", "Move up"),
                                        ))
                                        .aria_label(l.pick("上移", "Move up"))
                                        .child(Icon::Up.tinted(13., p.fg_muted)),
                                )
                            },
                        )
                        .when(
                            can_steer
                                && item.files.is_none()
                                && active == Some(item.after)
                                && item.scope == scope,
                            |r| {
                                r.child(
                                    control("steer", Action::Steer)
                                        .child(l.pick("立即补充", "Steer")),
                                )
                            },
                        )
                        .when(
                            index == 0
                                && matches!(item.state, State::Expired)
                                && self.hold(session, item).is_none()
                                && self.composer.read(cx).is_empty(),
                            |r| {
                                r.child(
                                    control("send-next", Action::SendNext)
                                        .child(l.pick("作为新消息发送", "Send as new")),
                                )
                            },
                        )
                        .when(active.is_none(), |r| {
                            r.child(
                                control("draft", Action::Restore)
                                    .child(l.pick("移回输入框", "Restore")),
                            )
                        })
                        .child(
                            control("edit", Action::Edit)
                                .tooltip(crate::gpui_chrome::hint(
                                    p,
                                    l.pick("编辑消息", "Edit message"),
                                ))
                                .aria_label(l.pick("编辑", "Edit"))
                                .child(Icon::Compose.tinted(13., p.fg_muted)),
                        )
                    })
                    .child(
                        control("cancel", Action::Cancel)
                            .tooltip(crate::gpui_chrome::hint(
                                p,
                                if offered {
                                    l.pick("撤回补充", "Withdraw message")
                                } else {
                                    l.pick("移出队列", "Remove from queue")
                                },
                            ))
                            .aria_label(if offered {
                                l.pick("撤回补充", "Withdraw message")
                            } else {
                                l.pick("移出队列", "Remove from queue")
                            })
                            .child(Icon::Close.tinted(13., p.fg_muted)),
                    );
                row = if width < 480. {
                    row.child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(summary.flex_none().w_full())
                            .child(actions.justify_end()),
                    )
                } else {
                    row.child(summary).child(actions.flex_none())
                };
            }
            list = list.child(row);
        }
        Some(div().child(list))
    }
}
#[cfg(test)]
mod tests;
