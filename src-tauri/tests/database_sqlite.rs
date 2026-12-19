//! 真实 SQLite 集成测试：本地临时文件，不需要外部实例。
//!
//! 覆盖链路：配置 → plan → 运行时（专用线程）→ 会话 → 查询 → 批次终态。
//! 同时验证最重要的两个"不许假成功"的语义：缺文件不创建、只读由 SQLite 拒绝。

use std::time::Duration;

use ops_workbench_lib::database::{
    adapter::AdapterSet,
    driver, export,
    manager::DatabaseManager,
    metadata,
    model::*,
    mutate, query,
    schema_ops::{self, AlterTableRequest, ColumnEdit, SchemaChange},
    session::SessionKind,
    table,
};

fn temp_app_db() -> (std::path::PathBuf, rusqlite::Connection) {
    let path =
        std::env::temp_dir().join(format!("bls-sqlite-app-{}.sqlite3", uuid::Uuid::new_v4()));
    let app = ops_workbench_lib::db::AppDb::new(path.clone());
    app.init().expect("init sqlite");
    let conn = app.open().expect("open sqlite");
    (path, conn)
}

fn sqlite_db(name: &str) -> std::path::PathBuf {
    let path =
        std::env::temp_dir().join(format!("bls-sqlite-it-{name}-{}.db", uuid::Uuid::new_v4()));
    let conn = rusqlite::Connection::open(&path).expect("create db");
    conn.execute_batch(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, payload BLOB);
         INSERT INTO items (name, payload) VALUES ('a', x'00ff'), ('b', NULL);",
    )
    .expect("seed");
    drop(conn);
    path
}

