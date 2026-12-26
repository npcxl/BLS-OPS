use super::*;
use base64::Engine as _;

/// 模拟 `snapshot_command` 的输出（size / 规范路径 / base64 正文）。
fn snapshot_output(content: &str) -> String {
    format!(
        "\n{size}{len}\n\n{path}/etc/nginx/nginx.conf\n{b64}\n{payload}\n",
        size = SNAP_SIZE,
        len = content.len(),
        path = SNAP_PATH,
        b64 = SNAP_B64,
        payload = base64::engine::general_purpose::STANDARD.encode(content.as_bytes()),
    )
}

#[test]
fn missing_and_directory_are_not_errors() {
    let missing = parse_snapshot(&format!("\n{SNAP_MISSING}\n"), "/tmp/a.conf").unwrap();
    assert!(!missing.exists);
    assert!(missing.comparable());
    let dir = parse_snapshot(&format!("\n{SNAP_DIR}\n"), "/etc").unwrap();
    assert!(!dir.comparable(), "目录不能生成 Diff");
    assert!(dir.note.is_some());
}

#[test]
fn unreadable_output_is_an_error_not_an_empty_file() {
    assert!(parse_snapshot("ok: cat /etc/passwd\n", "/etc/passwd").is_err());
}

/// 空文件：**协议完整走完 + 大小为 0** 两个条件同时成立才算。
#[test]
fn empty_file_requires_the_full_protocol() {
    let empty = format!(
        "\n{size}0\n\n{path}/etc/a.conf\n{b64}\n",
        size = SNAP_SIZE,
        path = SNAP_PATH,
        b64 = SNAP_B64,
    );
    let parsed = parse_snapshot(&empty, "/etc/a.conf").unwrap();
    assert!(parsed.exists);
    assert_eq!(parsed.size, 0);
    assert!(parsed.content.is_empty());
    assert!(parsed.comparable());

    // 只看到 SIZE（输出被截断）：必须报错，不能当成"写入前是空文件"。
    let cut = format!("\n{SNAP_SIZE}42\n");
    assert!(parse_snapshot(&cut, "/etc/a.conf").is_err());
}

/// 正文标记之后的 ERROR（无权限 / base64 不存在）不能被当成文件内容。
#[test]
fn error_after_the_body_marker_is_not_content() {
    let out = format!(
        "\n{size}10\n\n{path}/etc/secret\n{b64}\n{error}\n",
        size = SNAP_SIZE,
        path = SNAP_PATH,
        b64 = SNAP_B64,
        error = SNAP_ERROR,
    );
    assert!(parse_snapshot(&out, "/etc/secret").is_err());
}

/// 协议顺序：正文标记必须在 `base64` 输出**之前**。
///
/// 反了的话解析器会把整份正文当成头部丢掉，每个文件都被读成空文件 ——
/// A 改成 B 也只剩"新增行"，等于文件变更整体失效。
#[test]
fn snapshot_protocol_puts_the_marker_before_the_body() {
    let command = snapshot_command("/etc/a.conf");
    let marker = command.find(SNAP_B64).expect("body marker");
    let body = command
        .find("base64 \"$__bls_snap\"")
        .expect("base64 output");
    assert!(
        marker < body,
        "正文标记要在 base64 输出之前，否则整份正文会当成空文件"
    );
}

/// 非空文本 A → B：解析出来的两份快照要能生成一行增、一行删。
#[test]
fn changing_non_empty_text_produces_a_diff() {
    let before = parse_snapshot(&snapshot_output("listen 80;\n"), "/etc/a.conf").unwrap();
    let after = parse_snapshot(&snapshot_output("listen 8080;\n"), "/etc/a.conf").unwrap();
    assert_eq!(before.size, "listen 80;\n".len() as u64);
    assert_eq!(after.size, "listen 8080;\n".len() as u64);
    let diff = diff_lines(&before.content, &after.content);
    assert_eq!(diff.additions, 1);
    assert_eq!(diff.deletions, 1);
    assert_eq!(diff.hunks.len(), 1);
}

/// 声明的字节数与解码后的长度不一致：不能当成"那一刻的完整内容"。
#[test]
fn declared_size_must_match_the_decoded_bytes() {
    let payload = base64::engine::general_purpose::STANDARD.encode(b"ab\n");
    let out = format!(
        "\n{size}99\n\n{path}/tmp/a\n{b64}\n{payload}\n",
        size = SNAP_SIZE,
        path = SNAP_PATH,
        b64 = SNAP_B64,
    );
    assert!(parse_snapshot(&out, "/tmp/a").is_err());
}

