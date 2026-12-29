//! A plan describes intent. Only an executor result represents an operation.
use super::AgentObserver;
use rust_ops_common::{
    events::{AgentToolStatus, AgentToolStep},
    ids::ToolCallId,
    redact::redact_str,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Local planning call. It cannot run an operation or confer permission.
pub const NAME: &str = "update_plan";
/// Model-reported progress for one goal.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No action has started.
    Pending,
    /// Being investigated.
    InProgress,
    /// Reported finished.
    Completed,
    /// Needs input or further investigation.
    Blocked,
}
/// A child check or alternate approach within a goal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    /// Short public description.
    pub title: String,
    /// Current reported progress.
    pub status: Status,
}
/// One phase of a larger task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Phase {
    /// The parent goal.
    pub title: String,
    /// State of this goal, independent of later phases.
    pub status: Status,
    /// Related checks, including fallback approaches.
    #[serde(default)]
    pub checks: Vec<Check>,
}
/// Latest complete plan snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// Ordered goals.
    pub phases: Vec<Phase>,
}

pub(super) fn extend(schema: &mut Value) {
    let fields = json!({"title":{"type":"string"},"status":{"type":"string","enum":["pending","in_progress","completed","blocked"]}});
    let mut phase = fields.clone();
    phase["checks"] = json!({"type":"array","items":{"type":"object","properties":fields,"required":["title","status"]}});
    if let Some(tools) = schema.as_array_mut() {
        tools.push(json!({"type":"function","function":{"name":NAME,
            "description":"本轮按要求审阅计划，简单任务可只提交一个阶段。先简述方案，传入完整主计划和子步骤。阶段改变时更新原计划，失败时在该阶段补充替代步骤。有证据再标完成。不要列每条命令。",
            "parameters":{"type":"object","properties":{"phases":{"type":"array","items":{"type":"object","properties":phase,"required":["title","status"]}}},"required":["phases"]}}}))
    }
}
fn valid(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= 100
        && !text.chars().any(char::is_control)
        && redact_str(text) == text
}
impl Plan {
    /// Validate untrusted assistant output before storage or display.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > 16_384 {
            return None;
        }
        let plan: Self = serde_json::from_str(text).ok()?;
        if !(1..=10).contains(&plan.phases.len()) {
            return None;
        }
        for phase in &plan.phases {
            if !valid(&phase.title)
                || phase.checks.len() > 12
                || phase.checks.iter().any(|c| !valid(&c.title))
            {
                return None;
            }
            if phase.status == Status::Completed
                && phase.checks.iter().any(|c| c.status != Status::Completed)
            {
                return None;
            }
        }
        Some(plan)
    }
}
/// Keep the progress card aligned with the choices actually submitted. Review
/// indexes refer to the original, validated plan, before removing any siblings.
pub(super) fn accepted_snapshot(raw: &str, feedback: &str) -> Option<String> {
    let mut plan = Plan::parse(raw)?;
    let data: Value = serde_json::from_str(feedback).ok()?;
    let decisions = data.get("user_plan_review")?.as_array()?;
    let skipped = |phase, check: Option<u64>| {
        decisions.iter().any(|row| {
            row["phase"].as_u64() == Some(phase)
                && row["step"].as_u64() == check
                && row["skip"] == true
        })
    };
    let mut i = 0;
    plan.phases.retain_mut(|p| {
        i += 1;
        if skipped(i, None) {
            return false;
        }
        let mut j = 0;
        p.checks.retain(|_| {
            j += 1;
            !skipped(i, Some(j))
        });
        true
    });
    if plan.phases.is_empty() {
        return None;
    }
    serde_json::to_string(&plan).ok()
}

pub(super) fn review_step(id: ToolCallId, plan: &Plan) -> AgentToolStep {
    AgentToolStep {
        context: None,
        step_id: id,
        tool: NAME.into(),
        content_offset: 0,
        elapsed_ms: None,
        output: serde_json::to_string(plan).unwrap_or_default(),
        summary: format!("计划待审阅 · {} 个阶段", plan.phases.len()),
        status: AgentToolStatus::Running,
    }
}
pub(super) fn update(id: ToolCallId, raw: &str, observer: &mut dyn AgentObserver) -> String {
    let Some(plan) = Plan::parse(raw) else {
        return "请提供简洁的完整阶段列表，未执行的子步骤不能标成已完成，不要附密钥或命令。".into();
    };
    let done = plan
        .phases
        .iter()
        .filter(|p| p.status == Status::Completed)
        .count();
    observer.on_step(&AgentToolStep {
        context: None,
        step_id: id,
        tool: NAME.into(),
        output: serde_json::to_string(&plan).unwrap_or_default(),
        summary: format!("主计划 {done}/{}", plan.phases.len()),
        status: AgentToolStatus::Succeeded,
        content_offset: 0,
        elapsed_ms: None,
    });
    "已更新当前任务计划。".into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skipped_children_keep_their_original_indexes() {
        let raw = r#"{"phases":[{"title":"first","status":"pending"},{"title":"second","status":"pending","checks":[{"title":"a","status":"pending"},{"title":"b","status":"pending"}]}]}"#;
        let edit =
            r#"{"user_plan_review":[{"phase":1,"skip":true},{"phase":2,"step":1,"skip":true}]}"#;
        let p = Plan::parse(&accepted_snapshot(raw, edit).unwrap()).unwrap();
        assert_eq!(p.phases.len(), 1);
        assert_eq!(p.phases[0].checks.len(), 1);
        assert_eq!(p.phases[0].checks[0].title, "b");
    }
    #[test]
    fn incomplete_substeps_cannot_make_a_complete_goal() {
        let raw = r#"{"phases":[{"title":"部署","status":"completed","checks":[{"title":"回读验证","status":"pending"}]}]}"#;
        assert!(Plan::parse(raw).is_none());
        assert!(Plan::parse(&raw.replace("completed", "in_progress")).is_some());
        assert!(Plan::parse(r#"{"phases":[]}"#).is_none());
    }
}
