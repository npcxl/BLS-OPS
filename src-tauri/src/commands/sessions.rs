#[tauri::command]
pub async fn session_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    limit: Option<i64>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::SessionRecord>> {
    ops_core::commands::session_list(state.inner(), limit)
}

#[tauri::command]
pub async fn session_stats(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::SessionStats> {
    ops_core::commands::session_stats(state.inner()).await
}

#[tauri::command]
pub async fn history_record(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    server_id: String,
    server_name: String,
    command: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::history_record(state.inner(), session_id, server_id, server_name, command)
}

#[tauri::command]
pub async fn history_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    limit: Option<i64>,
    filter: Option<ops_core::db::CommandHistoryFilter>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::CommandHistoryRecord>> {
    ops_core::commands::history_list(state.inner(), limit, filter)
}

#[tauri::command]
pub async fn audit_log_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    limit: Option<i64>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::AuditLogRecord>> {
    ops_core::commands::audit_log_list(state.inner(), limit)
}
