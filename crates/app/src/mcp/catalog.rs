pub fn list_servers(db: &AppDb) -> Result<Vec<McpServerConfig>> {
    let conn = db.open()?;
    let mut servers = load_servers(&conn)?;
    for server in &mut servers {
        mark_secret_presence(server);
    }
    Ok(servers)
}

// 0.16.0 的同名入口是交互式 CLI。只修复市场生成的默认启动参数，保留用户自定义项。
fn resolve_registry_entrypoint(config: &mut McpServerConfig) {
    if config.transport == "stdio"
        && config.command == "uvx"
        && config.args == ["k8s-aiops==0.16.0"]
        && config
            .catalog_id
            .as_deref()
            .is_some_and(|id| id.starts_with("registry:"))
    {
        config.args = vec![
            "--from".into(),
            "k8s-aiops==0.16.0".into(),
            "k8s-aiops-mcp".into(),
        ];
    }
}

fn load_servers(conn: &Connection) -> Result<Vec<McpServerConfig>> {
    let mut stmt =
        conn.prepare("SELECT payload_json FROM mcp_servers ORDER BY updated_at DESC, id ASC")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        let payload = row?;
        if let Ok(mut config) = serde_json::from_str::<McpServerConfig>(&payload) {
            config.binding = effective_binding(config.binding);
            resolve_registry_entrypoint(&mut config);
            out.push(config);
        }
    }
    Ok(out)
}