/// 一轮里同一文件改两次：净变化只留一条，对比首次前与末次后。
#[test]
fn net_change_collapses_repeated_edits_of_one_path() {
    let registry = ChangeRegistry::default();
    for (id, before, after) in [("c1", "a\n", "b\n"), ("c2", "b\n", "c\n")] {
        registry.create(
            ChangeDraft {
                id: id.to_string(),
                task_id: "t1".to_string(),
                call_id: "call".to_string(),
                step_index: 0,
                workspace_id: Some("w1".to_string()),
                server_id: None,
                server: "prod".to_string(),
                tool: "write_file".to_string(),
                path: "/etc/a.conf".to_string(),
            },
            "written",
            "actual",
        );
        registry.update(id, |record| {
            record.before = Some(FileSnapshot::from_text("/etc/a.conf", before));
            record.actual = Some(FileSnapshot::from_text("/etc/a.conf", after));
            record.recount();
        });
    }

    let net = registry.net_changes(Some("w1"), "t1");
    assert!(net.available);
    assert_eq!(net.rows.len(), 1, "同一路径只出现一次");
    assert_eq!(net.rows[0].additions, 1, "a → c 是一行增");
    assert_eq!(net.rows[0].deletions, 1, "a → c 是一行删");
    assert!(net.rows[0]
        .note
        .clone()
        .unwrap_or_default()
        .contains("2 次修改"));

    let detail = registry.detail(&net.rows[0].id).expect("净变化详情");
    assert!(detail.before_text.unwrap_or_default().contains('a'));
    assert!(detail.after_text.unwrap_or_default().contains('c'));

    // 归属过滤：别的对话看不到这条。
    let other = registry.net_changes(Some("other"), "t1");
    assert!(!other.available);
    assert!(other.rows.is_empty());
}

#[test]
fn symlink_target_is_reported_in_the_note() {
    let payload = base64::engine::general_purpose::STANDARD.encode(b"srv\n");
    let out = format!(
        "\n{link}/etc/nginx/sites-enabled/site.conf\n{size}4\n\n{path}/etc/nginx/sites-enabled/site.conf\n{b64}\n{payload}\n",
        link = SNAP_LINK,
        size = SNAP_SIZE,
        path = SNAP_PATH,
        b64 = SNAP_B64,
        payload = payload,
    );
    let parsed = parse_snapshot(&out, "/etc/nginx/sites-enabled/site.conf").unwrap();
    assert!(
        parsed.note.unwrap_or_default().contains("符号链接"),
        "软链接要能看出来"
    );
}

#[test]
fn snapshot_parses_base64_and_flags_binary() {
    let text = parse_snapshot(&snapshot_output("server {\n  listen 80;\n}\n"), "/x").unwrap();
    assert!(text.exists);
    assert_eq!(text.content, "server {\n  listen 80;\n}\n");
    assert_eq!(text.sha.len(), 64);

    let binary = base64::engine::general_purpose::STANDARD.encode([0u8, 1, 2, 3]);
    let out = format!("\n{SNAP_SIZE}4\n\n{SNAP_PATH}/bin/a\n{SNAP_B64}\n{binary}\n");
    let parsed = parse_snapshot(&out, "/bin/a").unwrap();
    assert!(parsed.binary);
    assert!(parsed.content.is_empty());
}

#[test]
fn large_files_keep_metadata_only() {
    let out = format!("\n{SNAP_SIZE}900000\n\n{SNAP_TOO_LARGE}900000\n");
    let parsed = parse_snapshot(&out, "/var/log/big").unwrap();
    assert!(parsed.too_large);
    assert_eq!(parsed.size, 900_000);
    assert!(!parsed.comparable());
}

