//! Database handle, schema and migrations.
//!
//! Migrations are keyed off SQLite's `PRAGMA user_version` and every step is
//! idempotent, so an app start is safe to run them on any database, twice.

use anyhow::Result;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// How the SQLite file is opened and upgraded.
#[derive(Debug, Clone)]
pub struct AppDb {
    path: PathBuf,
}

impl AppDb {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open(&self) -> Result<Connection> {
        let conn = Connection::open(&self.path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(conn)
    }

    pub fn init(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = self.open()?;
        // 升级前先复制一份旧库：迁移中途失败时，用户还能拿这份文件退回去。
        // 备份失败不阻止启动（打不开应用比没有备份更糟），但必须留下痕迹。
        if self.path.exists() {
            let version: u32 = conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .unwrap_or(0);
            if version > 0 && version < SCHEMA_VERSION {
                if let Err(error) = crate::backup::backup_before_migration(&self.path, version) {
                    eprintln!("[db] 迁移前自动备份失败：{error}");
                }
            }
        }
        conn.execute_batch(SCHEMA_SQL)?;
        migrate(&conn)?;
        Ok(())
    }

    pub fn now() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
}

/// Current schema version. Bump it whenever `migrate()` gains a new step so an
/// already-created database is upgraded in place instead of silently drifting.
///
/// v19 建 `extreme_tasks`，v20 补索引，v21 / v22 分别加 `kind` 与 `name`，
/// v23 补 `server_id` / `workspace_id`（任务归属），v24 补 `goal` / `risk`
/// （类型按用户目标判断，风险单独记录），v25 补 `outcome_json`（验证结论，
/// 重启后仍能显示「已验证 / 部分完成」），v26 补 `cwd`（恢复执行时的起点目录），
/// v27 补模型能力声明，v28 建 `extreme_workspaces`（对话正文也进数据库），
/// v29 补 `extreme_tasks.changes_json`（文件变更随任务持久化），
/// v30 建 `mcp_servers`（MCP 服务配置与能力缓存），v31/v32 建并补充
/// `extreme_memories`，v33 建 `agent_operations`（写操作的意图、审批、结果与证据）。
/// v34 建 `work_automations`，保存一次性任务、服务器绑定、执行时间与结果。
/// v35 安全值守、事件时间线、邮件发件箱和采集器变更记录；v40 缓存公共免费模型目录。
/// 这个常量还决定 `init()` 要不要在迁移前自动备份旧库 —— 落后于真实迁移步数
/// 时，v18 的库会**跳过**那次备份直接升上来。
pub const SCHEMA_VERSION: u32 = 40;

/// Project and deployment tables (P3-2.2, P3-2.3).
///
/// A macro rather than a plain constant so the same literal can be spliced
/// into `SCHEMA_SQL` (fresh databases) and re-run by `migrate()` (existing
/// ones): both paths must produce exactly the same shape.
macro_rules! p3_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    server_id TEXT NOT NULL,
    repo_url TEXT NOT NULL DEFAULT '',
    branch TEXT NOT NULL DEFAULT 'main',
    deploy_path TEXT NOT NULL,
    commands TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL DEFAULT 'idle',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS deployments (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    project_name TEXT NOT NULL,
    server_id TEXT NOT NULL,
    server_name TEXT NOT NULL,
    status TEXT NOT NULL,
    trigger_source TEXT NOT NULL DEFAULT 'manual',
    branch TEXT NOT NULL DEFAULT '',
    commit_sha TEXT NOT NULL DEFAULT '',
    started_at INTEGER,
    finished_at INTEGER,
    duration_ms INTEGER,
    log TEXT NOT NULL DEFAULT '',
    error_message TEXT,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_deployments_project
    ON deployments (project_id, created_at DESC);
"#
    };
}

/// The P3 tables on their own, for `migrate()`.
pub const P3_SCHEMA_SQL: &str = p3_schema_sql!();

