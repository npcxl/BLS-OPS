//! 数据库工作台的 Tauri 命令层。
//!
//! 这一层只做三件事：同步读 SQLite（`open_db` 不跨 await）、把 plan 交给
//! `DatabaseManager`、把 `DbErrorInfo` 原样返回。**没有任何 SQL 拼接**。

use futures_util::FutureExt;

use super::open_db;
use crate::database::chat_access::{classify, Access, ChatAccess};
use crate::database::runtime::ProfileRuntime;
use crate::database::session::SessionEntry;
use crate::database::{
    adapter::AdapterSet, driver, metadata, model::*, mutate, profiles, query, schema_ops, table,
    table_ops,
};
use crate::state::AppState;
use std::sync::Arc;

fn db_error(error: impl std::fmt::Display) -> DbErrorInfo {
    DbErrorInfo::new("config", error.to_string())
}

/// async 命令里 panic 时，Tauri 的 IPC responder 永远不会被调用：前端拿到的是
/// 一个空响应（旧代码显示成 `[object ArrayBuffer]`），真正原因只留在 stderr 里。
/// 把 panic 收成普通错误返回，界面至少能指出"后端崩在哪一句"。
async fn guard_panic<T, F>(task: F) -> Result<T, DbErrorInfo>
where
    F: std::future::Future<Output = Result<T, DbErrorInfo>>,
{
    match std::panic::AssertUnwindSafe(task).catch_unwind().await {
        Ok(result) => result,
        Err(payload) => Err(DbErrorInfo::new("internal", panic_text(payload))),
    }
}

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    let detail = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "未知 panic（payload 不是字符串）".to_string());
    format!("后端命令异常中断：{detail}")
}

/// 同步阶段读出连接计划（`rusqlite::Connection` 在块结束时析构）。
fn plan_for(state: &AppState, profile_id: &str) -> Result<driver::EndpointPlan, DbErrorInfo> {
    let conn = open_db(state).map_err(db_error)?;
    driver::plan_from_db(&conn, profile_id)
}

async fn session_and_runtime(
    state: &AppState,
    session_id: &str,
) -> Result<(Arc<SessionEntry>, Arc<ProfileRuntime>), DbErrorInfo> {
    let session = state.database.session(session_id).await?;
    let plan = plan_for(state, &session.profile_id)?;
    let runtime = state.database.runtime(plan).await?;
    Ok((session, runtime))
}

async fn runtime_for(
    state: &AppState,
    profile_id: &str,
) -> Result<Arc<ProfileRuntime>, DbErrorInfo> {
    let plan = plan_for(state, profile_id)?;
    state.database.runtime(plan).await
}

// ---------------------------------------------------------------------------
// 配置
// ---------------------------------------------------------------------------

pub fn db_profile_list(state: &AppState) -> Result<Vec<DatabaseProfile>, DbErrorInfo> {
    let conn = open_db(&state).map_err(db_error)?;
    profiles::list_profiles(&conn).map_err(db_error)
}

pub fn db_profile_get(
    state: &AppState,
    id: String,
) -> Result<Option<DatabaseProfile>, DbErrorInfo> {
    let conn = open_db(&state).map_err(db_error)?;
    profiles::get_profile(&conn, &id).map_err(db_error)
}

fn connection_fields_changed(old: &DatabaseProfile, new: &DatabaseProfile) -> bool {
    old.engine != new.engine
        || old.engine_options != new.engine_options
        || old.host != new.host
        || old.port != new.port
        || old.username != new.username
        || old.default_database != new.default_database
        || old.ssh_server_id != new.ssh_server_id
        || old.tls_mode != new.tls_mode
        || old.tls_ca_path != new.tls_ca_path
        || old.tls_server_name != new.tls_server_name
        || old.read_only != new.read_only
        || old.connect_timeout_ms != new.connect_timeout_ms
        || old.query_timeout_ms != new.query_timeout_ms
        // Redis 专属连接参数：模式/哨兵 master/集群节点任一变化都要求断开重连。
        || old.redis_mode != new.redis_mode
        || old.sentinel_master != new.sentinel_master
        || old.nodes_json != new.nodes_json
}

