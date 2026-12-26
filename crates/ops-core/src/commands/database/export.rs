use super::*;
pub async fn db_pick_export_path(
    app: crate::host::Host,
    state: &AppState,
    suggested_name: String,
    format: Option<ExportFormat>,
) -> Result<Option<String>, DbErrorInfo> {
    let format = format.unwrap_or_default();
    let extension = format.extension();
    let picked = app
        .bridge
        .save(&export_file_name(&suggested_name, format), extension)
        .map_err(db_error)?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let mut path = picked;
    if path.extension().is_none() {
        path.set_extension(extension);
    }
    let path = path.to_string_lossy().to_string();
    state
        .export_paths
        .lock()
        .map_err(|_| DbErrorInfo::new("config", "导出路径授权状态不可用"))?
        .insert(path.clone());
    Ok(Some(path))
}

pub async fn db_export_start(
    state: &AppState,
    profile_id: String,
    request: ExportRequest,
) -> Result<ExportStarted, DbErrorInfo> {
    if !state
        .export_paths
        .lock()
        .map_err(|_| DbErrorInfo::new("config", "导出路径授权状态不可用"))?
        .contains(&request.target_path)
    {
        return Err(DbErrorInfo::new(
            "permission",
            "导出路径必须通过系统“另存为”对话框选择",
        ));
    }
    let runtime = runtime_for(&state, &profile_id).await?;
    let detail = match &request.table {
        Some(target) => Some(
            metadata::table_detail(
                &runtime,
                &state.database.metadata,
                &target.database,
                &target.table,
            )
            .await?,
        ),
        None => None,
    };
    state.database.exports.start(runtime, request, detail).await
}

pub async fn db_export_status(
    state: &AppState,
    export_id: String,
) -> Result<ExportProgress, DbErrorInfo> {
    state.database.exports.status(&export_id).await
}

pub async fn db_export_outcome(
    state: &AppState,
    export_id: String,
) -> Result<ExportOutcome, DbErrorInfo> {
    state.database.exports.outcome(&export_id).await
}

pub async fn db_export_cancel(state: &AppState, export_id: String) -> Result<(), DbErrorInfo> {
    state.database.exports.cancel(&export_id).await
}

pub async fn db_export_remove(state: &AppState, export_id: String) -> Result<(), DbErrorInfo> {
    state.database.exports.remove(&export_id).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// SQL 历史（显式、可清空）
// ---------------------------------------------------------------------------

pub fn db_history_list(
    state: &AppState,
    profile_id: String,
) -> Result<Vec<profiles::QueryHistoryEntry>, DbErrorInfo> {
    let conn = open_db(&state).map_err(db_error)?;
    profiles::list_history(&conn, &profile_id).map_err(db_error)
}

pub fn db_history_record(
    state: &AppState,
    request: profiles::HistoryWrite,
) -> Result<profiles::QueryHistoryEntry, DbErrorInfo> {
    let conn = open_db(&state).map_err(db_error)?;
    profiles::record_history_request(&conn, &request).map_err(db_error)
}

pub fn db_history_clear(state: &AppState, profile_id: Option<String>) -> Result<(), DbErrorInfo> {
    let conn = open_db(&state).map_err(db_error)?;
    profiles::clear_history(&conn, profile_id.as_deref()).map_err(db_error)
}

// ---------------------------------------------------------------------------
// SQL 文件（对话框由 Rust 打开，前端不能自行指定任意路径）
// ---------------------------------------------------------------------------

/// 单个 SQL 文件的上限：防止误选一个巨大文件把编辑器卡死。
pub(super) const MAX_SQL_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SqlFilePayload {
    pub path: String,
    pub content: String,
}

pub(super) fn sql_file_name(suggested: &str) -> String {
    let trimmed = suggested.trim();
    let base = last_name_segment(trimmed).unwrap_or("query.sql");
    if base.to_ascii_lowercase().ends_with(".sql") {
        base.to_string()
    } else {
        format!("{base}.sql")
    }
}

pub(super) async fn read_sql_file_at(path: &std::path::Path) -> Result<String, DbErrorInfo> {
    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|error| DbErrorInfo::new("config", format!("无法读取 SQL 文件：{error}")))?;
    if metadata.len() > MAX_SQL_FILE_BYTES {
        return Err(DbErrorInfo::new(
            "config",
            format!(
                "SQL 文件超过 {} MiB，拒绝打开",
                MAX_SQL_FILE_BYTES / 1024 / 1024
            ),
        ));
    }
    tokio::fs::read_to_string(path).await.map_err(|error| {
        DbErrorInfo::new(
            "config",
            format!("SQL 文件不是 UTF-8 文本或无法读取：{error}"),
        )
    })
}

