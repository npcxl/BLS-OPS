//! 真实 MySQL 集成测试（不是 mock）。
//!
//! 默认连接 `127.0.0.1:33306`（`bls-mysql-test` 容器），可用
//! `BLS_TEST_MYSQL_HOST` / `BLS_TEST_MYSQL_PORT` / `BLS_TEST_MYSQL_PASSWORD`
//! 覆盖。数据库不可达时**跳过**（打印原因），而不是用假数据通过。
//!
//! 覆盖：直连认证、类型协议、多结果集、keyset/OFFSET 分页、服务端取消、
//! 事务修改与冲突、CSV 导出。

use std::sync::Arc;
use std::time::Duration;

use mysql_async::prelude::Queryable;
use ops_workbench_lib::database::{
    adapter::AdapterSet, driver, export::ExportRegistry, manager::DatabaseManager, metadata,
    model::*, mutate, profiles, query, runtime::ProfileRuntime, schema_ops, session::SessionEntry,
    table, table_ops, tunnel::TunnelRegistry,
};

fn env(key: &str, fallback: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| fallback.to_string())
}

fn profile() -> DatabaseProfile {
    let now = chrono::Utc::now().timestamp_millis();
    DatabaseProfile {
        id: "test-profile".to_string(),
        name: "integration".to_string(),
        engine: "mysql".to_string(),
        host: env("BLS_TEST_MYSQL_HOST", "127.0.0.1"),
        port: env("BLS_TEST_MYSQL_PORT", "33306").parse().unwrap_or(33306),
        username: env("BLS_TEST_MYSQL_USER", "root"),
        // 测试库由 setup_schema 创建；连接阶段不能预选一个还不存在的库。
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
        engine_options: Default::default(),
    }
}

fn password() -> String {
    env("BLS_TEST_MYSQL_PASSWORD", "bls_test_pw")
}

/// 临时 AppDb（真实 SQLite 文件），返回路径与连接。
fn temp_app_db() -> (std::path::PathBuf, rusqlite::Connection) {
    let path = std::env::temp_dir().join(format!("bls-db-test-{}.sqlite3", uuid::Uuid::new_v4()));
    let app = ops_workbench_lib::db::AppDb::new(path.clone());
    app.init().expect("init sqlite");
    let conn = app.open().expect("open sqlite");
    (path, conn)
}