pub async fn db_profile_save(
    state: &AppState,
    request: SaveProfileRequest,
) -> Result<DatabaseProfile, DbErrorInfo> {
    let (saved, old) = {
        let conn = open_db(&state).map_err(db_error)?;
        // 先归一化再校验：切过引擎的表单可能还带着上一个引擎的 host/port，
        // 那不该阻塞保存，但也不该被原样写进库。
        let normalized = profiles::normalize_profile(&request.profile);
        profiles::validate_profile(&conn, &normalized)?;
        let old = profiles::get_profile(&conn, &normalized.id).map_err(db_error)?;
        let saved = profiles::save_profile(&conn, &normalized, request.password.as_deref())
            .map_err(db_error)?;
        (saved, old)
    };

    // 连接参数变了：旧的池、隧道与会话都不再代表新配置，必须断开。
    // 只改名字/注释则保留会话，用户不会因为重命名丢掉正在编辑的查询。
    let reset = old
        .as_ref()
        .map(|old| request.password.is_some() || connection_fields_changed(old, &saved))
        .unwrap_or(false);
    if reset {
        state.database.close_profile(&saved.id).await;
        // Redis 的运行时不归 SQL 管理器管，同样要断开（否则改完配置
        // 旧连接还挂在内存里，前端状态与真实配置不一致）。
        state.redis.close_profile(&saved.id).await;
    }
    Ok(saved)
}

pub async fn db_profile_delete(state: &AppState, id: String) -> Result<(), DbErrorInfo> {
    state.database.close_profile(&id).await;
    state.redis.close_profile(&id).await;
    let conn = open_db(&state).map_err(db_error)?;
    profiles::delete_profile(&conn, &id).map_err(db_error)
}

pub async fn db_test_connection(
    state: &AppState,
    request: TestConnectionRequest,
) -> Result<ConnectionTestResult, DbErrorInfo> {
    let plan = {
        let conn = open_db(&state).map_err(db_error)?;
        // 与保存走同一条归一化路径：否则会出现"能保存、但测试连接说配置非法"。
        let normalized = profiles::normalize_profile(&request.profile);
        profiles::validate_profile(&conn, &normalized)?;
        driver::plan_from_profile(&conn, &normalized, request.password.as_deref())?
    };
    // Redis 与 MySQL 的测试路径完全平行：建连 + PING + 立即关闭，
    // 不留运行时（测试连接不该有副作用）。
    if plan.profile.engine == ENGINE_REDIS {
        // 测试使用独立的临时会话，不能关闭此配置正在使用的连接和订阅。
        return Ok(state
            .redis
            .test_connection(&state.database.tunnels, plan)
            .await);
    }
    Ok(state.database.test_connection(plan).await)
}

// ---------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------

pub async fn db_connect(
    state: &AppState,
    profile_id: String,
    session_id: String,
) -> Result<DbSessionInfo, DbErrorInfo> {
    let plan = plan_for(&state, &profile_id)?;
    if plan.profile.engine == ENGINE_REDIS {
        return Err(DbErrorInfo::new(
            "unsupported",
            "Redis 连接请使用键浏览器入口（db_redis_connect）",
        ));
    }
    state.database.open_session(plan, &session_id).await
}

pub async fn db_session_info(
    state: &AppState,
    session_id: String,
) -> Result<DbSessionInfo, DbErrorInfo> {
    Ok(state
        .database
        .session(&session_id)
        .await?
        .refresh_info()
        .await)
}

pub async fn db_disconnect(state: &AppState, session_id: String) -> Result<(), DbErrorInfo> {
    state.database.close_session(&session_id).await;
    Ok(())
}

