use super::*;

/// 新建连接列表里只能有真实驱动：没驱动的引擎必须 Hidden（旧配置仍可编辑）。
#[test]
fn only_implemented_engines_are_listed() {
    for engine in all() {
        if engine.is_listed() {
            assert!(
                engine.is_implemented(),
                "{} 没有驱动却出现在新建列表",
                engine.id
            );
        }
    }
    for id in ["mysql", "mariadb", "postgres", "sqlite", "redis"] {
        let engine = find(id).expect("registered");
        assert!(engine.is_implemented(), "{id} 应已实现");
        assert!(engine.is_listed(), "{id} 有驱动但不在新建列表");
    }
    // 明确不做的引擎：注册与旧配置保留，但不再出现在新建入口。
    for id in [
        "cockroach",
        "aurora_pg",
        "sqlserver",
        "oracle",
        "mongodb",
        "clickhouse",
    ] {
        let engine = find(id).expect("registered");
        assert!(!engine.is_implemented(), "{id} 不能宣称已实现");
        assert!(!engine.is_listed(), "{id} 没有驱动，不能出现在新建列表");
        assert!(
            engine
                .hidden_reason()
                .is_some_and(|reason| !reason.is_empty()),
            "{id} 隐藏必须给原因"
        );
    }
}

#[test]
fn mysql_compatible_default_ports_follow_the_product() {
    // 不能所有 MySQL 协议产品都用 3306：TiDB 4000、OceanBase 2881、
    // Doris/StarRocks 的 MySQL 入口 9030、Aurora 3306。
    for (id, port) in [
        ("mysql", 3306),
        ("mariadb", 3306),
        ("tidb", 4000),
        ("oceanbase_mysql", 2881),
        ("doris", 9030),
        ("starrocks", 9030),
        ("aurora_mysql", 3306),
    ] {
        let engine = find(id).unwrap_or_else(|| panic!("{id} 未注册"));
        assert_eq!(engine.default_port, Some(port), "{id} 默认端口");
    }
}

#[test]
fn olap_products_do_not_claim_transactions_or_server_read_only() {
    for id in ["doris", "starrocks"] {
        let engine = find(id).expect("registered");
        assert_eq!(engine.implementation, Implementation::Implemented, "{id}");
        assert!(
            !engine.capabilities.transaction.is_available(),
            "{id} 没有跨语句事务，不能声明支持"
        );
        assert!(
            engine.capabilities.read_only_enforcement.reason().is_some(),
            "{id} 的只读只在客户端拦截，必须给出原因"
        );
        assert_eq!(
            engine.verified[0].level,
            VerifiedLevel::DriverOnly,
            "{id} 没有实机验证，不能写成 Connect 以上"
        );
        assert!(
            engine.capabilities.table_edit.reason().is_some(),
            "{id} 的行编辑范围必须写明"
        );
    }
    assert!(find("tidb")
        .unwrap()
        .capabilities
        .transaction
        .is_available());
    assert_eq!(
        find("tidb").unwrap().verified[0].level,
        VerifiedLevel::DriverOnly
    );
}

#[test]
fn mysql_product_profiles_are_per_product() {
    assert_eq!(
        mysql_product("doris").expect("doris").read_only,
        super::super::capability::ReadOnlyMode::ClientOnly
    );
    assert!(matches!(
        mysql_product("starrocks").expect("starrocks").cancel,
        super::super::capability::CancelMode::Unsupported { .. }
    ));
    assert!(mysql_product("tidb")
        .expect("tidb")
        .system_databases
        .contains(&"metrics_schema"));
    assert!(mysql_product("oceanbase_mysql")
        .expect("oceanbase")
        .system_databases
        .contains(&"oceanbase"));
    assert!(mysql_product("postgres").is_none());
}

#[test]
fn registry_ids_are_unique_and_stable() {
    let mut ids: Vec<&str> = all().iter().map(|engine| engine.id).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "引擎 id 必须唯一");
    assert!(ids.contains(&"mysql"));
    assert!(ids.contains(&"mariadb"));
    assert!(ids.contains(&"redis"));
    assert!(ids.contains(&"sqlite"));
}

#[test]
fn only_real_drivers_are_marked_implemented() {
    for id in [
        "mysql",
        "mariadb",
        "redis",
        "sqlite",
        "postgres",
        "tidb",
        "oceanbase_mysql",
        "aurora_mysql",
        "doris",
        "starrocks",
    ] {
        assert!(is_supported(id), "{id} 应有真实驱动");
    }
    for id in [
        "cockroach",
        "aurora_pg",
        "sqlserver",
        "oracle",
        "mongodb",
        "clickhouse",
    ] {
        let engine = find(id).expect("engine registered");
        assert!(!engine.is_implemented(), "{id} 不能宣称已实现");
        assert!(
            !engine.capabilities.query.is_available(),
            "{id} 未接入驱动前不能允许执行 SQL"
        );
    }
}

