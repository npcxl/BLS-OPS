#[tauri::command]
pub async fn extreme_export_report(app: tauri::AppHandle, content: String) -> Result<bool, String> {
    ops_core::commands::extreme_export_report(crate::bridge::host(app), content).await
}

#[tauri::command]
pub async fn extreme_pick_workspace_folders(
    app: tauri::AppHandle,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::commands::WorkspaceFolderImport>> {
    ops_core::commands::extreme_pick_workspace_folders(crate::bridge::host(app)).await
}

#[tauri::command]
pub async fn extreme_memory_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::commands::ExtremeMemory>> {
    ops_core::commands::extreme_memory_list(state.inner())
}

#[tauri::command]
pub async fn extreme_memory_context(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: Option<String>,
    workspace_id: String,
    recovery_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::commands::ExtremeMemory>> {
    ops_core::commands::extreme_memory_context(state.inner(), server_id, workspace_id, recovery_id)
}

#[tauri::command]
pub async fn extreme_memory_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    memory: ops_core::commands::ExtremeMemory,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_memory_save(state.inner(), memory)
}

#[tauri::command]
pub async fn extreme_memory_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_memory_delete(state.inner(), id)
}

#[tauri::command]
pub async fn extreme_memory_clear(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_memory_clear(state.inner())
}

#[tauri::command]
pub async fn extreme_workspace_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<serde_json::Value>> {
    ops_core::commands::extreme_workspace_list(state.inner())
}

#[tauri::command]
pub async fn extreme_workspace_sync(
    state: tauri::State<'_, ops_core::state::AppState>,
    workspaces: Vec<serde_json::Value>,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_workspace_sync(state.inner(), workspaces)
}

#[tauri::command]
pub async fn extreme_chat_export(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
    workspace_ids: Option<Vec<String>>,
    server_mode: Option<String>,
) -> ops_core::ops_error::OpsResult<crate::extreme_chat_archive::ExtremeChatExportSummary> {
    ops_core::commands::extreme_chat_export(state.inner(), path, workspace_ids, server_mode).await
}

#[tauri::command]
pub async fn extreme_chat_import_preview(
    path: String,
) -> ops_core::ops_error::OpsResult<crate::extreme_chat_archive::ExtremeChatImportPreview> {
    ops_core::commands::extreme_chat_import_preview(path).await
}

#[tauri::command]
pub async fn extreme_chat_import(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
    assignments: Option<std::collections::HashMap<String, String>>,
    options: Option<ops_core::extreme_chat_archive::ExtremeChatImportOptions>,
) -> ops_core::ops_error::OpsResult<crate::extreme_chat_archive::ExtremeChatImportResult> {
    ops_core::commands::extreme_chat_import(state.inner(), path, assignments, options).await
}

#[tauri::command]
pub async fn extreme_task_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    task: ops_core::commands::ExtremeTaskRecord,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_task_save(state.inner(), task)
}

#[tauri::command]
pub async fn extreme_task_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    limit: Option<i64>,
    kind: Option<String>,
    status: Option<String>,
    server: Option<String>,
    server_id: Option<String>,
    workspace_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::commands::ExtremeTaskRecord>> {
    ops_core::commands::extreme_task_list(
        state.inner(),
        limit,
        kind,
        status,
        server,
        server_id,
        workspace_id,
    )
}

#[tauri::command]
pub async fn extreme_context_tasks(
    state: tauri::State<'_, ops_core::state::AppState>,
    workspace_id: String,
    ids: Vec<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::commands::ExtremeTaskRecord>> {
    ops_core::commands::extreme_context_tasks(state.inner(), workspace_id, ids)
}

#[tauri::command]
pub async fn extreme_task_rename(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    name: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_task_rename(state.inner(), id, name)
}

#[tauri::command]
pub async fn extreme_task_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::extreme_task_delete(state.inner(), id)
}