pub async fn db_profile_status(
    state: &AppState,
    profile_id: String,
) -> Result<ProfileRuntimeStatus, DbErrorInfo> {
    // 引擎路由：Redis 的运行时在 RedisManager，状态从那边读。
    let is_redis = {
        let conn = open_db(&state).map_err(db_error)?;
        profiles::get_profile(&conn, &profile_id)
            .map_err(db_error)?
            .map(|profile| profile.engine == ENGINE_REDIS)
            .unwrap_or(false)
    };
    if is_redis {
        return Ok(state.redis.status(&profile_id).await);
    }
    Ok(state.database.profile_status(&profile_id).await)
}

pub async fn db_profile_close(state: &AppState, profile_id: String) -> Result<(), DbErrorInfo> {
    state.database.close_profile(&profile_id).await;
    state.redis.close_profile(&profile_id).await;
    Ok(())
}

pub async fn db_use_database(
    state: &AppState,
    session_id: String,
    database: String,
) -> Result<DbSessionInfo, DbErrorInfo> {
    state.database.use_database(&session_id, &database).await
}

// ---------------------------------------------------------------------------
// 元数据
// ---------------------------------------------------------------------------

pub async fn db_metadata_databases(
    state: &AppState,
    profile_id: String,
) -> Result<Vec<DbDatabase>, DbErrorInfo> {
    let runtime = runtime_for(&state, &profile_id).await?;
    metadata::list_databases(&runtime, &state.database.metadata).await
}

pub async fn db_metadata_tables(
    state: &AppState,
    profile_id: String,
    database: String,
) -> Result<Vec<DbTable>, DbErrorInfo> {
    let runtime = runtime_for(&state, &profile_id).await?;
    metadata::list_tables(&runtime, &state.database.metadata, &database).await
}

pub async fn db_metadata_table(
    state: &AppState,
    profile_id: String,
    database: String,
    table: String,
) -> Result<DbTableDetail, DbErrorInfo> {
    guard_panic(async {
        let runtime = runtime_for(&state, &profile_id).await?;
        metadata::table_detail(&runtime, &state.database.metadata, &database, &table).await
    })
    .await
}

pub async fn db_schema_change_preview(
    state: &AppState,
    session_id: String,
    request: schema_ops::SchemaChange,
) -> Result<schema_ops::SchemaPreview, DbErrorInfo> {
    // 预览必须和真正执行时用同一个引擎：否则预览的 SQL 与执行的不是一回事。
    let (_session, runtime) = session_and_runtime(&state, &session_id).await?;
    let adapter = AdapterSet::of(&runtime.endpoint.profile.engine)?;
    schema_ops::preview(&adapter, &request)
}

pub async fn db_table_schema_preview(
    state: &AppState,
    session_id: String,
    request: schema_ops::AlterTableRequest,
) -> Result<schema_ops::SchemaPreview, DbErrorInfo> {
    let (_session, runtime) = session_and_runtime(&state, &session_id).await?;
    let detail = metadata::table_detail(
        &runtime,
        &state.database.metadata,
        &request.database,
        &request.table,
    )
    .await?;
    let adapter = AdapterSet::of(&runtime.endpoint.profile.engine)?;
    schema_ops::alter_table_preview(&adapter, &detail, &request)
}

fn ensure_preview_matches(expected_sql: &str, actual_sql: &str) -> Result<(), DbErrorInfo> {
    if expected_sql.trim() != actual_sql.trim() {
        return Err(DbErrorInfo::new(
            "config",
            "对象结构在预览后发生变化，已拒绝执行；请重新预览 DDL",
        ));
    }
    Ok(())
}

