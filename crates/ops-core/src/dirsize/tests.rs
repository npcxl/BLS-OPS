use super::*;

#[test]
fn parses_gnu_du_bytes() {
    assert_eq!(
        parse_du_bytes("1234567\t/var/www/project\n"),
        Some((1234567, "/var/www/project"))
    );
    assert_eq!(parse_du_bytes("0\t/\n"), Some((0, "/")));
}

#[test]
fn parses_busybox_du_kibibytes() {
    // 800 MiB → 819200 KiB → 838860800 bytes.
    assert_eq!(
        parse_du_kibibytes("819200\t/var/www/node_modules\n"),
        Some((838860800, "/var/www/node_modules"))
    );
}

#[test]
fn du_parser_ignores_garbage() {
    assert_eq!(parse_du_bytes("not a number\tpath"), None);
    assert_eq!(parse_du_bytes(""), None);
}

#[test]
fn shell_quote_escapes_inner_quotes() {
    assert_eq!(shell_quote("/a/b"), "'/a/b'");
    assert_eq!(shell_quote("/a'b"), "'/a'\\''b'");
}

#[test]
fn a_queued_task_is_pending_and_not_complete() {
    let queued = DirectorySizeResult::pending("s", "/x");
    assert_eq!(queued.status, DirectorySizeStatus::Pending);
    assert!(!queued.complete, "排队中不能算完成");
}

#[test]
fn du_warnings_are_never_reported_as_completed() {
    // 干净的一跑（含真正的空目录）才算完整。
    assert_eq!(classify_du(0, 0, true), DirectorySizeStatus::Completed);
    assert_eq!(classify_du(4_096, 0, true), DirectorySizeStatus::Completed);
    // 有数字但跳过了一部分 → partial，绝不 completed。
    assert_eq!(classify_du(4_096, 3, true), DirectorySizeStatus::Partial);
    assert_eq!(classify_du(4_096, 0, false), DirectorySizeStatus::Partial);
    // 一点都没读到并且报错 → 权限不足，不是"0 字节已完成"。
    assert_eq!(
        classify_du(0, 2, true),
        DirectorySizeStatus::PermissionDenied
    );
    assert_eq!(
        classify_du(0, 0, false),
        DirectorySizeStatus::PermissionDenied
    );
}

#[test]
fn terminal_state_is_complete() {
    let done = DirectorySizeResult::computing("s", "/x").terminal(DirectorySizeStatus::Completed);
    assert!(done.complete);
    assert_eq!(done.status, DirectorySizeStatus::Completed);

    let running = DirectorySizeResult::computing("s", "/x");
    assert!(!running.complete);
}

#[test]
fn record_entry_sums_files_and_counts_directories() {
    let mut result = DirectorySizeResult::computing("s", "/x");
    assert!(!record_entry(&mut result, ssh::KIND_FILE, 100));
    assert!(!record_entry(&mut result, ssh::KIND_FILE, 250));
    // A directory is reported as "recurse into me" and counted, but adds no
    // bytes on its own (only its contents do).
    assert!(record_entry(&mut result, ssh::KIND_DIRECTORY, 4096));
    // Symlinks are skipped: no bytes, no follow, counted as skipped.
    assert!(!record_entry(&mut result, ssh::KIND_SYMLINK, 0));

    assert_eq!(result.size_bytes, 350);
    assert_eq!(result.file_count, 2);
    assert_eq!(result.directory_count, 1);
    assert_eq!(result.skipped_count, 1);
}

// -- 前端序列化契约（命令返回值与 directory-size-update 事件共用） --------

#[test]
fn directory_size_result_serializes_for_frontend() {
    let result = DirectorySizeResult::computing("session-1", "/srv/app");
    let value = serde_json::to_value(result).unwrap();

    assert_eq!(value["sessionId"], "session-1");
    assert_eq!(value["path"], "/srv/app");
    assert!(value.get("sizeBytes").is_some());
    assert!(value.get("fileCount").is_some());
    assert!(value.get("calculatedAt").is_some());

    assert!(value.get("session_id").is_none());
    assert!(value.get("size_bytes").is_none());
}

