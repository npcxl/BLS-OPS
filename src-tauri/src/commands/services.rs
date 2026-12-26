#[tauri::command]
pub async fn service_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Vec<crate::systemd::ServiceUnit>> {
    ops_core::commands::service_list(state.inner(), session_id).await
}

#[tauri::command]
pub async fn service_action(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    action: String,
    unit: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::service_action(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        action,
        unit,
    )
    .await
}

#[tauri::command]
pub async fn service_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    unit: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::service_status(state.inner(), session_id, unit).await
}

#[tauri::command]
pub async fn journal_query(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    unit: Option<String>,
    lines: u32,
    priority: Option<u8>,
) -> ops_core::ops_error::OpsResult<Vec<crate::journal::JournalEntry>> {
    ops_core::commands::journal_query(state.inner(), session_id, unit, lines, priority).await
}

#[tauri::command]
pub async fn journal_disk_usage(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<crate::journal::JournalDiskUsage> {
    ops_core::commands::journal_disk_usage(state.inner(), session_id).await
}