/// Metadata only. Never hydrate keyring values into a UI draft or a search request.
pub(crate) fn metadata(db: &AppDb) -> Result<Vec<McpServerConfig>> {
    load_servers(&db.open()?)
}
pub(crate) fn saved_config(db: &AppDb, id: &str) -> Result<McpServerConfig> {
    load_one(&db.open()?, id)
}
fn load_one(conn: &Connection, id: &str) -> Result<McpServerConfig> {
    let payload: String = conn
        .query_row(
            "SELECT payload_json FROM mcp_servers WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .context("找不到这个 MCP 服务")?;
    let mut config: McpServerConfig = serde_json::from_str(&payload).context("MCP 服务配置损坏")?;
    config.binding = effective_binding(config.binding);
    resolve_registry_entrypoint(&mut config);
    Ok(config)
}

fn save_server(conn: &Connection, config: &McpServerConfig) -> Result<()> {
    let payload = serde_json::to_string(config)?;
    conn.execute(
        "INSERT INTO mcp_servers (id, payload_json, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(id) DO UPDATE SET payload_json = excluded.payload_json,
                                       updated_at = excluded.updated_at",
        params![config.id, payload, config.updated_at as i64],
    )?;
    Ok(())
}

/// 把表单输入变成一份临时配置（不落库、不写钥匙串）：用于"先测再存"。
pub fn draft_config(input: McpServerInput) -> Result<McpServerConfig> {
    let transport = input.transport.trim().to_ascii_lowercase();
    if transport != "stdio" && transport != "http" {
        return Err(anyhow!("传输方式只支持 stdio 或 http"));
    }
    if transport == "stdio" && input.command.trim().is_empty() {
        return Err(anyhow!("stdio 服务需要填写启动命令"));
    }
    if transport == "http" && !input.url.trim().starts_with("http") {
        return Err(anyhow!("HTTP 服务需要填写 http(s) 地址"));
    }
    Ok(McpServerConfig {
        id: input.id.clone().unwrap_or_else(|| "draft".to_string()),
        name: input.name,
        catalog_id: input.catalog_id,
        binding: effective_binding(input.binding),
        default_enabled: input.default_enabled,
        transport,
        command: input.command.trim().to_string(),
        args: input.args,
        env: input.env,
        url: input.url.trim().to_string(),
        headers: input.headers,
        enabled: input.enabled,
        tools: input.tools,
        resources: input.resources,
        prompts: input.prompts,
        status: "unknown".to_string(),
        error: None,
        warnings: Vec::new(),
        protocol_version: None,
        updated_at: 0,
    })
}

/// 未保存配置的连接测试：表单里先测一次，不落库。
pub async fn test_draft(config: &McpServerConfig) -> McpTestResult {
    let began = Instant::now();
    match list_capabilities(config).await {
        Ok(snapshot) => McpTestResult {
            ok: true,
            latency_ms: began.elapsed().as_millis() as u64,
            status: "connected".to_string(),
            error: None,
            warnings: snapshot.warnings,
            protocol_version: snapshot.protocol_version,
            tools: snapshot.tools,
            resources: snapshot.resources,
            prompts: snapshot.prompts,
        },
        Err(error) => McpTestResult {
            ok: false,
            latency_ms: began.elapsed().as_millis() as u64,
            status: if error.stage == "tools" {
                "tools_error".to_string()
            } else {
                "error".to_string()
            },
            error: Some(error.message),
            warnings: Vec::new(),
            protocol_version: None,
            tools: Vec::new(),
            resources: Vec::new(),
            prompts: Vec::new(),
        },
    }
}

pub fn save(db: &AppDb, input: McpServerInput) -> Result<McpServerConfig> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(anyhow!("服务名称不能为空"));
    }
    let transport = input.transport.trim().to_ascii_lowercase();
    if transport != "stdio" && transport != "http" {
        return Err(anyhow!("传输方式只支持 stdio 或 http"));
    }
    if transport == "stdio" && input.command.trim().is_empty() {
        return Err(anyhow!("stdio 服务需要填写启动命令"));
    }
    if transport == "http" && !input.url.trim().starts_with("http") {
        return Err(anyhow!("HTTP 服务需要填写 http(s) 地址"));
    }
    let now = AppDb::now() as u64;
    let id = input
        .id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("mcp-{now}-{}", rand_suffix()));
    let conn = db.open()?;
    /*
     * 编辑时只有"连接身份"没变才保留验证结果：改 URL / 启动命令 / 参数 /
     * 鉴权 Header / env 都意味着旧工具列表不再可信；只改显示名称则保留。
     */
    let previous = load_servers(&conn)?.into_iter().find(|item| item.id == id);
    let now = previous
        .as_ref()
        .map_or(now, |s| now.max(s.updated_at.saturating_add(1)));
    let changed = previous
        .as_ref()
        .is_some_and(|prev| connection_changed(prev, &input));
    let tools = if changed {
        Vec::new()
    } else {
        merge_tools(&input.tools, previous.as_ref())
    };
    let mut config = McpServerConfig {
        id,
        name: name.to_string(),
        catalog_id: input.catalog_id,
        binding: effective_binding(input.binding),
        default_enabled: input.default_enabled,
        transport,
        command: input.command.trim().to_string(),
        args: input.args,
        env: input.env,
        url: input.url.trim().to_string(),
        headers: input.headers,
        enabled: input.enabled,
        tools,
        resources: if changed { Vec::new() } else { input.resources },
        prompts: if changed { Vec::new() } else { input.prompts },
        status: if changed {
            "unknown".to_string()
        } else {
            previous
                .as_ref()
                .map(|item| item.status.clone())
                .unwrap_or_else(|| "unknown".to_string())
        },
        error: if changed {
            None
        } else {
            previous.as_ref().and_then(|item| item.error.clone())
        },
        warnings: if changed {
            Vec::new()
        } else {
            previous
                .as_ref()
                .map(|item| item.warnings.clone())
                .unwrap_or_default()
        },
        protocol_version: if changed {
            None
        } else {
            previous
                .as_ref()
                .and_then(|item| item.protocol_version.clone())
        },
        updated_at: now,
    };
    // 新填的令牌写钥匙串；空值保留原值。返回值只带 hasValue。
    store_secrets(&mut config)?;
    save_server(&conn, &config)?;
    Ok(config)
}

fn connection_changed(previous: &McpServerConfig, input: &McpServerInput) -> bool {
    let transport = input.transport.trim().to_ascii_lowercase();
    if previous.transport != transport
        || previous.url != input.url.trim()
        || previous.command != input.command.trim()
        || previous.args != input.args
    {
        return true;
    }
    let names = |items: &[McpKeyValue]| {
        items
            .iter()
            .filter(|item| !item.name.trim().is_empty())
            .map(|item| item.name.trim().to_string())
            .collect::<Vec<_>>()
    };
    if names(&previous.headers) != names(&input.headers)
        || names(&previous.env) != names(&input.env)
    {
        return true;
    }
    // 新填了令牌 / env 值（哪怕看起来一样）就按凭据变化处理，宁可多测一次。
    if input
        .headers
        .iter()
        .any(|item| !item.value.trim().is_empty())
        || input.env.iter().any(|item| !item.value.trim().is_empty())
    {
        return true;
    }
    false
}

