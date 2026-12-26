//! MCP（Model Context Protocol）服务管理 + 最小客户端。
//!
//! 只实现客户端需要的三件事：
//! * stdio / Streamable HTTP 的 JSON-RPC 2.0 会话（initialize → 请求）；
//! * `tools/list` / `resources/list` / `prompts/list` 能力刷新与缓存；
//! * `tools/call` 执行，供超能 Agent 把启用的 MCP 工具当成普通工具调用。
//!
//! 设计取舍：
//! * **每次调用一个会话**（stdio 起一个子进程，HTTP 走 initialize + 请求），
//!   不维护常驻连接 —— 配置简单、进程不会泄漏；代价是首次调用有握手延迟。
//! * 能力缓存写进 SQLite（`mcp_servers` 一行一个服务的 JSON），刷新由用户触发，
//!   发任务时把启用工具的定义带进 `AgentInput`，执行时不再查库。
//! * env / headers 里的值写进系统钥匙串（`mcp:<id>:header|env:<name>`），
//!   SQLite 只存名字与是否已设置；连接/调用前再从钥匙串取出。

use std::collections::HashMap;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

use crate::agent::Lang;
use crate::db::AppDb;
use crate::keyring;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
/// 首次启动（`initialize`）单独给的预算。
///
/// 实测（Windows + nvm4w + Docker Desktop 的 k8s）：`npx -y
/// kubernetes-mcp-server@latest` 冷启动要下载 27 MB 的平台二进制包（约 6 秒，
/// 取决于网络），之后服务自己连集群目标还要 ~16 秒，合计 22–25 秒 —— 和 25 秒
/// 预算几乎重合。网络稍慢就必然超时，而超时会把连接打成 `error` 并**清空工具
/// 列表**，任务侧 `bindings_for` 只认 `connected` 的连接，于是这个 MCP 在任务里
/// 「消失」（JSON 导入的纯 JS 服务 1 秒内就握手完，所以看起来只有它不能用）。
///
/// 所以只放宽握手阶段；`tools/list` 与逐次调用仍是原预算。
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);
const TOOL_TIMEOUT: Duration = Duration::from_secs(120);
const OUTPUT_LIMIT: usize = 256 * 1024;
/// 客户端声明的 MCP 协议版本。Streamable HTTP 从 2025-03-26 开始支持。
const CLIENT_PROTOCOL_VERSION: &str = "2025-06-18";
const HTTP_MIN_PROTOCOL: &str = "2025-03-26";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpKeyValue {
    pub name: String,
    /// **永不落库**：保存时写进系统钥匙串，配置 JSON 里留空。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// 钥匙串里是否已有值（前端只用来显示"已保存"，不回显明文）。
    #[serde(default)]
    pub has_value: bool,
}

/// 连接实例绑到哪一层：具体服务器 / 工作区 / 全局。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpScope {
    /// `server` / `workspace` / `global`
    #[serde(default = "default_workspace_scope")]
    pub scope: String,
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
}

impl Default for McpScope {
    fn default() -> Self {
        Self {
            scope: default_workspace_scope(),
            server_id: None,
            workspace_id: None,
        }
    }
}

fn default_workspace_scope() -> String {
    "workspace".to_string()
}

mod preview;
pub use preview::preview_capability;