pub(super) async fn write_sql_file_at(
    path: &std::path::Path,
    sql: &str,
) -> Result<(), DbErrorInfo> {
    if sql.len() as u64 > MAX_SQL_FILE_BYTES {
        return Err(DbErrorInfo::new(
            "config",
            format!(
                "SQL 内容超过 {} MiB，拒绝写入",
                MAX_SQL_FILE_BYTES / 1024 / 1024
            ),
        ));
    }
    tokio::fs::write(path, sql)
        .await
        .map_err(|error| DbErrorInfo::new("config", format!("写入 SQL 文件失败：{error}")))
}

pub async fn db_open_sql_file(
    app: crate::host::Host,
) -> Result<Option<SqlFilePayload>, DbErrorInfo> {
    let picked = app.bridge.open("sql").map_err(db_error)?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked;
    let content = read_sql_file_at(&path).await?;
    Ok(Some(SqlFilePayload {
        path: path.to_string_lossy().to_string(),
        content,
    }))
}

pub async fn db_save_sql_file(
    app: crate::host::Host,
    sql: String,
    suggested_name: String,
) -> Result<Option<String>, DbErrorInfo> {
    if sql.len() as u64 > MAX_SQL_FILE_BYTES {
        return Err(DbErrorInfo::new(
            "config",
            format!(
                "SQL 内容超过 {} MiB，拒绝写入",
                MAX_SQL_FILE_BYTES / 1024 / 1024
            ),
        ));
    }
    let picked = app
        .bridge
        .save(&sql_file_name(&suggested_name), "sql")
        .map_err(db_error)?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let mut path = picked;
    if path.extension().is_none() {
        path.set_extension("sql");
    }
    write_sql_file_at(&path, &sql).await?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 供前端检查同名命令是否注册（调试用；不参与业务）。
pub fn db_module_info() -> serde_json::Value {
    let engines: Vec<serde_json::Value> = crate::database::engine_registry::all()
        .iter()
        .map(|engine| {
            serde_json::json!({
                "id": engine.id,
                "product": engine.product,
                "family": engine.family,
                "implementation": engine.implementation,
            })
        })
        .collect();
    serde_json::json!({
        "engines": engines,
        "mysql_driver": "mysql_async 0.37 (rustls, ring)",
    })
}

/// 引擎目录：前端连接表单、图标与能力门的**唯一事实来源**。
///
/// 后端注册表是权威的；前端不再维护 `supported` 布尔，避免"界面说支持、
/// 后端其实没有驱动"这种漂移。
pub fn db_engines_catalog() -> Vec<crate::database::capability::EngineDescriptor> {
    crate::database::engine_registry::all().to_vec()
}

#[cfg(test)]
mod tests {
    use super::super::{export_file_name, sql_file_name};
    use crate::database::model::ExportFormat;

    #[test]
    fn sql_file_name_never_contains_path_segments() {
        assert_eq!(sql_file_name("query"), "query.sql");
        assert_eq!(sql_file_name("../secret.sql"), "secret.sql");
        assert_eq!(sql_file_name(r"C:\Users\me\query.SQL"), "query.SQL");
        assert_eq!(sql_file_name("   "), "query.sql");
    }

    #[test]
    fn export_file_name_never_contains_path_segments() {
        assert_eq!(export_file_name("orders", ExportFormat::Csv), "orders.csv");
        assert_eq!(
            export_file_name("../../orders.csv", ExportFormat::Csv),
            "orders.csv"
        );
        assert_eq!(
            export_file_name(r"C:\exports\orders.CSV", ExportFormat::Csv),
            "orders.CSV"
        );
        assert_eq!(export_file_name("  ", ExportFormat::Csv), "export.csv");
    }
}

// ---------------------------------------------------------------------------
// Redis 引擎：与 SQL 管线平行的键值命令族。
// 命名统一 `db_redis_*`；所有命令按 profile_id 定位会话（Redis 没有
// 逻辑会话/事务的概念），db_index 由前端显式传（0..=15）。
// ---------------------------------------------------------------------------

use crate::database::redis_driver::{
    ListWrite, RedisHashPage, RedisKeyInfo, RedisListPage, RedisScanPage, RedisSession,
    RedisSetPage, RedisValuePayload, RedisZSetPage,
};

pub(super) async fn redis_session_for(
    state: &&AppState,
    profile_id: &str,
) -> Result<Arc<RedisSession>, DbErrorInfo> {
    state.redis.session(profile_id).await
}

pub async fn db_redis_connect(
    state: &AppState,
    profile_id: String,
) -> Result<ProfileRuntimeStatus, DbErrorInfo> {
    let plan = plan_for(&state, &profile_id)?;
    if plan.profile.engine != ENGINE_REDIS {
        return Err(DbErrorInfo::new(
            "unsupported",
            format!(
                "db_redis_connect 只接受 Redis 连接（当前 {}）",
                plan.profile.engine
            ),
        ));
    }
    let session = state.redis.runtime(&state.database.tunnels, plan).await?;
    Ok(session.status(0).await)
}

pub async fn db_redis_scan(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    pattern: Option<String>,
    cursor: u64,
    count: Option<usize>,
) -> Result<RedisScanPage, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session
        .scan(
            db_index,
            pattern.as_deref().unwrap_or("*"),
            cursor,
            count.unwrap_or(100),
        )
        .await
}