fn merge_tools(next: &[McpToolDef], previous: Option<&McpServerConfig>) -> Vec<McpToolDef> {
    let enabled_by_name: HashMap<String, bool> = previous
        .map(|item| {
            item.tools
                .iter()
                .map(|tool| (tool.name.clone(), tool.enabled))
                .collect()
        })
        .unwrap_or_default();
    next.iter()
        .map(|tool| {
            let mut tool = tool.clone();
            if let Some(enabled) = enabled_by_name.get(&tool.name) {
                tool.enabled = *enabled;
            }
            tool
        })
        .collect()
}

pub fn delete(db: &AppDb, id: &str) -> Result<()> {
    let conn = db.open()?;
    if let Ok(config) = load_one(&conn, id) {
        delete_secrets(&config);
    }
    conn.execute("DELETE FROM mcp_servers WHERE id = ?1", params![id])?;
    Ok(())
}

/// 保存单个工具的启用状态（不影响其他字段）。
pub fn set_tool_enabled(db: &AppDb, id: &str, tool: &str, enabled: bool) -> Result<()> {
    let conn = db.open()?;
    let mut config = load_one(&conn, id)?;
    let item = config
        .tools
        .iter_mut()
        .find(|item| item.name == tool)
        .context("该工具已移除，请刷新工具列表")?;
    item.enabled = enabled;
    config.updated_at = (AppDb::now() as u64).max(config.updated_at.saturating_add(1));
    save_server(&conn, &config)
}

fn rand_suffix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.subsec_nanos())
        .unwrap_or(0);
    format!("{nanos:06x}")
}

/* ------------------------------------------------------------------ */
/* 刷新能力 / 测试连接                                                  */
/* ------------------------------------------------------------------ */

