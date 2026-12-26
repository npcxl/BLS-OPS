//! 写操作记录的执行侧接入。
//!
//! 记录是**旁路**：写不进库不能让服务器操作失败（用户要的是命令结果，不是审计
//! 完整）。所以这里的每个入口都吞掉数据库错误并只留一行日志，调用方只拿
//! [`OperationTrace`] 去补结果。
//!
//! 目标归一规则（第 1 批）：
//! * 带明确路径的文件写入 → `file` + 规范化路径；
//! * 其它写命令 → `command` + 命令文本（去掉多余空白）；
//! * 认不出目标 → `unknown`，第 2 批再按资源锁收紧。

use crate::db::AppDb;

use super::operations::{
    attach_approval, record_outcome, start_operation, transition, NewOperation, OperationStatus,
    OperationTargetKind,
};

/// 一次写操作的追踪句柄：只在内存里带着 `operation_id`。
#[derive(Debug, Clone)]
pub(crate) struct OperationTrace {
    pub id: String,
}

/// 目标归一：同一文件的不同写法尽量落到同一个键上。
pub(crate) fn target_of(
    tool: &str,
    path: Option<&str>,
    display: &str,
) -> (OperationTargetKind, String) {
    if let Some(path) = path.map(str::trim).filter(|path| !path.is_empty()) {
        return (OperationTargetKind::File, normalize_path(path));
    }
    if let Some(found) = service_target(display) {
        return found;
    }
    if tool == "run_shell" {
        let key = display.split_whitespace().collect::<Vec<_>>().join(" ");
        return (OperationTargetKind::Command, key);
    }
    (OperationTargetKind::Unknown, String::new())
}

/// 从写命令里认出**已确认的服务身份**：systemd 单元、Docker 容器。
///
/// 只认最常见的写形态，且跳过 `--user` 这类选项；认不出就返回 `None`，
/// 由调用方退回命令级目标（锁整台服务器），绝不猜。
pub(crate) fn service_target(display: &str) -> Option<(OperationTargetKind, String)> {
    let words: Vec<&str> = display.split_whitespace().collect();
    // systemctl [选项] restart nginx[.service]
    if let Some(pos) = words.iter().position(|word| *word == "systemctl") {
        let mut rest = words[pos + 1..]
            .iter()
            .filter(|word| !word.starts_with('-'));
        if let (Some(verb), Some(unit)) = (rest.next(), rest.next()) {
            if matches!(
                *verb,
                "restart" | "start" | "stop" | "reload" | "enable" | "disable" | "try-restart"
            ) {
                let unit = unit.trim_end_matches(".service");
                if !unit.is_empty() {
                    return Some((OperationTargetKind::Service, format!("systemd:{unit}")));
                }
            }
        }
    }
    // docker restart web
    if let Some(pos) = words.iter().position(|word| *word == "docker") {
        let mut rest = words[pos + 1..]
            .iter()
            .filter(|word| !word.starts_with('-'));
        if let (Some(verb), Some(name)) = (rest.next(), rest.next()) {
            if matches!(*verb, "restart" | "start" | "stop" | "rm" | "kill") {
                return Some((OperationTargetKind::Container, format!("docker:{name}")));
            }
        }
    }
    None
}

/// 只取服务/容器的稳定键（`systemd:nginx` / `docker:web`），供完成判定比较。
///
/// 与 [`service_target`] 不同：这里也接受 `status` / `is-active` / `inspect`
/// 这类**只读核对**形态。写后验收最常用的证据恰恰是这些查询，不能因为不是
/// 写操作就认不出同一个目标。
pub(crate) fn service_key(display: &str) -> Option<String> {
    let words: Vec<&str> = display.split_whitespace().collect();
    if let Some(pos) = words.iter().position(|word| *word == "systemctl") {
        let mut rest = words[pos + 1..]
            .iter()
            .filter(|word| !word.starts_with('-'));
        if let (Some(verb), Some(unit)) = (rest.next(), rest.next()) {
            if matches!(
                *verb,
                "restart"
                    | "start"
                    | "stop"
                    | "reload"
                    | "enable"
                    | "disable"
                    | "try-restart"
                    | "status"
                    | "is-active"
                    | "is-enabled"
                    | "show"
            ) {
                let unit = unit.trim_end_matches(".service");
                if !unit.is_empty() {
                    return Some(format!("systemd:{unit}"));
                }
            }
        }
    }
    if let Some(pos) = words.iter().position(|word| *word == "docker") {
        let mut rest = words[pos + 1..]
            .iter()
            .filter(|word| !word.starts_with('-'));
        if let (Some(verb), Some(name)) = (rest.next(), rest.next()) {
            if matches!(
                *verb,
                "restart" | "start" | "stop" | "rm" | "kill" | "inspect" | "logs" | "stats"
            ) {
                return Some(format!("docker:{name}"));
            }
        }
    }
    None
}

