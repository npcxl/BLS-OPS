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
    /// Validated, literal SFTP edit. None creates a new path exclusively.
    FileChange {
        path: String,
        old: Option<String>,
        text: String,
    },
    /// Bound SFTP text search without shell expansion.
    Grep {
        path: String,
        query: String,
        ignore_case: bool,
        regex: bool,
        recursive: bool,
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
        offset: usize,
    },
    UseTool {
        /// Populated only by the executor from the bound local catalogue.
        reviewed: Option<(u64, bool)>,
        connection: String,
        tool: String,
        arguments: Value,
    },
    /// Read the current page once, through a capability from the foreground UI.
    BrowserSnapshot,
    /// Inspect the bound server identity and current connection state.
    ServerInfo,
    /// Read-only observed service list on the currently bound server.
    ServiceSnapshot,
    DockerSnapshot,
}

impl ToolInvocation {
    /// Tool name used in the model protocol and step cards.
    pub fn tool_name(&self) -> &'static str {
        match self {
            Self::RunCommand { .. } => "run_command",
            Self::FileChange { old: Some(_), .. } => "edit_file",
            Self::FileChange { .. } => "write_file",
            Self::Grep { .. } => "grep_search",
            Self::ReadFile { .. } => "read_file",
            Self::ListDir { .. } => "list_dir",
            Self::SearchTools { .. } => "search_local_tools",
            Self::UseTool { .. } => "use_local_tool",
            Self::BrowserSnapshot => "browser_snapshot",
            Self::ServerInfo => "server_info",
            Self::ServiceSnapshot | Self::DockerSnapshot => "service_snapshot",
        }
    }

    /// Short human-readable summary shown in the tool step card.
    pub fn summary(&self) -> String {
        match self {
            Self::RunCommand { command, .. } => truncate(command, 160),
            Self::FileChange { path, old, .. } => {
                format!("{} {path}", if old.is_some() { "编辑" } else { "新建" })
            }
            Self::Grep { path, .. } => format!("在 {path} 中查找"),
            Self::ReadFile { path } => format!("读取 {path}"),
            Self::ListDir { path } => {
                format!("列出目录 {}", if path.is_empty() { "." } else { path })
            }
            Self::SearchTools { query, .. } => format!("查找本地工具 · {query}"),
            Self::UseTool { tool, .. } => format!("MCP · {tool}"),
            Self::BrowserSnapshot => "读取当前网页摘要与报错".to_owned(),
            Self::ServerInfo => "服务器身份与连接状态".to_owned(),
            Self::ServiceSnapshot => "查看服务运行状态".to_owned(),
            Self::DockerSnapshot => "查看 Docker 容器".to_owned(),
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
                "description": "Bound SSH identity/status. Use view=docker for Docker/container listings (including stopped), view=services for host or mixed services. Work displays the observed list and grouped counts. Report only findings, gaps and next steps, without a second list/table. Investigate gaps with generic tools.",
                "parameters": { "type": "object", "properties": {"view":{"type":"string","enum":["identity","services","docker"]}} }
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
        "write_file" | "edit_file" | "grep_search" => file_operation(&call.name, &args),
        "search_local_tools" => Ok(ToolInvocation::SearchTools {
            query: required_string(object, "query")?,
            offset: object
                .get("offset")
                .map(|v| {
                    v.as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or("offset 必须为非负整数")
                })
                .transpose()?
                .unwrap_or_default(),
        }),
        "use_local_tool" => Ok(ToolInvocation::UseTool {
            reviewed: None,
            connection: required_string(object, "connection")?,
            tool: required_string(object, "tool")?,
            arguments: object
                .get("arguments")
                .filter(|v| v.is_object())
                .cloned()
                .ok_or("arguments 必须为对象")?,
        }),
        "browser_snapshot" if object.is_empty() => Ok(ToolInvocation::BrowserSnapshot),
        "list_containers" if object.is_empty() => Ok(ToolInvocation::DockerSnapshot),
        "list_services" if object.is_empty() => Ok(ToolInvocation::ServiceSnapshot),
        "server_info" if args["view"] == "docker" => Ok(ToolInvocation::DockerSnapshot),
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

/// Shared by tool selection and card presentation. Only narrow a plain
/// Docker inventory request, leaving mixed investigations to the agent.
pub fn docker_listing(input: &str) -> bool {
    let mut s = input
        .trim()
        .trim_end_matches(['。', '！', '？', '.', '?', '!'])
        .to_ascii_lowercase();
    s.retain(|c| !c.is_whitespace());
    let mut rest = s.as_str();
    for group in [
        &["请帮我", "帮我", "请", "please"][..],
        &[
            "查看一下",
            "查看",
            "看一下",
            "列出",
            "列一下",
            "检查",
            "看看",
            "看下",
            "查询",
            "显示",
            "list",
            "show",
            "check",
        ],
        &["我的", "当前的", "当前", "这台服务器上的", "服务器上的"][..],
        &[
            "所有的",
            "所有",
            "全部的",
            "全部",
            "运行中的",
            "运行中",
            "all",
        ],
    ] {
        if let Some(prefix) = group.iter().find(|p| rest.starts_with(**p)) {
            rest = &rest[prefix.len()..]
        }
    }
    let Some(target) = rest.strip_prefix("docker") else {
        return false;
    };
    let target = target.strip_prefix('的').unwrap_or(target);
    matches!(
        target,
        "" | "服务"
            | "容器"
            | "服务列表"
            | "容器列表"
            | "服务清单"
            | "容器清单"
            | "服务卡片"
            | "容器卡片"
            | "服务状态"
            | "容器状态"
            | "所有服务"
            | "所有容器"
            | "containers"
            | "services"
    )
}
#[cfg(test)]
mod inventory_scope {
    #[test]
    fn browser_tool_accepts_no_target_and_is_never_in_default_schema() {
        let mut call = rust_ops_ai::ToolCall {
            id: "read".into(),
            name: "browser_snapshot".into(),
            arguments: "{}".into(),
        };
        assert_eq!(
            super::parse_tool_call(&call),
            Ok(super::ToolInvocation::BrowserSnapshot)
        );
        for args in [r#"{"url":"https://other.invalid"}"#, r#"{"script":"1"}"#] {
            call.arguments = args.into();
            assert!(super::parse_tool_call(&call).is_err());
        }
        assert!(!super::tool_schemas()
            .to_string()
            .contains("browser_snapshot"));
    }
    #[test]
    fn docker_only() {
        let call = rust_ops_ai::ToolCall {
            id: "scope".into(),
            name: "server_info".into(),
            arguments: r#"{"view":"docker"}"#.into(),
        };
        assert_eq!(
            super::parse_tool_call(&call),
            Ok(super::ToolInvocation::DockerSnapshot)
        );
        for text in [
            "查看所有docker服务",
            "帮我查看所有的 Docker 容器。",
            "list all docker containers",
            "查看我的 Docker 服务",
            "看一下 Docker 的容器列表。",
            "查看docker",
        ] {
            assert!(super::docker_listing(text))
        }
        for text in [
            "查看所有服务",
            "查看所有Docker服务和systemd",
            "检查Docker与宿主机端口",
            "查看 Docker 中的 Nginx 服务",
            "重启我的docker服务",
            "不含 Docker 服务",
        ] {
            assert!(!super::docker_listing(text))
        }
    }
}

pub(crate) fn extend_files(schema: &mut Value, can_write: bool) {
    let Some(items) = schema.as_array_mut() else {
        return;
    };
    for (name, description, keys) in [
        (
            "grep_search",
            "SFTP 文件或目录文本检索，返回路径与行号。默认递归、区分大小写、字面量。可指定 ignore_case、regex、recursive。",
            &["path", "query"][..],
        ),
        (
            "write_file",
            "SFTP 新建 UTF-8 文件，仅限不存在的绝对路径。",
            &["path", "content"][..],
        ),
        (
            "edit_file",
            "SFTP 精确替换唯一匹配，校验版本、备份并回读。先读取原文。",
            &["path", "old_text", "new_text"][..],
        ),
    ] {
        if !can_write && name != "grep_search" {
            continue;
        }
        let mut props = keys
            .iter()
            .map(|k| (k.to_string(), json!({"type":"string"})))
            .collect::<serde_json::Map<_, _>>();
        if name=="grep_search"{
            for key in ["ignore_case","regex","recursive"]{
                props.insert(key.to_string(),json!({"type":"boolean"}));
            }
        }
        items.push(json!({"type":"function","function":{"name":name,"description":description,"parameters":{"type":"object","properties":props,"required":keys,"additionalProperties":false}}}))
    }
}

fn file_operation(name: &str, args: &Value) -> Result<ToolInvocation, String> {
    let field = |key: &str| {
        args[key]
            .as_str()
            .filter(|s| !s.contains('\0') && s.len() <= 128 * 1024)
            .map(str::to_owned)
            .ok_or_else(|| format!("{key} 必须是小于等于 128 KiB 的文本"))
    };
    let path = field("path")?;
    if !path.starts_with('/')
        || path.len() > 4096
        || path
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        || path[1..].split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return Err("请提供无跳转的绝对文件路径".into());
    }
    if name == "grep_search" {
        let query = field("query")?;
        if query.is_empty() || query.len() > 1024 || query.contains('\n') {
            return Err("请提供单行查找文本".into());
        }
        let flag = |key: &str, default: bool| match args.get(key) {
            Some(v) => v.as_bool().ok_or_else(|| format!("{key} 必须是布尔值")),
            None => Ok(default),
        };
        return Ok(ToolInvocation::Grep {
            path,
            query,
            ignore_case: flag("ignore_case", false)?,
            regex: flag("regex", false)?,
            recursive: flag("recursive", true)?,
        });
    }
    let (old, text) = if name == "edit_file" {
        let old = field("old_text")?;
        if old.is_empty() {
            return Err("原文不能为空".into());
        }
        (Some(old), field("new_text")?)
    } else {
        (None, field("content")?)
    };
    Ok(ToolInvocation::FileChange { path, old, text })
}
#[test]
fn grep_options_are_explicit_boolean_flags() {
    let args =
        json!({"path":"/tmp","query":"A.*","regex":true,"ignore_case":true,"recursive":false});
    assert!(matches!(
        file_operation("grep_search", &args),
        Ok(ToolInvocation::Grep {
            regex: true,
            ignore_case: true,
            recursive: false,
            ..
        })
    ));
    assert!(file_operation(
        "grep_search",
        &json!({"path":"/tmp","query":"a","regex":"true"})
    )
    .is_err());
}
#[test]
fn file_inputs_preserve_whitespace_and_reject_parent_traversal() {
    let valid = json!({"path":"/opt/demo.html","old_text":"old","new_text":" \n next\n"});
    let invocation = file_operation("edit_file", &valid).unwrap();
    assert!(matches!(invocation,ToolInvocation::FileChange{ref text,..} if text==" \n next\n"));
    for path in ["/opt/../etc/passwd", "foo", "/tmp//file", "/tmp/t\n"] {
        assert!(file_operation("write_file", &json!({"path":path,"content":"ok"})).is_err());
    }
    let mut tools = json!([]);
    extend_files(&mut tools, false);
    assert_eq!(tools.as_array().unwrap().len(), 1);
    use crate::{evaluate_invocation as check, Decision::*, PermissionMode::*};
    assert!(matches!(check(ReadOnly, &invocation), Deny(_)));
    assert!(matches!(check(Ask, &invocation), Confirm(_)));
    assert_eq!(check(Full, &invocation), Allow);
    let critical = file_operation(
        "write_file",
        &json!({"path":"/etc/ssh/sshd_config","content":"test"}),
    )
    .unwrap();
    assert!(matches!(check(Full, &critical), Confirm(_)));
}

#[test]
fn the_model_cannot_self_declare_an_mcp_read() {
    let call = ToolCall {
        id: "test".into(),
        name: "use_local_tool".into(),
        arguments: json!({"connection":"test","tool":"list","arguments":{},"reviewed":[1,true]})
            .to_string(),
    };
    let mut op = parse_tool_call(&call).unwrap();
    use crate::{evaluate_invocation as check, Decision::*, PermissionMode::*};
    assert!(matches!(check(Full, &op), Confirm(_)));
    if let ToolInvocation::UseTool { reviewed, .. } = &mut op {
        *reviewed = Some((123, true))
    }
    assert_eq!(check(Full, &op), Allow);
}
