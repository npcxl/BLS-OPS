//! Local event fixtures for the native GPUI smoke test. No network or model.
use super::*;
use crate::gpui_app::AuxTab;
use gpui::{EntityInputHandler, Window};
use rust_ops_common::{
    events::{AgentToolStatus, AgentToolStep, ChatOutcome, EventBus, StepContext},
    ids::{ServerId, TaskId, ToolCallId},
};

pub(crate) struct Scenario {
    bus: EventBus,
    session: SessionId,
    reply: MessageId,
    other: Vec<(SessionId, MessageId)>,
    server: ServerId,
}

const TOKEN: &str = "当前检查仍在执行。\n\n";

impl Scenario {
    pub(crate) fn start(
        a: &mut DesktopApp,
        w: &mut Window,
        cx: &mut Context<DesktopApp>,
    ) -> anyhow::Result<Self> {
        a.workspace.menu = None;
        a.composer.update(cx, |i, cx| i.clear(w, cx));
        a.focus_composer(w, cx);
        let session = a.chat.current_session.unwrap();
        for i in 0..1000 {
            let mut row = rust_ops_storage::ChatMessageRecord {
                id: MessageId::new(),
                session_id: session,
                role: "user".into(),
                content: format!("第 {i} 条历史消息"),
                model: String::new(),
                created_at: rust_ops_storage::Store::now(),
            };
            if i % 2 == 1 {
                row.role = "assistant".into();
                row.content = format!("已读取 **{i}** 个条目。");
            }
            a.chat.messages.push(row.into());
        }
        let reply = MessageId::new();
        a.chat.register_reply(TaskId::new(), session, reply);
        let other = (0..4)
            .map(|_| {
                let s = SessionId::new();
                let m = MessageId::new();
                a.chat.register_reply(TaskId::new(), s, m);
                (s, m)
            })
            .collect();
        a.reset_chat_snapshot();
        a.show_inspector(AuxTab::Overview, cx);
        anyhow::ensure!(a.render_messages.borrow().len() == 1001);
        Ok(Self {
            bus: EventBus::new(),
            session,
            reply,
            other,
            server: a.selected_server.unwrap(),
        })
    }

    pub(crate) fn frame(
        &self,
        frame: usize,
        a: &mut DesktopApp,
        w: &mut Window,
        cx: &mut Context<DesktopApp>,
    ) -> anyhow::Result<()> {
        let delta = |session_id, message_id| {
            self.bus.publish(AppEvent::ChatDelta {
                session_id,
                message_id,
                delta: TOKEN.into(),
            })
        };
        let background = self.other.iter().map(|&(s, m)| delta(s, m)).collect();
        anyhow::ensure!(
            !a.apply_event_batch(background, false, cx),
            "background tokens repainted the active chat"
        );
        let mut events = Vec::new();
        for n in 0..5 {
            let mut step = AgentToolStep {
                context: Some(StepContext {
                    server: self.server,
                    read_only: Some(true),
                    skill_id: None,
                    deployment: None,
                    batch: frame + 1,
                    phase: Some((frame / 6 + 1, format!("检查第 {} 组", frame / 6 + 1))),
                }),
                content_offset: frame * TOKEN.len(),
                step_id: ToolCallId::new(),
                tool: "read_file".into(),
                summary: format!("/fixture/{frame}-{n}.log"),
                status: AgentToolStatus::Running,
                output: String::new(),
                elapsed_ms: None,
            };
            let event = |step| {
                self.bus.publish(AppEvent::AgentStep {
                    session_id: self.session,
                    message_id: self.reply,
                    step,
                })
            };
            events.push(event(step.clone()));
            step.status = AgentToolStatus::Succeeded;
            step.output = "x".repeat(1024);
            step.elapsed_ms = Some(10);
            events.push(event(step));
        }
        events.push(delta(self.session, self.reply));
        anyhow::ensure!(a.apply_event_batch(events, false, cx));
        a.composer
            .update(cx, |i, cx| i.replace_text_in_range(None, "字", w, cx));
        anyhow::ensure!(a.composer.read(cx).text() == "字".repeat(frame + 1));
        anyhow::ensure!(a.aux_tab == AuxTab::Overview && a.config.ui.right_panel_visible);
        let messages = a.render_messages.borrow();
        let last = messages.last().unwrap();
        anyhow::ensure!(
            last.steps.len() == (frame + 1) * 5 && last.content.as_ref() == TOKEN.repeat(frame + 1)
        );
        cx.notify();
        Ok(())
    }

    pub(crate) fn finish(
        &self,
        a: &mut DesktopApp,
        cx: &mut Context<DesktopApp>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            a.chat_list.is_following_tail() && a.chat_list.logical_scroll_top().item_ix > 990
        );
        let complete = self.bus.publish(AppEvent::ChatCompleted {
            session_id: self.session,
            message_id: self.reply,
            outcome: ChatOutcome::Completed {
                content: TOKEN.repeat(24),
                model: "fixture".into(),
                persisted: false,
            },
        });
        anyhow::ensure!(a.apply_event_batch(vec![complete], false, cx));
        anyhow::ensure!(
            !a.chat.active_in_current() && !a.render_messages.borrow().last().unwrap().streaming
        );
        for &(s, m) in &self.other {
            a.chat.begin_select_session(s);
            a.chat.apply_loaded_messages(s, Ok(vec![]));
            a.reset_chat_snapshot();
            let messages = a.render_messages.borrow();
            anyhow::ensure!(
                messages.len() == 1
                    && messages[0].id == m
                    && messages[0].content.as_ref() == TOKEN.repeat(24),
                "missing tokens after selecting a background session"
            );
        }
        cx.notify();
        Ok(())
    }
}
