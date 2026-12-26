#[tauri::command]
pub async fn editor_list_available() -> Vec<crate::editor_sync::EditorInfo> {
    ops_core::commands::editor_list_available().await
}

#[tauri::command]
pub async fn editor_sync_open(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    remote_path: String,
    editor_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::editor_sync::SyncSessionInfo> {
    ops_core::commands::editor_sync_open(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        remote_path,
        editor_id,
    )
    .await
}

#[tauri::command]
pub async fn editor_sync_close(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    sync_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::editor_sync::SyncSessionInfo> {
    ops_core::commands::editor_sync_close(crate::bridge::host(app), state.inner(), sync_id).await
}

#[tauri::command]
pub async fn editor_sync_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::editor_sync::SyncSessionInfo>> {
    ops_core::commands::editor_sync_list(state.inner(), session_id).await
}
