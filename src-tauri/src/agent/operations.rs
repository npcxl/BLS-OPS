//! 后端操作记录：每次**会改变服务器状态**的写入都留一条稳定记录。
//!
//! 设计原则：
//! 1. 一条记录贯穿审批、执行、验证与恢复，`operation_id` 是唯一主键；
//! 2. 状态只能按 [`OperationStatus::can_transition`] 前进，非法迁移一律拒绝；
//! 3. 记录的是**事实**：还没发出就是 `unexecuted`，发出后结果未知就是
//!    `pending_verify`，绝不根据本地超时推断服务器状态。
//!
//! 本模块只做数据层（表 `agent_operations`，schema v33）。执行链路的接入
//! 在后续批次：写操作发出前落 `intent`，拿到退出码后补结果。

use anyhow::{anyhow, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 操作生命周期状态。
///
/// `sent` 表示命令已经交给 SSH 会话；`pending_verify` 表示**已经发出但还没拿到
/// 可信结果**（断线、超时、进程重启）——恢复时既不能当作成功，也不能直接重放。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationStatus {
    /// 已记录意图，还没拿到审批（或无需审批）。
    Intent,
    /// 审批通过，尚未发出。
    Approved,
    /// 审批被拒绝。
    Rejected,
    /// 审批超时 / 排队中取消 / 明确没执行。
    Unexecuted,
    /// 已发出，等待退出码。
    Sent,
    /// 已执行并拿到退出码，但还没有与目标绑定的验证证据。
    Executed,
    /// 已发出但结果无法确认（断线、崩溃）。
    PendingVerify,
    /// 完成并通过与目标绑定的验证。
    Verified,
    /// 执行失败，或验证不通过。
    Failed,
    /// 发出前被用户取消。
    Cancelled,
}

impl OperationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Intent => "intent",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Unexecuted => "unexecuted",
            Self::Sent => "sent",
            Self::Executed => "executed",
            Self::PendingVerify => "pending_verify",
            Self::Verified => "verified",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "intent" => Self::Intent,
            "approved" => Self::Approved,
            "rejected" => Self::Rejected,
            "unexecuted" => Self::Unexecuted,
            "sent" => Self::Sent,
            "executed" => Self::Executed,
            "pending_verify" => Self::PendingVerify,
            "verified" => Self::Verified,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }

    /// 该状态是否已是终态（不会再迁移）。
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Rejected | Self::Unexecuted | Self::Verified | Self::Failed | Self::Cancelled
        )
    }

    /// 只允许前进，不允许跳回或重复写入终态。
    pub fn can_transition(self, next: Self) -> bool {
        if self == next {
            return false;
        }
        match self {
            Self::Intent => matches!(
                next,
                Self::Approved | Self::Rejected | Self::Sent | Self::Unexecuted | Self::Cancelled
            ),
            Self::Approved => matches!(
                next,
                Self::Sent | Self::Unexecuted | Self::Cancelled | Self::PendingVerify
            ),
            // 发出即事实：之后的任何结论都必须以「已发出」为前提。
            Self::Sent => matches!(
                next,
                Self::Executed | Self::Verified | Self::Failed | Self::PendingVerify
            ),
            // 已执行但未验证：只能被验证终结，或记为验证失败。
            Self::Executed => matches!(next, Self::Verified | Self::Failed),
            // 结果未知只能被"核实"终结，不能回到未执行。
            Self::PendingVerify => matches!(next, Self::Verified | Self::Failed),
            Self::Rejected | Self::Unexecuted | Self::Verified | Self::Failed | Self::Cancelled => {
                false
            }
        }
    }
}

/// 目标资源类别。`target_key` 的具体归一规则由各工具定义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OperationTargetKind {
    File,
    Service,
    Container,
    Command,
    Unknown,
}

impl OperationTargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Service => "service",
            Self::Container => "container",
            Self::Command => "command",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "file" => Self::File,
            "service" => Self::Service,
            "container" => Self::Container,
            "command" => Self::Command,
            "unknown" => Self::Unknown,
            _ => return None,
        })
    }
}

