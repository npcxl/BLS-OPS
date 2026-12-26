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

CREATE TABLE IF NOT EXISTS ai_free_model_catalogs (
    source TEXT PRIMARY KEY NOT NULL,
    model_ids_json TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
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
-- The Tauri client replaces its entire workspace table on sync. Native
-- conversations use a different wire format and must survive that operation.
CREATE TABLE IF NOT EXISTS native_workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    payload_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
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
