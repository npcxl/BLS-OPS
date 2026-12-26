//! MCP 服务管理 IPC：列表 / 保存 / 删除 / 测试连接 / 工具启停。
//!
//! 真正的 JSON-RPC 客户端在 `crate::mcp`；命令层只做参数与错误转换。

use serde_json::Value;

use crate::mcp::{self, McpServerConfig, McpServerInput, McpTestResult};
use crate::ops_error::{OpsError, OpsResult};
use crate::state::AppState;

pub fn mcp_server_list(state: &AppState) -> OpsResult<Vec<McpServerConfig>> {
    mcp::list_servers(&state.db).map_err(|error| OpsError::new("config", error.to_string()))
}

pub fn mcp_server_save(state: &AppState, request: McpServerInput) -> OpsResult<McpServerConfig> {
    mcp::save(&state.db, request)
        .map_err(|error| OpsError::new("config", error.to_string()))
        .inspect(|_| state.changed("extreme-mcp-changed"))
}

pub fn mcp_server_delete(state: &AppState, id: String) -> OpsResult<()> {
    mcp::delete(&state.db, &id)
        .map_err(|error| OpsError::new("config", error.to_string()))
        .inspect(|_| state.changed("extreme-mcp-changed"))
}

/// 测试连接并刷新能力（tools / resources / prompts）。
pub async fn mcp_server_test(state: &AppState, id: String) -> OpsResult<McpTestResult> {
    let db = state.db.clone();
    mcp::test(&db, &id)
        .await
        .map_err(|error| OpsError::new("mcp", error.to_string()))
        .inspect(|_| state.changed("extreme-mcp-changed"))
}

pub async fn mcp_preview(
    state: &AppState,
    id: String,
    method: String,
    target: String,
    arguments: Value,
    server_id: Option<String>,
    workspace_id: Option<String>,
) -> OpsResult<Value> {
    mcp::preview_capability(
        &state.db,
        &id,
        &method,
        &target,
        arguments,
        server_id.as_deref(),
        workspace_id.as_deref(),
    )
    .await
    .map_err(|error| OpsError::new("mcp", error.to_string()))
}

/// 未保存配置的连接测试：表单里先测再存，不落库、不写钥匙串。
pub async fn mcp_server_test_draft(request: McpServerInput) -> OpsResult<McpTestResult> {
    let config =
        mcp::draft_config(request).map_err(|error| OpsError::new("config", error.to_string()))?;
    Ok(mcp::test_draft(&config).await)
}

/// 重新检测本机运行环境（uv / uvx / Node / npx / Docker）。
///
/// 每次都重新读 PATH / 用户级与系统级 PATH，所以用户装完环境后点"重新检测"
/// 就能看到最新结果，不需要重启应用。传入 `command` 时额外探测该条自定义命令。
pub async fn mcp_runtime_status(command: Option<String>) -> OpsResult<Value> {
    let report = crate::mcp_runtime::probe_all().await;
    let mut value =
        serde_json::to_value(&report).map_err(|error| OpsError::new("mcp", error.to_string()))?;
    if let Some(command) = command
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
    {
        let probe = crate::mcp_runtime::probe_command(&command).await;
        value["command"] =
            serde_json::to_value(probe).map_err(|error| OpsError::new("mcp", error.to_string()))?;
    }
    Ok(value)
}

/// 官方 MCP Registry 搜索（关键词 / 分页 / 失败重试在客户端实现）。
pub async fn mcp_registry_search(
    query: String,
    cursor: Option<String>,
    limit: Option<u32>,
) -> OpsResult<Value> {
    mcp::registry_search(&query, cursor.as_deref(), limit.unwrap_or(20))
        .await
        .map_err(|error| OpsError::new("mcp", error.to_string()))
}

/// 单个工具启用状态（只改缓存，不触发连接）。
pub fn mcp_tool_set_enabled(
    state: &AppState,
    id: String,
    tool: String,
    enabled: bool,
) -> OpsResult<()> {
    mcp::set_tool_enabled(&state.db, &id, &tool, enabled)
        .map_err(|error| OpsError::new("config", error.to_string()))
        .inspect(|_| state.changed("extreme-mcp-changed"))
}
