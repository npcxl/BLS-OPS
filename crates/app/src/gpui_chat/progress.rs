//! Interpret a reply receipt independently of the model's prose. An action count
//! is an audit record, never a count of incidents or proof that a goal was met.
use super::*;
use rust_ops_agent::plan::{Plan, Status};
use rust_ops_common::ids::ToolCallId;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finish {
    Reply,
    Question,
    IncompletePlan,
    Unverified,
    Review,
    MixedChecks,
}

impl Finish {
    pub(crate) fn from_raw(steps: &[AgentToolStep]) -> Self {
        let question = rust_ops_agent::question::Question::from_steps(steps).is_some();
        Self::assess(steps, plan::read(steps).as_ref(), question)
    }

    pub(super) fn assess(steps: &[AgentToolStep], plan: Option<&Plan>, question: bool) -> Self {
        if question {
            return Self::Question;
        }
        if plan.is_some_and(|p| {
            p.phases
                .iter()
                .any(|s| plan::phase_status(s) != Status::Completed)
        }) {
            return Self::IncompletePlan;
        }

        // A successful command after a publish isn't necessarily a verification.
        // Use the same host and latest publish rules as the deployment detail.
        if steps.iter().any(|s| {
            s.context.as_ref().is_some_and(|c| {
                matches!(
                    c.deployment,
                    Some(
                        rust_ops_common::events::DeploymentStage::Publish
                            | rust_ops_common::events::DeploymentStage::Rollback
                    )
                )
            })
        }) && !delivery::verified(steps)
        {
            return Self::Unverified;
        }

        // Keep policy decisions even for hidden tools (e.g. identity checks).
        // A successful hidden probe can never disguise an unsuccessful action.
        if steps
            .iter()
            .any(|s| !visible_step(s) && s.status != AgentToolStatus::Succeeded)
        {
            return Self::Review;
        }
        let mut read_failure = false;
        let mut observed = false;
        for s in steps
            .iter()
            .filter(|s| visible_step(s) && !steering::is_receipt(s))
        {
            match s.status {
                AgentToolStatus::Succeeded => observed = true,
                AgentToolStatus::Failed if diagnostic(s) => read_failure = true,
                _ => return Self::Review,
            }
        }
        match (read_failure, observed) {
            (true, true) => Self::MixedChecks,
            (true, false) => Self::Review,
            _ => Self::Reply,
        }
    }

    pub(crate) fn label(self, l: Language) -> &'static str {
        match self {
            Self::Reply => l.pick("回复已结束", "Reply ready"),
            Self::Question => l.pick("等待答复", "Awaiting input"),
            Self::IncompletePlan => l.pick("计划未完成", "Plan incomplete"),
            Self::Unverified => l.pick("发布结果待核对", "Review deployment"),
            Self::Review => l.pick("操作待核对", "Review actions"),
            Self::MixedChecks => l.pick("部分检查未通过", "Some checks failed"),
        }
    }
}

// A failed read is retained in the detail. A later success alone cannot
// prove it was resolved (summaries may be truncated or redacted).
fn diagnostic(s: &AgentToolStep) -> bool {
    s.context
        .as_ref()
        .is_some_and(|c| c.read_only == Some(true) && c.deployment.is_none())
}

pub(super) fn quiet_checks(steps: &[AgentToolStep]) -> bool {
    steps.iter().any(|s| s.status == AgentToolStatus::Failed)
        && steps.iter().any(|s| s.status == AgentToolStatus::Succeeded)
        && steps.iter().all(|s| {
            diagnostic(s)
                && matches!(
                    s.status,
                    AgentToolStatus::Failed | AgentToolStatus::Succeeded
                )
        })
}

// Presentation only. Keep Finish and every tool receipt intact for review,
// notifications and the queue's stricter clean-completion requirement.
#[derive(Debug, Clone, Default)]
pub(super) struct IntermediateFailures(Option<Arc<HashSet<ToolCallId>>>);

