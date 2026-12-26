#[tauri::command]
pub async fn db_profile_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> Result<Vec<ops_core::database::model::DatabaseProfile>, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_profile_list(state.inner())
}

#[tauri::command]
pub async fn db_profile_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> Result<
    Option<ops_core::database::model::DatabaseProfile>,
    ops_core::database::model::DbErrorInfo,
> {
    ops_core::commands::db_profile_get(state.inner(), id)
}

#[tauri::command]
pub async fn db_profile_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::database::SaveProfileRequest,
) -> Result<ops_core::database::model::DatabaseProfile, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_profile_save(state.inner(), request).await
}

#[tauri::command]
pub async fn db_profile_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_profile_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn db_test_connection(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::database::TestConnectionRequest,
) -> Result<ops_core::database::model::ConnectionTestResult, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_test_connection(state.inner(), request).await
}

#[tauri::command]
pub async fn db_connect(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    session_id: String,
) -> Result<ops_core::database::model::DbSessionInfo, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_connect(state.inner(), profile_id, session_id).await
}

#[tauri::command]
pub async fn db_session_info(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> Result<ops_core::database::model::DbSessionInfo, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_session_info(state.inner(), session_id).await
}

#[tauri::command]
pub async fn db_disconnect(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_disconnect(state.inner(), session_id).await
}

#[tauri::command]
pub async fn db_profile_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
) -> Result<ops_core::database::model::ProfileRuntimeStatus, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_profile_status(state.inner(), profile_id).await
}

#[tauri::command]
pub async fn db_profile_close(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_profile_close(state.inner(), profile_id).await
}

#[tauri::command]
pub async fn db_use_database(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    database: String,
) -> Result<ops_core::database::model::DbSessionInfo, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_use_database(state.inner(), session_id, database).await
}

#[tauri::command]
pub async fn db_metadata_databases(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
) -> Result<Vec<ops_core::database::model::DbDatabase>, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_metadata_databases(state.inner(), profile_id).await
}

#[tauri::command]
pub async fn db_metadata_tables(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    database: String,
) -> Result<Vec<ops_core::database::model::DbTable>, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_metadata_tables(state.inner(), profile_id, database).await
}

#[tauri::command]
pub async fn db_metadata_table(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    database: String,
    table: String,
) -> Result<ops_core::database::model::DbTableDetail, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_metadata_table(state.inner(), profile_id, database, table).await
}

#[tauri::command]
pub async fn db_schema_change_preview(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    request: ops_core::database::schema_ops::SchemaChange,
) -> Result<ops_core::database::schema_ops::SchemaPreview, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_schema_change_preview(state.inner(), session_id, request).await
}

#[tauri::command]
pub async fn db_table_schema_preview(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    request: ops_core::database::schema_ops::AlterTableRequest,
) -> Result<ops_core::database::schema_ops::SchemaPreview, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_table_schema_preview(state.inner(), session_id, request).await
}

#[tauri::command]
pub async fn db_table_schema_apply(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    request: ops_core::database::schema_ops::AlterTableRequest,
    expected_sql: String,
) -> Result<ops_core::database::schema_ops::SchemaOutcome, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_table_schema_apply(state.inner(), session_id, request, expected_sql)
        .await
}

#[tauri::command]
pub async fn db_schema_change_apply(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    request: ops_core::database::schema_ops::SchemaChange,
    expected_sql: String,
) -> Result<ops_core::database::schema_ops::SchemaOutcome, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_schema_change_apply(state.inner(), session_id, request, expected_sql)
        .await
}

#[tauri::command]
pub async fn db_table_operation_preview(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    request: ops_core::database::table_ops::TableOperationRequest,
) -> Result<
    ops_core::database::table_ops::TableOperationPreview,
    ops_core::database::model::DbErrorInfo,
> {
    ops_core::commands::db_table_operation_preview(state.inner(), session_id, request).await
}

#[tauri::command]
pub async fn db_table_operation_apply(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    request: ops_core::database::table_ops::TableOperationRequest,
    expected_sql: String,
) -> Result<
    ops_core::database::table_ops::TableOperationOutcome,
    ops_core::database::model::DbErrorInfo,
> {
    ops_core::commands::db_table_operation_apply(state.inner(), session_id, request, expected_sql)
        .await
}

#[tauri::command]
pub async fn db_metadata_invalidate(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: Option<String>,
) -> Result<ops_core::database::model::MetadataCacheStatus, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_metadata_invalidate(state.inner(), profile_id).await
}

#[tauri::command]
pub async fn db_table_browse(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::database::BrowseRequest,
) -> Result<ops_core::database::model::BrowseResult, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_table_browse(state.inner(), request).await
}

#[tauri::command]
pub async fn db_read_cell(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    database: String,
    table: String,
    key_values: Vec<Option<String>>,
    column: String,
    max_bytes: Option<usize>,
) -> Result<ops_core::database::model::DbValue, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_read_cell(
        state.inner(),
        profile_id,
        database,
        table,
        key_values,
        column,
        max_bytes,
    )
    .await
}

