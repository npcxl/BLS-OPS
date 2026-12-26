#[tauri::command]
pub async fn ai_free_models(source: String) -> Result<Vec<String>, String> {
    ops_core::commands::ai_free_models(source).await
}

#[tauri::command]
pub async fn ai_free_models_cached(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::FreeModelCatalog>> {
    ops_core::commands::ai_free_models_cached(state.inner()).await
}

#[tauri::command]
pub async fn ai_free_models_refresh(
    state: tauri::State<'_, ops_core::state::AppState>,
    source: String,
) -> ops_core::ops_error::OpsResult<ops_core::db::FreeModelCatalog> {
    ops_core::commands::ai_free_models_refresh(state.inner(), source).await
}
