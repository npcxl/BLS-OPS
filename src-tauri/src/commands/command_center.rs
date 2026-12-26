#[tauri::command]
pub async fn command_search(
    state: tauri::State<'_, ops_core::state::AppState>,
    query: String,
    limit: Option<u32>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::command_center::CommandSearchHit>> {
    ops_core::commands::command_search(state.inner(), query, limit).await
}

#[tauri::command]
pub async fn command_probe_tools(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    tools: Vec<String>,
) -> Result<Vec<String>, String> {
    ops_core::commands::command_probe_tools(state.inner(), session_id, tools).await
}

#[tauri::command]
pub async fn command_param_values(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    param: String,
) -> Result<Vec<String>, String> {
    ops_core::commands::command_param_values(state.inner(), session_id, param).await
}

#[tauri::command]
pub async fn command_execute(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    knowledge_id: String,
    params: Option<ops_core::command_center::CommandParams>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::CommandExecutionResult> {
    ops_core::commands::command_execute(state.inner(), session_id, knowledge_id, params).await
}

#[tauri::command]
pub async fn command_match_text(
    text: String,
) -> Result<Option<ops_core::command_center::CommandSearchHit>, String> {
    ops_core::commands::command_match_text(text).await
}

#[tauri::command]
pub async fn command_toggle_favorite(
    state: tauri::State<'_, ops_core::state::AppState>,
    knowledge_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::command_toggle_favorite(state.inner(), knowledge_id).await
}

#[tauri::command]
pub async fn command_favorites(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<String>> {
    ops_core::commands::command_favorites(state.inner()).await
}

#[tauri::command]
pub async fn command_catalog_meta(
) -> ops_core::ops_error::OpsResult<ops_core::commands::CommandCatalogMeta> {
    ops_core::commands::command_catalog_meta().await
}
