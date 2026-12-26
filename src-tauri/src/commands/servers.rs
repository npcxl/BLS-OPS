#[tauri::command]
pub async fn server_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::ServerRecord>> {
    ops_core::commands::server_list(state.inner())
}

#[tauri::command]
pub async fn server_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::db::ServerRecord>> {
    ops_core::commands::server_get(state.inner(), id)
}

#[tauri::command]
pub async fn server_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    server: ops_core::db::ServerRecord,
) -> ops_core::ops_error::OpsResult<ops_core::db::ServerRecord> {
    ops_core::commands::server_save(state.inner(), server)
}

#[tauri::command]
pub async fn server_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::db::CascadeResult> {
    ops_core::commands::server_delete(state.inner(), id)
}

#[tauri::command]
pub async fn server_set_favorite(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    favorite: bool,
) -> ops_core::ops_error::OpsResult<ops_core::db::ServerRecord> {
    ops_core::commands::server_set_favorite(state.inner(), id, favorite)
}

#[tauri::command]
pub async fn server_move_to_group(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    group_id: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::db::ServerRecord> {
    ops_core::commands::server_move_to_group(state.inner(), id, group_id)
}

#[tauri::command]
pub async fn group_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::ServerGroupRecord>> {
    ops_core::commands::group_list(state.inner())
}

#[tauri::command]
pub async fn group_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    group: ops_core::db::ServerGroupRecord,
) -> ops_core::ops_error::OpsResult<ops_core::db::ServerGroupRecord> {
    ops_core::commands::group_save(state.inner(), group)
}

#[tauri::command]
pub async fn group_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::group_delete(state.inner(), id)
}
