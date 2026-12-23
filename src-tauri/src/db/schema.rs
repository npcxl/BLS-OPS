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
/// v35 安全值守、事件时间线、邮件发件箱和采集器变更记录。
/// 这个常量还决定 `init()` 要不要在迁移前自动备份旧库 —— 落后于真实迁移步数
/// 时，v18 的库会**跳过**那次备份直接升上来。
pub const SCHEMA_VERSION: u32 = 39;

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

/// The P5.0 deployment-centre tables on their own, for `migrate()`.
pub const DEPLOYMENT_CENTER_SCHEMA_SQL: &str = deployment_center_schema_sql!();

/// P5.1 制品导入任务（v10）：**只保存最终态**。
///
/// 中间进度没有持久化价值（应用重启后任务本来就作废），所以这里存的是
/// 任务的对象快照：来源、指纹、安全报告、识别结果整段 JSON。
/// 这样"确认导入"在重启之后依然可做 —— 用户看到的东西和库里的一致。
macro_rules! deployment_import_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS artifact_import_tasks (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT,
    service_unit_id TEXT,
    source_json TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    stage TEXT NOT NULL,
    status TEXT NOT NULL,
    progress_json TEXT NOT NULL DEFAULT '{}',
    fingerprint_json TEXT,
    security_json TEXT,
    inspection_json TEXT,
    error TEXT,
    attempt INTEGER NOT NULL DEFAULT 1,
    artifact_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    finished_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_artifact_import_tasks_application
    ON artifact_import_tasks (application_id, created_at DESC);
"#
    };
}

/// The P5.1 artifact-import tables on their own, for `migrate()`.
pub const DEPLOYMENT_IMPORT_SCHEMA_SQL: &str = deployment_import_schema_sql!();

