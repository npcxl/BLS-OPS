#[tauri::command]
pub async fn trash_move(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<ops_core::trash::TrashEntry> {
    ops_core::commands::trash_move(crate::bridge::host(app), state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn trash_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::trash::TrashEntry>> {
    ops_core::commands::trash_list(state.inner(), session_id).await
}

#[tauri::command]
pub async fn trash_restore(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    id: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::trash_restore(crate::bridge::host(app), state.inner(), session_id, id).await
}

#[tauri::command]
pub async fn trash_purge(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::trash_purge(state.inner(), session_id, id).await
}

#[tauri::command]
pub async fn trash_empty(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<usize> {
    ops_core::commands::trash_empty(state.inner(), session_id).await
}