impl IntermediateFailures {
    pub(super) fn collect(
        msg: &ChatMessageView,
        finish: Finish,
        steps: &[AgentToolStep],
        parts: &[timeline::Part],
    ) -> Self {
        use rust_ops_common::events::{AgentToolStatus::*, DeploymentStage};
        if msg.streaming
            || msg.cancelled
            || msg.error.is_some()
            || !matches!(finish, Finish::MixedChecks | Finish::Review)
            || !steps.iter().any(|s| s.status == Failed)
        {
            return Self::default();
        }

        // Only explicit objectives can link a retry across separate rows.
        let mut goals = HashMap::<_, Vec<&AgentToolStep>>::new();
        let mut muted = HashSet::new();
        for part in parts {
            let timeline::Part::Activity(range) = part else {
                continue;
            };
            let section = &steps[range.clone()];
            let Some(ctx) = &section[0].context else {
                continue;
            };
            if let Some(phase) = &ctx.phase {
                goals
                    .entry((ctx.server, phase))
                    .or_default()
                    .extend(section);
            }
        }
        let verified = delivery::verified(steps);
        for goal in goals.values() {
            let mut verified_here = false;
            let mut last_success = None;
            let mut last_change = None;
            // Evaluate the final batches of this goal only. Don't treat an
            // unrelated read as a successful change or a sibling as a retry.
            let settled = goal.iter().rev().all(|step| {
                let Some(ctx) = &step.context else {
                    return false;
                };
                match step.status {
                    Succeeded => {
                        last_success.get_or_insert(ctx.batch);
                        if ctx.deployment == Some(DeploymentStage::Verify)
                            && step.tool == "run_command"
                        {
                            verified_here = verified;
                        }
                        if ctx.read_only == Some(false) {
                            last_change.get_or_insert(ctx.batch);
                        }
                        true
                    }
                    Failed => match (ctx.deployment, ctx.read_only) {
                        (Some(DeploymentStage::Rollback), _) => false,
                        (Some(_), _) => verified_here,
                        (_, Some(true)) => last_success.is_some_and(|b| b > ctx.batch),
                        (_, Some(false)) => last_change.is_some_and(|b| b > ctx.batch),
                        _ => false,
                    },
                    Running | Blocked | Unapproved => false,
                }
            });
            if settled {
                muted.extend(
                    goal.iter()
                        .filter(|s| s.status == Failed)
                        .map(|s| s.step_id),
                );
            }
        }
        Self((!muted.is_empty()).then(|| Arc::new(muted)))
    }
}

impl RenderMessage {
    pub(super) fn quiet_row(&self, steps: &[AgentToolStep]) -> bool {
        use AgentToolStatus::{Failed, Succeeded};
        // A mixed group is an activity summary, not a verdict. Don't make its
        // emphasis depend on which parallel check happened to finish last.
        // The expanded sections and the turn outcome still show the failures.
        if !self.cancelled
            && self.error.is_none()
            && steps.iter().any(|s| s.status == Failed)
            && steps.iter().any(|s| s.status == Succeeded)
            && steps.iter().all(|s| {
                matches!(s.status, Succeeded | Failed)
                    && s.context.as_ref().is_none_or(|c| c.deployment.is_none())
            })
        {
            return true;
        }
        self.intermediate.0.as_ref().is_some_and(|ids| {
            steps.iter().any(|s| ids.contains(&s.step_id))
                && steps
                    .iter()
                    .all(|s| s.status == AgentToolStatus::Succeeded || ids.contains(&s.step_id))
        })
    }
}

