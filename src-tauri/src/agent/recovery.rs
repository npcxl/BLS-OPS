//! 断线、重启、取消后的**恢复决策**（纯函数）。
//!
//! 规格里的恢复顺序是固定的：读后端记录 → 重新确认目标 → 只读核实 → 决定下一步。
//! 本模块只负责最后一步：给定一条操作记录，判断"能不能继续、能不能重放"。
//! 前三步（重确认目标、只读核实）必须由调用方用真实工具完成，这里绝不猜。
//!
//! 核心约束：**已经发出的写操作永不自动重放**。效果未知时只能先核实。

use super::operations::{OperationRecord, OperationStatus};
use super::protocol::Lang;

/// 单条操作在恢复时的处理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    /// 还没发出去：按当前权限与审批状态继续（可以重新确认后发送）。
    Resume,
    /// 已经生效或被验证：保留证据，继续后续步骤，不重发。
    ContinueAfterEffect,
    /// 已发出但效果未知：先做只读核实，**不得重放**。
    VerifyFirst,
    /// 明确没有生效或不打算执行：按事实汇报，不重试。
    DoNotRetry,
}

/// 一条操作的恢复结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryDecision {
    pub action: RecoveryAction,
    /// 面向用户的短句（中文；调用方可按语言再包装）。
    pub reason: &'static str,
}

/// 是否阻断依赖该操作的后续写入。
///
/// 只要还有"已发出、结果未知"的操作，后续写入可能覆盖同一目标，必须先核实。
pub fn blocks_followup_write(status: OperationStatus) -> bool {
    matches!(
        status,
        OperationStatus::Sent | OperationStatus::PendingVerify
    )
}

/// 按状态给出恢复动作。
pub fn decide(status: OperationStatus) -> RecoveryDecision {
    let (action, reason) = match status {
        OperationStatus::Intent | OperationStatus::Approved => {
            (RecoveryAction::Resume, "操作尚未发出，可按当前权限继续")
        }
        OperationStatus::Executed | OperationStatus::Verified => (
            RecoveryAction::ContinueAfterEffect,
            "操作已经生效，保留证据并继续后续步骤",
        ),
        OperationStatus::Sent | OperationStatus::PendingVerify => (
            RecoveryAction::VerifyFirst,
            "已发出但结果未知，先做只读核实，不能直接重放",
        ),
        OperationStatus::Rejected => (RecoveryAction::DoNotRetry, "审批被拒绝，未执行"),
        OperationStatus::Unexecuted => (RecoveryAction::DoNotRetry, "确认未执行，未改动服务器"),
        OperationStatus::Cancelled => (RecoveryAction::DoNotRetry, "发出前已取消，未改动服务器"),
        OperationStatus::Failed => (RecoveryAction::DoNotRetry, "执行失败，按失败事实汇报"),
    };
    RecoveryDecision { action, reason }
}

/// 一次恢复的汇总：哪些要先核实、哪些可以直接继续。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoverySummary {
    pub verify_first: Vec<String>,
    pub resume: Vec<String>,
    pub done: Vec<String>,
    pub do_not_retry: Vec<String>,
}

impl RecoverySummary {
    pub fn is_empty(&self) -> bool {
        self.verify_first.is_empty()
            && self.resume.is_empty()
            && self.done.is_empty()
            && self.do_not_retry.is_empty()
    }

    /// 还有未核实完的操作时，恢复阶段不允许发起新的写入。
    pub fn blocks_writes(&self) -> bool {
        !self.verify_first.is_empty()
    }
}

/// 面向模型的一条操作描述：目标比内部 id 更有用，id 用于回查记录。
fn describe(record: &OperationRecord) -> String {
    let target = if record.target_key.trim().is_empty() {
        record.target_kind.as_str()
    } else {
        record.target_key.as_str()
    };
    format!("{target} [{}] ({})", record.target_kind.as_str(), record.id)
}

/// 按任务的操作记录汇总恢复计划（按发生顺序）。
pub fn summarize(operations: &[OperationRecord]) -> RecoverySummary {
    let mut summary = RecoverySummary::default();
    for record in operations {
        let text = describe(record);
        match decide(record.status).action {
            RecoveryAction::VerifyFirst => summary.verify_first.push(text),
            RecoveryAction::Resume => summary.resume.push(text),
            RecoveryAction::ContinueAfterEffect => summary.done.push(text),
            RecoveryAction::DoNotRetry => summary.do_not_retry.push(text),
        }
    }
    summary
}

