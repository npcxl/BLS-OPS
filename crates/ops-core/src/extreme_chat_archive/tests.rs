use super::*;
use serde_json::json;

#[test]
fn export_limits_match_import_limits() {
    assert!(validate_archive_size(
        MAX_DECOMPRESSED_BYTES,
        Some(MAX_ARCHIVE_FILE_BYTES as usize)
    )
    .is_ok());
    assert!(validate_archive_size(MAX_DECOMPRESSED_BYTES + 1, None).is_err());
    assert!(validate_archive_size(1, Some(MAX_ARCHIVE_FILE_BYTES as usize + 1)).is_err());
}

fn setup_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE servers (id TEXT PRIMARY KEY);
         INSERT INTO servers (id) VALUES ('srv-local');
         CREATE TABLE extreme_workspaces (
             id TEXT PRIMARY KEY,
             payload_json TEXT NOT NULL,
             updated_at INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE extreme_tasks (
             id TEXT PRIMARY KEY,
             kind TEXT NOT NULL DEFAULT 'deploy',
             server TEXT NOT NULL DEFAULT '',
             server_id TEXT,
             workspace_id TEXT,
             session_id TEXT NOT NULL DEFAULT '',
             status TEXT NOT NULL DEFAULT 'success',
             name TEXT NOT NULL DEFAULT '',
             goal TEXT NOT NULL DEFAULT '',
             risk TEXT NOT NULL DEFAULT 'read',
             summary TEXT NOT NULL DEFAULT '',
             plan_json TEXT NOT NULL DEFAULT '[]',
             outcome_json TEXT NOT NULL DEFAULT '',
             cwd TEXT NOT NULL DEFAULT '',
             changes_json TEXT,
             created_at INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE agent_operations (
             id TEXT PRIMARY KEY NOT NULL,
             workspace_id TEXT,
             task_id TEXT NOT NULL,
             server_id TEXT NOT NULL,
             account TEXT NOT NULL DEFAULT '',
             target_kind TEXT NOT NULL,
             target_key TEXT NOT NULL DEFAULT '',
             intent_json TEXT NOT NULL DEFAULT '{}',
             approval_json TEXT,
             status TEXT NOT NULL,
             backup_ref TEXT,
             evidence_json TEXT,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL
         );",
    )
    .unwrap();
    conn
}

