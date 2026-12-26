#[tauri::command]
pub async fn ai_free_models(source: String) -> Result<Vec<String>, String> {
    ops_core::commands::ai_free_models(source).await
}