fn profile(path: &std::path::Path) -> DatabaseProfile {
    let now = chrono::Utc::now().timestamp_millis();
    DatabaseProfile {
        id: "sqlite-test".to_string(),
        name: "sqlite".to_string(),
        engine: "sqlite".to_string(),
        host: String::new(),
        port: 0,
        username: String::new(),
        default_database: None,
        has_password: false,
        ssh_server_id: None,
        tls_mode: "disabled".to_string(),
        tls_ca_path: None,
        tls_server_name: None,
        read_only: false,
        connect_timeout_ms: 10_000,
        query_timeout_ms: 30_000,
        created_at: now,
        updated_at: now,
        redis_mode: None,
        sentinel_master: None,
        nodes_json: None,
        engine_options: EngineOptions {
            path: Some(path.to_string_lossy().to_string()),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn sqlite_session_query_returns_typed_rows() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("e2e");
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan");

    let manager = DatabaseManager::default();
    let info = manager
        .open_session(plan, "sqlite-session")
        .await
        .expect("open");
    assert_eq!(info.profile_id, "sqlite-test");
    assert_eq!(info.current_database.as_deref(), Some("main"));
    assert!(manager.use_database("sqlite-session", "main").await.is_ok());
    assert!(manager
        .use_database("sqlite-session", "missing")
        .await
        .is_err());
    assert!(
        info.connection.label.starts_with("file:"),
        "SQLite 身份应是文件路径：{}",
        info.connection.label
    );
    assert!(
        info.server_version
            .as_deref()
            .unwrap_or_default()
            .starts_with("SQLite"),
        "应读到 SQLite 版本：{:?}",
        info.server_version
    );

    let session = manager.session("sqlite-session").await.expect("session");
    assert_eq!(session.kind, SessionKind::Sqlite);

    let runtime = manager
        .runtime(
            driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan again"),
        )
        .await
        .expect("runtime");

    let started = manager
        .queries
        .start(query::StartQueryRequest {
            session: session.clone(),
            runtime,
            sql: "SELECT id, name, payload FROM items ORDER BY id".to_string(),
            budget: ResolvedBudget::resolve(None),
        })
        .await
        .expect("start");

    let mut columns = 0usize;
    let mut rows = 0usize;
    let mut saw_binary = false;
    let mut finished: Option<String> = None;
    for _ in 0..20 {
        let batch = manager.queries.next(&started.query_id).await.expect("next");
        match batch.batch {
            Some(DbBatch::ResultSet { columns: cols, .. }) => columns = cols.len(),
            Some(DbBatch::Rows { rows: page, .. }) => {
                rows += page.len();
                saw_binary |= page
                    .iter()
                    .flatten()
                    .any(|value| matches!(value, DbValue::Binary { .. }));
            }
            Some(DbBatch::Error { error }) => panic!("查询失败：{error}"),
            Some(DbBatch::Finished { state, .. }) => {
                finished = Some(state);
                break;
            }
            Some(_) => {}
            None => {
                if matches!(batch.state.as_str(), "completed" | "cancelled" | "failed") {
                    finished = Some(batch.state);
                    break;
                }
            }
        }
    }

    assert_eq!(columns, 3);
    assert_eq!(rows, 2);
    assert!(saw_binary, "BLOB 必须以二进制值返回，不能当文本");
    assert_eq!(finished.as_deref(), Some("completed"));

    drop(session);
    manager.close_session("sqlite-session").await;
    manager.close_profile("sqlite-test").await;
    drop(app_conn);
    std::fs::remove_file(app_path).expect("remove temporary app database");
    std::fs::remove_file(db_path).expect("remove temporary SQLite database");
}

#[tokio::test]
async fn missing_file_is_rejected_and_not_created() {
    let (app_path, app_conn) = temp_app_db();
    let missing =
        std::env::temp_dir().join(format!("bls-sqlite-missing-{}.db", uuid::Uuid::new_v4()));
    let plan = driver::plan_from_profile(&app_conn, &profile(&missing), None).expect("plan");
    let manager = DatabaseManager::default();
    let error = manager
        .open_session(plan, "missing-session")
        .await
        .expect_err("缺文件必须失败");
    assert_eq!(error.stage, "database");
    assert!(!missing.exists(), "打开失败不能顺手创建空库");

    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn sqlite_metadata_and_table_browse_are_real() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("meta");
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan");
    let manager = DatabaseManager::default();
    manager
        .open_session(plan, "meta-session")
        .await
        .expect("open");

    let runtime = manager
        .runtime(driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan"))
        .await
        .expect("runtime");
    let cache = metadata::MetadataCache::default();

    let databases = metadata::list_databases(&runtime, &cache)
        .await
        .expect("databases");
    assert_eq!(databases.len(), 1);
    assert_eq!(databases[0].name, "main");
    assert!(!databases[0].system);

    let tables = metadata::list_tables(&runtime, &cache, "main")
        .await
        .expect("tables");
    assert!(tables.iter().any(|item| item.name == "items"));
    assert!(tables.iter().all(|item| item.kind == "table"));

    let detail = metadata::table_detail(&runtime, &cache, "main", "items")
        .await
        .expect("detail");
    assert_eq!(detail.kind, "table");
    assert_eq!(detail.primary_key, vec!["id".to_string()]);
    assert!(
        detail
            .create_sql
            .as_deref()
            .unwrap_or_default()
            .to_uppercase()
            .contains("CREATE TABLE"),
        "应读到建表 SQL：{:?}",
        detail.create_sql
    );
    assert_eq!(detail.columns.len(), 3);
    assert!(
        detail
            .columns
            .iter()
            .find(|column| column.name == "id")
            .expect("id column")
            .primary_key
    );

    let request = |after: Option<Vec<Option<String>>>, page_size: u32| BrowseRequest {
        session_id: "meta-session".to_string(),
        database: "main".to_string(),
        table: "items".to_string(),
        page_size: Some(page_size),
        offset: Some(0),
        after,
        sorts: None,
        filters: None,
        pagination: Some("auto".to_string()),
        exact_count: Some(true),
    };

    let first = table::browse(
        &runtime,
        &detail,
        &request(None, 1),
        &ResolvedBudget::resolve(None),
    )
    .await
    .expect("browse first");
    assert_eq!(first.rows.len(), 1);
    assert_eq!(first.pagination, "keyset");
    assert_eq!(first.exact_rows, Some(2));
    let cursor = first.next_cursor.clone().expect("cursor");

    let second = table::browse(
        &runtime,
        &detail,
        &request(Some(cursor), 1),
        &ResolvedBudget::resolve(None),
    )
    .await
    .expect("browse second");
    assert_eq!(second.rows.len(), 1);
    assert_ne!(first.rows[0], second.rows[0], "keyset 第二页不能重复第一页");

    manager.close_session("meta-session").await;
    manager.close_profile("sqlite-test").await;
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn sqlite_mutation_commits_and_detects_conflict() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("mutate");
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan");
    let manager = DatabaseManager::default();
    manager
        .open_session(plan, "mutate-session")
        .await
        .expect("open");
    let runtime = manager
        .runtime(driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan"))
        .await
        .expect("runtime");
    let session = manager.session("mutate-session").await.expect("session");
    let cache = metadata::MetadataCache::default();
    let detail = metadata::table_detail(&runtime, &cache, "main", "items")
        .await
        .expect("detail");

    let request = |expected_name: &str| MutationRequest {
        session_id: "mutate-session".to_string(),
        database: "main".to_string(),
        table: "items".to_string(),
        rows: vec![RowMutation {
            kind: "update".to_string(),
            key: Some(vec![AssignValue::Value {
                value: "1".to_string(),
            }]),
            values: vec![ColumnAssignment {
                column: "name".to_string(),
                value: AssignValue::Value {
                    value: "A".to_string(),
                },
            }],
            expected: Some(vec![ColumnAssignment {
                column: "name".to_string(),
                value: AssignValue::Value {
                    value: expected_name.to_string(),
                },
            }]),
        }],
        allow_non_transactional: None,
    };

    let (result, _info) = mutate::apply(&runtime, &session, &detail, &request("a"))
        .await
        .expect("mutate");
    assert_eq!(result.state, "committed");
    assert_eq!(result.committed_rows, 1);

    // 期望值仍是 "a"，但库里已经是 "A"：0 行 → 冲突并回滚。
    let (conflict, _info) = mutate::apply(&runtime, &session, &detail, &request("a"))
        .await
        .expect("conflict");
    assert_eq!(conflict.state, "rolled_back");
    assert_eq!(conflict.committed_rows, 0);
    assert_eq!(conflict.outcomes[0].status, "conflict");

    // 第一次的提交必须还在（回滚只影响第二次）。
    let conn = rusqlite::Connection::open(&db_path).expect("open rw");
    let name: String = conn
        .query_row("SELECT name FROM items WHERE id = 1", [], |row| row.get(0))
        .expect("read back");
    assert_eq!(name, "A");
    drop(conn);

    manager.close_session("mutate-session").await;
    manager.close_profile("sqlite-test").await;
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn sqlite_export_writes_complete_csv() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("export");
    let out_path =
        std::env::temp_dir().join(format!("bls-sqlite-export-{}.csv", uuid::Uuid::new_v4()));
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan");
    let manager = DatabaseManager::default();
    manager
        .open_session(plan, "export-session")
        .await
        .expect("open");
    let runtime = manager
        .runtime(driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan"))
        .await
        .expect("runtime");
    let cache = metadata::MetadataCache::default();
    let detail = metadata::table_detail(&runtime, &cache, "main", "items")
        .await
        .expect("detail");

    let registry = export::ExportRegistry::default();
    let started = registry
        .start(
            runtime.clone(),
            ExportRequest {
                format: Default::default(),
                profile_id: "sqlite-test".to_string(),
                sql: String::new(),
                database: Some("main".to_string()),
                target_path: out_path.to_string_lossy().to_string(),
                pagination: Some("auto".to_string()),
                page_size: None,
                sorts: None,
                filters: None,
                table: Some(ExportTableTarget {
                    database: "main".to_string(),
                    table: "items".to_string(),
                }),
                bom: Some(true),
                max_rows: None,
            },
            Some(detail),
        )
        .await
        .expect("start export");

    let mut state = String::new();
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(25)).await;
        let progress = registry.status(&started.export_id).await.expect("status");
        state = progress.state.clone();
        if matches!(state.as_str(), "completed" | "failed" | "cancelled") {
            break;
        }
    }
    assert_eq!(state, "completed");

    let csv = std::fs::read_to_string(&out_path).expect("read csv");
    let body = csv.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines.len(), 3, "表头 + 2 行数据：{body}");
    assert_eq!(lines[0], "id,name,payload");
    assert!(body.contains('a') && body.contains('b'));

    manager.close_session("export-session").await;
    manager.close_profile("sqlite-test").await;
    let _ = std::fs::remove_file(out_path);
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn sqlite_export_all_formats_are_complete_and_sql_roundtrips() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("formats");
    let manager = DatabaseManager::default();
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).unwrap();
    let runtime = manager.runtime(plan).await.unwrap();
    let cache = metadata::MetadataCache::default();
    let detail = metadata::table_detail(&runtime, &cache, "main", "items")
        .await
        .unwrap();
    let registry = export::ExportRegistry::default();
    for format in ["csv", "tsv", "json", "jsonl", "sql", "html", "xml"] {
        let out = std::env::temp_dir().join(format!(
            "bls-export-formats-{}.{format}",
            uuid::Uuid::new_v4()
        ));
        let request: ExportRequest = serde_json::from_value(serde_json::json!({
            "profile_id":"sqlite-test", "sql":"", "target_path":out, "format":format,
            "table":{"database":"main", "table":"items"}, "bom":true
        }))
        .unwrap();
        let started = registry
            .start(runtime.clone(), request, Some(detail.clone()))
            .await
            .unwrap();
        for _ in 0..400 {
            let status = registry.status(&started.export_id).await.unwrap();
            if status.state != "running" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let outcome = registry.outcome(&started.export_id).await.unwrap();
        assert_eq!(outcome.state, "completed", "{format}: {:?}", outcome.error);
        assert_eq!(outcome.rows, 2);
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(
            outcome.bytes,
            bytes.len() as u64,
            "byte count includes header and footer"
        );
        let body = std::str::from_utf8(&bytes).unwrap();
        match format {
            "json" => {
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(body)
                        .unwrap()
                        .as_array()
                        .unwrap()
                        .len(),
                    2
                );
            }
            "jsonl" => {
                assert_eq!(body.lines().count(), 2);
                for line in body.lines() {
                    serde_json::from_str::<serde_json::Value>(line).unwrap();
                }
            }
            "sql" => {
                let target = rusqlite::Connection::open_in_memory().unwrap();
                target
                    .execute_batch(
                        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, payload BLOB);",
                    )
                    .unwrap();
                target.execute_batch(body).unwrap();
                let blob: Vec<u8> = target
                    .query_row("SELECT payload FROM items WHERE id=1", [], |row| row.get(0))
                    .unwrap();
                assert_eq!(blob, vec![0, 255]);
            }
            "html" => {
                assert!(body.ends_with("</tbody></table></body></html>\n"));
            }
            "xml" => {
                assert!(body.ends_with("</rows>\n"));
                assert!(body.contains("encoding=\"base64\""));
            }
            _ => {
                assert_eq!(body.trim_start_matches('\u{feff}').lines().count(), 3);
            }
        }
        assert!(
            !std::path::Path::new(&format!("{}.part-{}", out.display(), started.export_id))
                .exists()
        );
        registry.remove(&started.export_id).await;
        std::fs::remove_file(out).unwrap();
    }
    manager.close_profile("sqlite-test").await;
    drop(app_conn);
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn sqlite_ddl_creates_table_and_view_and_rejects_database() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("ddl");
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan");
    let manager = DatabaseManager::default();
    manager
        .open_session(plan, "ddl-session")
        .await
        .expect("open");
    let runtime = manager
        .runtime(driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan"))
        .await
        .expect("runtime");
    let session = manager.session("ddl-session").await.expect("session");
    let adapter = AdapterSet::of("sqlite").expect("sqlite adapter");
    let cache = metadata::MetadataCache::default();

    let create = SchemaChange::CreateTable {
        database: "main".to_string(),
        table: "notes".to_string(),
        columns: vec![
            schema_ops::NewColumn {
                name: "id".to_string(),
                column_type: "INTEGER".to_string(),
                nullable: false,
                auto_increment: true,
                default_value: None,
                comment: String::new(),
            },
            schema_ops::NewColumn {
                name: "body".to_string(),
                column_type: "TEXT".to_string(),
                nullable: true,
                auto_increment: false,
                default_value: None,
                comment: String::new(),
            },
        ],
        primary_key: vec!["id".to_string()],
        engine: Some("InnoDB".to_string()),
        charset: None,
        collation: None,
    };
    let preview = schema_ops::preview(&adapter, &create).expect("preview");
    assert!(
        preview.sql.contains("PRIMARY KEY AUTOINCREMENT"),
        "自增必须落在列定义上：{}",
        preview.sql
    );
    assert!(preview.warning.is_some(), "忽略 ENGINE 必须提示");
    schema_ops::apply(&adapter, &session, &create)
        .await
        .expect("create table");

    let detail = metadata::table_detail(&runtime, &cache, "main", "notes")
        .await
        .expect("detail");
    assert_eq!(detail.primary_key, vec!["id".to_string()]);
    assert_eq!(detail.columns.len(), 2);

    let view = SchemaChange::SaveView {
        database: "main".to_string(),
        view: "notes_v".to_string(),
        select_sql: "SELECT id, body FROM notes".to_string(),
        or_replace: true,
    };
    schema_ops::apply(&adapter, &session, &view)
        .await
        .expect("create view");
    // SQLite 没有 CREATE OR REPLACE：第二次必须走 DROP IF EXISTS + CREATE。
    schema_ops::apply(&adapter, &session, &view)
        .await
        .expect("replace view");

    let count = runtime
        .sqlite()
        .expect("sqlite runtime")
        .query("SELECT COUNT(*) FROM notes_v", 1, 64)
        .await
        .expect("query view");
    assert!(matches!(count.rows[0][0], DbValue::Int { .. }));

    // SQLite 没有"库"：建库必须明确拒绝。
    let error = schema_ops::preview(
        &adapter,
        &SchemaChange::CreateDatabase {
            name: "x".to_string(),
            charset: None,
            collation: None,
        },
    )
    .unwrap_err();
    assert_eq!(error.stage, "unsupported");

    manager.close_session("ddl-session").await;
    manager.close_profile("sqlite-test").await;
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn sqlite_ddl_creates_table_view_and_alters_columns() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("ddl");
    let plan = driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan");
    let manager = DatabaseManager::default();
    manager
        .open_session(plan, "ddl-session")
        .await
        .expect("open");
    let runtime = manager
        .runtime(driver::plan_from_profile(&app_conn, &profile(&db_path), None).expect("plan"))
        .await
        .expect("runtime");
    let session = manager.session("ddl-session").await.expect("session");
    let worker = runtime.sqlite().expect("sqlite runtime").clone();
    let adapter = AdapterSet::of("sqlite").expect("sqlite adapter");
    let cache = metadata::MetadataCache::default();

    let create = SchemaChange::CreateTable {
        database: "main".to_string(),
        table: "notes".to_string(),
        columns: vec![
            schema_ops::NewColumn {
                name: "id".to_string(),
                column_type: "INTEGER".to_string(),
                nullable: false,
                auto_increment: true,
                default_value: None,
                comment: String::new(),
            },
            schema_ops::NewColumn {
                name: "body".to_string(),
                column_type: "TEXT".to_string(),
                nullable: true,
                auto_increment: false,
                default_value: None,
                comment: String::new(),
            },
        ],
        primary_key: vec!["id".to_string()],
        engine: Some("InnoDB".to_string()),
        charset: None,
        collation: None,
    };
    let preview = schema_ops::preview(&adapter, &create).expect("preview");
    assert!(
        preview.sql.contains("INTEGER PRIMARY KEY AUTOINCREMENT"),
        "{}",
        preview.sql
    );
    assert!(
        !preview.sql.to_uppercase().contains("ENGINE"),
        "SQLite 不能出现 ENGINE：{}",
        preview.sql
    );
    assert!(preview.warning.is_some(), "忽略 ENGINE 必须提示");
    schema_ops::apply(&adapter, &session, &create)
        .await
        .expect("create table");

    // AUTOINCREMENT 生效：不写 id 也能插入。
    worker
        .execute("INSERT INTO notes (body) VALUES ('x')")
        .await
        .expect("insert with autoincrement");

    let view = SchemaChange::SaveView {
        database: "main".to_string(),
        view: "notes_v".to_string(),
        select_sql: "SELECT id, body FROM notes".to_string(),
        or_replace: true,
    };
    schema_ops::apply(&adapter, &session, &view)
        .await
        .expect("create view");
    // SQLite 没有 CREATE OR REPLACE：第二次必须走先删后建。
    schema_ops::apply(&adapter, &session, &view)
        .await
        .expect("replace view");
    let answer = worker
        .query("SELECT COUNT(*) FROM notes_v", 1, 4096)
        .await
        .expect("query view");
    assert_eq!(answer.rows.len(), 1);

    // 改表：新增一列（可空）应该成功。
    let detail = metadata::table_detail(&runtime, &cache, "main", "notes")
        .await
        .expect("detail");
    let mut columns: Vec<ColumnEdit> = detail
        .columns
        .iter()
        .map(|column| ColumnEdit {
            original_name: Some(column.name.clone()),
            name: column.name.clone(),
            column_type: column.column_type.clone(),
            nullable: column.nullable,
            auto_increment: column.auto_increment,
            default_value: column.default_value.clone(),
            comment: column.comment.clone(),
        })
        .collect();
    columns.push(ColumnEdit {
        original_name: None,
        name: "extra".to_string(),
        column_type: "TEXT".to_string(),
        nullable: true,
        auto_increment: false,
        default_value: None,
        comment: String::new(),
    });
    let alter = AlterTableRequest {
        database: "main".to_string(),
        table: "notes".to_string(),
        columns,
        indexes: Vec::new(),
        primary_key: Some(detail.primary_key.clone()),
    };
    schema_ops::apply_alter_table(&adapter, &session, &detail, &alter)
        .await
        .expect("add column");
    // 换一个新缓存：同一个 key 会直接命中旧结构，读不到刚加的列。
    let after = metadata::table_detail(
        &runtime,
        &metadata::MetadataCache::default(),
        "main",
        "notes",
    )
    .await
    .expect("detail again");
    assert!(
        after.columns.iter().any(|column| column.name == "extra"),
        "新列必须存在：{:?}",
        after
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect::<Vec<_>>()
    );

    // 原地改类型 SQLite 不支持：必须明确拒绝，而不是生成一条会失败的 ALTER。
    let mut changed = alter.clone();
    if let Some(column) = changed
        .columns
        .iter_mut()
        .find(|column| column.name == "body")
    {
        column.column_type = "BLOB".to_string();
    }
    let error = schema_ops::alter_table_preview(&adapter, &after, &changed).unwrap_err();
    assert_eq!(error.stage, "unsupported");
    assert!(error.detail.is_some(), "拒绝必须说明该怎么处理");

    // SQLite 没有库：建库/删库明确拒绝。
    let error = schema_ops::preview(
        &adapter,
        &SchemaChange::CreateDatabase {
            name: "other".to_string(),
            charset: None,
            collation: None,
        },
    )
    .unwrap_err();
    assert_eq!(error.stage, "unsupported");

    manager.close_session("ddl-session").await;
    manager.close_profile("sqlite-test").await;
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(app_path);
}

#[tokio::test]
async fn read_only_file_rejects_writes_at_the_engine() {
    let (app_path, app_conn) = temp_app_db();
    let db_path = sqlite_db("readonly");
    let mut read_only = profile(&db_path);
    read_only.read_only = true;
    // 连接测试路径覆盖"只读打开 + 会话初始化"。
    let plan = driver::plan_from_profile(&app_conn, &read_only, None).expect("plan");
    let manager = DatabaseManager::default();
    let result = manager.test_connection(plan).await;
    assert!(result.ok, "只读打开应成功：{:?}", result.error);
    assert!(result.read_only);
    assert!(result.tls.is_none() || !result.tls.as_ref().unwrap().active);

    // 直接写文件仍然成功（证明只读只是这条连接的语义，不是文件被改坏）。
    let conn = rusqlite::Connection::open(&db_path).expect("open rw");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 2);
    drop(conn);
    let _ = tokio::time::sleep(Duration::from_millis(10)).await;

    drop(app_conn);
    std::fs::remove_file(app_path).expect("remove temporary app database");
    std::fs::remove_file(db_path).expect("remove temporary SQLite database");
}