/// 应用重启后：内存注册表是空的，靠任务历史里那份 JSON 把记录与 Diff 放回来。
#[test]
fn stored_changes_survive_a_json_round_trip() {
    let registry = ChangeRegistry::default();
    registry.create(
        ChangeDraft {
            id: "c1".to_string(),
            task_id: "t1".to_string(),
            call_id: "editor-save".to_string(),
            step_index: 0,
            workspace_id: Some("w1".to_string()),
            server_id: Some("s1".to_string()),
            server: "prod".to_string(),
            tool: "editor".to_string(),
            path: "/etc/nginx/conf.d/ops.conf".to_string(),
        },
        "written",
        "actual",
    );
    registry.update("c1", |record| {
        record.before = Some(FileSnapshot::from_text(
            "/etc/nginx/conf.d/ops.conf",
            "server {\n  listen 80;\n}\n",
        ));
        record.actual = Some(FileSnapshot::from_text(
            "/etc/nginx/conf.d/ops.conf",
            "server {\n  listen 8080;\n}\n",
        ));
        record.recount();
    });

    let stored: Vec<StoredChange> = registry
        .records_for_task("t1")
        .iter()
        .map(StoredChange::from_record)
        .collect();
    let json = serde_json::to_string(&stored).expect("serialize");
    let back: Vec<StoredChange> = serde_json::from_str(&json).expect("deserialize");

    // 新进程：内存里什么都没有。
    let fresh = ChangeRegistry::default();
    assert!(fresh.list(None, Some("t1")).is_empty());
    fresh.remember(back);

    let list = fresh.list(Some("w1"), Some("t1"));
    assert_eq!(list.len(), 1, "历史记录要能按对话 + 任务查回来");
    assert_eq!(list[0].additions, 1);
    assert_eq!(list[0].deletions, 1);
    let detail = fresh.detail("c1").expect("历史详情要能取到");
    assert_eq!(detail.diff.hunks.len(), 1, "逐行 Diff 也要一起回来");
    assert!(detail.before_text.is_some() && detail.after_text.is_some());
}

#[test]
fn secrets_are_redacted_before_the_snapshot_is_kept() {
    let parsed = parse_snapshot(
        &snapshot_output("username=root\npassword=super-secret\n"),
        "/etc/app.conf",
    )
    .unwrap();
    assert!(
        parsed.content.contains("password=***"),
        "{}",
        parsed.content
    );
    assert!(!parsed.content.contains("super-secret"));
    assert!(parsed.note.is_some());
}

/// 私钥是多行 PEM 块：逐行 `key=value` 脱敏认不出来，必须整段盖掉。
#[test]
fn private_key_blocks_are_masked() {
    let text = "host=prod\n-----BEGIN OPENSSH PRIVATE KEY-----\n\
                b3BlbnNzaC1rZXktdjEAAAAA\nAAAA\n-----END OPENSSH PRIVATE KEY-----\nport=22\n";
    let (out, touched) = sanitize(text);
    assert!(touched);
    assert!(out.contains("-----BEGIN OPENSSH PRIVATE KEY-----"));
    assert!(out.contains("-----END OPENSSH PRIVATE KEY-----"));
    assert!(!out.contains("b3BlbnNzaC1rZXktdjEAAAAA"));
    assert!(out.contains("port=22"));
    // 普通文本不误伤。
    let (plain, changed) = sanitize("server {\n  listen 80;\n}\n");
    assert!(!changed);
    assert_eq!(plain, "server {\n  listen 80;\n}\n");
}

#[test]
fn stream_sanitizer_keeps_partial_lines_and_masks_secrets() {
    let mut sanitizer = StreamSanitizer::new();
    // 密钥被拆成两块：第一块不能先吐出去。
    assert_eq!(sanitizer.push("API_TOKEN=abc"), "");
    let out = sanitizer.push("123\nport=22\n");
    assert!(out.contains("API_TOKEN=***"), "{out}");
    assert!(!out.contains("abc123"));
    assert!(out.contains("port=22"));
    // 没有换行的尾行在结束时才处理。
    assert_eq!(sanitizer.push("password=tail"), "");
    let tail = sanitizer.finish();
    assert_eq!(tail, "password=***");
}

#[test]
fn stream_sanitizer_masks_private_key_blocks_and_progress_lines() {
    let mut sanitizer = StreamSanitizer::new();
    // 进度条只用 `\r` 也要及时回显。
    let progress = sanitizer.push("10%\r");
    assert_eq!(progress, "10%\r");
    let first = sanitizer.push("-----BEGIN OPENSSH PRIVATE KEY-----\n");
    assert!(first.contains("BEGIN"));
    let body = sanitizer.push("b3BlbnNzaC1rZXktdjEAAAAA\nAAAA\n");
    assert!(body.contains("***"));
    assert!(!body.contains("b3BlbnNzaC1rZXktdjEAAAAA"));
    let end = sanitizer.push("-----END OPENSSH PRIVATE KEY-----\n");
    assert!(end.contains("END"));
    assert_eq!(sanitizer.finish(), "");
}