/// 一条操作记录（数据库行）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationRecord {
    pub id: String,
    pub workspace_id: Option<String>,
    pub task_id: String,
    pub server_id: String,
    /// 实际执行账号（`root` / `deploy` …），与服务器展示名无关。
    pub account: String,
    pub target_kind: OperationTargetKind,
    pub target_key: String,
    /// 操作意图快照：工具名、参数、命令文本、风险等级。
    pub intent_json: String,
    pub approval_json: Option<String>,
    pub status: OperationStatus,
    pub backup_ref: Option<String>,
    pub evidence_json: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 新建操作的入参（id 与时间由本模块生成）。
#[derive(Debug, Clone)]
pub struct NewOperation<'a> {
    pub workspace_id: Option<&'a str>,
    pub task_id: &'a str,
    pub server_id: &'a str,
    pub account: &'a str,
    pub target_kind: OperationTargetKind,
    pub target_key: &'a str,
    pub intent_json: &'a str,
}

/// 时间有序的操作 id：UUID v7，自然按发生顺序排列。
pub fn new_operation_id() -> String {
    Uuid::now_v7().to_string()
}

const SELECT_COLUMNS: &str = "id, workspace_id, task_id, server_id, account, target_kind, \
     target_key, intent_json, approval_json, status, backup_ref, evidence_json, \
     created_at, updated_at";

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<OperationRecord> {
    let status_raw: String = row.get("status")?;
    let kind_raw: String = row.get("target_kind")?;
    Ok(OperationRecord {
        id: row.get("id")?,
        workspace_id: row.get("workspace_id")?,
        task_id: row.get("task_id")?,
        server_id: row.get("server_id")?,
        account: row.get("account")?,
        target_kind: OperationTargetKind::parse(&kind_raw).ok_or_else(|| {
            rusqlite::Error::InvalidColumnType(5, "target_kind".into(), rusqlite::types::Type::Text)
        })?,
        target_key: row.get("target_key")?,
        intent_json: row.get("intent_json")?,
        approval_json: row.get("approval_json")?,
        status: OperationStatus::parse(&status_raw).ok_or_else(|| {
            rusqlite::Error::InvalidColumnType(9, "status".into(), rusqlite::types::Type::Text)
        })?,
        backup_ref: row.get("backup_ref")?,
        evidence_json: row.get("evidence_json")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// 写入一条 `intent` 记录并返回它。
pub fn start_operation(
    conn: &Connection,
    new: NewOperation<'_>,
    now: i64,
) -> Result<OperationRecord> {
    let record = OperationRecord {
        id: new_operation_id(),
        workspace_id: new.workspace_id.map(str::to_string),
        task_id: new.task_id.to_string(),
        server_id: new.server_id.to_string(),
        account: new.account.to_string(),
        target_kind: new.target_kind,
        target_key: new.target_key.to_string(),
        intent_json: new.intent_json.to_string(),
        approval_json: None,
        status: OperationStatus::Intent,
        backup_ref: None,
        evidence_json: None,
        created_at: now,
        updated_at: now,
    };
    conn.execute(
        "INSERT INTO agent_operations (id, workspace_id, task_id, server_id, account, \
         target_kind, target_key, intent_json, approval_json, status, backup_ref, evidence_json, \
         created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, ?9, NULL, NULL, ?10, ?10)",
        params![
            record.id,
            record.workspace_id,
            record.task_id,
            record.server_id,
            record.account,
            record.target_kind.as_str(),
            record.target_key,
            record.intent_json,
            record.status.as_str(),
            now,
        ],
    )?;
    Ok(record)
}

pub fn get_operation(conn: &Connection, id: &str) -> Result<Option<OperationRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_COLUMNS} FROM agent_operations WHERE id = ?1"
    ))?;
    let mut rows = stmt.query([id])?;
    match rows.next()? {
        Some(row) => Ok(Some(row_to_record(row)?)),
        None => Ok(None),
    }
}

/// 按状态迁移一条记录；非法迁移返回错误，调用方必须当作 bug 处理。
pub fn transition(
    conn: &Connection,
    id: &str,
    next: OperationStatus,
    now: i64,
) -> Result<OperationRecord> {
    let current = get_operation(conn, id)?.ok_or_else(|| anyhow!("operation {id} not found"))?;
    if !current.status.can_transition(next) {
        return Err(anyhow!(
            "illegal operation transition {} -> {} ({id})",
            current.status.as_str(),
            next.as_str()
        ));
    }
    conn.execute(
        "UPDATE agent_operations SET status = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, next.as_str(), now],
    )?;
    let mut updated = current;
    updated.status = next;
    updated.updated_at = now;
    Ok(updated)
}