/// P5.2 部署方案与安全策略（v11）。
///
/// 方案整份存 JSON（**不可变的审计快照**），指纹关键字段另存列以便按哈希检索；
/// 安全策略同样存 JSON —— 它是策略不是数据，字段会随引擎演进。
macro_rules! deployment_proposal_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS deployment_proposals (
    id TEXT PRIMARY KEY NOT NULL,
    application_id TEXT NOT NULL,
    environment_id TEXT,
    server_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft',
    ready INTEGER NOT NULL DEFAULT 0,
    approvable INTEGER NOT NULL DEFAULT 0,
    input_hash TEXT NOT NULL,
    output_hash TEXT NOT NULL,
    model TEXT,
    prompt_version TEXT NOT NULL DEFAULT '',
    knowledge_version TEXT NOT NULL DEFAULT '',
    engine_version TEXT NOT NULL DEFAULT '',
    proposal_json TEXT NOT NULL,
    plan_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_deployment_proposals_application
    ON deployment_proposals (application_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_deployment_proposals_input_hash
    ON deployment_proposals (input_hash);

CREATE TABLE IF NOT EXISTS deployment_security_policies (
    application_id TEXT PRIMARY KEY NOT NULL,
    policy_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
"#
    };
}

/// The P5.2 proposal tables on their own, for `migrate()`.
pub const DEPLOYMENT_PROPOSAL_SCHEMA_SQL: &str = deployment_proposal_schema_sql!();

/// P5.5 AI 提供方、复核任务与用户知识库（v13）。
///
/// 三条纪律：
/// * `ai_providers` **只有 `api_key_ref`**（钥匙串账户名），没有任何能装明文密钥的列；
/// * `ai_review_tasks` 只存状态 / 耗时 / 次数 / 脱敏错误，**不存提示词与答复原文**；
/// * 知识库分两张表：当前版本（`knowledge_documents`）+ 历史版本
///   （`knowledge_document_versions`，只追加不覆盖），删除走归档而不是物理删除，
///   因此"历史方案引用了哪一版"永远查得到。
macro_rules! deployment_ai_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS ai_providers (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    provider_kind TEXT NOT NULL,
    base_url TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    api_key_ref TEXT,
    enabled INTEGER NOT NULL DEFAULT 0,
    is_default INTEGER NOT NULL DEFAULT 0,
    allow_insecure_http INTEGER NOT NULL DEFAULT 0,
    timeout_seconds INTEGER NOT NULL DEFAULT 30,
    max_output_tokens INTEGER NOT NULL DEFAULT 1200,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    model_catalog TEXT
);

CREATE INDEX IF NOT EXISTS idx_ai_providers_default
    ON ai_providers (enabled, is_default);

CREATE TABLE IF NOT EXISTS ai_review_tasks (
    id TEXT PRIMARY KEY NOT NULL,
    proposal_id TEXT NOT NULL,
    provider_id TEXT,
    model TEXT,
    status TEXT NOT NULL,
    started_at INTEGER,
    finished_at INTEGER,
    duration_ms INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    error_code TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_review_tasks_proposal
    ON ai_review_tasks (proposal_id, created_at DESC);

CREATE TABLE IF NOT EXISTS knowledge_documents (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    scope TEXT NOT NULL,
    application_id TEXT,
    environment_id TEXT,
    category TEXT NOT NULL,
    tags_json TEXT NOT NULL DEFAULT '[]',
    source_type TEXT NOT NULL,
    source_name TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 1,
    status TEXT NOT NULL,
    content TEXT NOT NULL DEFAULT '',
    content_hash TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 0,
    last_verified_at INTEGER,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_knowledge_documents_scope
    ON knowledge_documents (scope, status, enabled);

CREATE TABLE IF NOT EXISTS knowledge_document_versions (
    id TEXT PRIMARY KEY NOT NULL,
    document_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    source_type TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    UNIQUE (document_id, version)
);

CREATE INDEX IF NOT EXISTS idx_knowledge_versions_document
    ON knowledge_document_versions (document_id, version);

CREATE TABLE IF NOT EXISTS knowledge_usage_records (
    id TEXT PRIMARY KEY NOT NULL,
    document_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    proposal_id TEXT NOT NULL,
    used_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (document_id, version, proposal_id, used_by)
);

CREATE INDEX IF NOT EXISTS idx_knowledge_usage_document
    ON knowledge_usage_records (document_id, created_at DESC);
"#
    };
}

/// The P5.5 AI / knowledge tables on their own, for `migrate()`.
pub const DEPLOYMENT_AI_SCHEMA_SQL: &str = deployment_ai_schema_sql!();

/// P5.6：统一部署会话 + 会话事件 + 用户 Memory（纯新增，不触碰任何旧表）。
macro_rules! deployment_session_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS deployment_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    source_snapshot_id TEXT,
    application_id TEXT,
    environment_id TEXT,
    server_id TEXT,
    user_description TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    current_question_json TEXT,
    proposal_id TEXT,
    plan_id TEXT,
    run_id TEXT,
    input_fingerprint TEXT NOT NULL DEFAULT '',
    -- 幂等键：同一次确认只允许产生一个 Plan / Run（防双击）。
    confirm_idempotency_key TEXT,
    confirm_result_json TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_deployment_sessions_status
    ON deployment_sessions (status, updated_at DESC);

CREATE TABLE IF NOT EXISTS deployment_session_events (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    from_status TEXT,
    to_status TEXT,
    -- 只允许脱敏摘要；任何 Secret 明文都不得写入。
    detail TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_deployment_session_events_session
    ON deployment_session_events (session_id, created_at ASC);

CREATE TABLE IF NOT EXISTS deployment_memory (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    scope_id TEXT,
    key TEXT NOT NULL,
    -- 受控 key 的类型化值（写入前已过 validate_value）。
    value_json TEXT NOT NULL,
    confidence INTEGER NOT NULL DEFAULT 0,
    source_type TEXT NOT NULL,
    source_event_id TEXT,
    status TEXT NOT NULL,
    success_count INTEGER NOT NULL DEFAULT 0,
    failure_count INTEGER NOT NULL DEFAULT 0,
    last_used_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_deployment_memory_lookup
    ON deployment_memory (status, key, scope, scope_id);
"#
    };
}

/// The P5.6 session / memory tables on their own, for `migrate()`.
pub const DEPLOYMENT_SESSION_SCHEMA_SQL: &str = deployment_session_schema_sql!();

/// 高性能数据库工作台（v16，纯新增）。
///
/// * `database_profiles` **没有密码列**：`secret_ref` 是钥匙串账户名。
/// * `database_query_history` 是可选的（前端显式写入，可清空）：
///   SQL 文本可能含敏感信息，后端不自动记录。
macro_rules! database_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS database_profiles (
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
    -- Redis 扩展（v17）：standalone 之外的模式配置。MySQL 全部为 NULL。
    -- `standalone` | `sentinel` | `cluster`
    redis_mode TEXT,
    sentinel_master TEXT,
    nodes_json TEXT,
    -- 引擎专属配置（v18）：SQLite 路径 / PG schema / Oracle service-SID /
    -- MongoDB URI。按引擎校验，不再为每种数据库加列。
    engine_options TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_database_profiles_updated
    ON database_profiles (updated_at DESC);

CREATE TABLE IF NOT EXISTS database_query_history (
    id TEXT PRIMARY KEY NOT NULL,
    profile_id TEXT NOT NULL,
    session_id TEXT,
    sql TEXT NOT NULL,
    succeeded INTEGER NOT NULL DEFAULT 0,
    rows INTEGER NOT NULL DEFAULT 0,
    elapsed_ms INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_database_query_history_profile
    ON database_query_history (profile_id, created_at DESC);
"#
    };
}

/// 数据库连接的配置表，供 `migrate()` 与新库初始化共用。
pub const DATABASE_SCHEMA_SQL: &str = database_schema_sql!();

/// 操作记录（v33）：每次会改变服务器状态的写入都留一条稳定记录。
///
/// `target_key` 是**归一后的资源键**（文件用规范化绝对路径、服务用具体单元名），
/// 供资源锁与「同一目标上的历史操作」查询使用；`intent_json` / `approval_json` /
/// `evidence_json` 存整份快照，字段还在演进时不必跟着改表。
macro_rules! agent_operations_schema_sql {
    () => {
        r#"
CREATE TABLE IF NOT EXISTS agent_operations (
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
);
CREATE INDEX IF NOT EXISTS idx_agent_operations_task
    ON agent_operations (task_id, created_at);
CREATE INDEX IF NOT EXISTS idx_agent_operations_target
    ON agent_operations (server_id, target_key, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_agent_operations_status
    ON agent_operations (status, updated_at DESC);
"#
    };
}

pub const AGENT_OPERATIONS_SCHEMA_SQL: &str = agent_operations_schema_sql!();

pub(crate) const SCHEMA_SQL: &str = concat!(
    r#"
CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    username TEXT NOT NULL,
    credential_id TEXT,
    group_id TEXT,
    tags TEXT NOT NULL DEFAULT '[]',
    proxy_jump_id TEXT,
    favorite INTEGER NOT NULL DEFAULT 0,
    last_connected_at INTEGER,
    status TEXT NOT NULL,
    -- `unspecified` / `production` / `staging` / `development`
    environment TEXT NOT NULL DEFAULT 'unspecified',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS server_groups (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS credentials (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    type TEXT NOT NULL,
    username TEXT NOT NULL,
    secret_ref TEXT,
    passphrase_ref TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS known_hosts (
                id TEXT PRIMARY KEY NOT NULL,
                host TEXT NOT NULL,
                port INTEGER NOT NULL,
                fingerprint TEXT NOT NULL,
                fingerprint_type TEXT NOT NULL,
                status TEXT NOT NULL,
                first_seen_at INTEGER NOT NULL,
                last_seen_at INTEGER NOT NULL,
                UNIQUE(host, port)
            );

            CREATE TABLE IF NOT EXISTS ssh_sessions (
                id TEXT PRIMARY KEY NOT NULL,
                server_id TEXT NOT NULL,
                server_name TEXT NOT NULL,
                server_host TEXT NOT NULL,
                server_port INTEGER NOT NULL,
                username TEXT NOT NULL,
                status TEXT NOT NULL,
                connected_at INTEGER,
                disconnected_at INTEGER,
                error_message TEXT,
                keep_alive_interval INTEGER NOT NULL,
                reconnect_policy TEXT NOT NULL,
                terminal_rows INTEGER,
                terminal_cols INTEGER,
                terminal_pty INTEGER,
                sftp_enabled INTEGER NOT NULL,
                port_forwards TEXT NOT NULL DEFAULT '[]'
            );

            CREATE TABLE IF NOT EXISTS command_history (
                id TEXT PRIMARY KEY NOT NULL,
                session_id TEXT NOT NULL,
                server_id TEXT NOT NULL,
                server_name TEXT NOT NULL,
                command TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                exit_code INTEGER,
                source TEXT NOT NULL,
                output TEXT
            );

            CREATE TABLE IF NOT EXISTS audit_logs (
                id TEXT PRIMARY KEY NOT NULL,
                action TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                user_id TEXT,
                server_id TEXT,
                server_name TEXT,
                project_id TEXT,
                project_name TEXT,
                details TEXT NOT NULL,
    ip_address TEXT,
    user_agent TEXT
);
"#,
    p3_schema_sql!(),
    project_reviews_schema_sql!(),
    project_inventory_schema_sql!(),
    confirmed_projects_schema_sql!(),
    project_merges_schema_sql!(),
    deployment_center_schema_sql!(),
    deployment_import_schema_sql!(),
    deployment_proposal_schema_sql!(),
    deployment_ai_schema_sql!(),
    deployment_session_schema_sql!(),
    database_schema_sql!(),
    agent_operations_schema_sql!()
);

pub(crate) fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(columns.iter().any(|existing| existing == column))
}

fn add_column(conn: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    if column_exists(conn, table, column)? {
        return Ok(());
    }
    conn.execute(
        &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
        [],
    )?;
    Ok(())
}

/// Idempotent, ordered schema upgrades. Every step must be safe to run twice.
pub fn migrate(conn: &Connection) -> Result<()> {
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
        .unwrap_or(0);

    if version < 1 {
        // v1 == the original `CREATE TABLE IF NOT EXISTS` baseline.
        conn.pragma_update(None, "user_version", 1u32)?;
    }
    if version < 2 {
        add_column(conn, "servers", "favorite", "INTEGER NOT NULL DEFAULT 0")?;
        add_column(conn, "servers", "last_connected_at", "INTEGER")?;
        add_column(conn, "credentials", "passphrase_ref", "TEXT")?;
        conn.pragma_update(None, "user_version", 2u32)?;
    }
    if version < 3 {
        // Projects and deployments are additive, so the same
        // `CREATE TABLE IF NOT EXISTS` block used for new databases works
        // here: an upgraded database ends up byte-identical in shape.
        conn.execute_batch(P3_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 3u32)?;
    }
    if version < 4 {
        // Project review decisions (确认项目 / 忽略目录) must survive a rescan.
        conn.execute_batch(PROJECT_REVIEWS_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 4u32)?;
    }
    if version < 5 {
        // 上一次扫描的快照缓存：用户再次打开"服务器项目"时立即展示，不必等
        // 后台重新扫描完成。每台服务器至多保留一份（整段 JSON）。
        conn.execute_batch(PROJECT_INVENTORY_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 5u32)?;
    }
    if version < 6 {
        // 已确认项目资产表：保存完整候选项目快照，即使后续扫描没再发现该路径
        // 也必须继续存在（修复"已确认项目消失"）。唯一键 (server_id, canonical_path)。
        conn.execute_batch(CONFIRMED_PROJECTS_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 6u32)?;
    }
    if version < 7 {
        // P4 命令中心：收藏与使用记录（知识条目本体是编译期常量，不进库）。
        conn.execute_batch(super::command_center::COMMAND_CENTER_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 7u32)?;
    }
    if version < 8 {
        // 人工合并/拆分项目关系：用户手动把多个目录并成一个项目，或拆分回去。
        // 结论持久化，后续扫描回填 merged_into 标注，绝不覆盖人工决定。
        conn.execute_batch(PROJECT_MERGES_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 8u32)?;
    }
    if version < 9 {
        // P5.0 部署中心：应用 / 环境 / 服务 / 关系 / 容量 / 域名 / 配置 / 密钥引用 /
        // 制品 / 方案图 / 运行 / 版本。纯新增，不触碰旧表（老库升级后形状与
        // 新库完全一致）。
        conn.execute_batch(DEPLOYMENT_CENTER_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 9u32)?;
    }
    if version < 10 {
        // P5.1 制品导入任务：纯新增一张表，不触碰 P5.0 的任何表。
        // 旧库升级后形状与新库完全一致（同一段 `CREATE TABLE IF NOT EXISTS`）。
        conn.execute_batch(DEPLOYMENT_IMPORT_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 10u32)?;
    }
    if version < 11 {
        // P5.2 部署方案与安全策略：同样纯新增，不触碰任何旧表。
        conn.execute_batch(DEPLOYMENT_PROPOSAL_SCHEMA_SQL)?;
        // 容量问卷补一个"响应时间目标"：填了它，容量估算就能用真实值，
        // 而不是"平均响应 0.5 秒"这条假设。老库升级时列不存在，补上即可。
        add_column(&conn, "capacity_profiles", "response_target_ms", "INTEGER")?;
        conn.pragma_update(None, "user_version", 11u32)?;
    }
    if version < 12 {
        // P5.3：运行节点要记录**类型化动作标识与风险级别**，否则重启之后历史
        // 运行只剩一句标题，无法复核"当时执行的是哪个动作、有多危险"。
        // 纯新增列（旧行取默认值），不触碰任何既有数据。
        add_column(&conn, "run_nodes", "action", "TEXT NOT NULL DEFAULT ''")?;
        add_column(
            &conn,
            "run_nodes",
            "risk_level",
            "TEXT NOT NULL DEFAULT 'low'",
        )?;
        conn.pragma_update(None, "user_version", 12u32)?;
    }
    if version < 13 {
        // P5.5：纯新增表（AI 提供方 / 复核任务 / 用户知识库），
        // 不触碰任何既有表 —— 没配置 AI 时老功能一行代码都不用改。
        conn.execute_batch(DEPLOYMENT_AI_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 13u32)?;
    }
    if version < 14 {
        // P5.6：统一部署会话 / 会话事件 / 用户 Memory。同样是纯新增表 ——
        // 老库就地升级，旧功能一行代码都不用改。
        conn.execute_batch(DEPLOYMENT_SESSION_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 14u32)?;
    }
    if version < 15 {
        // 生产环境保护：服务器要能标记生产 / 预发 / 开发。纯新增列，
        // 老服务器一律 `unspecified`（不替用户猜哪台是生产）。
        //
        // **表可能不存在**：有些测试库只建了部分表（只验证别的迁移步骤），
        // `ALTER TABLE` 在缺表时会报错，所以先确认表在不在。
        let has_servers: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'servers'",
            [],
            |row| row.get(0),
        )?;
        if has_servers > 0 {
            add_column(
                &conn,
                "servers",
                "environment",
                "TEXT NOT NULL DEFAULT 'unspecified'",
            )?;
        }
        conn.pragma_update(None, "user_version", 15u32)?;
    }
    if version < 16 {
        // 数据库工作台：连接配置 + 可选 SQL 历史。纯新增表，
        // 老库就地升级，SSH / 部署 / 监控一行代码都不用改。
        conn.execute_batch(DATABASE_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 16u32)?;
    }
    if version < 17 {
        // Redis 扩展：database_profiles 加 3 个可空列（连接模式 / sentinel
        // master 名 / 节点列表 JSON）。MySQL 的行保持 NULL，行为不变。
        // 表可能不存在（部分测试库只建了别的表），先确认再 ALTER。
        let has_profiles: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'database_profiles'",
            [],
            |row| row.get(0),
        )?;
        if has_profiles > 0 {
            add_column(&conn, "database_profiles", "redis_mode", "TEXT")?;
            add_column(&conn, "database_profiles", "sentinel_master", "TEXT")?;
            add_column(&conn, "database_profiles", "nodes_json", "TEXT")?;
        }
        conn.pragma_update(None, "user_version", 17u32)?;
    }
    if version < 18 {
        // 引擎专属配置：只加一列 JSON，不再为每种数据库加列。
        //
        // 回填规则（只回填能被明确推导的，绝不覆盖已有新值）：
        // * SQLite：`default_database` 曾被当成文件路径 → `engine_options.path`；
        // * PostgreSQL 系：写默认 schema `public`；
        // * Oracle：写默认 `identifier=service`（旧字段是服务名）。
        //
        // `default_database` 原值**不删除**，迁移出错时仍然可以据此恢复；
        // 整个回填在一个事务里完成。
        let has_profiles: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'database_profiles'",
            [],
            |row| row.get(0),
        )?;
        if has_profiles > 0 {
            add_column(
                &conn,
                "database_profiles",
                "engine_options",
                "TEXT NOT NULL DEFAULT '{}'",
            )?;
            backfill_engine_options(&conn)?;
        }
        conn.pragma_update(None, "user_version", 18u32)?;
    }
    if version < 19 {
        /*
         * 老库的 `ai_providers` 是 v13 建的，只有前 8 列；`allow_insecure_http`
         * / `timeout_seconds` / `max_output_tokens` 是后来加进建表语句的。
         * `CREATE TABLE IF NOT EXISTS` 不会修改已存在的表 —— 于是保存模型时
         * SQLite 直接报 `table ai_providers has no column named
         * allow_insecure_http`，AI 配置根本存不进去。
         *
         * 幂等补齐；没配过 AI 的库可能根本没有这张表，先确认再 ALTER。
         */
        let has_ai: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'ai_providers'",
            [],
            |row| row.get(0),
        )?;
        if has_ai > 0 {
            add_column(
                &conn,
                "ai_providers",
                "allow_insecure_http",
                "INTEGER NOT NULL DEFAULT 0",
            )?;
            add_column(
                &conn,
                "ai_providers",
                "timeout_seconds",
                "INTEGER NOT NULL DEFAULT 30",
            )?;
            add_column(
                &conn,
                "ai_providers",
                "max_output_tokens",
                "INTEGER NOT NULL DEFAULT 1200",
            )?;
        }
        conn.pragma_update(None, "user_version", 19u32)?;
    }
    if version < 20 {
        /*
         * 极核模式的**任务历史**：每次部署落一条，重启后还能查。
         *
         * `plan_json` 存完整步骤（含每步 stdout / stderr / 退出码），这样
         * 历史详情能恢复当时真实输出，而不是只留一句"失败"。
         */
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS extreme_tasks (
                id TEXT PRIMARY KEY,
                server TEXT NOT NULL,
                session_id TEXT NOT NULL,
                status TEXT NOT NULL,
                summary TEXT NOT NULL,
                plan_json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_extreme_tasks_created
                ON extreme_tasks (created_at DESC);",
        )?;
        conn.pragma_update(None, "user_version", 20u32)?;
    }
    if version < 21 {
        /*
         * 任务历史要按**类型**筛选，v20 只有"部署"一种（写死在前端），
         * 于是补一列 kind。老记录一律回填 `deploy` —— 那时确实只有部署。
         *
         * 不建额外索引：历史页一次最多 200 行、且始终带 created_at 排序，
         * 已有 idx_extreme_tasks_created 足够；多出来的索引只会拖慢写入。
         */
        conn.execute_batch(
            "ALTER TABLE extreme_tasks ADD COLUMN kind TEXT NOT NULL DEFAULT 'deploy';",
        )?;
        conn.pragma_update(None, "user_version", 21u32)?;
    }
    if version < 22 {
        /*
         * 任务可以被用户改名。`name` 与 `summary` 分开存：`summary` 是执行器
         * 每步覆盖的真实结论，改名不能被执行过程冲掉；未命名时前端显示 summary。
         */
        conn.execute_batch("ALTER TABLE extreme_tasks ADD COLUMN name TEXT NOT NULL DEFAULT '';")?;
        conn.pragma_update(None, "user_version", 22u32)?;
    }
    if version < 23 {
        /*
         * 任务归属：一条任务属于**哪条对话**（workspace）与**哪台服务器配置**
         * （server id）。同名服务器 / 同地址不同账号靠 `server_id` 区分。
         *
         * 两列都可空，且**不回填**：旧记录只有服务器展示名，无法证明属于哪台配
         * 置 —— 宁可留成未关联（前端显示"未关联"），也不能猜一台绑上去。
         */
        add_column(conn, "extreme_tasks", "server_id", "TEXT")?;
        add_column(conn, "extreme_tasks", "workspace_id", "TEXT")?;
        conn.pragma_update(None, "user_version", 23u32)?;
    }
    if version < 24 {
        /*
         * 任务类型改由**用户目标**判断，风险单独一列：两者不再互相推导。
         *
         * 旧记录没有 goal，回填空串（历史里仍可看，类型沿用 v21 的 kind，不猜）；
         * risk 回填 `read`，下次保存时会被真实步骤覆盖。
         */
        add_column(conn, "extreme_tasks", "goal", "TEXT NOT NULL DEFAULT ''")?;
        add_column(
            conn,
            "extreme_tasks",
            "risk",
            "TEXT NOT NULL DEFAULT 'read'",
        )?;
        conn.pragma_update(None, "user_version", 24u32)?;
    }
    if version < 25 {
        /*
         * 验证结论（`verified` / `partial` / `needs_info` + 证据）。
         *
         * 与 `summary` 分开：摘要是"发生了什么"，结论是"凭什么说目标达成"。
         * 旧记录留空，前端不显示结论标签（不猜）。
         */
        add_column(
            conn,
            "extreme_tasks",
            "outcome_json",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        conn.pragma_update(None, "user_version", 25u32)?;
    }
    if version < 26 {
        /*
         * 恢复执行的起点目录。旧记录留空，恢复时退回 `/` 并在检查点里说明
         * （绝不猜一个可能不存在的目录）。
         */
        add_column(conn, "extreme_tasks", "cwd", "TEXT NOT NULL DEFAULT ''")?;
        conn.pragma_update(None, "user_version", 26u32)?;
    }
    if version < 27 {
        /*
         * 模型能力的**用户声明**（v27）。
         *
         * 内置能力表只认 DeepSeek 与 OpenAI 推理模型，用户接的别家模型落到
         * "未知"，界面只剩「默认 / 自动」而看不出原因。三列都允许 NULL：
         * NULL = 用内置表，空数组 = 用户明确声明"没有"（两者语义不同，不能合并）。
         *
         * 迁移测试会构造只含部分表的旧库；别为了补列把测试库弄挂，表不存在
         * 就跳过补列（真实旧库一定有这张表）。
         */
        let has_ai_providers = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'ai_providers'",
                [],
                |_| Ok(()),
            )
            .is_ok();
        if has_ai_providers {
            add_column(conn, "ai_providers", "context_window", "INTEGER")?;
            add_column(conn, "ai_providers", "context_budgets", "TEXT")?;
            add_column(conn, "ai_providers", "reasoning_efforts", "TEXT")?;
        }
        conn.pragma_update(None, "user_version", 27u32)?;
    }
    if version < 28 {
        /*
         * 对话正文 / 草稿 / 上下文进数据库（v28）。
         *
         * 一条 workspace 一行 JSON：字段还在快速演进（附件快照、任务卡、
         * 用量…），先不把消息拆成列，避免每加一个字段就迁移；id 与 updated_at
         * 单独成列，左栏排序和增量同步不需要解析整份 JSON。
         */
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS extreme_workspaces (
                id TEXT PRIMARY KEY NOT NULL,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_extreme_workspaces_updated
                ON extreme_workspaces (updated_at DESC);",
        )?;
        conn.pragma_update(None, "user_version", 28u32)?;
    }
    if version < 29 {
        /*
         * 文件变更摘要 + 脱敏 Diff 跟着任务记录走（v29）。
         *
         * 以前变更只在内存里，应用一重启面板就空了 —— 用户看不到"上次改了
         * 哪个文件"。存成 JSON：字段还年轻，拆列只会让迁移更频繁；正文在
         * 写入前已经脱敏并按条截断（64 KiB / 2000 行）。
         */
        add_column(conn, "extreme_tasks", "changes_json", "TEXT")?;
        conn.pragma_update(None, "user_version", 29u32)?;
    }
    if version < 30 {
        /*
         * MCP 服务配置与能力缓存（v30）。
         *
         * 一行一个服务：配置字段还在演进（环境变量、Header、能力缓存），
         * 先存整份 JSON；列表按 updated_at 排序不需要解析正文。
         */
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS mcp_servers (
                id TEXT PRIMARY KEY NOT NULL,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_mcp_servers_updated
                ON mcp_servers (updated_at DESC);",
        )?;
        conn.pragma_update(None, "user_version", 30u32)?;
    }
    if version < 31 {
        conn.execute_batch("CREATE TABLE IF NOT EXISTS extreme_memories (
            id TEXT PRIMARY KEY NOT NULL, scope TEXT NOT NULL, server_id TEXT,
            workspace_id TEXT, content TEXT NOT NULL, source TEXT NOT NULL, updated_at INTEGER NOT NULL
        ); CREATE INDEX IF NOT EXISTS idx_extreme_memories_scope ON extreme_memories(scope, server_id, workspace_id);")?;
        conn.pragma_update(None, "user_version", 31u32)?;
    }
    if version < 32 {
        add_column(
            conn,
            "extreme_memories",
            "title",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        conn.pragma_update(None, "user_version", 32u32)?;
    }
    if version < 33 {
        /*
         * 操作记录（v33）：写操作在**发出之前**落一条 intent，拿到退出码后补结果；
         * 断线或崩溃时停在"已发出、结果未知"，恢复时据此判断要不要重放。
         */
        conn.execute_batch(AGENT_OPERATIONS_SCHEMA_SQL)?;
        conn.pragma_update(None, "user_version", 33u32)?;
    }
    if version < 34 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS work_automations (
                id TEXT PRIMARY KEY, server_id TEXT NOT NULL, spec TEXT NOT NULL,
                binding TEXT NOT NULL, status TEXT NOT NULL, due_at INTEGER NOT NULL,
                revision INTEGER NOT NULL, result TEXT NOT NULL, updated_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_work_automation_due ON work_automations(status, due_at);
             CREATE UNIQUE INDEX IF NOT EXISTS idx_work_automation_running
                 ON work_automations(server_id) WHERE status = 'running';",
        )?;
        conn.pragma_update(None, "user_version", 34u32)?;
    }
    if version < 35 {
        conn.execute_batch(include_str!("security.sql"))?;
        conn.pragma_update(None, "user_version", 35u32)?;
    }
    if version < 36 {
        add_column(
            conn,
            "security_watch",
            "channels",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        conn.execute_batch(include_str!("notification_channels.sql"))?;
        conn.pragma_update(None, "user_version", 36u32)?;
    }
    if version < 37 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS git_grants (
                id TEXT PRIMARY KEY NOT NULL,
                server_id TEXT NOT NULL,
                repository TEXT NOT NULL,
                scope TEXT NOT NULL,
                UNIQUE(server_id,repository)
            );",
        )?;
        conn.pragma_update(None, "user_version", 37u32)?;
    }
    if version < 38 {
        let has_providers: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ai_providers')",
            [],
            |row| row.get(0),
        )?;
        if has_providers {
            add_column(conn, "ai_providers", "model_catalog", "TEXT")?;
        }
        conn.pragma_update(None, "user_version", 38u32)?;
    }
    if version < 39 {
        let has_providers: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ai_providers')",
            [],
            |row| row.get(0),
        )?;
        if has_providers {
            add_column(conn, "ai_providers", "supports_image", "INTEGER")?;
            add_column(conn, "ai_providers", "supports_video", "INTEGER")?;
        }
        conn.pragma_update(None, "user_version", 39u32)?;
    }
    Ok(())
}