/// 写锁用的资源键：能确定资源时锁具体资源，返回 `None` 表示锁整台服务器。
///
/// 文件、systemd 单元、Docker 容器都算确定目标；其余写命令的影响范围可能扩散到
/// 任意文件或服务，按服务器级处理。
pub(crate) fn lock_key_of(tool: &str, path: Option<&str>, display: &str) -> Option<String> {
    let (kind, key) = target_of(tool, path, display);
    match kind {
        OperationTargetKind::File
        | OperationTargetKind::Service
        | OperationTargetKind::Container => Some(key),
        OperationTargetKind::Command | OperationTargetKind::Unknown => None,
    }
}

/// 只做字符串层面的归一：`/a/./b/../c` → `/a/c`。不访问服务器。
pub(crate) fn normalize_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => continue,
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if path.starts_with('/') {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    }
}

/// 发出写操作**之前**落一条记录：`intent`，必要时补审批结论，然后标记 `sent`。
///
/// `approved` 为 `true` 表示这次已通过审批；`false` 表示无需审批（只读以外的
/// 普通写入在 full 模式下直接执行）。返回 `None` 表示这次不记录（只读、或库打不开）。
pub(crate) fn begin_write(
    db: Option<&AppDb>,
    task_id: &str,
    workspace_id: Option<&str>,
    server_id: &str,
    tool: &str,
    display: &str,
    path: Option<&str>,
    approved: bool,
    permission: &str,
    now: i64,
) -> Option<OperationTrace> {
    let db = db?;
    let conn = match db.open() {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!("[operations] 打不开数据库，跳过操作记录：{error}");
            return None;
        }
    };
    let (kind, key) = target_of(tool, path, display);
    /*
     * 命令级目标的键就是命令正文：`--password=...` 这类参数不能原样进审计。
     * 文件 / 服务键是归一后的路径或单元名，保持原样（不能把路径里合法的
     * "key:" 片段误伤）。
     */
    let key = if kind == OperationTargetKind::Command {
        super::changes::sanitize(&key).0
    } else {
        key
    };
    let intent = serde_json::json!({
        "tool": tool,
        "display": super::changes::sanitize(display).0,
        "path": path,
        "permission": permission,
    })
    .to_string();
    let record = match start_operation(
        &conn,
        NewOperation {
            workspace_id,
            task_id,
            server_id,
            // 实际执行账号属于第 2 批的目标绑定；先留空，避免用展示名冒充身份。
            account: "",
            target_kind: kind,
            target_key: &key,
            intent_json: &intent,
        },
        now,
    ) {
        Ok(record) => record,
        Err(error) => {
            eprintln!("[operations] 写入操作意图失败：{error}");
            return None;
        }
    };
    if approved {
        let _ = attach_approval(
            &conn,
            &record.id,
            OperationStatus::Approved,
            r#"{"decision":"allow"}"#,
            now,
        );
    }
    if let Err(error) = transition(&conn, &record.id, OperationStatus::Sent, now) {
        eprintln!("[operations] 标记已发出失败：{error}");
    }
    Some(OperationTrace { id: record.id })
}