#[test]
fn sqlite_is_a_file_engine_without_network_fields() {
    let sqlite = find("sqlite").expect("sqlite registered");
    assert!(sqlite.is_local_file());
    assert!(!sqlite.fields.host);
    assert!(!sqlite.fields.port);
    assert!(!sqlite.fields.username);
    assert!(!sqlite.fields.tls);
    assert!(!sqlite.fields.ssh_tunnel);
    assert_eq!(sqlite.requirements.endpoint, EndpointRequirement::FilePath);
    assert!(sqlite.allows_option("path"));
}

#[test]
fn mongo_accepts_uri_instead_of_host() {
    let mongo = find("mongodb").expect("mongodb registered");
    assert_eq!(mongo.requirements.endpoint, EndpointRequirement::UriOrHost);
    assert!(mongo.allows_option("uri"));
    assert!(mongo.fields.uri);
}

#[test]
fn oracle_is_config_only_and_says_so() {
    let oracle = find("oracle").expect("oracle registered");
    assert!(!oracle.is_implemented());
    assert!(oracle.capabilities.query.reason().is_some());
    assert!(oracle.hidden_reason().is_some(), "Oracle 不在新建列表里");
}

/// 新建连接列表 = 主力产品，且**每一个都有真实驱动**。
///
/// 这条断言挡住两种回归：把没驱动的产品放回列表（点了必失败），
/// 以及把有驱动的产品误标成隐藏。
#[test]
fn new_connection_list_only_contains_implemented_products() {
    let ids: Vec<&str> = listed().iter().map(|engine| engine.id).collect();
    assert_eq!(
        ids,
        vec!["mysql", "mariadb", "postgres", "sqlite", "redis"],
        "新建连接的一级入口"
    );
    for engine in listed() {
        assert!(
            engine.is_implemented(),
            "{} 出现在新建列表却没有驱动",
            engine.id
        );
    }
}

/// 隐藏 ≠ 删除：产品身份、配置校验与（有驱动时的）能力都要保留。
#[test]
fn hidden_engines_keep_identity_and_configuration() {
    for (id, product) in [
        ("tidb", "TiDB"),
        ("oceanbase_mysql", "OceanBase（MySQL 模式）"),
        ("doris", "Apache Doris"),
        ("starrocks", "StarRocks"),
        ("aurora_mysql", "Amazon Aurora MySQL"),
        ("aurora_pg", "Amazon Aurora PostgreSQL"),
        ("cockroach", "CockroachDB"),
        ("sqlserver", "SQL Server"),
        ("mongodb", "MongoDB"),
        ("oracle", "Oracle"),
        ("clickhouse", "ClickHouse"),
    ] {
        let engine = find(id).unwrap_or_else(|| panic!("{id} 必须仍在注册表里"));
        assert!(!engine.is_listed(), "{id} 不应出现在新建连接列表");
        assert_eq!(engine.product, product, "{id} 的产品名不能被改写");
        assert!(
            engine
                .hidden_reason()
                .is_some_and(|reason| !reason.is_empty()),
            "{id} 必须说明为什么不在列表里"
        );
    }
    // 有驱动的隐藏产品仍然可用：老配置能连上，能力没有被清空。
    assert!(is_supported("tidb"));
    assert!(find("tidb").unwrap().capabilities.query.is_available());
}

/// 回归：`config_only(sqlite)` 曾把 SQLite 的全部能力覆盖成"尚未适配"。
#[test]
fn sqlite_declares_its_real_capabilities() {
    let sqlite = find("sqlite").expect("sqlite registered");
    assert!(sqlite.is_implemented());
    for cap in [
        &sqlite.capabilities.query,
        &sqlite.capabilities.cancel,
        &sqlite.capabilities.transaction,
        &sqlite.capabilities.table_browse,
        &sqlite.capabilities.keyset_pagination,
        &sqlite.capabilities.table_edit,
        &sqlite.capabilities.schema_edit,
        &sqlite.capabilities.view_edit,
        &sqlite.capabilities.export,
    ] {
        assert!(
            cap.is_available(),
            "SQLite 的这些链路已接入，不能被 config_only 覆盖：{:?}",
            cap
        );
    }
    // 受限范围必须写清楚：建库/删库与"原地改类型"确实不支持。
    let reason = sqlite.capabilities.schema_edit.reason().unwrap_or_default();
    assert!(reason.contains("建库/删库不支持"), "实际：{reason}");
    assert!(reason.contains("重建表"), "实际：{reason}");
}