pub async fn db_redis_key_info(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
) -> Result<RedisKeyInfo, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.key_info(db_index, &key).await
}

pub async fn db_redis_read_value(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    // false/缺省 = 只给预览（大 string 只取前 256 KiB 并带 truncated 标记）。
    full: Option<bool>,
) -> Result<RedisValuePayload, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session
        .read_value(db_index, &key, full.unwrap_or(false))
        .await
}

pub async fn db_redis_write_string(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    value: String,
    // true = value 是原始字节的 Base64 编码，写入前解码（二进制无损往返）。
    binary: Option<bool>,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session
        .write_string(db_index, &key, &value, binary.unwrap_or(false))
        .await
}

/// 新建 string 键：SET NX 原子写入，键已存在时报错、绝不静默覆盖。
pub async fn db_redis_key_create(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    value: String,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.create_string_key(db_index, &key, &value).await
}

/// SSCAN 续扫一页：set 一律游标分页，绝不 SMEMBERS / SRANDMEMBER 采样。
pub async fn db_redis_set_scan(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    cursor: u64,
    count: usize,
) -> Result<RedisSetPage, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.set_scan(db_index, &key, cursor, count).await
}

/// list 按索引分页：翻到第 5000 条以后的部分（LRANGE 的 start/stop 是稳定索引）。
pub async fn db_redis_list_page(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    start: i64,
    count: usize,
) -> Result<RedisListPage, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.list_page(db_index, &key, start, count).await
}

