#[tauri::command]
pub async fn backup_export(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
    settings: Option<serde_json::Value>,
) -> ops_core::ops_error::OpsResult<crate::backup::BackupSummary> {
    ops_core::commands::backup_export(state.inner(), path, settings).await
}

#[tauri::command]
pub async fn backup_preview(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
) -> ops_core::ops_error::OpsResult<crate::backup::BackupPreview> {
    ops_core::commands::backup_preview(state.inner(), path).await
}

#[tauri::command]
pub async fn backup_import(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
    overwrite: bool,
) -> ops_core::ops_error::OpsResult<crate::backup::BackupImportResult> {
    ops_core::commands::backup_import(state.inner(), path, overwrite).await
}