/// 记录审批结论（approved / rejected 都带上审批快照）。
pub fn attach_approval(
    conn: &Connection,
    id: &str,
    status: OperationStatus,
    approval_json: &str,
    now: i64,
) -> Result<OperationRecord> {
    if !matches!(
        status,
        OperationStatus::Approved | OperationStatus::Rejected
    ) {
        return Err(anyhow!(
            "attach_approval expects approved/rejected, got {status:?}"
        ));
    }
    let current = get_operation(conn, id)?.ok_or_else(|| anyhow!("operation {id} not found"))?;
    if !current.status.can_transition(status) {
        return Err(anyhow!(
            "illegal operation transition {} -> {} ({id})",
            current.status.as_str(),
            status.as_str()
        ));
    }
    conn.execute(
        "UPDATE agent_operations SET status = ?2, approval_json = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, status.as_str(), approval_json, now],
    )?;
    let mut updated = current;
    updated.status = status;
    updated.approval_json = Some(approval_json.to_string());
    updated.updated_at = now;
    Ok(updated)
}

/// 补结果、备份引用与验证证据；三者都可为空（例如验证失败的步骤没有证据）。
pub fn record_outcome(
    conn: &Connection,
    id: &str,
    status: OperationStatus,
    backup_ref: Option<&str>,
    evidence_json: Option<&str>,
    now: i64,
) -> Result<OperationRecord> {
    let current = get_operation(conn, id)?.ok_or_else(|| anyhow!("operation {id} not found"))?;
    if !current.status.can_transition(status) {
        return Err(anyhow!(
            "illegal operation transition {} -> {} ({id})",
            current.status.as_str(),
            status.as_str()
        ));
    }
    conn.execute(
        "UPDATE agent_operations SET status = ?2, backup_ref = COALESCE(?3, backup_ref), \
         evidence_json = COALESCE(?4, evidence_json), updated_at = ?5 WHERE id = ?1",
        params![id, status.as_str(), backup_ref, evidence_json, now],
    )?;
    let mut updated = current;
    updated.status = status;
    if backup_ref.is_some() {
        updated.backup_ref = backup_ref.map(str::to_string);
    }
    if evidence_json.is_some() {
        updated.evidence_json = evidence_json.map(str::to_string);
    }
    updated.updated_at = now;
    Ok(updated)
}

/// 某个任务的全部操作，按发生顺序（恢复时按此顺序重放检查）。
pub fn list_task_operations(conn: &Connection, task_id: &str) -> Result<Vec<OperationRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_COLUMNS} FROM agent_operations WHERE task_id = ?1 ORDER BY created_at ASC"
    ))?;
    let rows = stmt.query_map([task_id], row_to_record)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// 所有「已发出但结果未知」的操作：恢复时必须先核实它们，再决定后续写入。
