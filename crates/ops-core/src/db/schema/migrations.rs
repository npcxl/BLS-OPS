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
        conn.execute_batch(include_str!("../security.sql"))?;
        conn.pragma_update(None, "user_version", 35u32)?;
    }
    if version < 36 {
        add_column(
            conn,
            "security_watch",
            "channels",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        conn.execute_batch(include_str!("../notification_channels.sql"))?;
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
    if version < 40 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ai_free_model_catalogs (
                source TEXT PRIMARY KEY NOT NULL,
                model_ids_json TEXT NOT NULL,
                fetched_at INTEGER NOT NULL
            );",
        )?;
        conn.pragma_update(None, "user_version", 40u32)?;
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