/// zset 按索引分页（ZRANGE start/stop WITHSCORES）。
pub async fn db_redis_zset_page(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    start: i64,
    count: usize,
) -> Result<RedisZSetPage, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.zset_page(db_index, &key, start, count).await
}

/// HSCAN 续扫一页：hash 一律分页读取，绝不 HGETALL。
pub async fn db_redis_hash_scan(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    cursor: u64,
    count: Option<usize>,
) -> Result<RedisHashPage, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session
        .hash_scan(db_index, &key, cursor, count.unwrap_or(200))
        .await
}

pub async fn db_redis_write_hash_field(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    field: String,
    // None = 删除字段。
    value: Option<String>,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session
        .write_hash_field(db_index, &key, &field, value.as_deref())
        .await
}

pub async fn db_redis_write_list(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    action: ListWrite,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.write_list(db_index, &key, action).await
}

pub async fn db_redis_write_set(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    member: String,
    add: bool,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.write_set(db_index, &key, &member, add).await
}

pub async fn db_redis_write_zset(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    member: String,
    // None = 移除成员。
    score: Option<f64>,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.write_zset(db_index, &key, &member, score).await
}

pub async fn db_redis_key_delete(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.delete_key(db_index, &key).await
}

pub async fn db_chat_redis_expire(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    ttl_ms: i64,
    access: ChatAccess,
) -> Result<(), DbErrorInfo> {
    let plan = plan_for(&state, &profile_id)?;
    if plan.profile.updated_at != access.revision || access.database != Some(db_index.to_string()) {
        return Err(DbErrorInfo::new("permission", "Redis 连接或库已变更"));
    }
    access.check(&profile_id, plan.profile.read_only, Access::Change)?;
    if ttl_ms <= 0 {
        return Err(DbErrorInfo::new("permission", "TTL must be positive"));
    }
    let session = redis_session_for(&state, &profile_id).await?;
    session.expire_key(db_index, &key, Some(ttl_ms)).await
}

pub async fn db_redis_key_expire(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    key: String,
    // None = PERSIST（永久）。
    ttl_ms: Option<i64>,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.expire_key(db_index, &key, ttl_ms).await
}

pub async fn db_redis_key_rename(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    old_key: String,
    new_key: String,
    // false/缺省 = RENAMENX（目标已存在就报错）；true = 用户明确同意覆盖。
    overwrite: Option<bool>,
) -> Result<(), DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session
        .rename_key(db_index, &old_key, &new_key, overwrite.unwrap_or(false))
        .await
}

pub async fn db_redis_publish(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    channel: String,
    message: String,
) -> Result<i64, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    session.publish(db_index, &channel, &message).await
}

pub async fn db_chat_redis_subscribe(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    channel: String,
    on_message: crate::host::Channel<serde_json::Value>,
    access: ChatAccess,
) -> Result<String, DbErrorInfo> {
    let plan = plan_for(&state, &profile_id)?;
    if plan.profile.updated_at != access.revision || access.database != Some(db_index.to_string()) {
        return Err(DbErrorInfo::new("permission", "Redis 连接或库已变更"));
    }
    access.check(&profile_id, plan.profile.read_only, Access::Listen)?;
    db_redis_subscribe(state, profile_id, db_index, channel, on_message).await
}

/// 订阅：后台长任务把消息经 Channel 推给前端；返回 sub_id。
pub async fn db_redis_subscribe(
    state: &AppState,
    profile_id: String,
    db_index: i64,
    channel: String,
    on_message: crate::host::Channel<serde_json::Value>,
) -> Result<String, DbErrorInfo> {
    let session = redis_session_for(&state, &profile_id).await?;
    state
        .redis
        .subscribe(session, db_index, channel, on_message)
        .await
}

pub async fn db_redis_unsubscribe(state: &AppState, sub_id: String) -> Result<(), DbErrorInfo> {
    state.redis.unsubscribe(&sub_id).await;
    Ok(())
}
