#[tokio::test]
async fn mysql_tls_verification_is_real() {
    let (path, conn) = temp_app_db();
    let ca_path = env("BLS_TEST_MYSQL_CA", "target/test-mysql-ca.pem");
    if !std::path::Path::new(&ca_path).is_file() {
        eprintln!("skip TLS: CA 文件不存在（{ca_path}）");
        let _ = std::fs::remove_file(path);
        return;
    }

    let base = profile();
    let plan = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let endpoint = match driver::resolve_plan(&TunnelRegistry::default(), plan).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            eprintln!("skip: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    if !setup_schema(driver::build_opts(&endpoint, false).expect("opts")).await {
        return;
    }

    async fn try_connect(
        conn: &rusqlite::Connection,
        profile: &DatabaseProfile,
    ) -> Result<mysql_async::Conn, DbErrorInfo> {
        let plan = driver::plan_from_profile(conn, profile, Some("bls_test_pw")).expect("plan");
        let endpoint = driver::resolve_plan(&TunnelRegistry::default(), plan)
            .await
            .expect("endpoint");
        let opts = driver::build_opts(&endpoint, false).expect("opts");
        driver::connect_once(opts, Duration::from_secs(10)).await
    }

    let mut without_ca = base.clone();
    without_ca.tls_mode = "verify_ca".to_string();
    without_ca.tls_ca_path = None;
    let error = try_connect(&conn, &without_ca)
        .await
        .expect_err("自签 CA 不应被默认信任");
    assert_eq!(error.stage, "tls", "应为 TLS 阶段错误，实际 {error:?}");

    let mut with_ca = base.clone();
    with_ca.tls_mode = "verify_identity".to_string();
    with_ca.tls_ca_path = Some(ca_path.clone());
    // 证书 SAN 含 IP:127.0.0.1，默认用数据库 host 作为验证名 → 必须成功。
    let mut tls_conn = match try_connect(&conn, &with_ca).await {
        Ok(conn) => conn,
        Err(error) => panic!("自定义 CA 应成功，实际：{error:?}"),
    };
    let status = driver::read_tls_status(&mut tls_conn).await;
    assert!(status.active, "TLS 必须真的启用");
    assert!(status.cipher.is_some());
    let _ = tokio::time::timeout(Duration::from_secs(2), tls_conn.disconnect()).await;

    // 明确填一个证书里不存在的名字 → 必须失败（证明名称校验没被关闭）。
    let mut wrong_name = base.clone();
    wrong_name.tls_mode = "verify_identity".to_string();
    wrong_name.tls_ca_path = Some(ca_path.clone());
    wrong_name.tls_server_name = Some("wrong.example".to_string());
    let error = try_connect(&conn, &wrong_name)
        .await
        .expect_err("验证名与证书不匹配时必须失败");
    assert_eq!(error.stage, "tls", "域名验证必须真实生效，实际 {error:?}");

    // SSH 隧道场景：连 127.0.0.1，但用证书里的 DNS 名验证。
    let mut tunnel_like = base.clone();
    tunnel_like.tls_mode = "verify_ca".to_string();
    tunnel_like.tls_ca_path = Some(ca_path);
    tunnel_like.tls_server_name = Some("localhost".to_string());
    let mut conn = try_connect(&conn, &tunnel_like)
        .await
        .expect("TLS 验证名称应独立于连接地址");
    let status = driver::read_tls_status(&mut conn).await;
    assert!(status.active);
    let _ = tokio::time::timeout(Duration::from_secs(2), conn.disconnect()).await;

    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn mysql_million_rows_keyset_stays_bounded() {
    let (path, conn) = temp_app_db();
    let base = profile();
    let plan = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let endpoint = match driver::resolve_plan(&TunnelRegistry::default(), plan).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            eprintln!("skip: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    if !setup_schema(driver::build_opts(&endpoint, false).expect("opts")).await {
        return;
    }

    let (runtime, session) = runtime_for(&conn).await;
    let cache = metadata::MetadataCache::default();

    // 补到 1,000,000 行（setup_schema 已建 200,000 行）。
    {
        let opts = driver::build_opts(&runtime.endpoint, false).expect("opts");
        let mut setup = driver::connect_once(opts, Duration::from_secs(10))
            .await
            .expect("setup conn");
        let insert_started = std::time::Instant::now();
        setup
            .query_drop(
                r#"
                INSERT INTO ops_test.big_table (id, v)
                SELECT n, n MOD 97 FROM (
                    SELECT a.d + b.d * 10 + c.d * 100 + d.d * 1000 + e.d * 10000
                           + f.d * 100000 + 1 AS n
                    FROM (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) a
                    CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) b
                    CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) c
                    CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) d
                    CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) e
                    CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) f
                ) seq
                WHERE seq.n > 200000
                "#,
            )
            .await
            .expect("insert million");
        eprintln!(
            "[perf] inserted 800k rows in {}ms",
            insert_started.elapsed().as_millis()
        );
        let _ = tokio::time::timeout(Duration::from_secs(2), setup.disconnect()).await;
    }

    let detail = metadata::table_detail(&runtime, &cache, "ops_test", "big_table")
        .await
        .expect("detail");
    assert_eq!(
        detail.reliable_key.as_deref(),
        Some(["id".to_string()].as_slice())
    );

    let count_started = std::time::Instant::now();
    let counted = table::browse(
        &runtime,
        &detail,
        &BrowseRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "big_table".to_string(),
            page_size: Some(1),
            offset: Some(0),
            after: None,
            sorts: None,
            filters: None,
            pagination: Some("offset".to_string()),
            exact_count: Some(true),
        },
        &ResolvedBudget::resolve(None),
    )
    .await
    .expect("count");
    eprintln!(
        "[perf] exact COUNT(*) = {:?} in {}ms",
        counted.exact_rows,
        count_started.elapsed().as_millis()
    );
    assert_eq!(counted.exact_rows, Some(1_000_000));

    // 只取一页：返回行数必须等于 page_size，而不是把百万行读进内存。
    let started = std::time::Instant::now();
    let page1 = table::browse(
        &runtime,
        &detail,
        &BrowseRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "big_table".to_string(),
            page_size: Some(200),
            offset: Some(0),
            after: None,
            sorts: None,
            filters: None,
            pagination: Some("auto".to_string()),
            exact_count: Some(false),
        },
        &ResolvedBudget::resolve(None),
    )
    .await
    .expect("page1");
    eprintln!(
        "[perf] big_table page1 rows={} elapsed={}ms",
        page1.rows.len(),
        started.elapsed().as_millis()
    );
    assert_eq!(page1.rows.len(), 200);
    assert_eq!(page1.pagination, "keyset");

    let cursor = page1.next_cursor.clone().expect("cursor");
    let started = std::time::Instant::now();
    let page2 = table::browse(
        &runtime,
        &detail,
        &BrowseRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "big_table".to_string(),
            page_size: Some(200),
            offset: Some(0),
            after: Some(cursor),
            sorts: None,
            filters: None,
            pagination: Some("keyset".to_string()),
            exact_count: Some(false),
        },
        &ResolvedBudget::resolve(None),
    )
    .await
    .expect("page2");
    eprintln!(
        "[perf] big_table page2 rows={} elapsed={}ms",
        page2.rows.len(),
        started.elapsed().as_millis()
    );
    assert_eq!(page2.rows.len(), 200);
    assert_ne!(page1.rows[0][0], page2.rows[0][0]);

    runtime.close().await;
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn profile_roundtrip_and_history() {
    let (path, conn) = temp_app_db();
    let profile = profile();
    let saved = profiles::save_profile(&conn, &profile, None).expect("save");
    assert!(!saved.has_password);
    let loaded = profiles::get_profile(&conn, &saved.id)
        .expect("load")
        .expect("exists");
    assert_eq!(loaded.host, profile.host);

    let entry = profiles::record_history_request(
        &conn,
        &profiles::HistoryWrite {
            profile_id: saved.id.clone(),
            session_id: None,
            sql: "SELECT 1".to_string(),
            succeeded: true,
            rows: 1,
            elapsed_ms: 3,
            error: None,
        },
    )
    .expect("history");
    assert_eq!(entry.sql, "SELECT 1");
    let list = profiles::list_history(&conn, &saved.id).expect("list");
    assert_eq!(list.len(), 1);
    profiles::clear_history(&conn, Some(&saved.id)).expect("clear");
    assert!(profiles::list_history(&conn, &saved.id).unwrap().is_empty());

    profiles::delete_profile(&conn, &saved.id).expect("delete");
    assert!(profiles::get_profile(&conn, &saved.id).unwrap().is_none());
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn mysql_table_operations_are_real() {
    let (path, conn) = temp_app_db();
    let base = profile();
    let plan = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip table ops: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let endpoint = match driver::resolve_plan(&TunnelRegistry::default(), plan).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            eprintln!("skip table ops: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let mut admin = match driver::connect_once(
        driver::build_opts(&endpoint, false).expect("opts"),
        Duration::from_secs(10),
    )
    .await
    {
        Ok(conn) => conn,
        Err(error) => {
            if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() == Ok("1") {
                panic!("required table ops test cannot connect: {error}");
            }
            eprintln!("skip table ops: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    admin
        .query_drop("CREATE DATABASE IF NOT EXISTS ops_test CHARACTER SET utf8mb4")
        .await
        .expect("database");
    admin
        .query_drop("DROP TABLE IF EXISTS ops_test.object_ops_demo")
        .await
        .expect("drop old demo");
    admin
        .query_drop(
            "CREATE TABLE ops_test.object_ops_demo (id INT PRIMARY KEY, note VARCHAR(40)) ENGINE=InnoDB",
        )
        .await
        .expect("create demo");
    admin
        .exec_drop(
            "INSERT INTO ops_test.object_ops_demo (id, note) VALUES (1, 'one'), (2, 'two')",
            (),
        )
        .await
        .expect("seed demo");

    let (runtime, session) = runtime_for(&conn).await;
    let cache = metadata::MetadataCache::default();
    let detail = metadata::table_detail(&runtime, &cache, "ops_test", "object_ops_demo")
        .await
        .expect("detail");
    let rename = table_ops::TableOperationRequest {
        kind: table_ops::TableOperationKind::Rename,
        database: "ops_test".to_string(),
        table: "object_ops_demo".to_string(),
        new_name: Some("object_ops_renamed".to_string()),
    };
    table_ops::apply(&AdapterSet::mysql(), &session, &detail, &rename)
        .await
        .expect("rename");
    cache.invalidate(None).await;
    let renamed = metadata::table_detail(&runtime, &cache, "ops_test", "object_ops_renamed")
        .await
        .expect("renamed detail");
    assert_eq!(renamed.table, "object_ops_renamed");

    let copy = table_ops::TableOperationRequest {
        kind: table_ops::TableOperationKind::CopyData,
        database: "ops_test".to_string(),
        table: "object_ops_renamed".to_string(),
        new_name: Some("object_ops_copy".to_string()),
    };
    table_ops::apply(&AdapterSet::mysql(), &session, &renamed, &copy)
        .await
        .expect("copy");
    let copied: Option<u64> = admin
        .query_first("SELECT COUNT(*) FROM ops_test.object_ops_copy")
        .await
        .expect("count copy");
    assert_eq!(copied, Some(2));

    let truncate = table_ops::TableOperationRequest {
        kind: table_ops::TableOperationKind::Truncate,
        database: "ops_test".to_string(),
        table: "object_ops_copy".to_string(),
        new_name: None,
    };
    let copied_detail = metadata::table_detail(&runtime, &cache, "ops_test", "object_ops_copy")
        .await
        .expect("copy detail");
    table_ops::apply(&AdapterSet::mysql(), &session, &copied_detail, &truncate)
        .await
        .expect("truncate");
    let empty: Option<u64> = admin
        .query_first("SELECT COUNT(*) FROM ops_test.object_ops_copy")
        .await
        .expect("count truncated");
    assert_eq!(empty, Some(0));

    let drop_copy = table_ops::TableOperationRequest {
        kind: table_ops::TableOperationKind::Drop,
        database: "ops_test".to_string(),
        table: "object_ops_copy".to_string(),
        new_name: None,
    };
    table_ops::apply(&AdapterSet::mysql(), &session, &copied_detail, &drop_copy)
        .await
        .expect("drop copy");
    let drop_renamed = table_ops::TableOperationRequest {
        kind: table_ops::TableOperationKind::Drop,
        database: "ops_test".to_string(),
        table: "object_ops_renamed".to_string(),
        new_name: None,
    };
    table_ops::apply(&AdapterSet::mysql(), &session, &renamed, &drop_renamed)
        .await
        .expect("drop renamed");

    let _ = tokio::time::timeout(Duration::from_secs(2), admin.disconnect()).await;
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn mysql_schema_operations_are_real() {
    let (path, conn) = temp_app_db();
    let base = profile();
    let plan = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip schema ops: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let endpoint = match driver::resolve_plan(&TunnelRegistry::default(), plan).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            eprintln!("skip schema ops: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let mut admin = match driver::connect_once(
        driver::build_opts(&endpoint, false).expect("opts"),
        Duration::from_secs(10),
    )
    .await
    {
        Ok(conn) => conn,
        Err(error) => {
            if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() == Ok("1") {
                panic!("required schema ops test cannot connect: {error}");
            }
            eprintln!("skip schema ops: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let db_name = "ops_schema_ops";
    let _ = admin
        .query_drop(format!("DROP DATABASE IF EXISTS `{db_name}`"))
        .await;

    let (runtime, session) = runtime_for(&conn).await;
    schema_ops::apply(
        &AdapterSet::mysql(),
        &session,
        &schema_ops::SchemaChange::CreateDatabase {
            name: db_name.to_string(),
            charset: Some("utf8mb4".to_string()),
            collation: None,
        },
    )
    .await
    .expect("create database");

    schema_ops::apply(
        &AdapterSet::mysql(),
        &session,
        &schema_ops::SchemaChange::CreateTable {
            database: db_name.to_string(),
            table: "items".to_string(),
            columns: vec![
                schema_ops::NewColumn {
                    name: "id".to_string(),
                    column_type: "BIGINT".to_string(),
                    nullable: false,
                    auto_increment: true,
                    default_value: None,
                    comment: String::new(),
                },
                schema_ops::NewColumn {
                    name: "name".to_string(),
                    column_type: "VARCHAR(64)".to_string(),
                    nullable: false,
                    auto_increment: false,
                    default_value: None,
                    comment: String::new(),
                },
            ],
            primary_key: vec!["id".to_string()],
            engine: Some("InnoDB".to_string()),
            charset: Some("utf8mb4".to_string()),
            collation: None,
        },
    )
    .await
    .expect("create table");

    let cache = metadata::MetadataCache::default();
    let detail = metadata::table_detail(&runtime, &cache, db_name, "items")
        .await
        .expect("table detail");
    let alter = schema_ops::AlterTableRequest {
        database: db_name.to_string(),
        table: "items".to_string(),
        columns: vec![
            schema_ops::ColumnEdit {
                original_name: Some("id".to_string()),
                name: "item_id".to_string(),
                column_type: "BIGINT".to_string(),
                nullable: false,
                auto_increment: true,
                default_value: None,
                comment: String::new(),
            },
            schema_ops::ColumnEdit {
                original_name: Some("name".to_string()),
                name: "name".to_string(),
                column_type: "VARCHAR(128)".to_string(),
                nullable: false,
                auto_increment: false,
                default_value: None,
                comment: "renamed type".to_string(),
            },
        ],
        indexes: vec![schema_ops::IndexEdit {
            original_name: None,
            name: "idx_item_name".to_string(),
            columns: vec!["name".to_string()],
            unique: false,
        }],
        primary_key: None,
    };
    schema_ops::apply_alter_table(&AdapterSet::mysql(), &session, &detail, &alter)
        .await
        .expect("alter table");
    let type_len: Option<u64> = admin
        .query_first(format!(
            "SELECT CHARACTER_MAXIMUM_LENGTH FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = '{db_name}' AND TABLE_NAME = 'items' AND COLUMN_NAME = 'name'"
        ))
        .await
        .expect("column length");
    assert_eq!(type_len, Some(128));
    let renamed: Option<u64> = admin
        .query_first(format!(
            "SELECT COUNT(*) FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = '{db_name}' AND TABLE_NAME = 'items' AND COLUMN_NAME = 'item_id'"
        ))
        .await
        .expect("renamed column");
    assert_eq!(renamed, Some(1));
    let index: Option<u64> = admin
        .query_first(format!(
            "SELECT COUNT(*) FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = '{db_name}' AND TABLE_NAME = 'items' AND INDEX_NAME = 'idx_item_name'"
        ))
        .await
        .expect("new index");
    assert_eq!(index, Some(1));

    schema_ops::apply(
        &AdapterSet::mysql(),
        &session,
        &schema_ops::SchemaChange::SaveView {
            database: db_name.to_string(),
            view: "item_names".to_string(),
            select_sql: "SELECT item_id, name FROM items".to_string(),
            or_replace: false,
        },
    )
    .await
    .expect("create view");
    let count: Option<u64> = admin
        .query_first(format!("SELECT COUNT(*) FROM `{db_name}`.`item_names`"))
        .await
        .expect("query view");
    assert_eq!(count, Some(0));

    // USE 成功、CREATE VIEW 失败：必须返回部分执行详情，不能报告成功。
    let partial = schema_ops::apply(
        &AdapterSet::mysql(),
        &session,
        &schema_ops::SchemaChange::SaveView {
            database: db_name.to_string(),
            view: "broken_view".to_string(),
            select_sql: "SELECT * FROM missing_table".to_string(),
            or_replace: false,
        },
    )
    .await
    .expect_err("broken view must fail");
    assert!(
        partial
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("前 1 条")),
        "partial DDL detail missing: {partial:?}"
    );

    schema_ops::apply(
        &AdapterSet::mysql(),
        &session,
        &schema_ops::SchemaChange::DropView {
            database: db_name.to_string(),
            view: "item_names".to_string(),
        },
    )
    .await
    .expect("drop view");
    schema_ops::apply(
        &AdapterSet::mysql(),
        &session,
        &schema_ops::SchemaChange::DropDatabase {
            name: db_name.to_string(),
        },
    )
    .await
    .expect("drop database");

    let exists: Option<u64> = admin
        .query_first(format!(
            "SELECT COUNT(*) FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = '{db_name}'"
        ))
        .await
        .expect("check database");
    assert_eq!(exists, Some(0));
    let _ = tokio::time::timeout(Duration::from_secs(2), admin.disconnect()).await;
    let _ = std::fs::remove_file(path);
    let _ = runtime;
}

#[tokio::test]
async fn mysql_manager_session_creation_is_serialized() {
    let (path, conn) = temp_app_db();
    let base = profile();
    let plan_a = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip manager session race: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let plan_b = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip manager session race: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let manager = DatabaseManager::default();
    let (first, second) = tokio::join!(
        manager.open_session(plan_a, "race-session"),
        manager.open_session(plan_b, "race-session"),
    );
    if first.is_err() && second.is_err() {
        let error = format!(
            "first={:?} second={:?}",
            first.as_ref().err(),
            second.as_ref().err()
        );
        let _ = manager.close_profile(&base.id).await;
        let _ = std::fs::remove_file(path);
        if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() == Ok("1") {
            panic!("required manager session race cannot connect: {error}");
        }
        eprintln!("skip manager session race: {error}");
        return;
    }
    assert_eq!(
        manager.sessions.count_for_profile(&base.id).await,
        1,
        "concurrent open_session must leave exactly one registered session"
    );

    manager.close_session("race-session").await;
    assert_eq!(
        manager.sessions.count_for_profile(&base.id).await,
        0,
        "close_session must remove the raced session"
    );
    manager.close_profile(&base.id).await;
    let _ = std::fs::remove_file(path);
}

/// 不改业务表：仅关闭本测试自己的连接，验证注册表不再伪报在线。
#[tokio::test]
async fn mysql_connection_health_and_explicit_reconnect() {
    let (path, db) = temp_app_db();
    let mut base = profile();
    base.id = format!("health-{}", uuid::Uuid::new_v4());
    let make_plan =
        || driver::plan_from_profile(&db, &base, Some(&password())).expect("health plan");
    let manager = DatabaseManager::default();
    let info = match manager.open_session(make_plan(), "health-session").await {
        Ok(info) => info,
        Err(error) => {
            drop(db);
            let _ = std::fs::remove_file(path);
            if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() == Ok("1") {
                panic!("required connection health test cannot connect: {error}");
            }
            eprintln!("skip connection health: {error}");
            return;
        }
    };
    assert!(manager.profile_status(&base.id).await.connected);
    let runtime = manager.runtime(make_plan()).await.expect("runtime");
    let mut killer = driver::connect_once(
        driver::build_opts(&runtime.endpoint, false).expect("opts"),
        Duration::from_secs(5),
    )
    .await
    .expect("test control connection");
    killer
        .query_drop(format!(
            "KILL CONNECTION {}",
            info.connection.numeric.expect("MySQL id")
        ))
        .await
        .expect("close only this test's session");
    let lost = manager
        .session("health-session")
        .await
        .expect("session")
        .refresh_info()
        .await;
    assert_eq!(lost.state, "lost");
    assert_eq!(
        lost.transaction,
        ops_workbench_lib::database::protocol::TransactionState::Unknown
    );
    // 池还活着不代表被 KILL 的 SQL 会话复活。
    assert!(manager.profile_status(&base.id).await.connected);
    assert_eq!(
        manager
            .session("health-session")
            .await
            .unwrap()
            .info()
            .await
            .state,
        "lost"
    );
    runtime.close().await;
    assert!(
        !manager.profile_status(&base.id).await.connected,
        "a registered but closed runtime must not be reported connected"
    );
    manager.close_profile(&base.id).await;
    let fresh = manager
        .open_session(make_plan(), "health-session-new")
        .await
        .expect("explicit reconnect");
    assert_eq!(fresh.state, "ready");
    assert_ne!(fresh.generation, info.generation);
    let session = manager.session("health-session-new").await.unwrap();
    let mut conn = session.acquire_conn().await.expect("new connection");
    let one: Option<u8> = conn
        .query_first("SELECT 1")
        .await
        .expect("real query after reconnect");
    assert_eq!(one, Some(1));
    session.release_conn(conn, true).await;
    manager.close_profile(&base.id).await;
    killer.disconnect().await.ok();
    drop(db);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn mysql_ddl_disconnect_is_reported_unknown() {
    let (path, conn) = temp_app_db();
    let base = profile();
    let plan = match driver::plan_from_profile(&conn, &base, Some(&password())) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("skip ddl disconnect: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let endpoint = match driver::resolve_plan(&TunnelRegistry::default(), plan).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            eprintln!("skip ddl disconnect: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    let mut admin = match driver::connect_once(
        driver::build_opts(&endpoint, false).expect("opts"),
        Duration::from_secs(10),
    )
    .await
    {
        Ok(conn) => conn,
        Err(error) => {
            if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() == Ok("1") {
                panic!("required ddl disconnect cannot connect: {error}");
            }
            eprintln!("skip ddl disconnect: {error}");
            let _ = std::fs::remove_file(path);
            return;
        }
    };
    admin
        .query_drop("DROP DATABASE IF EXISTS ops_ddl_kill")
        .await
        .expect("clean");
    admin
        .query_drop("CREATE DATABASE ops_ddl_kill")
        .await
        .expect("database");
    admin
        .query_drop("CREATE TABLE ops_ddl_kill.t (id INT PRIMARY KEY) ENGINE=InnoDB")
        .await
        .expect("table");
    admin
        .query_drop("LOCK TABLES ops_ddl_kill.t WRITE")
        .await
        .expect("lock");

    let (runtime, session) = runtime_for(&conn).await;
    let thread_id = session
        .cancel
        .mysql_thread_id()
        .expect("MySQL 会话必须有 thread id");
    let session_for_ddl = session.clone();
    let task = tokio::spawn(async move {
        schema_ops::apply(
            &AdapterSet::mysql(),
            &session_for_ddl,
            &schema_ops::SchemaChange::DropDatabase {
                name: "ops_ddl_kill".to_string(),
            },
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    admin
        .query_drop(format!("KILL CONNECTION {thread_id}"))
        .await
        .expect("kill ddl connection");
    let error = task.await.expect("join").expect_err("killed DDL must fail");
    assert_eq!(
        error.stage, "outcome_unknown",
        "unexpected error: {error:?}"
    );
    assert_eq!(session.state().await, "lost");

    let _ = admin.query_drop("UNLOCK TABLES").await;
    let _ = admin
        .query_drop("DROP DATABASE IF EXISTS ops_ddl_kill")
        .await;
    let _ = tokio::time::timeout(Duration::from_secs(2), admin.disconnect()).await;
    runtime.close().await;
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn chat_mysql_preview_keeps_the_same_read_only_session() {
    if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() != Ok("1") {
        eprintln!("skip: requires the isolated MySQL integration server");
        return;
    }
    let (path, conn) = temp_app_db();
    let plan = driver::plan_from_profile(&conn, &profile(), Some(&password())).unwrap();
    let manager = DatabaseManager::default();
    let opened = manager.open_chat_session(plan).await.unwrap();
    let session = manager.session(&opened.session_id).await.unwrap();
    assert!(session.read_only_enforced);
    for count in [49, 50, 51, 1] {
        let mut budget = ResolvedBudget::resolve(None);
        budget.max_rows = 50;
        budget.max_bytes = 65536;
        let preview = manager
            .queries
            .start(query::StartQueryRequest {
                session: session.clone(),
                runtime: session.chat_runtime.get().unwrap().clone(),
                sql: vec!["SELECT 1"; count].join(" UNION ALL "),
                budget,
            })
            .await
            .unwrap();
        let batches = drain(&manager.queries, &preview.query_id).await;
        assert!(
            batches.iter().any(
                |b| matches!(b, DbBatch::Finished { state, truncated, rows, .. }
            if state == "completed" && *truncated == (count > 50) && *rows == count.min(50) as u64)
            ),
            "preview {count}: {batches:?}"
        );
        manager.queries.release(&preview.query_id).await;
        let current = session.refresh_info().await;
        assert_eq!(current.state, "ready");
        assert_eq!(current.connection.numeric, opened.connection.numeric);
    }
    manager.close_session(&opened.session_id).await;
    drop(conn);
    let _ = std::fs::remove_file(path);
}
