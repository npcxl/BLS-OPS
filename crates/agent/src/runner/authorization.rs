//! Per-turn inspection prompts. A remembered question is never a grant.
use super::*;
use crate::rules::Evaluation;
use rust_ops_common::ids::ServerId;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct EvidenceRequests {
    seen: HashSet<(Option<ServerId>, String)>,
    probed: HashSet<(ServerId, String)>,
}
impl EvidenceRequests {
    pub fn clear(&mut self) {
        self.seen.clear();
        self.probed.clear()
    }
    pub fn lookup(
        &mut self,
        executor: &dyn ToolExecutor,
        op: &ToolInvocation,
    ) -> Option<ToolInvocation> {
        let target = executor.inspection_id()?;
        let ToolInvocation::RunCommand { command, .. } = op else {
            return None;
        };
        let name = executor.inspect_executable(command)?;
        if name.is_empty()
            || !name.as_bytes()[0].is_ascii_alphabetic()
            || name.len() > 40
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
            || self.probed.len() >= 8
            || self.probed.contains(&(target, name.to_owned()))
        {
            return None;
        }
        let probe = ToolInvocation::RunCommand {
            command: format!("command -v {name}"),
            timeout_seconds: 3,
        };
        let report = executor.policy_report(PermissionMode::ReadOnly, &probe);
        if report.decision != Decision::Allow || report.risk.risk != crate::ToolRisk::Read {
            return None;
        }
        self.probed.insert((target, name.to_owned()));
        Some(probe)
    }
    pub fn first(
        &mut self,
        target: Option<ServerId>,
        mode: PermissionMode,
        request: &ToolInvocation,
        evaluation: &Evaluation,
    ) -> Option<String> {
        let ToolInvocation::RunCommand { command, .. } = request else {
            return None;
        };
        // Changing an argument after we have already investigated this
        // executable must not restart discovery indefinitely. Returning None
        // keeps the Confirm decision for the *new* operation intact.
        let already_probed = target
            .zip(command.split_ascii_whitespace().next())
            .is_some_and(|(id, name)| {
                self.probed
                    .iter()
                    .any(|(t, program)| *t == id && program == name)
            });
        if !evaluation.needs_evidence(mode)
            || already_probed
            || self.seen.len() >= 64
            || !self.seen.insert((target, command.trim().to_owned()))
        {
            return None;
        }
        Some(format!("尚未执行，当前权限未改变。{} 仅用只读查询核实程序来源、参数、目标或版本。优先使用能直接验证结果的内置工具。不要重复已有检查，也不要通过包装命令规避审批。若仍需原操作，原样提交，由执行器向用户确认。",evaluation.risk.reason))
    }
}

/// Only the independently authorized lookup gets a receipt. The original
/// request stays unexecuted and existence never implies permission.
pub(super) async fn probe(
    executor: &dyn ToolExecutor,
    call: ToolInvocation,
    context: Option<rust_ops_common::events::StepContext>,
    step_id: ToolCallId,
    observer: &mut dyn AgentObserver,
    cancel: &CancellationToken,
) -> String {
    let step = AgentToolStep {
        context,
        content_offset: 0,
        elapsed_ms: None,
        step_id,
        tool: call.tool_name().to_owned(),
        summary: call.summary(),
        status: AgentToolStatus::Running,
        output: String::new(),
    };
    observer.on_operation(&step, true, None, None, None);
    let outcome = run_step(executor, call, observer, &step, cancel).await;
    let output = tail_truncate(&outcome.content, 1600);
    let hint = format!(
        "\n仅执行了只读位置查询，结果限于当前 SSH 环境，不代表原命令成功。{}\n{}",
        step.summary, output
    );
    observer.on_step(&AgentToolStep {
        status: if outcome.success {
            AgentToolStatus::Succeeded
        } else {
            AgentToolStatus::Failed
        },
        output,
        ..step
    });
    hint
}

pub(super) fn batchable(request: &ToolInvocation, report: &Evaluation) -> bool {
    let ToolInvocation::RunCommand { command, .. } = request else {
        return false;
    };
    report.ordinary_review()
        && !command
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && crate::shell_policy::single_operation(command)
}

pub(super) fn file_batch(
    executor: &dyn ToolExecutor,
    permission: PermissionMode,
    report: &Evaluation,
    siblings: &[(ToolCallId, rust_ops_ai::ToolCall)],
) -> Vec<(ToolCallId, ToolInvocation)> {
    if report.risk.severe
        || !matches!(
            report.source,
            crate::rules::Origin::Mode | crate::rules::Origin::Review
        )
    {
        return Vec::new();
    }
    let mut rest = Vec::new();
    for (id, pending) in siblings.iter().take(7) {
        let Ok(candidate @ ToolInvocation::FileChange { .. }) = parse_tool_call(pending) else {
            break;
        };
        let other = executor.policy_report(permission, &candidate);
        if other.risk.severe || report.source != other.source || other.decision != report.decision {
            break;
        }
        rest.push((*id, candidate));
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Policy;
    #[test]
    fn revised_arguments_after_discovery_still_require_exact_consent() {
        let mut prompts = EvidenceRequests::default();
        let id = ServerId::new();
        let op = ToolInvocation::RunCommand {
            command: "vendorctl status --verbose".into(),
            timeout_seconds: 10,
        };
        let mode = PermissionMode::Full;
        let report = Policy::default().report(mode, &op);
        prompts.probed.insert((id, "vendorctl".into()));
        assert!(prompts.first(Some(id), mode, &op, &report).is_none());
        assert!(matches!(report.decision, Decision::Confirm(_)));
        assert!(prompts
            .first(Some(ServerId::new()), mode, &op, &report)
            .is_some());
        prompts.clear();
        assert!(prompts.first(Some(id), mode, &op, &report).is_some());
    }
    #[test]
    fn clarification_is_specific_to_target_and_operation_and_never_authorizes() {
        let mut queries = EvidenceRequests::default();
        let a = Some(ServerId::new());
        let b = Some(ServerId::new());
        let mut check = |server, command: &str, policy: Policy| {
            let call = ToolInvocation::RunCommand {
                command: command.into(),
                timeout_seconds: 30,
            };
            let report = policy.report(PermissionMode::Full, &call);
            assert!(matches!(report.decision, Decision::Confirm(_)));
            queries
                .first(server, PermissionMode::Full, &call, &report)
                .is_some()
        };
        assert!(check(a, "vendorctl status", Policy::default()));
        assert!(check(a, "nextctl status", Policy::default()));
        assert!(!check(a, "vendorctl status", Policy::default()));
        assert!(check(b, "vendorctl status", Policy::default()));
        assert!(!check(a, "systemctl stop web", Policy::default()));
        assert!(!check(
            a,
            "thirdctl status",
            Policy {
                ask: vec!["thirdctl".into()],
                ..Default::default()
            }
        ));
    }
}