/// 人工复核结论表（P3 用户流程收敛）：用户的"确认项目 / 忽略目录"必须跨扫描
/// 保留，否则每次重扫都要重新处理一遍不确定项。
///
/// 一个 (server_id, path) 只有一条记录，重复复核用 UPSERT 覆盖。
macro_rules! project_reviews_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS project_reviews (
    server_id TEXT NOT NULL,
    path TEXT NOT NULL,
    review TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    project_type TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (server_id, path)
);

CREATE INDEX IF NOT EXISTS idx_project_reviews_server
    ON project_reviews (server_id, review);
"#
    };
}

/// The review table on its own, for `migrate()`.
pub const PROJECT_REVIEWS_SCHEMA_SQL: &str = project_reviews_schema_sql!();

/// 项目扫描快照缓存：每台服务器保留最近一次成功扫描的结果（候选 + 实例 + 能力），
/// 让前端打开"服务器项目"时立即展示，后台再增量复核。整段以 JSON 存储。
macro_rules! project_inventory_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS project_inventory (
    server_id TEXT PRIMARY KEY NOT NULL,
    payload TEXT NOT NULL,
    completed_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
"#
    };
}

/// The inventory cache table on its own, for `migrate()`.
pub const PROJECT_INVENTORY_SCHEMA_SQL: &str = project_inventory_schema_sql!();

/// 已确认项目资产表（修复"已确认项目消失"的核心）。
///
/// 与 `project_reviews`（只存确认/忽略结论）不同，这里**保存完整候选项目快照**，
/// 即使后续扫描没有再次发现该路径，项目也必须继续存在，直到用户主动取消确认
/// 或软删除。`canonical_path` 是统一规范化后的路径，review / candidate /
/// inventory 全部使用它，避免 `/opt/app` 与 `/opt/app/` 被当成两个项目。
///
/// `scan_state` 记录最近一次扫描对该项目的态度：active（本次发现）/ missing
/// （本次未发现，保留快照）/ inaccessible（服务器暂不可访问）/ changed（分类或
/// 关键信息有变化，待复核）。`missing_since` 记录首次未发现的时间。
macro_rules! confirmed_projects_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS confirmed_projects (
    id TEXT PRIMARY KEY NOT NULL,
    server_id TEXT NOT NULL,
    canonical_path TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    project_type TEXT NOT NULL DEFAULT '',
    candidate_payload TEXT NOT NULL,
    scan_state TEXT NOT NULL DEFAULT 'active',
    confirmed_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    missing_since INTEGER,
    deleted_at INTEGER
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_confirmed_projects_server_path
    ON confirmed_projects (server_id, canonical_path);

CREATE INDEX IF NOT EXISTS idx_confirmed_projects_server
    ON confirmed_projects (server_id, deleted_at);
"#
    };
}

/// The confirmed-projects table on its own, for `migrate()`.
pub const CONFIRMED_PROJECTS_SCHEMA_SQL: &str = confirmed_projects_schema_sql!();

/// 人工合并/拆分项目关系表（P3 合同：多模块仓库默认合并 + 用户手动合并/拆分）。
///
/// 每行表示"child_path 被用户**手动并入** parent_path"。唯一键
/// `(server_id, child_path)`：一个子目录只能并入一个父项目；拆分 = 删除行。
/// 后续扫描用该表回填候选的 `merged_into` 标注 —— 人工决定持久化，
/// 重扫不覆盖。路径全部为 canonical 形式。
macro_rules! project_merges_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS project_merges (
    id TEXT PRIMARY KEY NOT NULL,
    server_id TEXT NOT NULL,
    child_path TEXT NOT NULL,
    parent_path TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_project_merges_server_child
    ON project_merges (server_id, child_path);

CREATE INDEX IF NOT EXISTS idx_project_merges_server
    ON project_merges (server_id, parent_path);
"#
    };
}

/// The project-merges table on its own, for `migrate()`.
pub const PROJECT_MERGES_SCHEMA_SQL: &str = project_merges_schema_sql!();