#[test]
fn diff_counts_additions_and_deletions() {
    let diff = diff_lines("a\nb\nc\n", "a\nB\nc\nd\n");
    assert_eq!(diff.additions, 2, "{diff:?}");
    assert_eq!(diff.deletions, 1, "{diff:?}");
    // 正文与计数必须一致：把 hunk 里的增删行数出来比对。
    let adds = diff
        .hunks
        .iter()
        .flat_map(|hunk| hunk.lines.iter())
        .filter(|line| line.kind == DiffKind::Add)
        .count() as u32;
    let dels = diff
        .hunks
        .iter()
        .flat_map(|hunk| hunk.lines.iter())
        .filter(|line| line.kind == DiffKind::Del)
        .count() as u32;
    assert_eq!(adds, diff.additions);
    assert_eq!(dels, diff.deletions);
}

#[test]
fn unchanged_files_have_no_hunks() {
    let diff = diff_lines("a\nb\n", "a\nb\n");
    assert!(diff.hunks.is_empty());
    assert_eq!(diff.additions, 0);
    assert_eq!(diff.deletions, 0);
    assert_eq!(diff.unchanged, 2);
}

#[test]
fn new_file_is_all_additions() {
    let diff = diff_lines("", "server {\n}\n");
    assert_eq!(diff.additions, 2);
    assert_eq!(diff.deletions, 0);
    assert_eq!(diff.hunks.len(), 1);
    assert!(diff.hunks[0]
        .lines
        .iter()
        .all(|line| line.kind == DiffKind::Add));
}

#[test]
fn far_apart_changes_become_separate_hunks() {
    let before: String = (0..40).map(|index| format!("line {index}\n")).collect();
    let after = before
        .replace("line 2\n", "line two\n")
        .replace("line 35\n", "line thirty-five\n");
    let diff = diff_lines(&before, &after);
    assert_eq!(diff.hunks.len(), 2, "{diff:?}");
    assert_eq!(diff.additions, 2);
    assert_eq!(diff.deletions, 2);
}

#[test]
fn registry_filters_by_workspace_and_task() {
    let registry = ChangeRegistry::default();
    for (id, task, space) in [("c1", "t1", "w1"), ("c2", "t1", "w1"), ("c3", "t2", "w2")] {
        registry.create(
            ChangeDraft {
                id: id.to_string(),
                task_id: task.to_string(),
                call_id: format!("call-{id}"),
                step_index: 0,
                workspace_id: Some(space.to_string()),
                server_id: None,
                server: "prod".to_string(),
                tool: "write_file".to_string(),
                path: "/etc/nginx/nginx.conf".to_string(),
            },
            "proposed",
            "proposed",
        );
    }
    assert_eq!(registry.list(Some("w1"), None).len(), 2);
    assert_eq!(registry.list(Some("w2"), None).len(), 1);
    assert_eq!(registry.list(None, Some("t1")).len(), 2);
    assert_eq!(registry.list(Some("w2"), Some("t1")).len(), 0);
}

#[test]
fn recorded_preview_keeps_its_own_content() {
    let registry = ChangeRegistry::default();
    let id = registry.create(
        ChangeDraft {
            id: "c1".to_string(),
            task_id: "t1".to_string(),
            call_id: "call-1".to_string(),
            step_index: 0,
            workspace_id: None,
            server_id: None,
            server: "prod".to_string(),
            tool: "write_file".to_string(),
            path: "/etc/a.conf".to_string(),
        },
        "proposed",
        "proposed",
    );
    registry.update(&id, |record| {
        record.before = Some(FileSnapshot {
            exists: true,
            path: "/etc/a.conf".to_string(),
            sha: "a".to_string(),
            size: 4,
            binary: false,
            too_large: false,
            is_dir: false,
            redacted: false,
            content: "old\n".to_string(),
            note: None,
        });
        record.proposed = "new\n".to_string();
        record.recount();
    });
    let detail = registry.detail(&id).unwrap();
    assert_eq!(detail.summary.additions, 1);
    assert_eq!(detail.summary.deletions, 1);
    assert_eq!(detail.diff.hunks.len(), 1);
    // 之后再改记录里的 before，也不能影响已经取出的 detail（快照是值拷贝）。
    registry.update(&id, |record| record.proposed = "third\n".to_string());
    assert_eq!(detail.diff.additions, 1);
    assert_eq!(registry.detail(&id).unwrap().summary.deletions, 1);
}