impl DesktopApp {
    pub(super) fn turn_label(&self, l: Language) -> &'static str {
        if self.stopping_reply() {
            return l.pick("正在停止", "Stopping");
        }
        if self.pending_approval() {
            return l.pick("等待确认", "Awaiting approval");
        }
        if let Some(r) = self.chat.current_active() {
            if let Some(m) = self
                .render_messages
                .borrow()
                .last()
                .filter(|m| m.id == r.message_id)
            {
                if let Some(title) = self.model_wait_label(m, l) {
                    return title;
                }
            }
            return l.pick("运行中", "Running");
        }
        if self.workspace.loading.is_some() {
            return l.pick("正在加载", "Loading");
        }
        if self.chat.load_error.is_some() {
            return l.pick("加载失败", "Load failed");
        }
        if let Some(last) = self
            .render_messages
            .borrow()
            .last()
            .filter(|m| m.role == "assistant")
        {
            if last.cancelled {
                return l.pick("已停止", "Stopped");
            }
            if last.error.is_some() {
                return l.pick("回复中断", "Reply interrupted");
            }
            return last.finish.label(l);
        }
        if self
            .chat
            .current_session
            .is_some_and(|id| self.needs_attention(id))
        {
            return l.pick("已中断", "Interrupted");
        }
        l.pick("空闲", "Idle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::{
        events::{AgentToolStatus::*, DeploymentStage::*, StepContext},
        ids::{ServerId, ToolCallId},
    };
    fn step(status: AgentToolStatus) -> AgentToolStep {
        AgentToolStep {
            context: Some(StepContext {
                server: ServerId::new(),
                read_only: Some(true),
                skill_id: None,
                deployment: None,
                batch: 0,
                phase: None,
            }),
            step_id: ToolCallId::new(),
            status,
            tool: "run_command".into(),
            content_offset: 0,
            summary: "check".into(),
            output: "success".into(),
            elapsed_ms: None,
        }
    }
    #[test]
    fn a_completed_response_does_not_prove_goal_success() {
        let mut steps = vec![step(Failed); 122];
        assert_eq!(Finish::from_raw(&steps), Finish::Review);
        steps.push(step(Succeeded));
        assert_eq!(Finish::from_raw(&steps), Finish::MixedChecks);
        assert!(quiet_checks(&steps));
        for status in [Unapproved, Blocked, Running, Failed] {
            steps[0].status = status;
            steps[0].context.as_mut().unwrap().read_only = Some(false);
            assert_eq!(Finish::from_raw(&steps), Finish::Review);
            assert!(!quiet_checks(&steps));
        }
        steps[0].context = None;
        assert_eq!(Finish::from_raw(&steps), Finish::Review);
        assert_eq!(Finish::from_raw(&[]), Finish::Reply);
        let mut hidden = step(Blocked);
        hidden.tool = "server_info".into();
        assert_eq!(Finish::from_raw(&[hidden, step(Succeeded)]), Finish::Review);
    }
    #[test]
    fn no_unverified_publish_is_reported_as_ready() {
        let mut publish = step(Succeeded);
        publish.context.as_mut().unwrap().deployment = Some(Publish);
        let mut verify = publish.clone();
        verify.step_id = ToolCallId::new();
        verify.context.as_mut().unwrap().deployment = Some(Verify);
        let mut steps = vec![publish];
        assert_eq!(Finish::from_raw(&steps), Finish::Unverified);
        steps.push(verify);
        assert_eq!(Finish::from_raw(&steps), Finish::Reply);
        steps[1].context.as_mut().unwrap().server = ServerId::new();
        assert_eq!(Finish::from_raw(&steps), Finish::Unverified);
    }
    #[test]
    fn unfinished_plan_and_question_take_priority_over_normal_completion() {
        let plan =
            Plan::parse(r#"{"phases":[{"title":"Inspect","status":"in_progress"}]}"#).unwrap();
        assert_eq!(
            Finish::assess(&[], Some(&plan), false),
            Finish::IncompletePlan
        );
        assert_eq!(Finish::assess(&[], Some(&plan), true), Finish::Question);
        let mut closed = plan;
        closed.phases[0].status = Status::Completed;
        closed.phases[0].checks.push(rust_ops_agent::plan::Check {
            title: "Verify".into(),
            status: Status::Blocked,
        });
        assert_eq!(plan::phase_status(&closed.phases[0]), Status::Blocked);
        assert_eq!(
            Finish::assess(&[], Some(&closed), false),
            Finish::IncompletePlan
        );
    }
}
