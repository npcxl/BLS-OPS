#[tauri::command]
pub async fn mcp_server_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::mcp::McpServerConfig>> {
    ops_core::commands::mcp_server_list(state.inner())
}

#[tauri::command]
pub async fn mcp_server_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::mcp::McpServerInput,
) -> ops_core::ops_error::OpsResult<ops_core::mcp::McpServerConfig> {
    ops_core::commands::mcp_server_save(state.inner(), request)
}

#[tauri::command]
pub async fn mcp_server_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::mcp_server_delete(state.inner(), id)
}

#[tauri::command]
pub async fn mcp_server_test(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::mcp::McpTestResult> {
    ops_core::commands::mcp_server_test(state.inner(), id).await
}

#[tauri::command]
pub async fn mcp_preview(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    method: String,
    target: String,
    arguments: serde_json::Value,
    server_id: Option<String>,
    workspace_id: Option<String>,
) -> ops_core::ops_error::OpsResult<serde_json::Value> {
    ops_core::commands::mcp_preview(
        state.inner(),
        id,
        method,
        target,
        arguments,
        server_id,
        workspace_id,
    )
    .await
}

#[tauri::command]
pub async fn mcp_server_test_draft(
    request: ops_core::mcp::McpServerInput,
) -> ops_core::ops_error::OpsResult<ops_core::mcp::McpTestResult> {
    ops_core::commands::mcp_server_test_draft(request).await
}

#[tauri::command]
pub async fn mcp_runtime_status(
    command: Option<String>,
) -> ops_core::ops_error::OpsResult<serde_json::Value> {
    ops_core::commands::mcp_runtime_status(command).await
}

#[tauri::command]
pub async fn mcp_registry_search(
    query: String,
    cursor: Option<String>,
    limit: Option<u32>,
) -> ops_core::ops_error::OpsResult<serde_json::Value> {
    ops_core::commands::mcp_registry_search(query, cursor, limit).await
}

#[tauri::command]
pub async fn mcp_tool_set_enabled(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    tool: String,
    enabled: bool,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::mcp_tool_set_enabled(state.inner(), id, tool, enabled)
}