/* ---------------- 净变化：首末对比 / 隐藏无变化 / 未确认 ---------------- */

fn snap(text: &str) -> FileSnapshot {
    FileSnapshot::from_text("/etc/a.conf", text)
}

fn absent() -> FileSnapshot {
    FileSnapshot::absent("/etc/a.conf")
}

/// 造一条执行过的记录：`before` 是操作前，`after` 是回读结果（None = 回读失败）。
fn apply(
    registry: &ChangeRegistry,
    id: &str,
    before: FileSnapshot,
    after: Option<FileSnapshot>,
    status: &str,
) {
    registry.create(
        ChangeDraft {
            id: id.to_string(),
            task_id: "t1".to_string(),
            call_id: format!("call-{id}"),
            step_index: 0,
            workspace_id: Some("w1".to_string()),
            server_id: None,
            server: "prod".to_string(),
            tool: "write_file".to_string(),
            path: "/etc/a.conf".to_string(),
        },
        status,
        if after.is_some() { "actual" } else { "none" },
    );
    registry.update(id, |record| {
        record.before = Some(before);
        record.actual = after;
        record.recount();
    });
}

/// A → B → A：首末一致，默认列表里不出现，但计一次「无净变化」。
#[test]
fn net_change_hides_a_file_that_ends_where_it_started() {
    let registry = ChangeRegistry::default();
    apply(&registry, "c1", snap("a\n"), Some(snap("b\n")), "written");
    apply(&registry, "c2", snap("b\n"), Some(snap("a\n")), "written");
    let net = registry.net_changes(Some("w1"), "t1");
    assert!(net.available);
    assert!(net.rows.is_empty(), "A→B→A 不能算净变化：{:?}", net.rows);
    assert_eq!(net.unchanged, 1);
}

/// 原样保存 + 写入失败但回读确认没改动：都从默认列表隐藏。
#[test]
fn net_change_hides_untouched_and_failed_writes() {
    let registry = ChangeRegistry::default();
    apply(
        &registry,
        "c1",
        snap("same\n"),
        Some(snap("same\n")),
        "unchanged",
    );
    apply(
        &registry,
        "c2",
        snap("same\n"),
        Some(snap("same\n")),
        "write_failed",
    );
    let net = registry.net_changes(Some("w1"), "t1");
    assert!(net.rows.is_empty(), "{:?}", net.rows);
    assert_eq!(net.unchanged, 1, "同一路径只算一次");
}

/// A → B → B：真的变了，计数按首末对比（不是两次写入相加）。
#[test]
fn net_change_keeps_the_real_difference_of_repeated_writes() {
    let registry = ChangeRegistry::default();
    apply(&registry, "c1", snap("a\n"), Some(snap("b\n")), "written");
    apply(&registry, "c2", snap("b\n"), Some(snap("b\n")), "unchanged");
    let net = registry.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert_eq!(net.rows[0].status, "written");
    assert_eq!(net.rows[0].additions, 1);
    assert_eq!(net.rows[0].deletions, 1);
}

/// 新建 / 删除空文件：零行变化也必须留在列表里，并说明原因。
#[test]
fn net_change_keeps_empty_files_with_a_reason() {
    let registry = ChangeRegistry::default();
    apply(&registry, "created", absent(), Some(snap("")), "written");
    apply(&registry, "deleted", snap(""), Some(absent()), "written");
    let net = registry.net_changes(Some("w1"), "t1");
    // 两条记录的路径相同，A→B 语义上它们是同一个文件：新建后又删除 = 没有净变化。
    assert!(net.rows.is_empty(), "{:?}", net.rows);
    assert_eq!(net.unchanged, 1);

    let single = ChangeRegistry::default();
    apply(&single, "created", absent(), Some(snap("")), "written");
    let net = single.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert!(net.rows[0].created);
    assert_eq!(net.rows[0].additions, 0);
    assert_eq!(net.rows[0].deletions, 0);
    assert_eq!(net.rows[0].reason.as_deref(), Some("新增空文件"));

    let removed = ChangeRegistry::default();
    apply(&removed, "deleted", snap(""), Some(absent()), "written");
    let net = removed.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert_eq!(net.rows[0].status, "deleted");
    assert_eq!(net.rows[0].reason.as_deref(), Some("删除空文件"));
}

