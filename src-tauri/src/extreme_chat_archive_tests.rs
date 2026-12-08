use crate::{
    db,
    extreme_chat_archive::{
        export_chats, export_chats_with_mode, import_chats_with_mapping, import_chats_with_options,
        preview_chat_import, ExtremeChatImportOptions,
    },
};
use rusqlite::{params, Connection};
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;
fn setup() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE servers (id TEXT PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL, port INTEGER NOT NULL, username TEXT NOT NULL, credential_id TEXT, group_id TEXT, tags TEXT NOT NULL, proxy_jump_id TEXT, favorite INTEGER NOT NULL, last_connected_at INTEGER, status TEXT NOT NULL, environment TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL); CREATE TABLE extreme_workspaces (id TEXT PRIMARY KEY, payload_json TEXT NOT NULL, updated_at INTEGER NOT NULL); CREATE TABLE extreme_tasks (id TEXT PRIMARY KEY, kind TEXT NOT NULL, server TEXT NOT NULL, server_id TEXT, workspace_id TEXT, session_id TEXT NOT NULL, status TEXT NOT NULL, name TEXT NOT NULL, goal TEXT NOT NULL, risk TEXT NOT NULL, summary TEXT NOT NULL, plan_json TEXT NOT NULL, outcome_json TEXT NOT NULL, cwd TEXT NOT NULL, changes_json TEXT, created_at INTEGER NOT NULL);").unwrap();
    c
}
fn server(c: &Connection, id: &str, jump: Option<&str>) {
    db::insert_or_replace_server(
        c,
        &db::ServerRecord {
            id: id.into(),
            name: id.into(),
            host: format!("{id}.example"),
            port: 22,
            username: "root".into(),
            credential_id: Some("secret-id".into()),
            group_id: None,
            tags: vec![],
            proxy_jump_id: jump.map(str::to_string),
            favorite: false,
            last_connected_at: None,
            status: "connected".into(),
            environment: "production".into(),
            created_at: 1,
            updated_at: 1,
        },
    )
    .unwrap();
}
fn workspace(c: &Connection, id: &str, sid: &str) {
    let p = json!({"id":id,"serverId":sid,"server":sid,"host":"root@old:22","sessionId":"session","messages":[{"id":"msg","role":"assistant","text":"history","parts":[{"kind":"service-list","list":{"items":[{"name":"svc","target":{"kind":"systemd","unit":"svc.service"},"actions":[],"configPaths":["/etc/svc"]}]}}]}],"updatedAt":1});
    c.execute(
        "INSERT INTO extreme_workspaces VALUES (?1,?2,1)",
        params![id, p.to_string()],
    )
    .unwrap();
}
fn path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("chat-mapping-{}.blschat", Uuid::new_v4()))
}
#[test]
fn included_servers_are_created_and_linked_without_credentials() {
    let source = setup();
    server(&source, "jump", None);
    server(&source, "a", Some("jump"));
    workspace(&source, "one", "a");
    let file = path();
    export_chats_with_mode(&source, &file, None, "1", Some("included")).unwrap();
    let preview = preview_chat_import(&file).unwrap();
    assert_eq!(preview.servers, 2);
    assert_eq!(preview.server_mode.as_deref(), Some("included"));
    let mut dest = setup();
    let result = import_chats_with_mapping(&mut dest, &file, None).unwrap();
    let sid = result.workspaces[0]["serverId"].as_str().unwrap();
    assert_ne!(sid, "a");
    let imported = db::get_server(&dest, sid).unwrap().unwrap();
    assert_eq!(imported.host, "a.example");
    assert!(imported.credential_id.is_none());
    let jump = db::get_server(&dest, imported.proxy_jump_id.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(jump.host, "jump.example");
    assert_eq!(result.workspaces[0]["sessionId"], "");
    let mut existing = setup();
    server(&existing, "jump", None);
    server(&existing, "a", Some("jump"));
    let reused = import_chats_with_mapping(&mut existing, &file, None).unwrap();
    assert_eq!(reused.workspaces[0]["serverId"], "a");
    assert_eq!(
        db::get_server(&existing, "a")
            .unwrap()
            .unwrap()
            .credential_id
            .as_deref(),
        Some("secret-id")
    );
    assert_eq!(db::list_servers(&existing).unwrap().len(), 2);
    std::fs::remove_file(file).unwrap();
}
#[test]
fn manual_assignment_requires_existing_server_and_invalidates_old_service_target() {
    let source = setup();
    server(&source, "a", None);
    workspace(&source, "one", "a");
    let file = path();
    export_chats_with_mode(&source, &file, None, "1", Some("assign")).unwrap();
    let mut dest = setup();
    server(&dest, "b", None);
    assert!(import_chats_with_mapping(&mut dest, &file, None).is_err());
    assert!(import_chats_with_mapping(
        &mut dest,
        &file,
        Some(HashMap::from([("one".into(), "missing".into())]))
    )
    .is_err());
    assert_eq!(
        dest.query_row("SELECT count(*) FROM extreme_workspaces", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let result = import_chats_with_mapping(
        &mut dest,
        &file,
        Some(HashMap::from([("one".into(), "b".into())])),
    )
    .unwrap();
    let ws = &result.workspaces[0];
    assert_eq!(ws["serverId"], "b");
    assert_eq!(ws["server"], "b");
    let item = &ws["messages"][0]["parts"][0]["list"]["items"][0];
    assert_eq!(item["target"]["kind"], "unknown");
    assert_eq!(item["historicalTarget"]["unit"], "svc.service");
    assert!(item.get("configPaths").is_none());
    std::fs::remove_file(file).unwrap();
}

#[test]
fn import_options_pin_title_mark_and_unique_host_matching() {
    let source = setup();
    server(&source, "a", None);
    let ws1 = json!({
        "id": "ws-1",
        "serverId": "a",
        "server": "prod-a",
        "host": "root@a.example:22",
        "sessionId": "",
        "title": "排查 502",
        "updatedAt": 1_700_000_002_000i64,
        "messages": [{"id": "m1", "role": "user", "text": "排查 502"}]
    });
    let ws2 = json!({
        "id": "ws-2",
        "serverId": "a",
        "server": "prod-a",
        "host": "root@a.example:22",
        "sessionId": "",
        "title": "已标记（导入）",
        "updatedAt": 1_700_000_001_000i64,
        "messages": [{"id": "m2", "role": "user", "text": "第二条"}]
    });
    source
        .execute(
            "INSERT INTO extreme_workspaces VALUES (?1, ?2, ?3)",
            params!["ws-1", ws1.to_string(), 1_700_000_002_000i64],
        )
        .unwrap();
    source
        .execute(
            "INSERT INTO extreme_workspaces VALUES (?1, ?2, ?3)",
            params!["ws-2", ws2.to_string(), 1_700_000_001_000i64],
        )
        .unwrap();
    source
        .execute(
            "INSERT INTO extreme_tasks VALUES ('t-1', 'agent', 'prod-a', 'a', 'ws-1', '', 'success', '查', '查', 'read', 'ok', '[]', '', '/', NULL, 1700000002000)",
            [],
        )
        .unwrap();

    // 1) v1 备份：测试置顶、标题后缀（不重复追加）与跨机主机地址唯一匹配
    let v1_file = path();
    export_chats(&source, &v1_file, None, "1").unwrap();

    let mut dest_unique = setup();
    // 本机有一台不同 ID 但同 host/port/username 的服务器
    db::insert_or_replace_server(
        &dest_unique,
        &db::ServerRecord {
            id: "local-prod-a".into(),
            name: "Local Prod A".into(),
            host: "a.example".into(),
            port: 22,
            username: "root".into(),
            credential_id: Some("local-cred".into()),
            group_id: None,
            tags: vec![],
            proxy_jump_id: None,
            favorite: false,
            last_connected_at: None,
            status: "idle".into(),
            environment: "production".into(),
            created_at: 1,
            updated_at: 1,
        },
    )
    .unwrap();

    let opts = ExtremeChatImportOptions {
        pin_to_top: true,
        mark_imported_title: true,
        title_suffix: Some("（导入）".into()),
        match_server_by_host: true,
    };
    let res = import_chats_with_options(&mut dest_unique, &v1_file, None, &opts).unwrap();
    assert_eq!(res.workspaces.len(), 2);
    // 置顶：updatedAt 跳到当前时刻且保持先后相对顺序
    let t0 = res.workspaces[0]["updatedAt"].as_i64().unwrap();
    let t1 = res.workspaces[1]["updatedAt"].as_i64().unwrap();
    assert!(t0 > 1_700_000_002_000);
    assert!(t0 > t1);
    // 标题追加后缀，且已带后缀的不重复追加
    assert_eq!(res.workspaces[0]["title"], "排查 502（导入）");
    assert_eq!(res.workspaces[1]["title"], "已标记（导入）");
    // 严格唯一主机匹配：自动关联到 local-prod-a，关联任务也继承
    assert_eq!(res.workspaces[0]["serverId"], "local-prod-a");
    let task_sid: Option<String> = dest_unique
        .query_row("SELECT server_id FROM extreme_tasks LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(task_sid.as_deref(), Some("local-prod-a"));

    // 2) 多台同地址服务器时绝不误绑（保持 null）
    let mut dest_ambiguous = setup();
    for id in ["dup-1", "dup-2"] {
        db::insert_or_replace_server(
            &dest_ambiguous,
            &db::ServerRecord {
                id: id.into(),
                name: id.into(),
                host: "a.example".into(),
                port: 22,
                username: "root".into(),
                credential_id: None,
                group_id: None,
                tags: vec![],
                proxy_jump_id: None,
                favorite: false,
                last_connected_at: None,
                status: "idle".into(),
                environment: "production".into(),
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
    }
    let res_amb = import_chats_with_options(&mut dest_ambiguous, &v1_file, None, &opts).unwrap();
    assert!(res_amb.workspaces[0]["serverId"].is_null());

    // 3) v2 included 模式开启按主机地址匹配时，复用本机唯一同地址服务器且保留凭据、不新建重复项
    let v2_file = path();
    export_chats_with_mode(&source, &v2_file, None, "1", Some("included")).unwrap();
    let res_v2 = import_chats_with_options(&mut dest_unique, &v2_file, None, &opts).unwrap();
    assert_eq!(res_v2.workspaces[0]["serverId"], "local-prod-a");
    assert_eq!(db::list_servers(&dest_unique).unwrap().len(), 1);
    assert_eq!(
        db::get_server(&dest_unique, "local-prod-a")
            .unwrap()
            .unwrap()
            .credential_id
            .as_deref(),
        Some("local-cred")
    );

    std::fs::remove_file(v1_file).unwrap();
    std::fs::remove_file(v2_file).unwrap();
}