/// 这套测试共用 `ops_test` 库里的同一批表，**必须串行执行**：
/// CI 用 `cargo test --all-targets -- --test-threads=1`，本地并行跑会互相
/// TRUNCATE/删除而随机失败。这里不做进程内加锁——那只会掩盖"夹具共享"的事实。
async fn setup_schema(endpoint_opts: mysql_async::Opts) -> bool {
    let mut conn = match driver::connect_once(endpoint_opts, Duration::from_secs(10)).await {
        Ok(conn) => conn,
        Err(error) => {
            // CI 设置 REQUIRED=1：数据库不可达必须红，不允许 skip 成假绿。
            if std::env::var("BLS_TEST_MYSQL_REQUIRED").as_deref() == Ok("1") {
                panic!("required MySQL integration test cannot connect: {error}");
            }
            eprintln!("skip MySQL integration test: cannot connect for schema: {error}");
            return false;
        }
    };

    conn.query_drop(
        r#"
        CREATE DATABASE IF NOT EXISTS ops_test CHARACTER SET utf8mb4;
        USE ops_test;
        DROP TABLE IF EXISTS types_demo;
        CREATE TABLE types_demo (
            id BIGINT UNSIGNED PRIMARY KEY AUTO_INCREMENT,
            big_signed BIGINT,
            big_unsigned BIGINT UNSIGNED,
            amount DECIMAL(30,10),
            ratio DOUBLE,
            name VARCHAR(100),
            note LONGTEXT,
            payload JSON,
            blob_col BLOB,
            created_at DATETIME(6),
            d DATE,
            t TIME(6),
            flag BIT(8),
            empty_str VARCHAR(20),
            nullable VARCHAR(20),
            duplicate_a INT,
            duplicate_b INT
        ) ENGINE=InnoDB;

        DROP TABLE IF EXISTS no_pk;
        CREATE TABLE no_pk (a INT, b VARCHAR(20)) ENGINE=InnoDB;

        DROP TABLE IF EXISTS composite_pk;
        CREATE TABLE composite_pk (
            tenant INT NOT NULL,
            seq INT NOT NULL,
            label VARCHAR(30),
            PRIMARY KEY (tenant, seq)
        ) ENGINE=InnoDB;
        TRUNCATE TABLE composite_pk;
        "#,
    )
    .await
    .expect("schema");

    let long_note = "长文本".repeat(40_000); // 约 120 KB（UTF-8）
    conn.exec_drop(
        r#"
        INSERT INTO types_demo
            (big_signed, big_unsigned, amount, ratio, name, note, payload, blob_col,
             created_at, d, t, flag, empty_str, nullable, duplicate_a, duplicate_b)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, b'10101010', '', NULL, 7, 9)
        "#,
        (
            -9_223_372_036_854_775_807i64,
            18_446_744_073_709_551_615u64,
            "12345678901234567890.1234567890",
            1.25f64,
            "类型测试",
            long_note,
            r#"{"a":1,"b":["x","y"]}"#,
            vec![0u8, 1, 2, 255],
            "2024-02-29 12:34:56.123456",
            "1000-01-01",
            "838:59:59.000000",
        ),
    )
    .await
    .expect("insert types");

    // 20 万行用「数字笛卡尔积」生成，而不是 MySQL 8 的
    // `cte_max_recursion_depth` + 递归 CTE：那个会话变量 MariaDB 没有，
    // 夹具会在这里把 MariaDB 一起挡在门外（测的就不再是产品差异了）。
    conn.query_drop(
        r#"
        DROP TABLE IF EXISTS big_table;
        CREATE TABLE big_table (id BIGINT PRIMARY KEY, v INT) ENGINE=InnoDB;
        INSERT INTO big_table (id, v)
        SELECT n, n MOD 97 FROM (
            SELECT a.d + b.d * 10 + c.d * 100 + d.d * 1000 + e.d * 10000 + f.d * 100000 + 1 AS n
            FROM (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
                  UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6
                  UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) a
            CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
                  UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6
                  UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) b
            CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
                  UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6
                  UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) c
            CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
                  UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6
                  UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) d
            CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
                  UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6
                  UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) e
            CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
                  UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6
                  UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9) f
        ) seq
        WHERE seq.n <= 200000;
        "#,
    )
    .await
    .expect("big table");
    true
}

async fn runtime_for(conn: &rusqlite::Connection) -> (Arc<ProfileRuntime>, Arc<SessionEntry>) {
    let profile = profile();
    let plan = driver::plan_from_profile(conn, &profile, Some(&password())).expect("plan");
    let runtime = Arc::new(
        ProfileRuntime::connect(&TunnelRegistry::default(), plan)
            .await
            .expect("runtime"),
    );
    let opts = driver::build_opts(&runtime.endpoint, false).expect("opts");
    let mut session_conn = driver::connect_once(opts, Duration::from_secs(10))
        .await
        .expect("session conn");
    driver::apply_session_settings(
        &mut session_conn,
        false,
        &ops_workbench_lib::database::capability::MYSQL_STANDARD_PROFILE,
    )
    .await
    .expect("session settings");
    let tls = driver::read_tls_status(&mut session_conn).await;
    let session = Arc::new(SessionEntry::new(
        "test-session".to_string(),
        profile.id.clone(),
        1,
        session_conn,
        None,
        tls,
        false,
        false,
    ));
    (runtime, session)
}

