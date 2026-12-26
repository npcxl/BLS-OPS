//! Generic tool schema and invocation parsing for the agent loop.

use serde_json::{json, Value};

use rust_ops_ai::ToolCall;

/// Maximum timeout a model-requested command may ask for.
pub const MAX_COMMAND_TIMEOUT_SECS: u64 = 120;
/// Default timeout for model-requested read-only commands.
pub const DEFAULT_COMMAND_TIMEOUT_SECS: u64 = 30;

/// A validated tool invocation requested by the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolInvocation {
    /// Run one command on the bound server.
    RunCommand {
        /// Shell command text.
        command: String,
        /// Hard execution timeout.
        timeout_seconds: u64,
    },
    /// Read one remote text file over SFTP.
    ReadFile {
        /// Remote POSIX path.
        path: String,
    },
    /// List one remote directory over SFTP.
    ListDir {
        /// Remote POSIX path (`.` / empty for the login home).
        path: String,
    },
    SearchTools {
        query: String,
    },
    UseTool {
        connection: String,
        tool: String,
        arguments: Value,
    },
    /// Inspect the bound server identity and current connection state.
    ServerInfo,
    /// Read-only observed service list on the currently bound server.
    ServiceSnapshot,
}

impl ToolInvocation {
    /// Tool name used in the model protocol and step cards.
    pub fn tool_name(&self) -> &'static str {
        match self {
            Self::RunCommand { .. } => "run_command",
            Self::ReadFile { .. } => "read_file",
            Self::ListDir { .. } => "list_dir",
            Self::SearchTools { .. } => "search_local_tools",
            Self::UseTool { .. } => "use_local_tool",
            Self::ServerInfo => "server_info",
            Self::ServiceSnapshot => "service_snapshot",
        }
    }

    /// Short human-readable summary shown in the tool step card.
    pub fn summary(&self) -> String {
        match self {
            Self::RunCommand { command, .. } => truncate(command, 160),
            Self::ReadFile { path } => format!("读取 {path}"),
            Self::ListDir { path } => {
                format!("列出目录 {}", if path.is_empty() { "." } else { path })
            }
            Self::SearchTools { query } => format!("查找本地工具 · {query}"),
            Self::UseTool { tool, .. } => format!("MCP · {tool}"),
            Self::ServerInfo => "服务器身份与连接状态".to_owned(),
            Self::ServiceSnapshot => "查看服务运行状态".to_owned(),
        }
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let cleaned = text.replace('\n', " ⏎ ");
    let mut out: String = cleaned.chars().take(max_chars).collect();
    if cleaned.chars().count() > max_chars {
        out.push('…');
    }
    out
}

/// JSON schema list describing all tools exposed to the model.
pub fn tool_schemas() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "server_info",
                "description": "Bound SSH identity/status. Use view=services for service listings. Work displays the observed list and grouped counts. Report only findings, gaps and next steps, without a second list/table. Investigate gaps with generic tools.",
                "parameters": { "type": "object", "properties": {"view":{"type":"string","enum":["identity","services"]}} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "Run a command on the bound SSH server under the active permission policy. Provide one auditable operation at a time. Returns stdout, stderr, exit code and truncation flag.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Command to execute on the remote server" },
                        "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": MAX_COMMAND_TIMEOUT_SECS }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a remote text file over SFTP on the bound server.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Absolute remote POSIX path" }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List a remote directory over SFTP on the bound server.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Absolute remote POSIX path; empty or . for the login home" }
                    }
                }
            }
        }
    ])
}

/// Parses and validates one model tool call.
pub fn parse_tool_call(call: &ToolCall) -> Result<ToolInvocation, String> {
    let args: Value = if call.arguments.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&call.arguments)
            .map_err(|error| format!("工具 {} 的参数不是合法 JSON：{error}", call.name))?
    };
    let object = args
        .as_object()
        .ok_or_else(|| format!("工具 {} 的参数必须是 JSON 对象", call.name))?;
    match call.name.as_str() {
        "search_local_tools" => Ok(ToolInvocation::SearchTools {
            query: required_string(object, "query")?,
        }),
        "use_local_tool" => Ok(ToolInvocation::UseTool {
            connection: required_string(object, "connection")?,
            tool: required_string(object, "tool")?,
            arguments: object
                .get("arguments")
                .filter(|v| v.is_object())
                .cloned()
                .ok_or("arguments 必须为对象")?,
        }),
        "server_info" if args["view"] == "services" => Ok(ToolInvocation::ServiceSnapshot),
        "server_info" => Ok(ToolInvocation::ServerInfo),
        "run_command" => {
            let command = required_string(object, "command")?;
            let timeout_seconds = object
                .get("timeout_seconds")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_COMMAND_TIMEOUT_SECS)
                .clamp(1, MAX_COMMAND_TIMEOUT_SECS);
            Ok(ToolInvocation::RunCommand {
                command,
                timeout_seconds,
            })
        }
        "read_file" => Ok(ToolInvocation::ReadFile {
            path: required_string(object, "path")?,
        }),
        "list_dir" => {
            let path = object
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            Ok(ToolInvocation::ListDir { path })
        }
        other => Err(format!("模型请求了未知工具：{other}")),
    }
}

fn required_string(object: &serde_json::Map<String, Value>, key: &str) -> Result<String, String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("缺少必填字符串参数 {key}"))
}