fn binary_snap(sha: &str) -> FileSnapshot {
    FileSnapshot {
        exists: true,
        path: "/bin/app".to_string(),
        sha: sha.to_string(),
        size: 8,
        binary: true,
        too_large: false,
        is_dir: false,
        redacted: false,
        content: String::new(),
        note: None,
    }
}

/// 二进制改动：指纹变了但没法逐行比较 —— 留在列表里，写清原因，不画 +N/-N。
#[test]
fn net_change_keeps_binary_edits_without_line_counts() {
    let registry = ChangeRegistry::default();
    apply(
        &registry,
        "c1",
        binary_snap("before"),
        Some(binary_snap("after")),
        "written",
    );
    let net = registry.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert_eq!(net.rows[0].additions, 0);
    assert_eq!(net.rows[0].deletions, 0);
    assert!(!net.rows[0].diff_ready);
    assert!(net.rows[0]
        .reason
        .clone()
        .unwrap_or_default()
        .contains("二进制"));
}

/// 脱敏后可见文本相同：指纹变了就还是变化，但差异不可见。
#[test]
fn net_change_keeps_redacted_edits_with_a_reason() {
    let registry = ChangeRegistry::default();
    let mut before = snap("password=***\n");
    before.redacted = true;
    before.sha = "old-secret".to_string();
    let mut after = snap("password=***\n");
    after.redacted = true;
    after.sha = "new-secret".to_string();
    apply(&registry, "c1", before, Some(after), "written");
    let net = registry.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert_eq!(net.rows[0].additions, 0);
    assert_eq!(net.rows[0].deletions, 0);
    assert!(net.rows[0]
        .reason
        .clone()
        .unwrap_or_default()
        .contains("敏感内容已变化"));
}

/// 最后一次回读失败：不能把更早那次成功回放当成最终状态。
#[test]
fn net_change_marks_the_final_state_unconfirmed() {
    let registry = ChangeRegistry::default();
    apply(&registry, "c1", snap("a\n"), Some(snap("b\n")), "written");
    apply(&registry, "c2", snap("b\n"), None, "readback_failed");
    let net = registry.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert_eq!(net.rows[0].status, "readback_failed");
    assert_eq!(net.rows[0].stage, "none", "未确认不能显示成实际变更");
    assert_eq!(net.rows[0].additions, 0);
    assert!(net.rows[0]
        .reason
        .clone()
        .unwrap_or_default()
        .contains("最终状态未确认"));
}

/// 没有本轮记录（重启后看历史）：`available=false`，不能报告"无净变化"。
#[test]
fn net_change_reports_unavailable_without_live_records() {
    let registry = ChangeRegistry::default();
    let net = registry.net_changes(Some("w1"), "t1");
    assert!(!net.available);
    assert!(net.rows.is_empty());
    assert_eq!(net.unchanged, 0);
}

/// 未采集的占位：照常列出，但不带可信快照，也不算已确认变更。
#[test]
fn net_change_keeps_uncollected_rows_separate() {
    let registry = ChangeRegistry::default();
    registry.create(
        ChangeDraft {
            id: "u1".to_string(),
            task_id: "t1".to_string(),
            call_id: "call-u1".to_string(),
            step_index: 0,
            workspace_id: Some("w1".to_string()),
            server_id: None,
            server: "prod".to_string(),
            tool: "run_shell".to_string(),
            path: String::new(),
        },
        "uncollected",
        "none",
    );
    registry.update("u1", |record| record.uncollected = true);
    let net = registry.net_changes(Some("w1"), "t1");
    assert_eq!(net.rows.len(), 1);
    assert_eq!(net.rows[0].status, "uncollected");
    assert!(!net.rows[0].diff_ready);
    assert!(net.rows[0]
        .reason
        .clone()
        .unwrap_or_default()
        .contains("未采集"));
}