fn seed_sample(conn: &Connection) {
    let question_part = json!({
        "kind": "question",
        "id": "q-orig-1",
        "taskId": "task-orig-1",
        "status": "pending",
        "draftSelected": [],
        "draftCustom": "",
        "draftCustomActive": false,
        "question": {
            "questionId": "q-orig-1",
            "taskId": "task-orig-1",
            "workspaceId": "ws-orig-1",
            "serverId": "srv-local",
            "question": "确认重启？",
            "kind": "single",
            "options": [],
            "allowCustom": false,
            "deadline": 0
        }
    });
    let service_item = json!({
        "serviceId": "svc-orig-1",
        "workspaceId": "ws-orig-1",
        "serverId": "srv-local",
        "serverName": "prod-a",
        "sessionId": "ssh-live-1",
        "kind": "systemd",
        "name": "nginx",
        "status": "running",
        "statusText": "running",
        "summary": "active",
        "target": { "kind": "systemd", "unit": "nginx.service" },
        "actions": [],
        "verifiedAt": 1700000000000i64
    });
    let service_list_part = json!({
        "kind": "service-list",
        "id": "sl-orig-1",
        "taskId": "task-orig-1",
        "list": {
            "type": "service-list.v1",
            "listId": "svclist-orig-1",
            "taskId": "task-orig-1",
            "title": "服务列表",
            "workspaceId": "ws-orig-1",
            "serverId": "srv-local",
            "serverName": "prod-a",
            "sessionId": "ssh-live-1",
            "verifiedAt": 1700000000000i64,
            "items": [service_item]
        }
    });
    let ws = json!({
        "id": "ws-orig-1",
        "serverId": "srv-local",
        "server": "prod-a",
        "host": "10.0.0.1",
        "serverKey": "[\"prod-a\",\"10.0.0.1\"]",
        "sessionId": "ssh-live-1",
        "folders": ["/etc/nginx"],
        "draft": "",
        "title": "排查 Nginx 502",
        "updatedAt": 1700000001000i64,
        "messages": [
            {
                "id": "msg-orig-1",
                "role": "user",
                "text": "帮我看下 Nginx 为什么 502",
                "attachmentIds": ["att-orig-1"],
                "attachmentSnapshot": [{ "id": "att-orig-1", "name": "nginx.conf", "size": 120 }]
            },
            {
                "id": "msg-orig-2",
                "role": "assistant",
                "text": "已核查 Nginx 配置与上游端口。".repeat(20),
                "taskId": "task-orig-1",
                "parts": [
                    { "kind": "text", "id": "txt-1", "text": "正在检查" },
                    { "kind": "step", "id": "step-task-orig-1-0", "taskId": "task-orig-1", "stepIndex": 0 },
                    question_part,
                    service_list_part
                ]
            }
        ]
    });
    conn.execute(
        "INSERT INTO extreme_workspaces (id, payload_json, updated_at) VALUES (?1, ?2, ?3)",
        params![
            "ws-orig-1",
            serde_json::to_string(&ws).unwrap(),
            1700000001000i64
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO extreme_tasks (id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, changes_json, created_at)
         VALUES ('task-orig-1', 'agent', 'prod-a', 'srv-local', 'ws-orig-1', 'ssh-live-1', 'running', '查 502', '查 502', 'read', 'ok', '[]', '', '/root', '[{\"taskId\":\"task-orig-1\",\"path\":\"/etc/nginx/nginx.conf\"}]', 1700000000000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO agent_operations (id, workspace_id, task_id, server_id, account, \
         target_kind, target_key, intent_json, approval_json, status, backup_ref, \
         evidence_json, created_at, updated_at) \
         VALUES ('op-orig-1', 'ws-orig-1', 'task-orig-1', 'srv-local', '', 'file', \
         '/etc/nginx/nginx.conf', '{\"tool\":\"write_file\",\"permission\":\"ask\"}', \
         NULL, 'verified', '/etc/nginx/nginx.conf.bls-bak-1', '{\"exitKnown\":true}', \
         1700000000000, 1700000000001)",
        [],
    )
    .unwrap();
}

#[test]
fn export_and_repeated_imports_allocate_fresh_ids_and_preserve_originals() {
    let mut conn = setup_db();
    seed_sample(&conn);

    let archive_path =
        std::env::temp_dir().join(format!("bls-chat-test-{}.blschat", Uuid::new_v4()));

    // 1) 导出并验证压缩体积显著小于原 JSON
    let summary = export_chats(&conn, &archive_path, None, "0.1.43").unwrap();
    assert_eq!(summary.workspaces, 1);
    assert_eq!(summary.messages, 2);
    assert_eq!(summary.tasks, 1);
    assert!(
        summary.bytes < summary.uncompressed_bytes,
        "compressed={} uncompressed={}",
        summary.bytes,
        summary.uncompressed_bytes
    );

    // 2) 预览不写库，能识别标题与条数
    let preview = preview_chat_import(&archive_path).unwrap();
    assert_eq!(preview.workspaces, 1);
    assert_eq!(preview.tasks, 1);
    assert_eq!(preview.items[0].title, "排查 Nginx 502");

    // 3) 第一次导入 + 第二次重复导入同一个文件：每次都新增，且 ID 全新不复用老 ID
    let first = import_chats(&mut conn, &archive_path).unwrap();
    let second = import_chats(&mut conn, &archive_path).unwrap();

    let ws1 = &first.workspaces[0];
    let ws2 = &second.workspaces[0];
    let ws1_id = ws1["id"].as_str().unwrap();
    let ws2_id = ws2["id"].as_str().unwrap();
    assert_ne!(ws1_id, "ws-orig-1");
    assert_ne!(ws2_id, "ws-orig-1");
    assert_ne!(ws1_id, ws2_id);

    // 校验消息、任务、步骤片段、服务卡、提问、附件 ID 全部重分配且内部自洽
    let msg1 = &ws1["messages"][1];
    let new_task_id_1 = msg1["taskId"].as_str().unwrap();
    let new_task_id_2 = ws2["messages"][1]["taskId"].as_str().unwrap();
    assert_ne!(new_task_id_1, "task-orig-1");
    assert_ne!(new_task_id_2, "task-orig-1");
    assert_ne!(new_task_id_1, new_task_id_2);

    let parts1 = msg1["parts"].as_array().unwrap();
    assert_eq!(parts1[1]["taskId"].as_str(), Some(new_task_id_1));
    assert_eq!(
        parts1[1]["id"].as_str(),
        Some(format!("step-{new_task_id_1}-0").as_str())
    );
    // pending question 已被收敛为 expired
    assert_eq!(parts1[2]["status"].as_str(), Some("expired"));
    assert_eq!(
        parts1[2]["question"]["taskId"].as_str(),
        Some(new_task_id_1)
    );
    assert_eq!(parts1[2]["question"]["workspaceId"].as_str(), Some(ws1_id));
    // service-list 已被重分配并标为 fromHistory = true
    assert_eq!(parts1[3]["list"]["taskId"].as_str(), Some(new_task_id_1));
    assert_eq!(parts1[3]["list"]["workspaceId"].as_str(), Some(ws1_id));
    assert_eq!(
        parts1[3]["list"]["items"][0]["fromHistory"].as_bool(),
        Some(true)
    );
    assert_ne!(
        parts1[3]["list"]["items"][0]["serviceId"].as_str(),
        Some("svc-orig-1")
    );

    // 附件 ID 在 attachmentIds 与 attachmentSnapshot 中一致重映射
    let att_id = ws1["messages"][0]["attachmentIds"][0].as_str().unwrap();
    assert_ne!(att_id, "att-orig-1");
    assert_eq!(
        ws1["messages"][0]["attachmentSnapshot"][0]["id"].as_str(),
        Some(att_id)
    );

    // 数据库中原有 1 条 + 导入 2 次 = 3 条对话与 3 条任务；导入的 running 任务已收敛为 cancelled
    let ws_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM extreme_workspaces", [], |r| r.get(0))
        .unwrap();
    let task_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM extreme_tasks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ws_count, 3);
    assert_eq!(task_count, 3);

    let (imported_status, imported_ws_id, imported_changes): (String, String, String) = conn
        .query_row(
            "SELECT status, workspace_id, changes_json FROM extreme_tasks WHERE id = ?1",
            params![new_task_id_1],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(imported_status, "cancelled");
    assert_eq!(imported_ws_id, ws1_id);
    assert!(imported_changes.contains(new_task_id_1));
    assert!(!imported_changes.contains("task-orig-1"));

    // 写操作审计跟着任务走：两次导入各留一条，id 全新、目标与证据保留。
    let mut op_stmt = conn
        .prepare(
            "SELECT id, task_id, target_key, status, intent_json, backup_ref \
             FROM agent_operations ORDER BY created_at ASC",
        )
        .unwrap();
    let ops: Vec<(String, String, String, String, String, Option<String>)> = op_stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    assert_eq!(ops.len(), 3, "original + two imports");
    assert!(ops.iter().any(|(id, ..)| id == "op-orig-1"));
    let imported_ops: Vec<_> = ops
        .iter()
        .filter(|(_, task_id, ..)| task_id != "task-orig-1")
        .cloned()
        .collect();
    assert_eq!(imported_ops.len(), 2);
    for (id, task_id, target, status, intent, backup) in &imported_ops {
        assert_ne!(id.as_str(), "op-orig-1");
        assert_ne!(task_id.as_str(), "task-orig-1");
        assert_eq!(target, "/etc/nginx/nginx.conf");
        assert_eq!(status, "verified");
        assert!(intent.contains("\"permission\":\"ask\""));
        assert_eq!(backup.as_deref(), Some("/etc/nginx/nginx.conf.bls-bak-1"));
    }
    assert_ne!(imported_ops[0].0, imported_ops[1].0);

    let _ = fs::remove_file(&archive_path);
}

#[test]
fn corrupted_or_wrong_files_are_rejected_without_touching_db() {
    let mut conn = setup_db();
    seed_sample(&conn);

    let archive_path =
        std::env::temp_dir().join(format!("bls-chat-corrupt-{}.blschat", Uuid::new_v4()));
    export_chats(&conn, &archive_path, None, "0.1.43").unwrap();

    let original_bytes = fs::read(&archive_path).unwrap();

    // 1) 非备份文件（纯文本 JSON）
    let plain_err = decode_archive(br#"{"workspaces":[]}"#).unwrap_err();
    assert!(plain_err.contains(".blschat"));

    // 2) 截断损坏
    let truncated_err = decode_archive(&original_bytes[..original_bytes.len() - 12]).unwrap_err();
    assert!(truncated_err.contains("损坏") || truncated_err.contains("截断"));

    // 3) 修改 SHA-256 摘要（模拟篡改/比特翻转）
    let mut tampered = original_bytes.clone();
    tampered[12] ^= 0xFF;
    let hash_err = decode_archive(&tampered).unwrap_err();
    assert!(hash_err.contains("SHA-256"));

    // 确认损坏文件导入不会写入数据库
    fs::write(&archive_path, &tampered).unwrap();
    assert!(import_chats(&mut conn, &archive_path).is_err());
    let ws_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM extreme_workspaces", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ws_count, 1);

    let _ = fs::remove_file(&archive_path);
}
