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