pub async fn db_table_schema_apply(
    state: &AppState,
    session_id: String,
    request: schema_ops::AlterTableRequest,
    expected_sql: String,
) -> Result<schema_ops::SchemaOutcome, DbErrorInfo> {
    let (session, runtime) = session_and_runtime(&state, &session_id).await?;
    let detail = metadata::table_detail(
        &runtime,
        &state.database.metadata,
        &request.database,
        &request.table,
    )
    .await?;
    let adapter = AdapterSet::of(&runtime.endpoint.profile.engine)?;
    let preview = schema_ops::alter_table_preview(&adapter, &detail, &request)?;
    ensure_preview_matches(&expected_sql, &preview.sql)?;
    let outcome = schema_ops::apply_alter_table(&adapter, &session, &detail, &request).await;
    // 部分 DDL 可能已经隐式提交；失败也必须刷新元数据缓存。
    state
        .database
        .metadata
        .invalidate(Some(&session.profile_id))
        .await;
    outcome
}

pub async fn db_schema_change_apply(
    state: &AppState,
    session_id: String,
    request: schema_ops::SchemaChange,
    expected_sql: String,
) -> Result<schema_ops::SchemaOutcome, DbErrorInfo> {
    let (session, runtime) = session_and_runtime(&state, &session_id).await?;
    let adapter = AdapterSet::of(&runtime.endpoint.profile.engine)?;
    let preview = schema_ops::preview(&adapter, &request)?;
    ensure_preview_matches(&expected_sql, &preview.sql)?;
    let outcome = schema_ops::apply(&adapter, &session, &request).await;
    state
        .database
        .metadata
        .invalidate(Some(&session.profile_id))
        .await;
    outcome
}

pub async fn db_table_operation_preview(
    state: &AppState,
    session_id: String,
    request: table_ops::TableOperationRequest,
) -> Result<table_ops::TableOperationPreview, DbErrorInfo> {
    let (_session, runtime) = session_and_runtime(&state, &session_id).await?;
    let detail = metadata::table_detail(
        &runtime,
        &state.database.metadata,
        &request.database,
        &request.table,
    )
    .await?;
    let adapter = AdapterSet::of(&runtime.endpoint.profile.engine)?;
    table_ops::preview(&adapter, &detail, &request)
}

pub async fn db_table_operation_apply(
    state: &AppState,
    session_id: String,
    request: table_ops::TableOperationRequest,
    expected_sql: String,
) -> Result<table_ops::TableOperationOutcome, DbErrorInfo> {
    let (session, runtime) = session_and_runtime(&state, &session_id).await?;
    let detail = metadata::table_detail(
        &runtime,
        &state.database.metadata,
        &request.database,
        &request.table,
    )
    .await?;
    let adapter = AdapterSet::of(&runtime.endpoint.profile.engine)?;
    let preview = table_ops::preview(&adapter, &detail, &request)?;
    ensure_preview_matches(&expected_sql, &preview.sql)?;
    let outcome = table_ops::apply(&adapter, &session, &detail, &request).await;
    // 复制表等操作可能第一条 DDL 成功、第二条失败。
    state
        .database
        .metadata
        .invalidate(Some(&session.profile_id))
        .await;
    outcome
}

pub async fn db_metadata_invalidate(
    state: &AppState,
    profile_id: Option<String>,
) -> Result<MetadataCacheStatus, DbErrorInfo> {
    let target = profile_id.unwrap_or_default();
    state
        .database
        .metadata
        .invalidate(if target.is_empty() {
            None
        } else {
            Some(&target)
        })
        .await;
    Ok(state.database.metadata.status(&target).await)
}

// ---------------------------------------------------------------------------
// 表数据 / 单元格详情
// ---------------------------------------------------------------------------

pub async fn db_table_browse(
    state: &AppState,
    request: BrowseRequest,
) -> Result<BrowseResult, DbErrorInfo> {
    guard_panic(async {
        let (_session, runtime) = session_and_runtime(&state, &request.session_id).await?;
        let detail = metadata::table_detail(
            &runtime,
            &state.database.metadata,
            &request.database,
            &request.table,
        )
        .await?;
        let budget = ResolvedBudget::resolve(None);
        table::browse(&runtime, &detail, &request, &budget).await
    })
    .await
}