#[tauri::command]
pub async fn db_chat_connect(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
) -> Result<ops_core::database::model::DbSessionInfo, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_chat_connect(state.inner(), profile_id).await
}

#[tauri::command]
pub async fn db_chat_query_kind(
    sql: String,
) -> Result<ops_core::database::chat_access::Access, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_chat_query_kind(sql)
}

#[tauri::command]
pub async fn db_chat_query_start(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    sql: String,
    budget: Option<ops_core::database::QueryBudget>,
    access: ops_core::database::chat_access::ChatAccess,
) -> Result<ops_core::database::query::QueryStarted, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_chat_query_start(state.inner(), session_id, sql, budget, access).await
}

#[tauri::command]
pub async fn db_query_start(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    sql: String,
    budget: Option<ops_core::database::QueryBudget>,
) -> Result<ops_core::database::query::QueryStarted, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_query_start(state.inner(), session_id, sql, budget).await
}

#[tauri::command]
pub async fn db_query_next(
    state: tauri::State<'_, ops_core::state::AppState>,
    query_id: String,
) -> Result<ops_core::database::model::QueryBatchResponse, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_query_next(state.inner(), query_id).await
}

#[tauri::command]
pub async fn db_query_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    query_id: String,
) -> Result<String, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_query_cancel(state.inner(), query_id).await
}

#[tauri::command]
pub async fn db_query_release(
    state: tauri::State<'_, ops_core::state::AppState>,
    query_id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_query_release(state.inner(), query_id).await
}

#[tauri::command]
pub async fn db_query_state(
    state: tauri::State<'_, ops_core::state::AppState>,
    query_id: String,
) -> Result<Option<String>, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_query_state(state.inner(), query_id).await
}

#[tauri::command]
pub async fn db_mutate_apply(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    database: String,
    table: String,
    rows: Vec<ops_core::database::RowMutation>,
    allow_non_transactional: Option<bool>,
) -> Result<ops_core::database::model::MutationResult, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_mutate_apply(
        state.inner(),
        session_id,
        database,
        table,
        rows,
        allow_non_transactional,
    )
    .await
}

#[tauri::command]
pub async fn db_pick_export_path(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    suggested_name: String,
    format: Option<ops_core::database::ExportFormat>,
) -> Result<Option<String>, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_pick_export_path(
        crate::bridge::host(app),
        state.inner(),
        suggested_name,
        format,
    )
    .await
}

#[tauri::command]
pub async fn db_export_start(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    request: ops_core::database::ExportRequest,
) -> Result<ops_core::database::model::ExportStarted, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_export_start(state.inner(), profile_id, request).await
}

#[tauri::command]
pub async fn db_export_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    export_id: String,
) -> Result<ops_core::database::model::ExportProgress, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_export_status(state.inner(), export_id).await
}

#[tauri::command]
pub async fn db_export_outcome(
    state: tauri::State<'_, ops_core::state::AppState>,
    export_id: String,
) -> Result<ops_core::database::model::ExportOutcome, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_export_outcome(state.inner(), export_id).await
}

#[tauri::command]
pub async fn db_export_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    export_id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_export_cancel(state.inner(), export_id).await
}

#[tauri::command]
pub async fn db_export_remove(
    state: tauri::State<'_, ops_core::state::AppState>,
    export_id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_export_remove(state.inner(), export_id).await
}

#[tauri::command]
pub async fn db_history_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
) -> Result<
    Vec<ops_core::database::profiles::QueryHistoryEntry>,
    ops_core::database::model::DbErrorInfo,
> {
    ops_core::commands::db_history_list(state.inner(), profile_id)
}

#[tauri::command]
pub async fn db_history_record(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::database::profiles::HistoryWrite,
) -> Result<ops_core::database::profiles::QueryHistoryEntry, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_history_record(state.inner(), request)
}

#[tauri::command]
pub async fn db_history_clear(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: Option<String>,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_history_clear(state.inner(), profile_id)
}

#[tauri::command]
pub async fn db_open_sql_file(
    app: tauri::AppHandle,
) -> Result<Option<ops_core::commands::SqlFilePayload>, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_open_sql_file(crate::bridge::host(app)).await
}

#[tauri::command]
pub async fn db_save_sql_file(
    app: tauri::AppHandle,
    sql: String,
    suggested_name: String,
) -> Result<Option<String>, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_save_sql_file(crate::bridge::host(app), sql, suggested_name).await
}

#[tauri::command]
pub fn db_module_info() -> serde_json::Value {
    ops_core::commands::db_module_info()
}

#[tauri::command]
pub fn db_engines_catalog() -> Vec<crate::database::capability::EngineDescriptor> {
    ops_core::commands::db_engines_catalog()
}

#[tauri::command]
pub async fn db_redis_connect(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
) -> Result<ops_core::database::model::ProfileRuntimeStatus, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_connect(state.inner(), profile_id).await
}

#[tauri::command]
pub async fn db_redis_scan(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    pattern: Option<String>,
    cursor: u64,
    count: Option<usize>,
) -> Result<ops_core::database::redis_driver::RedisScanPage, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_scan(state.inner(), profile_id, db_index, pattern, cursor, count)
        .await
}