pub fn list_pending_verify(conn: &Connection) -> Result<Vec<OperationRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SELECT_COLUMNS} FROM agent_operations WHERE status = 'pending_verify' \
         ORDER BY updated_at ASC"
    ))?;
    let rows = stmt.query_map([], row_to_record)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_db() -> Connection {
        let conn = Connection::open_in_memory().expect("open memory db");
        // 用整库 schema 建表：内存库没有迁移历史，直接落当前形状即可。
        conn.execute_batch(crate::db::SCHEMA_SQL)
            .expect("create schema");
        conn
    }

    fn start(conn: &Connection) -> OperationRecord {
        start_operation(
            conn,
            NewOperation {
                workspace_id: Some("ws-1"),
                task_id: "task-1",
                server_id: "srv-1",
                account: "root",
                target_kind: OperationTargetKind::File,
                target_key: "/etc/nginx/nginx.conf",
                intent_json: r#"{"tool":"write_file"}"#,
            },
            1000,
        )
        .expect("start")
    }

    #[test]
    fn intent_to_verified_records_every_step() {
        let conn = memory_db();
        let op = start(&conn);
        assert_eq!(op.status, OperationStatus::Intent);
        assert!(!op.id.is_empty());

        attach_approval(
            &conn,
            &op.id,
            OperationStatus::Approved,
            r#"{"decision":"allow"}"#,
            1001,
        )
        .expect("approve");
        transition(&conn, &op.id, OperationStatus::Sent, 1002).expect("sent");
        let done = record_outcome(
            &conn,
            &op.id,
            OperationStatus::Verified,
            Some("bak-1"),
            Some(r#"{"hash":"abc"}"#),
            1003,
        )
        .expect("verified");

        assert_eq!(done.status, OperationStatus::Verified);
        assert_eq!(done.backup_ref.as_deref(), Some("bak-1"));
        assert_eq!(
            done.approval_json.as_deref(),
            Some(r#"{"decision":"allow"}"#)
        );
        assert_eq!(done.created_at, 1000);
        assert_eq!(done.updated_at, 1003);
    }

    #[test]
    fn intent_without_approval_can_transition_directly_to_sent() {
        let conn = memory_db();
        let op = start(&conn);
        let sent = transition(&conn, &op.id, OperationStatus::Sent, 1001).expect("direct sent");
        assert_eq!(sent.status, OperationStatus::Sent);
        assert!(sent.approval_json.is_none());
        let executed = record_outcome(
            &conn,
            &op.id,
            OperationStatus::Executed,
            None,
            Some(r#"{"exitKnown":true,"succeeded":true}"#),
            1002,
        )
        .expect("executed");
        assert_eq!(executed.status, OperationStatus::Executed);
    }

    #[test]
    fn rejected_operation_cannot_be_sent() {
        let conn = memory_db();
        let op = start(&conn);
        attach_approval(&conn, &op.id, OperationStatus::Rejected, "{}", 1).expect("reject");
        assert!(transition(&conn, &op.id, OperationStatus::Sent, 2).is_err());
    }

    #[test]
    fn unsent_operation_is_unexecuted_not_failed() {
        let conn = memory_db();
        let op = start(&conn);
        let done = record_outcome(&conn, &op.id, OperationStatus::Unexecuted, None, None, 5)
            .expect("unexecuted");
        assert_eq!(done.status, OperationStatus::Unexecuted);
        assert!(done.backup_ref.is_none());
    }

    #[test]
    fn sent_without_result_is_pending_verify_and_listed() {
        let conn = memory_db();
        let op = start(&conn);
        attach_approval(&conn, &op.id, OperationStatus::Approved, "{}", 1).expect("approve");
        transition(&conn, &op.id, OperationStatus::Sent, 2).expect("sent");
        transition(&conn, &op.id, OperationStatus::PendingVerify, 3).expect("pending");

        let pending = list_pending_verify(&conn).expect("list");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, op.id);
        // 结果未知只能被核实终结，不能回到未执行。
        assert!(transition(&conn, &op.id, OperationStatus::Unexecuted, 4).is_err());
        transition(&conn, &op.id, OperationStatus::Verified, 5).expect("verified later");
    }

    #[test]
    fn task_operations_are_time_ordered() {
        let conn = memory_db();
        let first = start(&conn);
        let second = start_operation(
            &conn,
            NewOperation {
                workspace_id: Some("ws-1"),
                task_id: "task-1",
                server_id: "srv-1",
                account: "root",
                target_kind: OperationTargetKind::Service,
                target_key: "systemd:nginx",
                intent_json: "{}",
            },
            2000,
        )
        .expect("second");
        let listed = list_task_operations(&conn, "task-1").expect("list");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, first.id);
        assert_eq!(listed[1].id, second.id);
    }

    #[test]
    fn status_strings_round_trip() {
        for status in [
            OperationStatus::Intent,
            OperationStatus::Approved,
            OperationStatus::Rejected,
            OperationStatus::Unexecuted,
            OperationStatus::Sent,
            OperationStatus::Executed,
            OperationStatus::PendingVerify,
            OperationStatus::Verified,
            OperationStatus::Failed,
            OperationStatus::Cancelled,
        ] {
            assert_eq!(OperationStatus::parse(status.as_str()), Some(status));
        }
    }
}