/// PostgreSQL：执行/浏览/编辑/导出都已接通，但每项都有真实限制。
#[test]
fn postgres_capabilities_are_limited_with_reasons() {
    let postgres = find("postgres").expect("postgres registered");
    for (cap, label) in [
        (&postgres.capabilities.table_edit, "编辑表数据"),
        (&postgres.capabilities.schema_edit, "修改表结构"),
        (&postgres.capabilities.view_edit, "编辑视图"),
        (&postgres.capabilities.export, "导出"),
    ] {
        assert!(cap.is_available(), "PostgreSQL 的{label}已接入");
        assert!(
            cap.reason().is_some_and(|reason| !reason.is_empty()),
            "PostgreSQL 的{label}必须说明限制"
        );
    }
    // 结构和表数据浏览已经接线（metadata::* / table::browse 的 PostgreSQL 分支），
    // 这里放开入口；"有没有实机验证"由 `verified` 单独记录，不混进能力位。
    assert!(postgres.capabilities.query.is_available());
    assert!(postgres.capabilities.table_browse.is_available());
    // 六个集成用例覆盖连接/查询/浏览/编辑/DDL/导出/服务端只读，够 Manage；
    // 没做的改表、自定义 SQL 导出、TLS 必须在 notes 里点名。
    assert_eq!(
        postgres.verified[0].level,
        VerifiedLevel::Manage,
        "实机验证到编辑/DDL/导出/只读后才允许写 Manage"
    );
    assert!(
        postgres.verified[0].notes.contains("未验证"),
        "未验证的部分必须写出来"
    );
    // 自定义 SQL 导出确实没接：SQL 工作区的导出按钮据此禁用。
    assert!(
        !postgres.capabilities.export_sql.is_available(),
        "PostgreSQL 的自定义 SQL 导出未接入，不能开放"
    );
    assert!(
        postgres.capabilities.export_sql.reason().is_some(),
        "禁用的导出必须说明原因"
    );
}

/// 自定义 SQL 导出是**独立链路**：只有走 MySQL 导出池的引擎接了，
/// 其它引擎必须在能力位上禁用并说明原因，不能靠后端报错兜底。
#[test]
fn export_sql_is_only_claimed_where_the_chain_exists() {
    for id in [
        "mysql",
        "mariadb",
        "tidb",
        "oceanbase_mysql",
        "aurora_mysql",
        "doris",
        "starrocks",
    ] {
        let engine = find(id).expect("registered");
        assert!(
            engine.capabilities.export_sql.is_available(),
            "{id} 复用 MySQL 导出池，自定义 SQL 导出应可用"
        );
    }
    for id in ["postgres", "sqlite", "redis"] {
        let engine = find(id).expect("registered");
        let cap = &engine.capabilities.export_sql;
        assert!(
            !cap.is_available(),
            "{id} 的自定义 SQL 导出未接入，不能开放"
        );
        assert!(
            cap.reason().is_some_and(|reason| !reason.is_empty()),
            "{id} 必须说明为什么不能导出"
        );
    }
    // 两个口径不能互相顶替：PG 能按表导出，但不能导出自定义 SQL。
    let postgres = find("postgres").expect("registered");
    assert!(postgres.capabilities.export.is_available());
    assert!(!postgres.capabilities.export_sql.is_available());
}

/// `limited` 的语义是"能用但有边界"，界面会照着它放行。把"还没实现"写成
/// `limited`，用户点下去只会拿到一条失败——这正是本次收敛要修掉的那类错。
#[test]
fn unimplemented_work_is_never_declared_as_limited() {
    // 只拦"未接入"这种结论式措辞；"未实机验证""语法差异"属于真实边界，允许。
    const FORBIDDEN: [&str; 3] = ["未接入", "尚未接入", "没接"];

    for engine in registry() {
        let caps = &engine.capabilities;
        let pairs: [(&str, &Capability); 11] = [
            ("query", &caps.query),
            ("multiple_result_sets", &caps.multiple_result_sets),
            ("cancel", &caps.cancel),
            ("transaction", &caps.transaction),
            ("read_only_enforcement", &caps.read_only_enforcement),
            ("table_browse", &caps.table_browse),
            ("keyset_pagination", &caps.keyset_pagination),
            ("table_edit", &caps.table_edit),
            ("schema_edit", &caps.schema_edit),
            ("view_edit", &caps.view_edit),
            ("export", &caps.export),
        ];
        for (name, cap) in pairs
            .into_iter()
            .chain(std::iter::once(("export_sql", &caps.export_sql)))
        {
            let Capability::Limited { reason } = cap else {
                continue;
            };
            for word in FORBIDDEN {
                assert!(
                    !reason.contains(word),
                    "{} 的 {} 标成 limited，但原因写着「{word}」：{reason}",
                    engine.id,
                    name
                );
            }
        }
    }
}