/// v18 回填：把旧列里"其实属于引擎专属配置"的值搬进 `engine_options`。
///
/// * 已经是非空对象（用户在新版本里存过）→ 跳过，不覆盖；
/// * 旧值不删除，迁移失败可以人工恢复；
/// * 全程一个事务，失败则整批回滚。
fn backfill_engine_options(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let mut updates: Vec<(String, String)> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT id, engine, default_database, engine_options FROM database_profiles",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        for row in rows {
            let (id, engine, default_database, existing) = row?;
            let existing = existing.unwrap_or_default();
            let existing = existing.trim();
            if !existing.is_empty() && existing != "{}" {
                // 已有新配置：新值优先。
                continue;
            }
            let database = default_database
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let json = match engine.as_str() {
                "sqlite" => database.map(|path| serde_json::json!({ "path": path }).to_string()),
                "postgres" | "cockroach" | "aurora_pg" => {
                    Some(serde_json::json!({ "schema": "public" }).to_string())
                }
                "oracle" => Some(serde_json::json!({ "identifier": "service" }).to_string()),
                _ => None,
            };
            if let Some(json) = json {
                updates.push((id, json));
            }
        }
    }
    for (id, json) in updates {
        tx.execute(
            "UPDATE database_profiles SET engine_options = ?1 WHERE id = ?2",
            rusqlite::params![json, id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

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
