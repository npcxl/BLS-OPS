#[tauri::command]
pub async fn git_grant_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> Result<Vec<serde_json::Value>, String> {
    ops_core::commands::git_grant_list(state.inner())
}

#[tauri::command]
pub async fn git_grant_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    draft: ops_core::git_access::Draft,
) -> Result<(), String> {
    ops_core::commands::git_grant_save(state.inner(), draft)
}

#[tauri::command]
pub async fn git_grant_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> Result<(), String> {
    ops_core::commands::git_grant_delete(state.inner(), id)
}

#[tauri::command]
pub async fn git_grant_test(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> Result<(), String> {
    ops_core::commands::git_grant_test(state.inner(), id).await
}