pub async fn test(db: &AppDb, id: &str) -> Result<McpTestResult> {
    let conn = db.open()?;
    let original: String = conn.query_row(
        "SELECT payload_json FROM mcp_servers WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )?;
    let mut config: McpServerConfig = serde_json::from_str(&original)?;
    resolve_registry_entrypoint(&mut config);
    drop(conn);
    let began = Instant::now();
    let result = list_capabilities(&config).await;
    let latency_ms = began.elapsed().as_millis() as u64;
    match result {
        Ok(snapshot) => {
            let tools = merge_tools(&snapshot.tools, Some(&config));
            config.tools = tools.clone();
            config.resources = snapshot.resources.clone();
            config.prompts = snapshot.prompts.clone();
            config.status = "connected".to_string();
            config.error = None;
            config.warnings = snapshot.warnings.clone();
            config.protocol_version = snapshot.protocol_version.clone();
            config.updated_at = (AppDb::now() as u64).max(config.updated_at.saturating_add(1));
            let conn = db.open()?;
            save_test_result(&conn, &config, &original)?;
            Ok(McpTestResult {
                ok: true,
                latency_ms,
                status: "connected".to_string(),
                error: None,
                warnings: snapshot.warnings,
                protocol_version: snapshot.protocol_version,
                tools,
                resources: snapshot.resources,
                prompts: snapshot.prompts,
            })
        }
        Err(error) => {
            // Keep cached tool preferences for recovery. bindings_for only exposes
            // tools while status is connected, so failed checks cannot use them.
            config.status = if error.stage == "tools" {
                "tools_error".to_string()
            } else {
                "error".to_string()
            };
            config.error = Some(error.message.clone());
            config.warnings.clear();
            config.updated_at = (AppDb::now() as u64).max(config.updated_at.saturating_add(1));
            let conn = db.open()?;
            save_test_result(&conn, &config, &original)?;
            Ok(McpTestResult {
                ok: false,
                latency_ms,
                status: config.status.clone(),
                error: Some(error.message),
                warnings: Vec::new(),
                protocol_version: config.protocol_version.clone(),
                tools: config.tools.clone(),
                resources: config.resources.clone(),
                prompts: config.prompts.clone(),
            })
        }
    }
}

fn save_test_result(conn: &Connection, config: &McpServerConfig, original: &str) -> Result<()> {
    let changed = conn.execute(
        "UPDATE mcp_servers SET payload_json = ?1, updated_at = ?2 WHERE id = ?3 AND payload_json = ?4",
        params![serde_json::to_string(config)?, config.updated_at as i64, config.id, original],
    )?;
    if changed == 0 {
        anyhow::bail!("MCP 配置在检测期间发生变化，请重新检测");
    }
    Ok(())
}

/// 初始化结果里声明的能力决定要发哪些 list 请求。
///
/// 没声明 `resources` / `prompts` 就不请求；声明了但调用失败，记一条警告，
/// 不影响"已连接"结论。`tools` 是核心能力：声明了就必须成功，否则算工具发现失败。
fn capability_requests(init: &Value) -> Vec<(String, Value)> {
    let caps = init.get("capabilities");
    let declared = |name: &str| {
        caps.and_then(|value| value.get(name))
            .is_some_and(|value| !value.is_null())
    };
    let mut out = Vec::new();
    // 旧服务偶尔不返回 capabilities：只探测 tools，保持兼容。
    if caps.is_none() || declared("tools") {
        out.push(("tools/list".to_string(), json!({})));
    }
    if declared("resources") {
        out.push(("resources/list".to_string(), json!({})));
    }
    if declared("prompts") {
        out.push(("prompts/list".to_string(), json!({})));
    }
    out
}

async fn list_capabilities(
    config: &McpServerConfig,
) -> std::result::Result<CapabilitySnapshot, CapabilityFailure> {
    let output = session(config, capability_requests, REQUEST_TIMEOUT)
        .await
        .map_err(|error| {
            let mut message = error.to_string();
            // 只给出当前运行环境的提示，避免在错误信息中回显启动参数。
            if config.transport == "stdio"
                && message.contains("超时")
                && message.contains("失败阶段：初始化握手")
            {
                message.push_str(startup_timeout_hint(&config.command));
            }
            CapabilityFailure::handshake(message)
        })?;
    let protocol_version = output
        .initialize
        .get("protocolVersion")
        .and_then(Value::as_str)
        .map(str::to_string);
    let response = |method: &str| {
        output
            .results
            .iter()
            .find(|(name, _)| name == method)
            .map(|(_, value)| value)
    };

    let tools = match response("tools/list") {
        Some(Ok(value)) => value
            .get("tools")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| {
                        !item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .is_empty()
                    })
                    .map(parse_tool)
                    .collect()
            })
            .unwrap_or_default(),
        Some(Err(error)) => {
            return Err(CapabilityFailure::tools(format!(
                "工具发现失败（tools/list）：{error}"
            )));
        }
        // 服务没声明 tools：这是一个有效的"无工具"连接。
        None => Vec::new(),
    };
    let mut warnings = Vec::new();
    let mut resources = Vec::new();
    if let Some(result) = response("resources/list") {
        match result {
            Ok(value) => {
                resources = value
                    .get("resources")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().map(parse_resource).collect())
                    .unwrap_or_default();
            }
            Err(error) => warnings.push(format!("资源列表读取失败（resources/list）：{error}")),
        }
    }
    let mut prompts = Vec::new();
    if let Some(result) = response("prompts/list") {
        match result {
            Ok(value) => {
                prompts = value
                    .get("prompts")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().map(parse_prompt).collect())
                    .unwrap_or_default();
            }
            Err(error) => warnings.push(format!("提示模板读取失败（prompts/list）：{error}")),
        }
    }
    Ok(CapabilitySnapshot {
        tools,
        resources,
        prompts,
        warnings,
        protocol_version,
    })
}

fn parse_tool(value: &Value) -> McpToolDef {
    McpToolDef {
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        title: value
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_string),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string),
        input_schema: value
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({"type":"object","properties":{}})),
        read_only: value
            .get("annotations")
            .and_then(|annotations| annotations.get("readOnlyHint"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        enabled: true,
    }
}