pub async fn db_read_cell(
    state: &AppState,
    profile_id: String,
    database: String,
    table: String,
    key_values: Vec<Option<String>>,
    column: String,
    max_bytes: Option<usize>,
) -> Result<DbValue, DbErrorInfo> {
    let runtime = runtime_for(&state, &profile_id).await?;
    let detail =
        metadata::table_detail(&runtime, &state.database.metadata, &database, &table).await?;
    let (value, _total) = table::read_cell(
        &runtime,
        &detail,
        &key_values,
        &column,
        max_bytes.unwrap_or(256 * 1024),
    )
    .await?;
    Ok(value)
}

// ---------------------------------------------------------------------------
// 查询任务
// ---------------------------------------------------------------------------

pub async fn db_chat_connect(
    state: &AppState,
    profile_id: String,
) -> Result<DbSessionInfo, DbErrorInfo> {
    let plan = plan_for(&state, &profile_id)?;
    state.database.open_chat_session(plan).await
}

pub fn db_chat_query_kind(sql: String) -> Result<Access, DbErrorInfo> {
    classify(&sql)
}

pub async fn db_chat_query_start(
    state: &AppState,
    session_id: String,
    sql: String,
    budget: Option<QueryBudget>,
    access: ChatAccess,
) -> Result<query::QueryStarted, DbErrorInfo> {
    let kind = classify(&sql)?;
    let owner = state.database.session(&session_id).await?;
    let plan = plan_for(&state, &owner.profile_id)?;
    access.check(&owner.profile_id, plan.profile.read_only, kind)?;
    if kind == Access::Delete
        && access.delete_confirmation.as_deref() != Some(plan.profile.name.as_str())
    {
        return Err(DbErrorInfo::new("permission", "删除前必须确认当前连接名称"));
    }
    let read_runtime = owner
        .chat_runtime
        .get()
        .cloned()
        .ok_or_else(|| DbErrorInfo::new("permission", "需要独立的数据库任务连接"))?;
    if plan.profile.updated_at != access.revision
        || read_runtime.endpoint.profile.updated_at != access.revision
        || owner.info().await.current_database != access.database
    {
        return Err(DbErrorInfo::new(
            "permission",
            "连接或当前数据库已变更，请重新确认",
        ));
    }
    let limit = std::time::Duration::from_millis(
        access
            .timeout_ms
            .clamp(1000, 600000)
            .min(plan.profile.query_timeout_ms),
    );
    // Never promote a read session to writable. Each approved write gets a
    // separate single-use connection, bound to the reviewed database.
    let (session, runtime) = if kind == Access::Read {
        if !owner.read_only_enforced {
            return Err(DbErrorInfo::new(
                "permission",
                "此引擎无法强制只读，已拒绝任务查询",
            ));
        }
        (owner.clone(), read_runtime)
    } else {
        let pair = tokio::time::timeout(
            limit,
            state
                .database
                .isolated_chat_connection(plan, &session_id, access.database.as_deref()),
        )
        .await
        .map_err(|_| DbErrorInfo::new("timeout", "建立写入连接超时，未执行语句"))??;
        let current = state.database.session(&session_id).await?;
        if !Arc::ptr_eq(&current, &owner)
            || current.info().await.current_database != access.database
        {
            return Err(DbErrorInfo::new(
                "permission",
                "数据库会话已变更，未执行写入",
            ));
        }
        pair
    };
    let mut budget = ResolvedBudget::resolve(budget.as_ref());
    budget.max_rows = budget.max_rows.min(50);
    budget.max_bytes = budget.max_bytes.min(65536);
    let started = state
        .database
        .queries
        .start(query::StartQueryRequest {
            session,
            runtime,
            sql,
            budget,
        })
        .await?;
    state
        .database
        .queries
        .arm_deadline(started.query_id.clone(), limit);
    Ok(started)
}

