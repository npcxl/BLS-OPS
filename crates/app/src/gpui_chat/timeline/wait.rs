//! Exactly one waiting state, driven by the current request rather than a pause in text.
use super::{AgentToolStatus, Language, Part, Timeline};
use crate::gpui_events::MODEL_WAIT_DELAY;
use gpui::{div, prelude::*, px, Animation, AnimationExt, Div};
use rust_ops_agent::plan::{Plan, Status};
use rust_ops_ui::theme::OpsPalette;
use std::time::Duration;

pub(crate) fn activity(p: &OpsPalette, reduce: bool) -> Div {
    activity_ring(14., p.fg_muted, reduce)
}

pub(crate) fn activity_ring(side: f32, color: gpui::Rgba, reduce: bool) -> Div {
    const ARC: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round"><path d="M12 2a10 10 0 1 1-9.4 6.58"/></svg>"#;
    let frame = div().size(px(side)).flex_none();
    let arc = gpui::svg().data(ARC).size_full().text_color(color);
    if reduce {
        return frame.child(arc);
    }
    frame.child(arc.with_animation(
        "task-progress-ring",
        Animation::new(Duration::from_millis(1050)).repeat(),
        |e, t| {
            e.with_transformation(
                gpui::Transformation::alpha(1.)
                    .with_rotation(gpui::radians(std::f32::consts::TAU * t)),
            )
        },
    ))
}

pub(in crate::gpui_chat) fn elapsed(ms: u64) -> String {
    if ms == 0 {
        return "<1 ms".into();
    }
    if ms < 1000 {
        return format!("{ms} ms");
    }
    let seconds = ms / 1000;
    let rest = ms % 1000;
    if rest == 0 {
        return format!("{seconds} s");
    }
    format!("{seconds}.{} s", format!("{rest:03}").trim_end_matches('0'))
}

#[test]
fn command_duration_keeps_millisecond_precision() {
    for (ms, value) in [
        (0, "<1 ms"),
        (57, "57 ms"),
        (999, "999 ms"),
        (1000, "1 s"),
        (1001, "1.001 s"),
        (1250, "1.25 s"),
        (61700, "61.7 s"),
    ] {
        assert_eq!(elapsed(ms), value);
    }
}

impl Timeline<'_> {
    pub(super) fn wait_title(&self) -> Option<String> {
        let label = self.app.model_wait_label(self.message, self.lang)?;
        Some(match self.app.workspace.model_retry.get(&self.message.id) {
            Some((attempt, limit)) => format!("{label} · {attempt}/{limit}"),
            None => label.to_owned(),
        })
    }
}

impl crate::gpui_app::DesktopApp {
    pub(in crate::gpui_chat) fn model_wait_label(
        &self,
        m: &crate::gpui_chat::RenderMessage,
        l: Language,
    ) -> Option<&'static str> {
        if !m.streaming
            || self.stopping_reply()
            || m.question.is_some()
            || self.pending_approval()
            || self.connecting()
            || !self
                .chat
                .current_active()
                .is_some_and(|r| r.message_id == m.id)
            || m.steps.iter().any(|s| s.status == AgentToolStatus::Running)
        {
            return None;
        }
        let ui = &self.workspace;
        if ui.model_retry.contains_key(&m.id) {
            return Some(l.pick("正在重连模型", "Reconnecting to model"));
        }
        if ui.compacting.contains(&m.id) {
            return Some(l.pick("正在压缩上下文", "Compacting context"));
        }
        request_label(
            ui.model_wait.get(&m.id).map(|t| t.elapsed()),
            matches!(m.parts.last(), Some(Part::Supplement(_))),
            m.plan.as_deref(),
            !m.steps.is_empty(),
            l,
        )
    }
}

fn request_label(
    elapsed: Option<Duration>,
    supplement: bool,
    plan: Option<&Plan>,
    has_steps: bool,
    l: Language,
) -> Option<&'static str> {
    if elapsed? < MODEL_WAIT_DELAY {
        return None;
    }
    if supplement {
        return Some(l.pick("正在处理追加消息", "Processing your update"));
    }
    if let Some(plan) = plan {
        let mut states = plan
            .phases
            .iter()
            .flat_map(|p| std::iter::once(p.status).chain(p.checks.iter().map(|c| c.status)));
        if states
            .clone()
            .any(|s| matches!(s, Status::Pending | Status::InProgress))
        {
            return Some(l.pick("正在准备下一步", "Preparing the next step"));
        }
        if has_steps && !plan.phases.is_empty() && states.all(|s| s == Status::Completed) {
            return Some(l.pick("正在整理结果", "Summarizing results"));
        }
    }
    Some(l.pick("正在思考", "Thinking"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_agent::plan::{Check, Phase};

    #[test]
    fn fast_requests_and_pauses_in_prose_never_start_a_loader() {
        let label = |elapsed| request_label(elapsed, false, None, true, Language::Zh);
        assert_eq!(label(None), None);
        assert_eq!(label(Some(Duration::from_millis(199))), None);
        assert_eq!(label(Some(MODEL_WAIT_DELAY)), Some("正在思考"));
    }

    #[test]
    fn a_finished_batch_alone_does_not_mean_the_plan_is_done() {
        let mut plan = Plan {
            phases: vec![Phase {
                title: "Review".into(),
                status: Status::Completed,
                checks: vec![Check {
                    title: "Verify".into(),
                    status: Status::Pending,
                }],
            }],
        };
        let label = |plan: &Plan, steps, update| {
            request_label(
                Some(MODEL_WAIT_DELAY),
                update,
                Some(plan),
                steps,
                Language::En,
            )
        };
        assert_eq!(label(&plan, true, false), Some("Preparing the next step"));
        plan.phases[0].checks[0].status = Status::Blocked;
        assert_eq!(label(&plan, true, false), Some("Thinking"));
        plan.phases[0].checks[0].status = Status::Completed;
        assert_eq!(label(&plan, false, false), Some("Thinking"));
        assert_eq!(label(&plan, true, false), Some("Summarizing results"));
        assert_eq!(label(&plan, true, true), Some("Processing your update"));
    }
}