// Legacy server/workspace entries have historically been global. Only newly
// selected explicit restrictions change visibility.
fn effective_binding(scope: McpScope) -> McpScope {
    match scope.scope.as_str() {
        "global" | "workspace" | "server" => global_scope(),
        _ => scope,
    }
}
fn global_scope() -> McpScope {
    McpScope {
        scope: "global".to_string(),
        server_id: None,
        workspace_id: None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDef {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// 服务端给的 JSON Schema；调用时按它生成原生工具参数。
    #[serde(default)]
    pub input_schema: Value,
    /// `annotations.readOnlyHint`：只读工具可以直接执行（仍受只读任务边界约束）。
    #[serde(default)]
    pub read_only: bool,
    /// 用户在 MCP 页里的启用状态。
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// MCP 工具影响的**证据等级**。
///
/// `readOnlyHint` 只是第三方服务自己的声明，平台无法独立证明它真的不会写。
/// 因此这里把"声明只读"与"已验证只读"分开命名：子代理和确认流程都按这个
/// 等级决策，不能把声明当成绝对安全。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpEffect {
    /// 服务声明只读，名称 / 参数里也没有写入信号。仍然是**声明**，不是平台验证。
    DeclaredReadOnly,
    /// 服务没有声明只读（`readOnlyHint != true`）。
    Write,
    /// 声明只读，但名称 / 参数出现写入信号（自相矛盾），无法可靠判断影响。
    Unknown,
}

/// 工具名里出现这些动词时，即使声明只读也按"影响未知"处理。
const MUTATING_NAME_TOKENS: &[&str] = &[
    "create",
    "update",
    "delete",
    "remove",
    "write",
    "modify",
    "edit",
    "set",
    "put",
    "post",
    "patch",
    "insert",
    "upsert",
    "drop",
    "truncate",
    "purge",
    "destroy",
    "kill",
    "restart",
    "stop",
    "start",
    "execute",
    "exec",
    "run",
    "apply",
    "deploy",
    "upload",
    "install",
    "uninstall",
    "publish",
    "push",
    "commit",
    "merge",
    "move",
    "copy",
    "rename",
    "chmod",
    "chown",
    "mkdir",
    "touch",
    "grant",
    "revoke",
    "enable",
    "disable",
    "reset",
    "rollback",
    "send",
    "submit",
    "trigger",
    "invoke",
    "call",
];

/// 参数里出现这些字段时，工具通常会携带要写入的内容 / 命令。
const WRITE_PAYLOAD_KEYS: &[&str] = &[
    "content",
    "newcontent",
    "new_content",
    "text",
    "body",
    "payload",
    "patch",
    "command",
    "script",
    "stdin",
    "sql",
    "query",
];

fn mutating_name_signal(name: &str) -> bool {
    // 按 `_` / `-` / 大小写边界切词：`deleteFile` 与 `delete_file` 都要命中，
    // 但 `postgres_query` 不能被 `post` 前缀误伤。
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for (index, ch) in name.chars().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        if ch.is_ascii_uppercase() && index > 0 && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
        .iter()
        .any(|token| MUTATING_NAME_TOKENS.contains(&token.as_str()))
}

fn write_payload_signal(schema: &Value) -> bool {
    let keys = ["required", "properties"];
    keys.iter().any(|section| {
        let Some(object) = schema.get(*section).and_then(Value::as_object) else {
            return false;
        };
        object
            .keys()
            .any(|key| WRITE_PAYLOAD_KEYS.contains(&key.to_ascii_lowercase().as_str()))
    })
}

/// 根据声明与可观察信号判断影响等级。
///
/// 只读声明为真、且名称 / 参数没有写入信号 → 声明只读；
/// 声明为真但出现写入信号 → 影响未知（必须回到确认流程，不能静默执行）；
/// 声明为假 → 写入。
pub fn classify_effect(
    name: &str,
    description: &str,
    schema: &Value,
    read_only_hint: bool,
) -> McpEffect {
    if !read_only_hint {
        return McpEffect::Write;
    }
    let first_word = description
        .trim_start()
        .split(|ch: char| ch.is_whitespace() || ch == ':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let description_signal = MUTATING_NAME_TOKENS.contains(&first_word.as_str());
    if mutating_name_signal(name) || write_payload_signal(schema) || description_signal {
        return McpEffect::Unknown;
    }
    McpEffect::DeclaredReadOnly
}

impl McpToolDef {
    pub fn effect(&self) -> McpEffect {
        classify_effect(
            &self.name,
            self.description.as_deref().unwrap_or(""),
            &self.input_schema,
            self.read_only,
        )
    }
}

/// 调用被拒绝的结构化原因。与真实 MCP 调用错误分开：这里只表示权限 / 可用性。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpReject {
    /// 服务在设置里被停用。
    Disabled,
    /// 服务当前没有通过连接 / 工具发现验证。
    Disconnected,
    /// 配置读不出来（库损坏 / 记录被删除）：不能确认可用，但也不是权限拒绝。
    ConfigUnavailable,
    /// 工具在 MCP 页里被停用，或本次运行启用的清单已经不含它。
    ToolDisabled,
    /// 服务端工具列表里已经没有这个工具（授权被撤销 / 服务改名）。
    ToolMissing,
    /// 之前声明只读，现在声明可写。
    ReadOnlyRevoked,
    /// 声明与名称 / 参数冲突，无法可靠判断影响。
    EffectUnknown,
}

impl McpReject {
    /// 界面上的"未执行"原因代码：可用性问题不能说成权限拒绝。
    pub fn blocked_code(self) -> &'static str {
        match self {
            Self::ConfigUnavailable | Self::Disconnected => "mcp_unavailable",
            Self::Disabled
            | Self::ToolDisabled
            | Self::ToolMissing
            | Self::ReadOnlyRevoked
            | Self::EffectUnknown => "permission",
        }
    }

    pub fn reason_lang(self, lang: Lang, child_run: bool) -> String {
        let zh = match self {
            Self::Disabled => "MCP 服务已停用，这次调用没有执行。",
            Self::Disconnected => "MCP 服务未连接或未通过验证，这次调用没有执行。",
            Self::ConfigUnavailable => {
                "MCP 配置读取失败，无法确认该服务是否可用；这次调用没有执行（不是权限拒绝）。"
            }
            Self::ToolDisabled => "该 MCP 工具已在本轮禁用，这次调用没有执行。",
            Self::ToolMissing => "MCP 服务已不再提供该工具（授权可能已撤销），这次调用没有执行。",
            Self::ReadOnlyRevoked => {
                "该 MCP 工具的只读声明已改变，这次调用没有执行；请重新评估后再试。"
            }
            Self::EffectUnknown => "无法可靠判断该 MCP 工具会不会写入，这次调用没有执行。",
        };
        let en = match self {
            Self::Disabled => "The MCP service is disabled, so this call did not run.",
            Self::Disconnected => {
                "The MCP service is not connected or failed validation, so this call did not run."
            }
            Self::ConfigUnavailable => {
                "The MCP configuration could not be read, so availability cannot be confirmed; the call did not run (this is not a permission denial)."
            }
            Self::ToolDisabled => "This MCP tool is disabled for this run, so the call did not run.",
            Self::ToolMissing => {
                "The MCP service no longer exposes this tool (authorization may be revoked), so the call did not run."
            }
            Self::ReadOnlyRevoked => {
                "This MCP tool's read-only declaration changed, so the call did not run; re-evaluate before retrying."
            }
            Self::EffectUnknown => {
                "The platform cannot reliably tell whether this MCP tool writes, so the call did not run."
            }
        };
        let mut text = match lang {
            Lang::Zh => zh.to_string(),
            Lang::En => en.to_string(),
        };
        if child_run {
            text.push_str(match lang {
                Lang::Zh => " 子任务不能直接执行这一步：把它作为需要主 Agent 处理的请求返回。",
                Lang::En => {
                    " Child agents cannot run this; return it as a request for the parent agent."
                }
            });
        }
        text
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpResourceDef {
    pub uri: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpPromptDef {
    #[serde(default)]
    pub arguments: Vec<Value>,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    /// 市场条目 id（自定义连接为空）。
    #[serde(default)]
    pub catalog_id: Option<String>,
    /// 绑定的服务器 / 工作区。
    #[serde(default)]
    pub binding: McpScope,
    /// 连接成功后是否默认勾选到对应会话。
    #[serde(default)]
    pub default_enabled: bool,
    /// `stdio` / `http`
    pub transport: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<McpKeyValue>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<McpKeyValue>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub tools: Vec<McpToolDef>,
    #[serde(default)]
    pub resources: Vec<McpResourceDef>,
    #[serde(default)]
    pub prompts: Vec<McpPromptDef>,
    /// `unknown` / `connected` / `error` / `tools_error`
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    /// resources / prompts 这类非阻断能力发现失败的原因（不影响连接状态）。
    #[serde(default)]
    pub warnings: Vec<String>,
    /// 初始化协商出的协议版本（诊断用）。
    #[serde(default)]
    pub protocol_version: Option<String>,
    #[serde(default)]
    pub updated_at: u64,
}

fn default_true() -> bool {
    true
}

fn secret_account(id: &str, kind: &str, name: &str) -> String {
    format!("mcp:{id}:{kind}:{name}")
}

/// 把用户新填的 env / header 值写进钥匙串；空值表示"保留原来的"。
pub fn store_secrets(config: &mut McpServerConfig) -> Result<()> {
    for (kind, items) in [("header", &mut config.headers), ("env", &mut config.env)] {
        for item in items.iter_mut() {
            let account = secret_account(&config.id, kind, &item.name);
            if item.value.trim().is_empty() {
                item.has_value = keyring::read_secret(&account).is_ok();
                continue;
            }
            keyring::save_secret(&account, &item.value)
                .with_context(|| format!("保存 MCP {} {} 失败", kind, item.name))?;
            item.value.clear();
            item.has_value = true;
        }
    }
    Ok(())
}

/// 连接前把钥匙串里的值填回内存配置（只在这一层出现明文）。
pub fn resolve_secrets(config: &mut McpServerConfig) {
    for (kind, items) in [("header", &mut config.headers), ("env", &mut config.env)] {
        for item in items.iter_mut() {
            if !item.value.is_empty() {
                item.has_value = true;
                continue;
            }
            let account = secret_account(&config.id, kind, &item.name);
            if let Ok(value) = keyring::read_secret(&account) {
                item.value = value;
                item.has_value = true;
            }
        }
    }
}

/// UI 只看到"有没有值"，不拿到明文。
pub fn mark_secret_presence(config: &mut McpServerConfig) {
    for (kind, items) in [("header", &mut config.headers), ("env", &mut config.env)] {
        for item in items.iter_mut() {
            if !item.value.is_empty() {
                item.has_value = true;
                continue;
            }
            item.has_value =
                keyring::read_secret(&secret_account(&config.id, kind, &item.name)).is_ok();
        }
    }
}

fn delete_secrets(config: &McpServerConfig) {
    for (kind, items) in [("header", &config.headers), ("env", &config.env)] {
        for item in items {
            let _ = keyring::delete_secret(&secret_account(&config.id, kind, &item.name));
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub catalog_id: Option<String>,
    #[serde(default)]
    pub binding: McpScope,
    #[serde(default)]
    pub default_enabled: bool,
    pub transport: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<McpKeyValue>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<McpKeyValue>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 编辑时回传的已有能力（不刷新就保留原来的工具启用状态）。
    #[serde(default)]
    pub tools: Vec<McpToolDef>,
    #[serde(default)]
    pub resources: Vec<McpResourceDef>,
    #[serde(default)]
    pub prompts: Vec<McpPromptDef>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub status: String,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    pub protocol_version: Option<String>,
    pub tools: Vec<McpToolDef>,
    pub resources: Vec<McpResourceDef>,
    pub prompts: Vec<McpPromptDef>,
}

#[derive(Debug)]
struct CapabilitySnapshot {
    tools: Vec<McpToolDef>,
    resources: Vec<McpResourceDef>,
    prompts: Vec<McpPromptDef>,
    warnings: Vec<String>,
    protocol_version: Option<String>,
}

/// 能力发现失败发生在哪一步：握手（连接失败）还是 tools/list（工具发现失败）。
#[derive(Debug)]
struct CapabilityFailure {
    stage: &'static str,
    message: String,
}

impl CapabilityFailure {
    fn handshake(error: impl std::fmt::Display) -> Self {
        Self {
            stage: "handshake",
            message: error.to_string(),
        }
    }

    fn tools(error: impl std::fmt::Display) -> Self {
        Self {
            stage: "tools",
            message: error.to_string(),
        }
    }
}

/// 发任务时绑定到 Agent 的一个已启用工具。
#[derive(Debug, Clone)]
pub struct McpBinding {
    pub exposed_name: String,
    pub server_id: String,
    pub server_name: String,
    pub tool: String,
    pub description: String,
    pub input_schema: Value,
    pub read_only: bool,
    pub config: McpServerConfig,
}

impl McpBinding {
    /// 当前绑定携带的影响等级。调用前必须再用 [`revalidate_binding`] 复查。
    pub fn effect(&self) -> McpEffect {
        classify_effect(
            &self.tool,
            &self.description,
            &self.input_schema,
            self.read_only,
        )
    }

    /// 用刚读到的配置刷新工具声明；声明变化时返回变化前后的等级。
    fn refresh_from(&mut self, config: McpServerConfig) -> Option<(McpEffect, McpEffect)> {
        let before = self.effect();
        if let Some(tool) = config
            .tools
            .iter()
            .find(|tool| tool.name == self.tool)
            .cloned()
        {
            self.read_only = tool.read_only;
            self.input_schema = tool.input_schema.clone();
            self.description = tool
                .description
                .clone()
                .or(tool.title.clone())
                .unwrap_or_else(|| tool.name.clone());
        }
        self.config = config;
        let after = self.effect();
        (before != after).then_some((before, after))
    }
}

/// 执行前复查 MCP 工具是否仍可调用。
///
/// - 服务停用 / 断开 / 工具停用 / 工具消失都立即拒绝；
/// - 子任务只允许**声明只读且无写入信号**的工具；
/// - 主 Agent 允许写工具，但调用方必须按 [`McpBinding::effect`] 重新判定风险，
///   不能沿用启动时的 `read_only`。
///
/// `db == None` 只出现在测试替身里：此时按绑定自身的声明判断子任务边界，
/// 绝不把"读不到配置"当成"仍然安全"。
pub fn revalidate_binding(
    db: Option<&AppDb>,
    binding: &mut McpBinding,
    child_run: bool,
) -> Result<(), McpReject> {
    if let Some(db) = db {
        let fresh =
            load_config(db, &binding.server_id).map_err(|_| McpReject::ConfigUnavailable)?;
        if fresh.binding != effective_binding(binding.config.binding.clone()) {
            return Err(McpReject::ConfigUnavailable);
        }
        if !fresh.enabled {
            return Err(McpReject::Disabled);
        }
        if fresh.status != "connected" {
            return Err(McpReject::Disconnected);
        }
        let Some(tool) = fresh.tools.iter().find(|tool| tool.name == binding.tool) else {
            return Err(McpReject::ToolMissing);
        };
        if !tool.enabled {
            return Err(McpReject::ToolDisabled);
        }
        binding.refresh_from(fresh);
    }
    if child_run {
        match binding.effect() {
            McpEffect::DeclaredReadOnly => Ok(()),
            McpEffect::Write if binding.read_only => Err(McpReject::EffectUnknown),
            McpEffect::Write => Err(McpReject::ReadOnlyRevoked),
            McpEffect::Unknown => Err(McpReject::EffectUnknown),
        }
    } else {
        Ok(())
    }
}

/* ------------------------------------------------------------------ */
/* 持久化                                                              */

include!("mcp/servers.rs");

include!("mcp/transport.rs");

include!("mcp/test_cases.rs");