fn parse_resource(value: &Value) -> McpResourceDef {
    McpResourceDef {
        uri: value
            .get("uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        name: value
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string),
        mime_type: value
            .get("mimeType")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

fn parse_prompt(value: &Value) -> McpPromptDef {
    McpPromptDef {
        arguments: value
            .get("arguments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

/* ------------------------------------------------------------------ */
/* Agent 绑定与执行                                                    */
/* ------------------------------------------------------------------ */

fn sanitize(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "tool".to_string()
    } else {
        out
    }
}

/// 把当前启用的 MCP 工具解析成 Agent 可用的绑定。
///
/// `enabled` 是前端带上来的"本会话启用工具名"（暴露名）；没列出的就不注入。
pub fn bindings_for(
    db: &AppDb,
    enabled: &[String],
    server_id: Option<&str>,
    workspace_id: Option<&str>,
) -> Result<Vec<McpBinding>> {
    if enabled.is_empty() {
        return Ok(Vec::new());
    }
    let wanted: std::collections::HashSet<&str> = enabled.iter().map(String::as_str).collect();
    let conn = db.open()?;
    let servers = load_servers(&conn)?;
    let mut out = Vec::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Assign collision suffixes before filtering to preserve frontend tool names.
    for server in servers
        .into_iter()
        // 未验证 / 连接失败 / 工具发现失败的实例不注入工具。
        .filter(|item| item.enabled && item.status == "connected")
    {
        for tool in server.tools.iter().filter(|item| item.enabled) {
            let mut exposed = format!("mcp__{}__{}", sanitize(&server.id), sanitize(&tool.name));
            let mut index = 2;
            while !used.insert(exposed.clone()) {
                exposed = format!(
                    "mcp__{}__{}_{}",
                    sanitize(&server.id),
                    sanitize(&tool.name),
                    index
                );
                index += 1;
            }
            if !wanted.contains(exposed.as_str())
                || !binding_allows(&server.binding, server_id, workspace_id)
            {
                continue;
            }
            out.push(McpBinding {
                exposed_name: exposed,
                server_id: server.id.clone(),
                server_name: server.name.clone(),
                tool: tool.name.clone(),
                description: tool
                    .description
                    .clone()
                    .or_else(|| tool.title.clone())
                    .unwrap_or_else(|| tool.name.clone()),
                input_schema: tool.input_schema.clone(),
                read_only: tool.read_only,
                config: server.clone(),
            });
        }
    }
    Ok(out)
}

pub fn binding_allows(
    scope: &McpScope,
    server_id: Option<&str>,
    workspace_id: Option<&str>,
) -> bool {
    let matches = |bound: Option<&str>, current: Option<&str>| {
        bound.is_some_and(|id| !id.trim().is_empty() && Some(id) == current)
    };
    match scope.scope.as_str() {
        "global" | "server" | "workspace" => true,
        "onlyServer" => matches(scope.server_id.as_deref(), server_id),
        "onlyWorkspace" => {
            matches(scope.workspace_id.as_deref(), workspace_id)
                && matches(scope.server_id.as_deref(), server_id)
        }
        _ => false,
    }
}

/// 执行前重新读一遍配置（含钥匙串里的令牌），并确认服务仍在启用。
pub fn load_config(db: &AppDb, id: &str) -> Result<McpServerConfig> {
    let conn = db.open()?;
    let mut config = load_one(&conn, id)?;
    resolve_secrets(&mut config);
    Ok(config)
}

/// 调用前再确认一次：服务启用 + 工具仍启用（停用/撤销授权立即生效）。
pub fn tool_enabled(db: &AppDb, server_id: &str, tool: &str) -> Result<bool> {
    let config = load_config(db, server_id)?;
    Ok(config.enabled
        && config.status == "connected"
        && config
            .tools
            .iter()
            .any(|item| item.name == tool && item.enabled))
}

/// 计划模式下应用注入的"这一步属于计划哪一步"字段。
pub const PLAN_STEP_FIELD: &str = "step";
/**
 * 工具自己声明了 `step` 业务参数时，应用字段改用这个名字。
 *
 * 服务端工具完全可能有一个叫 `step` 的业务参数（流水线 / CI 类工具尤其常见）。
 * 直接 `insert("step")` 会覆盖它的类型与说明，执行前再 `remove("step")`
 * 会把模型给的值悄悄丢掉 —— 应用字段必须让路。
 */
pub const PLAN_STEP_FIELD_COLLISION: &str = "bls_plan_step";

/// 追加 MCP 工具的原生 schema；计划模式下要求模型带上应用计划字段。
pub fn append_tool_schemas<'a>(
    schemas: Value,
    bindings: impl IntoIterator<Item = &'a McpBinding>,
    plan_required: bool,
    lang: Lang,
) -> Value {
    let Value::Array(mut items) = schemas else {
        return schemas;
    };
    for binding in bindings {
        let mut parameters = if binding.input_schema.is_object() {
            binding.input_schema.clone()
        } else {
            json!({"type":"object","properties":{}})
        };
        if parameters.get("type").is_none() {
            parameters["type"] = json!("object");
        }
        if plan_required {
            if parameters.get("properties").is_none() {
                parameters["properties"] = json!({});
            }
            if let Some(properties) = parameters
                .get_mut("properties")
                .and_then(Value::as_object_mut)
            {
                // 服务自己声明了同名参数时不覆盖它，应用字段改名。
                let field = if properties.contains_key(PLAN_STEP_FIELD) {
                    PLAN_STEP_FIELD_COLLISION
                } else {
                    PLAN_STEP_FIELD
                };
                properties.insert(
                    field.to_string(),
                    json!({
                        "type": "string",
                        "description": match lang {
                            Lang::Zh => "这次调用属于执行计划的哪一步（步骤 id）",
                            Lang::En => "Which plan step this call belongs to (step id)",
                        }
                    }),
                );
            }
        }
        items.push(json!({
            "type": "function",
            "function": {
                "name": binding.exposed_name,
                "description": format!(
                    "[MCP: {}] {}{}",
                    binding.server_name.chars().take(80).collect::<String>(),
                    binding.description.chars().take(800).collect::<String>(),
                    match (binding.effect(), lang) {
                        (McpEffect::DeclaredReadOnly, Lang::Zh) => "（服务声明只读，应用未独立验证）",
                        (McpEffect::DeclaredReadOnly, Lang::En) => {
                            " (declared read-only by the service; not independently verified)"
                        }
                        (McpEffect::Unknown, Lang::Zh) => "（只读声明存疑，影响未知）",
                        (McpEffect::Unknown, Lang::En) => {
                            " (read-only claim is inconsistent; effect unknown)"
                        }
                        (McpEffect::Write, Lang::Zh) => "（可能写入）",
                        (McpEffect::Write, Lang::En) => " (may write)",
                    }
                ),
                "parameters": parameters,
            }
        }));
    }
    Value::Array(items)
}

/// 执行一个 MCP 工具，返回可展示的文本（stdout）。
pub async fn call_tool(binding: &McpBinding, arguments: &Value) -> Result<String> {
    let call = json!({ "name": binding.tool, "arguments": arguments });
    let output = session(
        &binding.config,
        |_| vec![("tools/call".to_string(), call.clone())],
        TOOL_TIMEOUT,
    )
    .await?;
    let response = output
        .results
        .into_iter()
        .find(|(method, _)| method == "tools/call")
        .ok_or_else(|| anyhow!("MCP 服务没有返回结果"))?
        .1
        .map_err(|error| anyhow!(error))?;
    let is_error = response
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = response
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    if item.get("type").and_then(Value::as_str) == Some("text") {
                        item.get("text").and_then(Value::as_str)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|text| !text.is_empty())
        .or_else(|| {
            response
                .get("structuredContent")
                .map(|value| serde_json::to_string_pretty(value).unwrap_or_default())
        })
        .unwrap_or_else(|| serde_json::to_string_pretty(&response).unwrap_or_default());
    let text = clip(text);
    if is_error {
        return Err(anyhow!(text));
    }
    Ok(text)
}

fn clip(text: String) -> String {
    if text.len() <= OUTPUT_LIMIT {
        return text;
    }
    let mut end = OUTPUT_LIMIT;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n…（输出超过 {} KB，已截断）",
        &text[..end],
        OUTPUT_LIMIT / 1024
    )
}