/// 拿到退出码之后补结果与**证据**：
/// * 有退出码且成功 → `executed`（已执行、待证据验证）
/// * 有退出码且失败 → `failed`
/// * 没有退出码（断线 / 超时）→ `pending_verify`，恢复时必须先核实
///
/// 证据只收本次执行的事实（退出码、输出首行、备份路径），不在这里推断"已验证"：
/// 完成判定要等与目标绑定的读回证据（第 3 批的验证步骤）。
pub(crate) fn finish_write(
    db: Option<&AppDb>,
    trace: Option<OperationTrace>,
    succeeded: bool,
    exit_known: bool,
    backup_ref: Option<&str>,
    evidence: &str,
    now: i64,
) {
    let (Some(db), Some(trace)) = (db, trace) else {
        return;
    };
    let status = if !exit_known {
        OperationStatus::PendingVerify
    } else if succeeded {
        OperationStatus::Executed
    } else {
        OperationStatus::Failed
    };
    let conn = match db.open() {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!("[operations] 打不开数据库，结果未记录：{error}");
            return;
        }
    };
    let evidence_json = serde_json::json!({
        "exitKnown": exit_known,
        "succeeded": succeeded,
        "firstLine": evidence,
    })
    .to_string();
    if let Err(error) = record_outcome(
        &conn,
        &trace.id,
        status,
        backup_ref,
        Some(&evidence_json),
        now,
    ) {
        eprintln!("[operations] 写入操作结果失败：{error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::operations::get_operation;

    #[test]
    fn normalize_path_collapses_dots_and_slashes() {
        assert_eq!(
            normalize_path("/etc/./nginx/../nginx/nginx.conf"),
            "/etc/nginx/nginx.conf"
        );
        assert_eq!(normalize_path("/etc/nginx/"), "/etc/nginx");
        assert_eq!(normalize_path("a/./b"), "a/b");
    }

    #[test]
    fn target_prefers_explicit_path() {
        let (kind, key) = target_of("write_file", Some("/etc/nginx/nginx.conf"), "write");
        assert_eq!(kind, OperationTargetKind::File);
        assert_eq!(key, "/etc/nginx/nginx.conf");
    }

    #[test]
    fn shell_target_normalizes_whitespace() {
        let (kind, key) = target_of("run_shell", None, "  systemctl   restart   nginx ");
        assert_eq!(kind, OperationTargetKind::Service);
        assert_eq!(key, "systemd:nginx");
    }

    #[test]
    fn service_target_skips_options_and_suffix() {
        let (kind, key) = target_of("run_shell", None, "systemctl --user restart api.service");
        assert_eq!(kind, OperationTargetKind::Service);
        assert_eq!(key, "systemd:api");
        // 只读状态查询不是写目标，仍按命令处理。
        let (kind, _) = target_of("run_shell", None, "systemctl status nginx");
        assert_eq!(kind, OperationTargetKind::Command);
    }

    #[test]
    fn docker_target_binds_container() {
        let (kind, key) = target_of("run_shell", None, "docker restart web-gateway");
        assert_eq!(kind, OperationTargetKind::Container);
        assert_eq!(key, "docker:web-gateway");
    }

    #[test]
    fn lock_scope_follows_target_certainty() {
        assert_eq!(
            lock_key_of("write_file", Some("/etc/a.conf"), "write"),
            Some("/etc/a.conf".to_string())
        );
        assert_eq!(
            lock_key_of("run_shell", None, "systemctl restart nginx"),
            Some("systemd:nginx".to_string())
        );
        // 影响不确定：锁整台服务器。
        assert_eq!(lock_key_of("run_shell", None, "bash deploy.sh"), None);
    }

    #[test]
    fn write_is_recorded_and_unknown_exit_stays_pending_verify() {
        let dir = std::env::temp_dir().join(format!("bls-ops-op-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let db = AppDb::new(dir.join("test.sqlite"));
        db.init().expect("init db");

        let trace = begin_write(
            Some(&db),
            "task-1",
            Some("ws-1"),
            "srv-1",
            "write_file",
            "写入 /tmp/a",
            Some("/tmp/./a"),
            true,
            "ask",
            1000,
        )
        .expect("trace");

        {
            let conn = db.open().expect("open");
            let record = get_operation(&conn, &trace.id)
                .expect("query")
                .expect("row");
            assert_eq!(record.status, OperationStatus::Sent);
            assert_eq!(record.target_kind, OperationTargetKind::File);
            assert_eq!(record.target_key, "/tmp/a");
            assert_eq!(
                record.approval_json.as_deref(),
                Some(r#"{"decision":"allow"}"#)
            );
        }

        // 没有退出码：已发出但结果未知，恢复时必须先核实。
        finish_write(Some(&db), Some(trace.clone()), true, false, None, "", 2000);
        {
            let conn = db.open().expect("open");
            let record = get_operation(&conn, &trace.id)
                .expect("query")
                .expect("row");
            assert_eq!(record.status, OperationStatus::PendingVerify);
        }

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn command_targets_and_display_are_redacted() {
        let dir = std::env::temp_dir().join(format!("bls-ops-op-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let db = AppDb::new(dir.join("test.sqlite"));
        db.init().expect("init db");

        let trace = begin_write(
            Some(&db),
            "task-1",
            None,
            "srv-1",
            "run_shell",
            "mysql --password=hunter2 -e 'select 1'",
            None,
            false,
            "full",
            3000,
        )
        .expect("trace");

        let conn = db.open().expect("open");
        let record = get_operation(&conn, &trace.id)
            .expect("query")
            .expect("row");
        assert_eq!(record.status, OperationStatus::Sent);
        assert!(record.approval_json.is_none());
        assert_eq!(record.target_kind, OperationTargetKind::Command);
        assert!(record.target_key.contains("mysql"));
        assert!(!record.target_key.contains("hunter2"));
        assert!(!record.intent_json.contains("hunter2"));
        drop(conn);

        finish_write(Some(&db), Some(trace.clone()), true, true, None, "ok", 3001);
        {
            let conn = db.open().expect("open");
            let done = get_operation(&conn, &trace.id)
                .expect("query")
                .expect("row");
            assert_eq!(done.status, OperationStatus::Executed);
        }

        std::fs::remove_dir_all(&dir).ok();
    }
}