/// 恢复时注入对话的提示：只在"有已发出、结果未知的写操作"时返回。
pub fn notice(operations: &[OperationRecord], lang: Lang) -> Option<String> {
    let summary = summarize(operations);
    if !summary.blocks_writes() {
        return None;
    }
    let join = |items: &[String]| items.join("；");
    let mut lines = Vec::new();
    match lang {
        Lang::Zh => {
            // 用平台回执前缀：不能被当成用户目标，也不能改变"只查询"判定。
            lines.push("【恢复检查】".to_string());
            lines.push(format!(
                "后端有 {} 条已发出但结果未知的写操作：{}。",
                summary.verify_first.len(),
                join(&summary.verify_first)
            ));
            lines.push(
                "请先用只读命令核实这些目标当前的真实状态，确认实际结果后再决定下一步；核实之前不要重放这些写入。"
                    .to_string(),
            );
            if !summary.done.is_empty() {
                lines.push(format!(
                    "已经生效、不要重发的操作：{}。",
                    join(&summary.done)
                ));
            }
            if !summary.resume.is_empty() {
                lines.push(format!(
                    "尚未发出、可按当前权限继续的操作：{}。",
                    join(&summary.resume)
                ));
            }
            if !summary.do_not_retry.is_empty() {
                lines.push(format!(
                    "未执行或被拒绝、不要重试的操作：{}。",
                    join(&summary.do_not_retry)
                ));
            }
        }
        Lang::En => {
            // Platform receipt prefix: must not be treated as the user's goal.
            lines.push("【Recovery check】".to_string());
            lines.push(format!(
                "The backend has {} write operation(s) that were sent but whose outcome is unknown: {}.",
                summary.verify_first.len(),
                summary.verify_first.join("; ")
            ));
            lines.push(
                "Verify the current state of these targets with read-only commands first, then decide the next step; do not replay these writes before verification."
                    .to_string(),
            );
            if !summary.done.is_empty() {
                lines.push(format!(
                    "Already effective — do not resend: {}.",
                    summary.done.join("; ")
                ));
            }
            if !summary.resume.is_empty() {
                lines.push(format!(
                    "Not sent yet — may continue under the current permission: {}.",
                    summary.resume.join("; ")
                ));
            }
            if !summary.do_not_retry.is_empty() {
                lines.push(format!(
                    "Not executed or rejected — do not retry: {}.",
                    summary.do_not_retry.join("; ")
                ));
            }
        }
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::operations::{OperationRecord, OperationTargetKind};

    fn record(id: &str, status: OperationStatus) -> OperationRecord {
        OperationRecord {
            id: id.to_string(),
            workspace_id: None,
            task_id: "task-1".to_string(),
            server_id: "srv-1".to_string(),
            account: String::new(),
            target_kind: OperationTargetKind::File,
            target_key: "/etc/a.conf".to_string(),
            intent_json: "{}".to_string(),
            approval_json: None,
            status,
            backup_ref: None,
            evidence_json: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn unsent_operations_can_resume() {
        assert_eq!(
            decide(OperationStatus::Intent).action,
            RecoveryAction::Resume
        );
        assert_eq!(
            decide(OperationStatus::Approved).action,
            RecoveryAction::Resume
        );
    }

    #[test]
    fn applied_operations_continue_without_replay() {
        assert_eq!(
            decide(OperationStatus::Executed).action,
            RecoveryAction::ContinueAfterEffect
        );
        assert_eq!(
            decide(OperationStatus::Verified).action,
            RecoveryAction::ContinueAfterEffect
        );
    }

    #[test]
    fn unknown_results_must_be_verified_first() {
        assert_eq!(
            decide(OperationStatus::Sent).action,
            RecoveryAction::VerifyFirst
        );
        assert_eq!(
            decide(OperationStatus::PendingVerify).action,
            RecoveryAction::VerifyFirst
        );
    }

    #[test]
    fn rejected_and_cancelled_are_not_retried() {
        for status in [
            OperationStatus::Rejected,
            OperationStatus::Unexecuted,
            OperationStatus::Cancelled,
            OperationStatus::Failed,
        ] {
            assert_eq!(decide(status).action, RecoveryAction::DoNotRetry);
        }
    }

    #[test]
    fn summary_blocks_writes_while_anything_is_unverified() {
        let ops = vec![
            record("op-1", OperationStatus::Verified),
            record("op-2", OperationStatus::PendingVerify),
        ];
        let summary = summarize(&ops);
        assert_eq!(summary.done.len(), 1);
        assert!(summary.done[0].contains("op-1"));
        assert_eq!(summary.verify_first.len(), 1);
        assert!(summary.verify_first[0].contains("op-2"));
        assert!(summary.verify_first[0].contains("/etc/a.conf"));
        assert!(summary.blocks_writes());
        assert!(!summary.is_empty());
    }

    #[test]
    fn notice_is_only_emitted_for_unknown_results() {
        let done = vec![record("op-1", OperationStatus::Verified)];
        assert!(notice(&done, Lang::Zh).is_none());

        let pending = vec![record("op-2", OperationStatus::PendingVerify)];
        let zh = notice(&pending, Lang::Zh).expect("zh notice");
        assert!(zh.starts_with('【'));
        assert!(zh.contains("不要重放"));
        assert!(zh.contains("op-2"));
        let en = notice(&pending, Lang::En).expect("en notice");
        assert!(en.starts_with('【'));
        assert!(en.contains("do not replay"));
        assert!(en.contains("op-2"));
    }

    #[test]
    fn blocked_write_follows_unknown_result() {
        assert!(blocks_followup_write(OperationStatus::Sent));
        assert!(blocks_followup_write(OperationStatus::PendingVerify));
        assert!(!blocks_followup_write(OperationStatus::Verified));
        assert!(!blocks_followup_write(OperationStatus::Executed));
    }
}
