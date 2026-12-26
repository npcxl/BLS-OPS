#[tauri::command]
pub async fn vscode_open_remote_folder(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<ops_core::commands::VscodeOpenResult> {
    ops_core::commands::vscode_open_remote_folder(state.inner(), server_id, path)
}