#[tauri::command]
pub async fn db_redis_key_info(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
) -> Result<ops_core::database::redis_driver::RedisKeyInfo, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_key_info(state.inner(), profile_id, db_index, key).await
}

#[tauri::command]
pub async fn db_redis_read_value(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    full: Option<bool>,
) -> Result<
    ops_core::database::redis_driver::RedisValuePayload,
    ops_core::database::model::DbErrorInfo,
> {
    ops_core::commands::db_redis_read_value(state.inner(), profile_id, db_index, key, full).await
}

#[tauri::command]
pub async fn db_redis_write_string(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    value: String,
    binary: Option<bool>,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_write_string(
        state.inner(),
        profile_id,
        db_index,
        key,
        value,
        binary,
    )
    .await
}

#[tauri::command]
pub async fn db_redis_key_create(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    value: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_key_create(state.inner(), profile_id, db_index, key, value).await
}

#[tauri::command]
pub async fn db_redis_set_scan(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    cursor: u64,
    count: usize,
) -> Result<ops_core::database::redis_driver::RedisSetPage, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_set_scan(state.inner(), profile_id, db_index, key, cursor, count)
        .await
}

#[tauri::command]
pub async fn db_redis_list_page(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    start: i64,
    count: usize,
) -> Result<ops_core::database::redis_driver::RedisListPage, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_list_page(state.inner(), profile_id, db_index, key, start, count)
        .await
}

#[tauri::command]
pub async fn db_redis_zset_page(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    start: i64,
    count: usize,
) -> Result<ops_core::database::redis_driver::RedisZSetPage, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_zset_page(state.inner(), profile_id, db_index, key, start, count)
        .await
}

#[tauri::command]
pub async fn db_redis_hash_scan(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    cursor: u64,
    count: Option<usize>,
) -> Result<ops_core::database::redis_driver::RedisHashPage, ops_core::database::model::DbErrorInfo>
{
    ops_core::commands::db_redis_hash_scan(state.inner(), profile_id, db_index, key, cursor, count)
        .await
}

#[tauri::command]
pub async fn db_redis_write_hash_field(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    field: String,
    value: Option<String>,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_write_hash_field(
        state.inner(),
        profile_id,
        db_index,
        key,
        field,
        value,
    )
    .await
}

#[tauri::command]
pub async fn db_redis_write_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    action: ops_core::database::redis_driver::ListWrite,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_write_list(state.inner(), profile_id, db_index, key, action).await
}

#[tauri::command]
pub async fn db_redis_write_set(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    member: String,
    add: bool,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_write_set(state.inner(), profile_id, db_index, key, member, add)
        .await
}

#[tauri::command]
pub async fn db_redis_write_zset(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    member: String,
    score: Option<f64>,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_write_zset(state.inner(), profile_id, db_index, key, member, score)
        .await
}

#[tauri::command]
pub async fn db_redis_key_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_key_delete(state.inner(), profile_id, db_index, key).await
}

#[tauri::command]
pub async fn db_chat_redis_expire(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    ttl_ms: i64,
    access: ops_core::database::chat_access::ChatAccess,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_chat_redis_expire(
        state.inner(),
        profile_id,
        db_index,
        key,
        ttl_ms,
        access,
    )
    .await
}

#[tauri::command]
pub async fn db_redis_key_expire(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    key: String,
    ttl_ms: Option<i64>,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_key_expire(state.inner(), profile_id, db_index, key, ttl_ms).await
}

#[tauri::command]
pub async fn db_redis_key_rename(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    old_key: String,
    new_key: String,
    overwrite: Option<bool>,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_key_rename(
        state.inner(),
        profile_id,
        db_index,
        old_key,
        new_key,
        overwrite,
    )
    .await
}

#[tauri::command]
pub async fn db_redis_publish(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    channel: String,
    message: String,
) -> Result<i64, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_publish(state.inner(), profile_id, db_index, channel, message)
        .await
}

#[tauri::command]
pub async fn db_chat_redis_subscribe(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    channel: String,
    on_message: tauri::ipc::Channel<serde_json::Value>,
    access: ops_core::database::chat_access::ChatAccess,
) -> Result<String, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_chat_redis_subscribe(
        state.inner(),
        profile_id,
        db_index,
        channel,
        ops_core::host::Channel::new(move |value| {
            on_message.send(value).map_err(|e| e.to_string())
        }),
        access,
    )
    .await
}

#[tauri::command]
pub async fn db_redis_subscribe(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile_id: String,
    db_index: i64,
    channel: String,
    on_message: tauri::ipc::Channel<serde_json::Value>,
) -> Result<String, ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_subscribe(
        state.inner(),
        profile_id,
        db_index,
        channel,
        ops_core::host::Channel::new(move |value| {
            on_message.send(value).map_err(|e| e.to_string())
        }),
    )
    .await
}

#[tauri::command]
pub async fn db_redis_unsubscribe(
    state: tauri::State<'_, ops_core::state::AppState>,
    sub_id: String,
) -> Result<(), ops_core::database::model::DbErrorInfo> {
    ops_core::commands::db_redis_unsubscribe(state.inner(), sub_id).await
}