pub async fn db_query_start(
    state: &AppState,
    session_id: String,
    sql: String,
    budget: Option<QueryBudget>,
) -> Result<query::QueryStarted, DbErrorInfo> {
    if sql.trim().is_empty() {
        return Err(DbErrorInfo::new("query", "SQL 不能为空"));
    }
    let (session, runtime) = session_and_runtime(&state, &session_id).await?;
    if session.chat_runtime.get().is_some() {
        return Err(DbErrorInfo::new("permission", "请使用数据库任务查询入口"));
    }
    // 只读连接 + 产品没有只读事务（Doris/StarRocks）：服务器不会拒绝写语句，
    // 只能在入口逐条拦截。**这是客户端保障**，界面必须如实说明。
    if session.read_only && !session.read_only_enforced {
        let adapter = runtime.adapter()?;
        let dialect = adapter.dialect();
        let writes: Vec<String> = dialect
            .split_statements(&sql)
            .into_iter()
            .filter(|statement| !dialect.is_read_only_statement(statement))
            .collect();
        if !writes.is_empty() {
            return Err(DbErrorInfo::new(
                "permission",
                "该连接配置为只读，但这个产品没有服务器只读事务：语句会写数据，已在客户端拒绝",
            )
            .with_detail(
                "只读在这里是客户端拦截，不是服务器保障。确需执行写语句请新建一个非只读连接。",
            ));
        }
    }

    let budget = ResolvedBudget::resolve(budget.as_ref());
    state
        .database
        .queries
        .start(query::StartQueryRequest {
            session,
            runtime,
            sql,
            budget,
        })
        .await
}

pub async fn db_query_next(
    state: &AppState,
    query_id: String,
) -> Result<QueryBatchResponse, DbErrorInfo> {
    state.database.queries.next(&query_id).await
}

pub async fn db_query_cancel(state: &AppState, query_id: String) -> Result<String, DbErrorInfo> {
    state.database.queries.cancel(&query_id).await
}

pub async fn db_query_release(state: &AppState, query_id: String) -> Result<(), DbErrorInfo> {
    state.database.queries.release(&query_id).await;
    Ok(())
}

pub async fn db_query_state(
    state: &AppState,
    query_id: String,
) -> Result<Option<String>, DbErrorInfo> {
    Ok(state.database.queries.state(&query_id).await)
}

// ---------------------------------------------------------------------------
// 数据修改
// ---------------------------------------------------------------------------

pub async fn db_mutate_apply(
    state: &AppState,
    session_id: String,
    database: String,
    table: String,
    rows: Vec<RowMutation>,
    allow_non_transactional: Option<bool>,
) -> Result<MutationResult, DbErrorInfo> {
    if rows.is_empty() {
        return Err(DbErrorInfo::new("query", "没有待提交的修改"));
    }
    let (session, runtime) = session_and_runtime(&state, &session_id).await?;
    let detail =
        metadata::table_detail(&runtime, &state.database.metadata, &database, &table).await?;
    let request = MutationRequest {
        session_id,
        database,
        table,
        rows,
        allow_non_transactional,
    };
    let (result, _info) = mutate::apply(&runtime, &session, &detail, &request).await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// 导出
// ---------------------------------------------------------------------------

/// 从用户给的"文件名"里取最后一段：`/` 与 `\` 都当分隔符。
///
/// 不能直接用 `Path::file_name`：它只认**当前平台**的分隔符，macOS / Linux 上
/// `C:\Users\me\query.sql` 会被整串当成文件名，另存为对话框里就带上了盘符和
/// 反斜杠。用户从别处粘贴 Windows 路径是常事，这里两种都切。
fn last_name_segment(input: &str) -> Option<&str> {
    input
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty() && *segment != "." && *segment != "..")
}

fn export_file_name(suggested: &str, format: ExportFormat) -> String {
    let trimmed = suggested.trim();
    let base = last_name_segment(trimmed).unwrap_or("export");
    let extension = format.extension();
    if base
        .to_ascii_lowercase()
        .ends_with(&format!(".{extension}"))
    {
        base.to_string()
    } else {
        format!("{base}.{extension}")
    }
}

/// 导出路径必须由用户在系统“另存为”对话框中明确选择。
mod export;
pub use export::*;