/// 前端按这套 JSON 结构写类型；键名或枚举值改了必须同步，否则界面会
/// 静默显示"未知"（`engineMeta` 不再回落 MySQL）。
#[test]
fn catalog_json_contract_is_stable() {
    let mysql = serde_json::to_value(find("mysql").expect("mysql")).expect("serialize");
    assert_eq!(mysql["id"], "mysql");
    assert_eq!(mysql["family"], "mysql");
    assert_eq!(mysql["dialect"], "mysql");
    assert_eq!(mysql["transport"], "network");
    assert_eq!(mysql["implementation"], "implemented");
    assert_eq!(mysql["entry"]["state"], "listed");
    assert_eq!(mysql["default_port"], 3306);
    assert_eq!(mysql["fields"]["host"], true);
    assert_eq!(mysql["requirements"]["endpoint"], "host_port");
    assert_eq!(mysql["capabilities"]["query"]["state"], "supported");
    assert_eq!(mysql["dialect_rules"]["identifier_quote"], "backtick");
    assert_eq!(mysql["dialect_rules"]["max_ident_bytes"], 64);
    assert_eq!(mysql["verified"][0]["level"], "manage");

    // 隐藏的引擎会带一句给用户看的原因；前端据此解释"为什么列表里没有"。
    let tidb = serde_json::to_value(find("tidb").expect("tidb")).expect("serialize");
    assert_eq!(tidb["entry"]["state"], "hidden");
    assert!(tidb["entry"]["reason"]
        .as_str()
        .is_some_and(|reason| !reason.is_empty()));

    let sqlite = serde_json::to_value(find("sqlite").expect("sqlite")).expect("serialize");
    assert_eq!(sqlite["transport"], "local_file");
    assert_eq!(sqlite["requirements"]["endpoint"], "file_path");
    assert_eq!(sqlite["options"][0]["key"], "path");
    assert_eq!(sqlite["options"][0]["kind"]["kind"], "path");
    assert_eq!(
        sqlite["capabilities"]["query"]["state"], "supported",
        "SQLite 有真实驱动，不能被写成未实现"
    );
    assert_eq!(sqlite["capabilities"]["table_browse"]["state"], "supported");
    assert_eq!(sqlite["entry"]["state"], "listed");
}

/// 逐项 DDL：同一个 `schema_edit` 之下必须能区分具体操作。
///
/// 回归点：以前菜单只读 `schema_edit` 一个开关，SQLite 的"复制表"跟着
/// 一起亮，点下去必然失败。
#[test]
fn ddl_operations_are_declared_per_action() {
    let mysql = find("mysql").expect("mysql");
    for (name, capability) in [
        ("create_table", &mysql.ddl_operations.create_table),
        ("rename_table", &mysql.ddl_operations.rename_table),
        ("copy_table", &mysql.ddl_operations.copy_table),
        ("truncate_table", &mysql.ddl_operations.truncate_table),
        ("drop_table", &mysql.ddl_operations.drop_table),
        ("alter_columns", &mysql.ddl_operations.alter_columns),
        ("create_view", &mysql.ddl_operations.create_view),
        ("drop_view", &mysql.ddl_operations.drop_view),
    ] {
        assert!(capability.is_available(), "MySQL 的 {name} 已接入");
    }

    let sqlite = find("sqlite").expect("sqlite");
    assert!(sqlite.ddl_operations.rename_table.is_available());
    assert!(!sqlite.ddl_operations.copy_table.is_available());
    assert!(
        sqlite
            .ddl_operations
            .copy_table
            .reason()
            .is_some_and(|reason| reason.contains("CREATE TABLE")),
        "SQLite 的复制表必须说明缺口，而不是笼统的「未支持」"
    );

    let postgres = find("postgres").expect("postgres");
    assert!(postgres.ddl_operations.drop_table.is_available());
    assert!(postgres.ddl_operations.copy_table.is_available());
    assert!(!postgres.ddl_operations.alter_columns.is_available());

    let redis = find("redis").expect("redis");
    assert!(!redis.ddl_operations.create_table.is_available());

    // JSON 契约：前端按 `ddl_operations.<op>.state` 读。
    let value = serde_json::to_value(mysql).expect("serialize");
    assert!(value["ddl_operations"]["copy_table"]["state"].is_string());
    assert!(value["ddl_operations"]["truncate_table"].is_object());
}

#[test]
fn capabilities_never_report_a_bare_false() {
    for engine in all() {
        for cap in [
            &engine.capabilities.query,
            &engine.capabilities.cancel,
            &engine.capabilities.table_edit,
            &engine.capabilities.schema_edit,
            &engine.capabilities.export,
        ] {
            if !cap.is_available() {
                assert!(
                    cap.reason().is_some(),
                    "{} 的禁用能力必须说明原因",
                    engine.id
                );
            }
        }
    }
}