/// P5.0 智能部署中心（v9）：应用 / 环境 / 服务 / 关系 / 容量 / 域名 / 配置 /
/// 密钥引用 / 制品 / 方案图 / 运行 / 版本。
///
/// 三条刻意的取舍：
///
/// * **`runtime_json` 存的是类型化枚举**（`ServiceRuntime`），不是命令字符串；
///   模型里没有任何字段能装下一条自由命令（见 `deployment::validate`）。
/// * **`secret_refs` 没有 value 列**：密钥只会出现在 OS Keyring 或部署期的
///   运行时临时文件里，库里只有引用。
/// * **不引用 `projects` / `deployments`**（P3 那套 `commands_json`）：新模型与
///   旧记录完全解耦，旧表原样保留（legacy）。唯一关联是
///   `service_units.confirmed_project_id` → P3.8 的已确认项目。
///
/// `server_id` 刻意**不加外键**：P3 的 `server_delete` 级联目前只清
/// sessions/history，加了 FK 会让删除服务器直接失败。删除服务器后残留的部署记录
/// 由后续阶段一起并入服务器级联（见 P5.0 报告的"已知缺口"）。
macro_rules! deployment_center_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS deployment_applications (
    id TEXT PRIMARY KEY NOT NULL,
    server_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    application_kind TEXT NOT NULL,
    source_kind TEXT NOT NULL,
    source_ref TEXT NOT NULL DEFAULT '',
    default_branch TEXT NOT NULL DEFAULT '',
    confirmed_project_path TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_deployment_applications_server_name
    ON deployment_applications (server_id, name);

CREATE TABLE IF NOT EXISTS deployment_environments (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    server_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    deploy_root TEXT NOT NULL,
    capacity_profile_id TEXT,
    notes TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_deployment_environments_app_name
    ON deployment_environments (application_id, name);

CREATE TABLE IF NOT EXISTS service_units (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    name TEXT NOT NULL,
    role TEXT NOT NULL,
    service_kind TEXT NOT NULL,
    runtime_json TEXT NOT NULL,
    deploy_path TEXT,
    confirmed_project_id TEXT,
    confirmed_project_path TEXT,
    artifact_id TEXT,
    status TEXT NOT NULL DEFAULT 'incomplete',
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE,
    FOREIGN KEY (environment_id) REFERENCES deployment_environments (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_service_units_env_name
    ON service_units (environment_id, name);

CREATE INDEX IF NOT EXISTS idx_service_units_application
    ON service_units (application_id);

CREATE INDEX IF NOT EXISTS idx_service_units_confirmed_project
    ON service_units (confirmed_project_id);

CREATE TABLE IF NOT EXISTS service_relations (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    from_service_id TEXT NOT NULL,
    to_service_id TEXT NOT NULL,
    relation_kind TEXT NOT NULL,
    required INTEGER NOT NULL DEFAULT 1,
    failure_policy TEXT NOT NULL DEFAULT 'block',
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_service_relations_triple
    ON service_relations (from_service_id, to_service_id, relation_kind);

CREATE INDEX IF NOT EXISTS idx_service_relations_application
    ON service_relations (application_id);

CREATE TABLE IF NOT EXISTS capacity_profiles (
    id TEXT PRIMARY KEY NOT NULL,
    environment_id TEXT NOT NULL,
    expected_dau INTEGER,
    concurrent_users INTEGER,
    peak_qps REAL,
    avg_qps REAL,
    websocket_connections INTEGER,
    response_target_ms INTEGER,
    monthly_bandwidth_gb REAL,
    monthly_upload_gb REAL,
    monthly_data_growth_gb REAL,
    availability_target TEXT,
    rpo_minutes INTEGER,
    rto_minutes INTEGER,
    monthly_budget REAL,
    budget_currency TEXT,
    estimation_basis TEXT NOT NULL DEFAULT 'unknown',
    assumptions TEXT NOT NULL DEFAULT '[]',
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (environment_id) REFERENCES deployment_environments (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_capacity_profiles_environment
    ON capacity_profiles (environment_id);

CREATE TABLE IF NOT EXISTS domain_bindings (
    id TEXT PRIMARY KEY NOT NULL,
    environment_id TEXT NOT NULL,
    service_unit_id TEXT,
    domain TEXT NOT NULL,
    listen_port INTEGER NOT NULL,
    path_prefix TEXT NOT NULL DEFAULT '/',
    dns_credential_ref TEXT,
    dns_status TEXT NOT NULL DEFAULT 'unknown',
    dns_checked_at INTEGER,
    ssl_mode TEXT NOT NULL DEFAULT 'none',
    ssl_status TEXT NOT NULL DEFAULT 'not_applicable',
    ssl_expires_at INTEGER,
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (environment_id) REFERENCES deployment_environments (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_domain_bindings_target
    ON domain_bindings (environment_id, domain, listen_port, path_prefix);

CREATE INDEX IF NOT EXISTS idx_domain_bindings_service
    ON domain_bindings (service_unit_id);

CREATE TABLE IF NOT EXISTS config_definitions (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    service_unit_id TEXT,
    key TEXT NOT NULL,
    data_type TEXT NOT NULL,
    required INTEGER NOT NULL DEFAULT 0,
    secret INTEGER NOT NULL DEFAULT 0,
    scope TEXT NOT NULL,
    source_kind TEXT NOT NULL,
    source_ref TEXT,
    default_value TEXT,
    description TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_config_definitions_key
    ON config_definitions (application_id, key, COALESCE(service_unit_id, ''));

CREATE TABLE IF NOT EXISTS secret_refs (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT,
    name TEXT NOT NULL,
    store_kind TEXT NOT NULL,
    keyring_service TEXT,
    keyring_account TEXT,
    runtime_path TEXT,
    description TEXT NOT NULL DEFAULT '',
    last_used_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_secret_refs_name
    ON secret_refs (COALESCE(application_id, ''), name);

CREATE TABLE IF NOT EXISTS artifact_records (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    service_unit_id TEXT,
    kind TEXT NOT NULL,
    source_kind TEXT NOT NULL,
    source_ref TEXT NOT NULL DEFAULT '',
    file_name TEXT,
    size_bytes INTEGER,
    sha256 TEXT,
    docker_digest TEXT,
    version_label TEXT,
    built_at INTEGER,
    checksum_verified INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'draft',
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_artifact_records_application
    ON artifact_records (application_id, created_at);

CREATE TABLE IF NOT EXISTS deployment_plans (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    name TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL DEFAULT 'draft',
    proposal_source TEXT NOT NULL DEFAULT 'manual',
    risk_level TEXT NOT NULL DEFAULT 'low',
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE,
    FOREIGN KEY (environment_id) REFERENCES deployment_environments (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_deployment_plans_env_name
    ON deployment_plans (environment_id, name);

CREATE TABLE IF NOT EXISTS plan_nodes (
    id TEXT PRIMARY KEY NOT NULL,
    plan_id TEXT NOT NULL,
    node_key TEXT NOT NULL,
    title TEXT NOT NULL,
    action TEXT NOT NULL,
    service_unit_id TEXT,
    risk_level TEXT NOT NULL,
    approval_required INTEGER NOT NULL DEFAULT 0,
    skippable INTEGER NOT NULL DEFAULT 1,
    params_json TEXT NOT NULL DEFAULT '{}',
    position INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (plan_id) REFERENCES deployment_plans (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_plan_nodes_key
    ON plan_nodes (plan_id, node_key);

CREATE TABLE IF NOT EXISTS plan_edges (
    id TEXT PRIMARY KEY NOT NULL,
    plan_id TEXT NOT NULL,
    from_node_id TEXT NOT NULL,
    to_node_id TEXT NOT NULL,
    condition TEXT NOT NULL DEFAULT 'always',
    created_at INTEGER NOT NULL,
    FOREIGN KEY (plan_id) REFERENCES deployment_plans (id) ON DELETE CASCADE
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_plan_edges_pair
    ON plan_edges (plan_id, from_node_id, to_node_id);

CREATE TABLE IF NOT EXISTS deployment_runs (
    id TEXT PRIMARY KEY NOT NULL,
    plan_id TEXT NOT NULL,
    application_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    server_id TEXT NOT NULL,
    server_name TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    trigger_source TEXT NOT NULL DEFAULT 'manual',
    plan_version INTEGER NOT NULL,
    started_at INTEGER,
    finished_at INTEGER,
    duration_ms INTEGER,
    log TEXT NOT NULL DEFAULT '',
    error_message TEXT,
    snapshot_json TEXT,
    release_id TEXT,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_deployment_runs_application
    ON deployment_runs (application_id, created_at);

CREATE INDEX IF NOT EXISTS idx_deployment_runs_plan
    ON deployment_runs (plan_id, created_at);

CREATE TABLE IF NOT EXISTS run_nodes (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL,
    node_id TEXT,
    node_key TEXT NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    attempt INTEGER NOT NULL DEFAULT 1,
    started_at INTEGER,
    finished_at INTEGER,
    duration_ms INTEGER,
    exit_code INTEGER,
    output TEXT NOT NULL DEFAULT '',
    error_message TEXT,
    created_at INTEGER NOT NULL,
    FOREIGN KEY (run_id) REFERENCES deployment_runs (id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_run_nodes_run
    ON run_nodes (run_id, created_at);

CREATE TABLE IF NOT EXISTS release_records (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    environment_id TEXT NOT NULL,
    service_unit_id TEXT,
    run_id TEXT,
    version_label TEXT NOT NULL,
    artifact_id TEXT,
    is_active INTEGER NOT NULL DEFAULT 0,
    activated_at INTEGER,
    replaced_release_id TEXT,
    nginx_backup_path TEXT,
    image_digest TEXT,
    config_snapshot_json TEXT,
    status TEXT NOT NULL DEFAULT 'superseded',
    notes TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (application_id) REFERENCES deployment_applications (id) ON DELETE CASCADE,
    FOREIGN KEY (environment_id) REFERENCES deployment_environments (id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_release_records_environment
    ON release_records (environment_id, created_at);

-- 一个服务在任一时刻只能有一个生效版本（部分唯一索引）。
CREATE UNIQUE INDEX IF NOT EXISTS idx_release_records_active
    ON release_records (service_unit_id)
    WHERE is_active = 1 AND service_unit_id IS NOT NULL;
"#
    };
}

include!("schema/deployment.rs");

include!("schema/migrations.rs");
#[cfg(test)]
mod tests {
    #[test]
    fn v38_model_catalog_preserves_provider_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE ai_providers(id TEXT PRIMARY KEY, model TEXT NOT NULL);
             INSERT INTO ai_providers VALUES ('saved', 'old-model');
             PRAGMA user_version=37;",
        )
        .unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap();
        let model: String = conn
            .query_row(
                "SELECT model FROM ai_providers WHERE id='saved' AND model_catalog IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(model, "old-model");
    }

    #[test]
    fn v40_free_model_catalogs_migrates_cleanly() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version=39;").unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap();
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ai_free_model_catalogs')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(exists);
    }

    #[test]
    fn memory_title_migration_preserves_existing_rows() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE extreme_memories (id TEXT PRIMARY KEY, scope TEXT NOT NULL, server_id TEXT, workspace_id TEXT, content TEXT NOT NULL, source TEXT NOT NULL, updated_at INTEGER NOT NULL); INSERT INTO extreme_memories VALUES ('m','global',NULL,NULL,'keep me','user',1); PRAGMA user_version=31;").unwrap();
        super::migrate(&conn).unwrap();
        let row: (String, String) = conn
            .query_row(
                "SELECT content,title FROM extreme_memories WHERE id='m'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, ("keep me".into(), "".into()));
        super::migrate(&conn).unwrap();
    }
    use super::*;

    /// v17 形态的 `database_profiles`：还没有 `engine_options` 列。
    fn v17_database() -> Connection {
        let conn = Connection::open_in_memory().expect("memory db");
        conn.execute_batch(
            r#"
            CREATE TABLE database_profiles (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                engine TEXT NOT NULL DEFAULT 'mysql',
                host TEXT NOT NULL,
                port INTEGER NOT NULL,
                username TEXT NOT NULL,
                default_database TEXT,
                secret_ref TEXT,
                ssh_server_id TEXT,
                tls_mode TEXT NOT NULL DEFAULT 'disabled',
                tls_ca_path TEXT,
                tls_server_name TEXT,
                read_only INTEGER NOT NULL DEFAULT 1,
                connect_timeout_ms INTEGER NOT NULL DEFAULT 10000,
                query_timeout_ms INTEGER NOT NULL DEFAULT 60000,
                redis_mode TEXT,
                sentinel_master TEXT,
                nodes_json TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            "#,
        )
        .expect("create v17 table");
        conn.pragma_update(None, "user_version", 17u32)
            .expect("set version");
        conn
    }

    fn insert_profile(conn: &Connection, id: &str, engine: &str, database: Option<&str>) {
        conn.execute(
            "INSERT INTO database_profiles
                (id, name, engine, host, port, username, default_database, created_at, updated_at)
             VALUES (?1, ?2, ?3, '127.0.0.1', 3306, 'root', ?4, 1, 1)",
            rusqlite::params![id, id, engine, database],
        )
        .expect("insert");
    }

    fn engine_options(conn: &Connection, id: &str) -> String {
        conn.query_row(
            "SELECT engine_options FROM database_profiles WHERE id = ?1",
            [id],
            |row| row.get::<_, String>(0),
        )
        .expect("read options")
    }

    #[test]
    fn v18_backfills_sqlite_path_and_keeps_old_column() {
        let conn = v17_database();
        insert_profile(&conn, "sqlite-1", "sqlite", Some("/data/app.db"));

        migrate(&conn).expect("migrate");

        let options = engine_options(&conn, "sqlite-1");
        assert!(options.contains("\"path\""), "应回填文件路径：{options}");
        assert!(options.contains("/data/app.db"));

        // 旧值不删除：迁移出错时还能据此恢复。
        let legacy: Option<String> = conn
            .query_row(
                "SELECT default_database FROM database_profiles WHERE id = 'sqlite-1'",
                [],
                |row| row.get(0),
            )
            .expect("read legacy");
        assert_eq!(legacy.as_deref(), Some("/data/app.db"));

        // 这个用例关心的是 v18 的回填，不是"停在 18"：迁移会一路升到最新版。
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("version");
        assert_eq!(version, i64::from(SCHEMA_VERSION));
    }

    #[test]
    fn v18_backfills_postgres_schema_and_leaves_mysql_empty() {
        let conn = v17_database();
        insert_profile(&conn, "pg-1", "postgres", Some("app"));
        insert_profile(&conn, "my-1", "mysql", Some("shop"));

        migrate(&conn).expect("migrate");

        assert!(engine_options(&conn, "pg-1").contains("\"public\""));
        assert_eq!(engine_options(&conn, "my-1"), "{}");
    }

    #[test]
    fn v18_never_overwrites_existing_options() {
        let conn = v17_database();
        insert_profile(&conn, "sqlite-2", "sqlite", Some("/old.db"));
        conn.execute(
            "ALTER TABLE database_profiles ADD COLUMN engine_options TEXT NOT NULL DEFAULT '{}'",
            [],
        )
        .expect("add column early");
        conn.execute(
            "UPDATE database_profiles SET engine_options = '{\"path\":\"/new.db\"}' WHERE id = 'sqlite-2'",
            [],
        )
        .expect("seed options");

        migrate(&conn).expect("migrate");

        assert!(engine_options(&conn, "sqlite-2").contains("/new.db"));
        assert!(!engine_options(&conn, "sqlite-2").contains("/old.db"));
    }

    #[test]
    fn migrate_is_idempotent() {
        let conn = v17_database();
        insert_profile(&conn, "oracle-1", "oracle", Some("ORCLPDB1"));
        migrate(&conn).expect("first");
        migrate(&conn).expect("second");
        assert!(engine_options(&conn, "oracle-1").contains("\"service\""));
    }
}