#[test]
fn directory_size_status_stays_snake_case() {
    // 前端 DirectorySizeStatus 联合类型按 snake_case 匹配，枚举值绝不能跟
    // 结构体字段一起被改成 camelCase。
    let pending = serde_json::to_value(DirectorySizeStatus::Pending).unwrap();
    assert_eq!(pending, "pending");
    let denied = serde_json::to_value(DirectorySizeStatus::PermissionDenied).unwrap();
    assert_eq!(denied, "permission_denied");
    let partial = serde_json::to_value(DirectorySizeStatus::Partial).unwrap();
    assert_eq!(partial, "partial");
    let completed = serde_json::to_value(DirectorySizeStatus::Completed).unwrap();
    assert_eq!(completed, "completed");
}

#[test]
fn terminal_states_are_complete_and_transient_states_are_not() {
    for status in [
        DirectorySizeStatus::Completed,
        DirectorySizeStatus::Partial,
        DirectorySizeStatus::PermissionDenied,
        DirectorySizeStatus::Cancelled,
        DirectorySizeStatus::TimedOut,
        DirectorySizeStatus::SessionGone,
        DirectorySizeStatus::Failed,
    ] {
        let result = DirectorySizeResult::computing("s", "/x").terminal(status);
        assert!(result.complete, "{status:?} 必须是终态");
    }
    for status in [DirectorySizeStatus::Pending, DirectorySizeStatus::Computing] {
        let result = DirectorySizeResult::computing("s", "/x").terminal(status);
        assert!(!result.complete, "{status:?} 不是终态");
    }
}

// -- 批量状态查询（watchdog 兜底） -----------------------------------------

#[test]
fn status_many_caps_dedupes_and_rejects_bad_input() {
    let registry = DirectorySizeRegistry::default();

    // 超过单轮上限整体拒绝。
    let too_many: Vec<String> = (0..MAX_STATUS_BATCH + 1)
        .map(|index| format!("/dir-{index}"))
        .collect();
    assert!(registry.status_many("s1", &too_many).is_err());

    // 空路径拒绝。
    assert!(registry
        .status_many("s1", &["/ok".to_string(), "   ".to_string()])
        .is_err());
    assert!(registry
        .status_many("s1", &["/ok".to_string(), String::new()])
        .is_err());

    // 没有任何任务的路径：去重后返回空，不报错。
    let paths = vec![
        "/a".to_string(),
        "/a".to_string(),
        "/b".to_string(),
        "/b".to_string(),
    ];
    assert_eq!(registry.status_many("s1", &paths).unwrap(), Vec::new());
}

#[test]
fn status_many_only_reads_the_registry_and_never_starts_a_task() {
    let registry = Arc::new(DirectorySizeRegistry::default());

    let paths = vec!["/var/www".to_string(), "/opt".to_string()];
    let results = registry.status_many("s1", &paths).unwrap();
    assert!(results.is_empty());

    // 只读语义：没有任务被创建，也没有会话级并发闸被分配。
    assert!(registry.tasks.lock().unwrap().is_empty());
    assert!(registry.gates.lock().unwrap().is_empty());
}

#[tokio::test]
async fn two_sessions_with_the_same_path_do_not_cross() {
    let registry = Arc::new(DirectorySizeRegistry::default());
    // 无 SSH 会话：exec 与 SFTP 都会失败，任务落到终态 permission_denied。
    let manager = Arc::new(SshSessionManager::default());
    registry.start(
        None,
        manager.clone(),
        "s1".to_string(),
        "/srv/app".to_string(),
        Duration::from_secs(5),
        false,
    );
    registry.start(
        None,
        manager,
        "s2".to_string(),
        "/srv/app".to_string(),
        Duration::from_secs(5),
        false,
    );

    for session in ["s1", "s2"] {
        let mut done = false;
        for _ in 0..100 {
            if let Some(result) = registry.status(session, "/srv/app") {
                if result.complete {
                    assert_eq!(result.session_id, session);
                    done = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(done, "{session} 的任务未在限时内到达终态");
    }

    // 两个会话各自持有独立任务：结果互不覆盖。
    let s1 = registry.status("s1", "/srv/app").unwrap();
    let s2 = registry.status("s2", "/srv/app").unwrap();
    assert_eq!(s1.session_id, "s1");
    assert_eq!(s2.session_id, "s2");
    assert_eq!(s1.status, DirectorySizeStatus::PermissionDenied);
    assert_eq!(s2.status, DirectorySizeStatus::PermissionDenied);
}
