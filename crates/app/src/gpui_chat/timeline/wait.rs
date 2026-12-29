//! Exactly one waiting state, driven by the current request rather than a pause in text.
use super::{AgentToolStatus, Language, Part, Timeline};
use crate::gpui_events::MODEL_WAIT_DELAY;
use rust_ops_agent::plan::{Plan, Status};
use std::time::Duration;

impl Timeline<'_> {
    pub(super) fn wait_title(&self) -> Option<String> {
        let m = self.message;
        if !m.streaming
            || self.app.stopping_reply()
            || m.question.is_some()
            || self.app.pending_approval()
            || self.app.connecting()
            || !self
                .app
                .chat
                .current_active()
                .is_some_and(|r| r.message_id == m.id)
            || m.steps.iter().any(|s| s.status == AgentToolStatus::Running)
        {
            return None;
        }
        let ui = &self.app.workspace;
        let l = self.lang;
        if let Some((attempt, limit)) = ui.model_retry.get(&m.id) {
            return Some(format!(
                "{} · {attempt}/{limit}",
                l.pick("正在重连模型", "Reconnecting to model")
            ));
        }
        if ui.compacting.contains(&m.id) {
            return Some(l.pick("正在压缩上下文", "Compacting context").to_owned());
        }
        request_label(
            ui.model_wait.get(&m.id).map(|t| t.elapsed()),
            matches!(m.parts.last(), Some(Part::Supplement(_))),
            m.plan.as_deref(),
            !m.steps.is_empty(),
            l,
        )
        .map(str::to_owned)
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