async fn drain(registry: &query::QueryRegistry, query_id: &str) -> Vec<DbBatch> {
    let mut batches = Vec::new();
    // 终态可能**先于**最后一条 `Finished` 批次被观察到（`next()` 等批次超时后
    // 只回状态）。因此"没有批次 + 终态"不能立刻 break，否则会漏掉 `Finished`，
    // 调用方拿到的终态是空的——这个竞态在 MariaDB 上必现概率明显更高。
    let mut idle_after_terminal = 0usize;
    for _ in 0..10_000 {
        let response = registry.next(query_id).await.expect("next batch");
        match response.batch {
            Some(batch) => {
                idle_after_terminal = 0;
                let finished = matches!(batch, DbBatch::Finished { .. });
                batches.push(batch);
                if finished {
                    break;
                }
            }
            None if matches!(
                response.state.as_str(),
                "completed" | "cancelled" | "failed" | "outcome_unknown"
            ) =>
            {
                idle_after_terminal += 1;
                if idle_after_terminal >= 5 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            None => {}
        }
    }
    batches
}

/// 握手探测：连接失败时的诊断靠它读服务器问候包，必须能对真实服务器工作。
#[tokio::test]
async fn greeting_probe_reads_the_real_server() {
    let profile = profile();
    let greeting =
        match driver::probe_greeting(&profile.host, profile.port, Duration::from_secs(5)).await {
            Ok(greeting) => greeting,
            Err(reason) => {
                eprintln!("skip greeting probe: {reason}");
                return;
            }
        };
    assert_eq!(greeting.protocol_version, 10);
    assert!(
        !greeting.server_version.is_empty(),
        "必须读出服务器版本，实际得到 {greeting:?}"
    );
    assert!(
        greeting
            .auth_plugin
            .as_deref()
            .is_some_and(|plugin| plugin.contains("password") || plugin.contains("auth")),
        "必须读出认证插件名，实际得到 {greeting:?}"
    );
    // 不硬性要求 TLS：只把事实打出来，排查时对照用。
    eprintln!(
        "[greeting] {} (ssl={} plugin={:?})",
        greeting.server_version, greeting.ssl_supported, greeting.auth_plugin
    );
}

#[tokio::test]
async fn mysql_types_multi_result_and_cancel() {
    let (path, conn) = temp_app_db();
    let profile = profile();
    let plan = match driver::plan_from_profile(&conn, &profile, Some(&password())) {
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
    let opts = driver::build_opts(&endpoint, false).expect("opts");
    if !setup_schema(opts).await {
        return;
    }

    let (runtime, session) = runtime_for(&conn).await;
    let queries = query::QueryRegistry::default();

    // -- 类型 + 重复列名 + 多结果集 --------------------------------------
    let started = queries
        .start(query::StartQueryRequest {
            session: session.clone(),
            runtime: runtime.clone(),
            sql: "SELECT * FROM ops_test.types_demo; SELECT duplicate_a AS id, duplicate_b AS id FROM ops_test.types_demo;"
                .to_string(),
            budget: ResolvedBudget::resolve(None),
        })
        .await
        .expect("start");
    let batches = drain(&queries, &started.query_id).await;

    let result_sets: Vec<&DbBatch> = batches
        .iter()
        .filter(|batch| matches!(batch, DbBatch::ResultSet { .. }))
        .collect();
    assert_eq!(result_sets.len(), 2, "两个结果集必须分别上报");

    let first_columns = match result_sets[0] {
        DbBatch::ResultSet { columns, .. } => columns.clone(),
        _ => unreachable!(),
    };
    let rows: Vec<Vec<DbValue>> = batches
        .iter()
        .filter_map(|batch| match batch {
            DbBatch::Rows { rows, .. } => Some(rows.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!rows.is_empty(), "应有数据行");
    let row = &rows[0];

    // 无符号大整数不丢精度
    assert_eq!(
        row[2],
        DbValue::Int {
            value: "18446744073709551615".to_string(),
            unsigned: true
        }
    );
    // DECIMAL 是精确字符串
    assert_eq!(
        row[3],
        DbValue::Decimal {
            value: "12345678901234567890.1234567890".to_string()
        }
    );
    // NULL 与空串严格区分
    assert_eq!(row[14], DbValue::Null);
    assert!(matches!(&row[13], DbValue::Text { value, .. } if value.is_empty()));
    // JSON / BLOB / BIT 有明确类型
    //
    // JSON 按**列声明**判断，不是按产品名猜：MySQL 8 有原生 JSON 类型
    // （映射成 `DbValue::Json`）；MariaDB 的 JSON 只是 `LONGTEXT` 加
    // `json_valid` 约束、列 charset 仍是 binary，驱动只能看到 `Binary`/`Text`。
    // 两种都是产品的真实行为，不能拿一边的标准否定另一边。
    let json_column = first_columns[7].type_name.to_ascii_lowercase();
    if json_column.contains("json") {
        assert!(
            matches!(row[7], DbValue::Json { .. }),
            "JSON 列应返回 Json：{:?}",
            row[7]
        );
    } else {
        assert!(
            matches!(
                &row[7],
                DbValue::Binary {
                    truncated: false,
                    ..
                }
            ) || matches!(&row[7], DbValue::Text { value, .. } if value.contains("\"a\"")),
            "MariaDB 的 JSON 列应以文本/二进制原样返回：{:?}",
            row[7]
        );
    }
    assert!(matches!(row[8], DbValue::Binary { .. }));
    assert!(matches!(row[12], DbValue::Bit { .. }));
    // 长文本在结果里被截断，但真实字节数保留
    match &row[6] {
        DbValue::Text {
            bytes, truncated, ..
        } => {
            assert!(*truncated);
            assert!(*bytes > 64 * 1024);
        }
        other => panic!("长文本类型错误: {other:?}"),
    }
    assert_eq!(first_columns.len(), 17);

    // 重复列名：按序号区分，两个都保留
    let duplicate_columns = match result_sets[1] {
        DbBatch::ResultSet { columns, .. } => columns.clone(),
        _ => unreachable!(),
    };
    assert_eq!(duplicate_columns.len(), 2);
    assert_eq!(duplicate_columns[0].name, "id");
    assert_eq!(duplicate_columns[1].name, "id");
    let duplicate_rows: Vec<Vec<DbValue>> = batches
        .iter()
        .skip_while(|batch| !matches!(batch, DbBatch::ResultSet { index, .. } if *index == 1))
        .filter_map(|batch| match batch {
            DbBatch::Rows { rows, .. } => Some(rows.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(matches!(duplicate_rows[0][0], DbValue::Int { .. }));
    assert!(matches!(duplicate_rows[0][1], DbValue::Int { .. }));

    let _ = queries.release(&started.query_id).await;
    assert_eq!(queries.active_count().await, 0);
    assert_eq!(session.state().await, "ready");

    // 正常完成/释放循环：不能泄漏任务，也不能把连接状态弄坏。
    for _ in 0..20 {
        let quick = queries
            .start(query::StartQueryRequest {
                session: session.clone(),
                runtime: runtime.clone(),
                sql: "SELECT 1".to_string(),
                budget: ResolvedBudget::resolve(None),
            })
            .await
            .expect("quick start");
        let batches = drain(&queries, &quick.query_id).await;
        assert!(
            batches.iter().any(
                |batch| matches!(batch, DbBatch::Finished { state, .. } if state == "completed")
            ),
            "quick query must complete"
        );
        let _ = queries.release(&quick.query_id).await;
        assert_eq!(queries.active_count().await, 0, "release leaked a task");
        assert_eq!(session.state().await, "ready", "session state leaked");
    }

    // -- 服务端取消 ------------------------------------------------------
    let slow = queries
        .start(query::StartQueryRequest {
            session: session.clone(),
            runtime: runtime.clone(),
            sql: "SELECT SLEEP(20) AS slept".to_string(),
            budget: ResolvedBudget::resolve(None),
        })
        .await
        .expect("slow start");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let cancel_state = queries.cancel(&slow.query_id).await.expect("cancel");
    assert_eq!(cancel_state, "cancelling");
    let slow_batches = drain(&queries, &slow.query_id).await;
    let final_state = slow_batches
        .iter()
        .find_map(|batch| match batch {
            DbBatch::Finished { state, .. } => Some(state.clone()),
            _ => None,
        })
        .unwrap_or_default();
    assert!(
        final_state == "cancelled" || final_state == "outcome_unknown",
        "取消必须有明确终态，收到 {final_state:?}（批次 {} 条，会话状态 {}）",
        slow_batches.len(),
        session.state().await
    );
    let _ = queries.release(&slow.query_id).await;
    assert_eq!(
        queries.active_count().await,
        0,
        "release must remove the task from the registry"
    );
    assert_eq!(
        session.state().await,
        "lost",
        "cancelled query must not leave a reusable unknown-state connection"
    );

    runtime.close().await;
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn mysql_paging_mutation_and_export() {
    let (path, conn) = temp_app_db();
    let profile = profile();
    let plan = match driver::plan_from_profile(&conn, &profile, Some(&password())) {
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
    let detail = metadata::table_detail(&runtime, &cache, "ops_test", "composite_pk")
        .await
        .expect("detail");
    assert_eq!(
        detail.reliable_key.as_deref(),
        Some(["tenant".to_string(), "seq".to_string()].as_slice())
    );

    // 复合主键 keyset：插入 100 行，按 (tenant, seq) 翻页
    {
        let mut setup = driver::connect_once(
            driver::build_opts(&runtime.endpoint, false).expect("opts"),
            Duration::from_secs(10),
        )
        .await
        .expect("setup conn");
        setup
            .query_drop(
                r#"
                INSERT INTO ops_test.composite_pk (tenant, seq, label)
                SELECT (n-1) DIV 10, (n-1) MOD 10, CONCAT('row-', n) FROM (
                    SELECT a.d + b.d * 10 + 1 AS n
                    FROM (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) a
                    CROSS JOIN (SELECT 0 AS d UNION ALL SELECT 1 UNION ALL SELECT 2
                          UNION ALL SELECT 3 UNION ALL SELECT 4 UNION ALL SELECT 5
                          UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8
                          UNION ALL SELECT 9) b
                ) seq
                "#,
            )
            .await
            .expect("insert composite");
        let _ = tokio::time::timeout(Duration::from_secs(2), setup.disconnect()).await;
    }

    let page1 = table::browse(
        &runtime,
        &detail,
        &BrowseRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "composite_pk".to_string(),
            page_size: Some(20),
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
    assert_eq!(page1.pagination, "keyset");
    assert_eq!(page1.rows.len(), 20);
    let cursor = page1.next_cursor.clone().expect("cursor");

    let page2 = table::browse(
        &runtime,
        &detail,
        &BrowseRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "composite_pk".to_string(),
            page_size: Some(20),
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
    assert_eq!(page2.rows.len(), 20);
    assert_ne!(page1.rows[0], page2.rows[0]);

    // 无可靠键 + 非唯一排序 → OFFSET，并给出警告
    let types_detail = metadata::table_detail(&runtime, &cache, "ops_test", "no_pk")
        .await
        .expect("no_pk detail");
    assert!(types_detail.reliable_key.is_none());
    let offset_page = table::browse(
        &runtime,
        &types_detail,
        &BrowseRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "no_pk".to_string(),
            page_size: Some(10),
            offset: Some(0),
            after: None,
            sorts: Some(vec![BrowseSort {
                column: "a".to_string(),
                direction: "desc".to_string(),
            }]),
            filters: None,
            pagination: Some("auto".to_string()),
            exact_count: Some(false),
        },
        &ResolvedBudget::resolve(None),
    )
    .await
    .expect("offset page");
    assert_eq!(offset_page.pagination, "offset");
    assert!(offset_page.warning.is_some());

    // -- 修改：事务 + 冲突 ----------------------------------------------
    let types_detail = metadata::table_detail(&runtime, &cache, "ops_test", "types_demo")
        .await
        .expect("types detail");
    let (result, _info) = mutate::apply(
        &runtime,
        &session,
        &types_detail,
        &MutationRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "types_demo".to_string(),
            rows: vec![RowMutation {
                kind: "update".to_string(),
                key: Some(vec![AssignValue::Value {
                    value: "1".to_string(),
                }]),
                values: vec![ColumnAssignment {
                    column: "name".to_string(),
                    value: AssignValue::Value {
                        value: "已修改".to_string(),
                    },
                }],
                expected: Some(vec![ColumnAssignment {
                    column: "name".to_string(),
                    value: AssignValue::Value {
                        value: "类型测试".to_string(),
                    },
                }]),
            }],
            allow_non_transactional: None,
        },
    )
    .await
    .expect("mutate");
    assert_eq!(result.state, "committed");
    assert_eq!(result.committed_rows, 1);

    // 同一个期望值再用一次 → 0 行 → 冲突并回滚
    let (conflict, _info) = mutate::apply(
        &runtime,
        &session,
        &types_detail,
        &MutationRequest {
            session_id: session.session_id.clone(),
            database: "ops_test".to_string(),
            table: "types_demo".to_string(),
            rows: vec![RowMutation {
                kind: "update".to_string(),
                key: Some(vec![AssignValue::Value {
                    value: "1".to_string(),
                }]),
                values: vec![ColumnAssignment {
                    column: "name".to_string(),
                    value: AssignValue::Value {
                        value: "第二次".to_string(),
                    },
                }],
                expected: Some(vec![ColumnAssignment {
                    column: "name".to_string(),
                    value: AssignValue::Value {
                        value: "类型测试".to_string(),
                    },
                }]),
            }],
            allow_non_transactional: None,
        },
    )
    .await
    .expect("conflict");
    assert_eq!(conflict.state, "rolled_back");
    assert!(conflict
        .outcomes
        .iter()
        .any(|outcome| outcome.status == "conflict"));

    // -- 导出 ------------------------------------------------------------
    let exports = ExportRegistry::default();
    let target = std::env::temp_dir().join(format!("bls-export-{}.csv", uuid::Uuid::new_v4()));
    let started = exports
        .start(
            runtime.clone(),
            ExportRequest {
                format: Default::default(),
                profile_id: profile.id.clone(),
                sql: "SELECT id, name, note FROM ops_test.types_demo".to_string(),
                database: Some("ops_test".to_string()),
                target_path: target.to_string_lossy().to_string(),
                pagination: None,
                page_size: None,
                sorts: None,
                filters: None,
                table: None,
                bom: Some(true),
                max_rows: None,
            },
            None,
        )
        .await
        .expect("export start");

    let mut outcome = None;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let status = exports.status(&started.export_id).await.expect("status");
        if ["completed", "cancelled", "failed"].contains(&status.state.as_str()) {
            outcome = Some(exports.outcome(&started.export_id).await.expect("outcome"));
            break;
        }
    }
    let outcome = outcome.expect("export did not finish");
    assert_eq!(outcome.state, "completed", "{:?}", outcome.error);
    let content = std::fs::read_to_string(&target).expect("read export");
    assert!(content.starts_with('\u{feff}'));
    assert!(content.contains("id,name,note"));
    assert!(content.contains("已修改"));
    let _ = std::fs::remove_file(&target);

    runtime.close().await;
    let _ = std::fs::remove_file(path);
}

/// TLS 验证必须是"真的在验证"：
/// * 自签 CA 不在系统/内置根里 → verify_ca 无自定义 CA 时必须失败；
/// * 提供 CA 后 verify_ca 必须成功，且 `Ssl_cipher` 非空；
/// * verify_identity 在 127.0.0.1 上必须失败（证书 SAN 不是这个地址）。
///
/// 这三条合起来证明我们没有"连不上就关闭验证"。
include!("database_mysql/tls_and_runtime.rs");
