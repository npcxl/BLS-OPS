//! In-memory notification targets. Neither session IDs nor commands are
//! serialized into a desktop alert. Activation can only navigate.
use super::*;
use crate::gpui_chat::progress::Finish;
use rust_ops_common::{
    events::ChatOutcome,
    ids::{MessageId, SessionId, TaskId, ToolCallId},
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Destination {
    #[default]
    Inbox,
    Background(TaskId),
    Job(uuid::Uuid),
    Reply(SessionId, MessageId),
    Review(SessionId, MessageId, Finish),
    Approval(SessionId, MessageId, ToolCallId),
    Question(SessionId, MessageId),
}

impl Destination {
    pub(super) fn decision(self) -> bool {
        matches!(self, Self::Approval(..) | Self::Question(..))
    }
    pub(super) fn allowed(self, ui: &UiConfig, level: NoticeLevel) -> bool {
        if self.decision() {
            !ui.work.quiet_review
        } else {
            enabled(ui, level)
        }
    }
    #[cfg(not(windows))]
    pub(super) fn toast(self, l: Language, level: NoticeLevel) -> &'static str {
        match self {
            Self::Approval(..) => l.pick(
                "操作等待确认，点击查看审批。",
                "Approval required. Click to review.",
            ),
            Self::Question(..) => l.pick("任务正在等待你的答复。", "A task needs your input."),
            _ => match level {
                NoticeLevel::Success => l.pick(
                    "任务已完成，点击查看。",
                    "Task complete. Click for details.",
                ),
                NoticeLevel::Error => l.pick(
                    "操作失败，点击查看。",
                    "Operation failed. Click for details.",
                ),
                _ => l.pick("有新的提醒，点击查看。", "Click to view the notification."),
            },
        }
    }
}
#[derive(Default)]
pub(super) struct Targets {
    // The bus issues ChatCompleted before TaskFinished. Retain the exact
    // turn even when a different conversation becomes active in between.
    tasks: HashMap<TaskId, Destination>,
    notices: std::collections::BTreeMap<u64, Destination>,
}
impl Targets {
    pub(super) fn take(&mut self, event: &EventEnvelope) -> Destination {
        self.notices.retain(|seq, _| *seq >= event.seq);
        if let AppEvent::TaskFinished { task_id, outcome } = &event.event {
            let route = self
                .tasks
                .remove(task_id)
                .unwrap_or(Destination::Background(*task_id));
            if let Destination::Question(session, turn) | Destination::Review(session, turn, _) =
                route
            {
                if !matches!(outcome, TaskOutcome::Succeeded) {
                    return Destination::Reply(session, turn);
                }
            }
            route
        } else {
            self.notices.remove(&event.seq).unwrap_or_default()
        }
    }
}
impl NoticeUi {
    pub(crate) fn track_job(&mut self, seq: u64, id: &str) {
        if let Ok(id) = uuid::Uuid::parse_str(id) {
            self.targets.notices.insert(seq, Destination::Job(id));
        }
    }
}
impl DesktopApp {
    pub(crate) fn notify_review(&mut self, session: SessionId, turn: MessageId, step: ToolCallId) {
        let notice = self.runtime.events().notify(
            NoticeLevel::Warning,
            self.lang()
                .pick("有一项操作等待确认", "An operation needs approval"),
        );
        let notices = &mut self.workspace.notices.targets.notices;
        if notices.len() >= 128 {
            notices.pop_first();
        }
        notices.insert(notice.seq, Destination::Approval(session, turn, step));
    }
    pub(super) fn track_reply(
        &mut self,
        session: SessionId,
        turn: MessageId,
        outcome: &ChatOutcome,
    ) {
        let Some(active) = self
            .chat
            .active_for(session)
            .filter(|r| r.message_id == turn)
        else {
            return;
        };
        let finish = match outcome {
            ChatOutcome::Completed { .. } => self
                .chat
                .reply_steps(session, turn)
                .map(Finish::from_raw)
                .unwrap_or(Finish::Review),
            _ => Finish::Reply,
        };
        let targets = &mut self.workspace.notices.targets.tasks;
        if targets.len() >= 512 {
            targets.clear()
        }
        targets.insert(
            active.task_id,
            match finish {
                Finish::Question => Destination::Question(session, turn),
                Finish::Reply => Destination::Reply(session, turn),
                other => Destination::Review(session, turn, other),
            },
        );
    }
    pub(crate) fn open_notice_target(
        &mut self,
        route: Destination,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.exit_prepared || self.deletion.busy {
            return;
        }
        if self.file_dialog_open()
            || self.workspace.create_after_save
            || (self.workspace.native.page.is_some()
                && self.workspace.native.jobs.editing.is_some())
        {
            self.notify_error(self.lang().pick(
                "请先处理正在编辑的内容，再从通知中心打开任务。",
                "Finish the current edit, then open this task from notifications.",
            ));
            return;
        }
        if self.workspace.picker.is_some() {
            self.close_picker(window, cx)
        }
        if self.palette_open {
            self.close_palette(window, cx)
        }
        self.workspace.menu = None;
        self.workspace.notices.clear_banner();
        match route {
            Destination::Approval(session, turn, _)
            | Destination::Review(session, turn, _)
            | Destination::Question(session, turn)
            | Destination::Reply(session, turn)
                if self.chat.sessions.iter().any(|v| v.id == session) =>
            {
                if let Destination::Approval(_, _, id) = route {
                    let live = self
                        .chat
                        .active_for(session)
                        .is_some_and(|r| r.message_id == turn)
                        && self
                            .workspace
                            .native
                            .approvals
                            .focus_request(session, turn, id);
                    if live {
                        self.workspace.anchors.remove(&session);
                        self.select_session(session, window, cx);
                        self.follow_output();
                        cx.notify();
                        return;
                    }
                }
                self.open_message_hit(session, turn, window, cx);
            }
            Destination::Job(id) => {
                self.return_to_chat(window, cx);
                self.open_job_report(id, cx);
            }
            Destination::Background(id) if self.model.task(id).is_some() => {
                self.return_to_chat(window, cx);
                self.workspace.notices.focused_task = Some(id);
                let delay = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(15));
                cx.spawn(async move |owner, cx| {
                    delay.await;
                    let _ = owner.update(cx, |app, cx| {
                        if app.workspace.notices.focused_task == Some(id) {
                            app.workspace.notices.focused_task = None;
                            cx.notify()
                        }
                    });
                })
                .detach();
                self.show_inspector(crate::gpui_app::AuxTab::Tasks, cx);
            }
            _ => self.open_settings(SettingsTab::Notifications, cx),
        }
    }
    pub(super) fn jump_to_notice(
        &self,
        index: usize,
        route: Destination,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if route == Destination::Inbox {
            return div().into_any_element();
        }
        let p = self.palette();
        icon_button(&p)
            .id(("notice-target", index))
            .child(self.lang().pick("查看", "View"))
            .on_click(
                cx.listener(move |a, _: &ClickEvent, w, cx| a.open_notice_target(route, w, cx)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::events::EventBus;
    #[test]
    fn review_and_error_filters_are_independent() {
        let mut ui = UiConfig {
            hide_errors: true,
            ..Default::default()
        };
        let route = Destination::Approval(SessionId::new(), MessageId::new(), ToolCallId::new());
        assert!(route.allowed(&ui, NoticeLevel::Warning));
        ui.hide_errors = false;
        ui.work.quiet_review = true;
        assert!(!route.allowed(&ui, NoticeLevel::Warning));
        assert!(Destination::Inbox.allowed(&ui, NoticeLevel::Warning));
    }
    #[test]
    fn routes_are_one_shot_and_not_derived_from_notification_text() {
        let bus = EventBus::with_capacity(8);
        let mut targets = Targets::default();
        let id = TaskId::new();
        let session = SessionId::new();
        let message = MessageId::new();
        let route = Destination::Approval(session, message, ToolCallId::new());
        let event = bus.notify(NoticeLevel::Warning, "approval");
        targets.notices.insert(event.seq, route);
        assert_eq!(targets.take(&event), route);
        assert_eq!(
            targets.take(&bus.notify(NoticeLevel::Warning, "approval")),
            Destination::Inbox
        );
        targets
            .tasks
            .insert(id, Destination::Question(session, message));
        let end = bus.publish(AppEvent::TaskFinished {
            task_id: id,
            outcome: TaskOutcome::Cancelled,
        });
        assert_eq!(targets.take(&end), Destination::Reply(session, message));
        assert_eq!(targets.take(&end), Destination::Background(id));
    }
}