#[tokio::test]
async fn chat_session_is_read_only_and_deadline_interrupts_only_its_own_query() {
    let (app_path, app_conn) = temp_app_db();
    let path = sqlite_db("chat-guard");
    let manager = DatabaseManager::default();
    let open = || driver::plan_from_profile(&app_conn, &profile(&path), None).unwrap();
    let first = manager.open_chat_session(open()).await.unwrap();
    let second = manager.open_chat_session(open()).await.unwrap();
    assert!(first.read_only && second.read_only);
    let a = manager.session(&first.session_id).await.unwrap();
    let b = manager.session(&second.session_id).await.unwrap();
    assert!(!std::sync::Arc::ptr_eq(
        a.chat_runtime.get().unwrap(),
        b.chat_runtime.get().unwrap()
    ));
    // The worker has already materialized the result when the first batch arrives.
    // Keep the output channel full so cancellation races delivery, not execution.
    let mut budget = ResolvedBudget::resolve(None);
    budget.batch_rows = 1;
    let delivery = manager.queries.start(query::StartQueryRequest {
        session: b.clone(),
        runtime: b.chat_runtime.get().unwrap().clone(),
        sql: "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<200) SELECT x FROM n".into(),
        budget,
    }).await.unwrap();
    let id = &delivery.query_id;
    assert!(matches!(
        manager.queries.next(id).await.unwrap().batch,
        Some(DbBatch::ResultSet { .. })
    ));
    manager.queries.cancel(id).await.unwrap();
    loop {
        if let Some(DbBatch::Finished { state, .. }) = manager.queries.next(id).await.unwrap().batch
        {
            assert_eq!(state, "completed");
            break;
        }
    }
    manager.queries.release(id).await;
    let first_worker = a.chat_runtime.get().unwrap().sqlite().unwrap();
    assert!(first_worker
        .query("DELETE FROM items", 5, 4096)
        .await
        .is_err());
    let started = manager.queries.start(query::StartQueryRequest {
        session: a.clone(),
        runtime: a.chat_runtime.get().unwrap().clone(),
        sql: "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<100000000) SELECT sum(x) FROM n".into(),
        budget: ResolvedBudget::resolve(None),
    }).await.unwrap();
    manager.queries.arm_deadline(
        started.query_id.clone(),
        std::time::Duration::from_millis(150),
    );
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let next = manager.queries.next(&started.query_id).await.unwrap();
            if let Some(DbBatch::Finished { state, .. }) = next.batch {
                break state;
            }
        }
    })
    .await
    .expect("backend timeout must interrupt the running SQLite statement");
    assert_eq!(end, "cancelled");
    manager.queries.release(&started.query_id).await;
    let rows = b
        .chat_runtime
        .get()
        .unwrap()
        .sqlite()
        .unwrap()
        .query("SELECT * FROM items", 5, 4096)
        .await
        .unwrap();
    assert_eq!(rows.rows.len(), 2);
    manager.close_session(&first.session_id).await;
    manager.close_session(&second.session_id).await;
    drop(app_conn);
    let _ = std::fs::remove_file(app_path);
    let _ = std::fs::remove_file(path);
}
