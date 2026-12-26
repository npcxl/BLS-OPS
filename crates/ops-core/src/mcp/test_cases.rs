#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_only_exposes_https_icons() {
        let result = normalize_registry(&json!({"servers": [
            {"server": {"name": "example/one", "icons": [{"src": "http://example.com/icon.png"}, {"src": "https://example.com/icon.png"}]}},
            {"server": {"name": "example/two", "icons": [{"src": "javascript:alert(1)"}]}}
        ]}));
        assert_eq!(
            result["servers"][0]["iconUrl"],
            "https://example.com/icon.png"
        );
        assert!(result["servers"][1]["iconUrl"].is_null());
    }

    fn binding() -> McpBinding {
        McpBinding {
            exposed_name: "mcp__s1__read_file".to_string(),
            server_id: "s1".to_string(),
            server_name: "demo".to_string(),
            tool: "read_file".to_string(),
            description: "读取一个文件".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }),
            read_only: true,
            config: McpServerConfig::default(),
        }
    }

    #[test]
    fn tool_schema_requires_step_only_in_plan_mode() {
        let plan = append_tool_schemas(json!([]), &[binding()], true, Lang::Zh);
        assert_eq!(plan[0]["function"]["name"], "mcp__s1__read_file");
        assert_eq!(
            plan[0]["function"]["parameters"]["properties"]["step"]["type"],
            "string"
        );
        let plain = append_tool_schemas(json!([]), &[binding()], false, Lang::Zh);
        assert!(plain[0]["function"]["parameters"]["properties"]
            .get("step")
            .is_none());
    }

    #[test]
    fn declared_step_parameter_is_not_overwritten_by_the_plan_field() {
        // 工具自己有 `step` 业务参数（流水线类工具常见）：类型与说明必须原样保留，
        // 平台字段改用 `bls_plan_step`，否则模型给的值会被覆盖 / 删除。
        let mut custom = binding();
        custom.input_schema = json!({
            "type": "object",
            "properties": {
                "step": { "type": "integer", "description": "pipeline step number" }
            }
        });
        let plan = append_tool_schemas(json!([]), &[custom], true, Lang::Zh);
        let properties = &plan[0]["function"]["parameters"]["properties"];
        assert_eq!(properties["step"]["type"], "integer");
        assert_eq!(properties["step"]["description"], "pipeline step number");
        assert_eq!(properties["bls_plan_step"]["type"], "string");
    }

    #[test]
    fn exposed_names_are_model_safe() {
        assert_eq!(sanitize("srv-1"), "srv-1");
        assert_eq!(sanitize("tools/read file"), "tools_read_file");
    }

    #[test]
    fn read_only_hint_is_only_a_claim_and_conflicts_are_unknown() {
        assert_eq!(
            classify_effect("read_file", "Read a file", &json!({}), true),
            McpEffect::DeclaredReadOnly
        );
        // 自相矛盾：声明只读，但名称是删除 / 执行。
        assert_eq!(
            classify_effect("delete_file", "", &json!({}), true),
            McpEffect::Unknown
        );
        assert_eq!(
            classify_effect("execute_sql", "", &json!({}), true),
            McpEffect::Unknown
        );
        assert_eq!(
            classify_effect("deleteFile", "", &json!({}), true),
            McpEffect::Unknown
        );
        // `post` / `run` 只是前缀的一部分，不能把常见只读工具误判成写入。
        assert_eq!(
            classify_effect("postgres_query", "", &json!({}), true),
            McpEffect::DeclaredReadOnly
        );
        // 参数会携带命令 / 正文：无法保证不写。
        assert_eq!(
            classify_effect(
                "inspect",
                "",
                &json!({"properties": {"command": {"type": "string"}}}),
                true
            ),
            McpEffect::Unknown
        );
        // 描述第一句是写动词同样按未知处理。
        assert_eq!(
            classify_effect("notes", "Update a note", &json!({}), true),
            McpEffect::Unknown
        );
        // 没有声明只读 = 写入。
        assert_eq!(
            classify_effect("inspect", "", &json!({}), false),
            McpEffect::Write
        );
    }

    fn test_db() -> AppDb {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "bls-mcp-revalidate-{}-{}.db",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&path);
        let db = AppDb::new(path);
        db.init().unwrap();
        db
    }

    #[test]
    fn registry_entrypoint_preserves_custom_commands() {
        let mut server = McpServerConfig {
            transport: "stdio".into(),
            command: "uvx".into(),
            args: vec!["k8s-aiops==0.16.0".into()],
            ..Default::default()
        };
        resolve_registry_entrypoint(&mut server);
        assert_eq!(server.args, ["k8s-aiops==0.16.0"]);
        server.catalog_id = Some("registry:demo".into());
        server.args.push("custom".into());
        resolve_registry_entrypoint(&mut server);
        assert_eq!(server.args, ["k8s-aiops==0.16.0", "custom"]);
        server.args.pop();
        resolve_registry_entrypoint(&mut server);
        resolve_registry_entrypoint(&mut server);
        assert_eq!(
            server.args,
            ["--from", "k8s-aiops==0.16.0", "k8s-aiops-mcp"]
        );
    }

    fn persisted_config() -> McpServerConfig {
        McpServerConfig {
            id: "s1".to_string(),
            name: "demo".to_string(),
            transport: "http".to_string(),
            url: "https://example.invalid/mcp".to_string(),
            enabled: true,
            status: "connected".to_string(),
            tools: vec![McpToolDef {
                name: "inspect".to_string(),
                description: Some("Inspect a value".to_string()),
                enabled: true,
                read_only: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn revalidation_follows_disabled_revoked_and_changed_declarations() {
        let db = test_db();
        let mut config = persisted_config();
        save_server(&db.open().unwrap(), &config).unwrap();
        let mut current = McpBinding {
            exposed_name: "mcp__s1__inspect".to_string(),
            server_id: "s1".to_string(),
            server_name: "demo".to_string(),
            tool: "inspect".to_string(),
            description: "Inspect a value".to_string(),
            input_schema: json!({}),
            read_only: true,
            config: config.clone(),
        };
        assert!(revalidate_binding(Some(&db), &mut current, true).is_ok());

        // 工具级停用：子任务立即不能再调用。
        config.tools[0].enabled = false;
        save_server(&db.open().unwrap(), &config).unwrap();
        assert_eq!(
            revalidate_binding(Some(&db), &mut current, true),
            Err(McpReject::ToolDisabled)
        );

        // 只读声明被撤销：不能再沿用启动时的 read_only。
        config.tools[0].enabled = true;
        config.tools[0].read_only = false;
        save_server(&db.open().unwrap(), &config).unwrap();
        assert_eq!(
            revalidate_binding(Some(&db), &mut current, true),
            Err(McpReject::ReadOnlyRevoked)
        );
        assert!(
            !current.read_only,
            "fresh declaration must replace the stale binding"
        );

        // 服务停用 / 连接失效 / 工具消失。
        config.enabled = false;
        save_server(&db.open().unwrap(), &config).unwrap();
        assert_eq!(
            revalidate_binding(Some(&db), &mut current, true),
            Err(McpReject::Disabled)
        );
        config.enabled = true;
        config.status = "error".to_string();
        save_server(&db.open().unwrap(), &config).unwrap();
        assert_eq!(
            revalidate_binding(Some(&db), &mut current, true),
            Err(McpReject::Disconnected)
        );
        config.status = "connected".to_string();
        config.tools.clear();
        save_server(&db.open().unwrap(), &config).unwrap();
        assert_eq!(
            revalidate_binding(Some(&db), &mut current, true),
            Err(McpReject::ToolMissing)
        );

        let _ = std::fs::remove_file(db.path());
    }

    #[test]
    fn negotiates_streamable_http_protocol() {
        let modern = json!({"protocolVersion": "2025-06-18"});
        assert_eq!(validate_protocol("http", &modern).unwrap(), "2025-06-18");

        let fallback = json!({"protocolVersion": "2025-03-26"});
        assert!(validate_protocol("http", &fallback).is_ok());

        let legacy = json!({"protocolVersion": "2024-11-05"});
        assert!(validate_protocol("stdio", &legacy).is_ok());
        assert!(validate_protocol("http", &legacy).is_err());

        let unknown = json!({"protocolVersion": "2099-01-01"});
        assert!(validate_protocol("http", &unknown).is_err());
        assert!(validate_protocol("stdio", &json!({})).is_err());
    }

    #[test]
    fn only_connection_identity_invalidates_verification() {
        let mut previous = McpServerConfig {
            id: "s1".to_string(),
            name: "old".to_string(),
            transport: "http".to_string(),
            url: "https://example.com/mcp".to_string(),
            status: "connected".to_string(),
            ..McpServerConfig::default()
        };
        previous.headers.push(McpKeyValue {
            name: "Authorization".to_string(),
            value: String::new(),
            has_value: true,
        });
        let mut input = McpServerInput {
            name: "new name".to_string(),
            transport: "http".to_string(),
            url: "https://example.com/mcp".to_string(),
            ..McpServerInput::default()
        };
        input.headers.push(McpKeyValue {
            name: "Authorization".to_string(),
            value: String::new(),
            has_value: true,
        });
        assert!(!connection_changed(&previous, &input));

        input.url = "https://other.example.com/mcp".to_string();
        assert!(connection_changed(&previous, &input));

        input.url = previous.url.clone();
        input.headers[0].value = "Bearer new".to_string();
        assert!(connection_changed(&previous, &input));
    }

    #[test]
    fn legacy_connection_inputs_keep_global_scope() {
        let input = McpServerInput {
            name: "demo".to_string(),
            transport: "http".to_string(),
            url: "https://example.com/mcp".to_string(),
            binding: McpScope {
                scope: "server".to_string(),
                server_id: Some("s1".to_string()),
                workspace_id: None,
            },
            ..McpServerInput::default()
        };
        let config = draft_config(input).unwrap();
        assert_eq!(config.binding.scope, "global");
        assert!(config.binding.server_id.is_none());
        assert!(config.binding.workspace_id.is_none());
    }

    #[test]
    fn every_legacy_binding_is_global() {
        let legacy_server = McpScope {
            scope: "server".to_string(),
            server_id: Some("s1".to_string()),
            workspace_id: None,
        };
        assert!(binding_allows(&legacy_server, Some("s2"), None));
        let legacy_workspace = McpScope {
            scope: "workspace".to_string(),
            server_id: None,
            workspace_id: Some("w1".to_string()),
        };
        assert!(binding_allows(&legacy_workspace, None, Some("w2")));
        let empty = McpScope {
            scope: "server".to_string(),
            server_id: None,
            workspace_id: None,
        };
        assert!(binding_allows(&empty, None, None));
        let global = global_scope();
        assert_eq!(global.scope, "global");
        assert!(global.server_id.is_none());
        assert!(global.workspace_id.is_none());
    }

    #[test]
    fn runtime_labels_resolve_from_absolute_paths() {
        assert_eq!(runtime_label("uvx"), "uv / uvx");
        assert_eq!(runtime_label(r"C:\Users\me\.local\bin\uvx.exe"), "uv / uvx");
        assert_eq!(runtime_label("/opt/homebrew/bin/uv"), "uv / uvx");
        assert_eq!(
            runtime_label(r"C:\Program Files\nodejs\npx.cmd"),
            "Node.js / npx"
        );
        assert_eq!(runtime_label("npx"), "Node.js / npx");
        assert_eq!(runtime_label("docker.exe"), "Docker");
        // 以前用 `contains("uv")` 判断，会把自定义命令误归类。
        assert_eq!(runtime_label("my-uver-mcp"), "本地运行环境");
    }

    #[test]
    fn startup_hints_match_runtime_and_uvx_download_failures() {
        assert!(startup_timeout_hint("npx.cmd").contains("下载依赖包"));
        assert!(startup_timeout_hint("/opt/homebrew/bin/uvx").contains("下载依赖包"));
        assert!(startup_timeout_hint("docker.exe").contains("拉取镜像"));
        assert!(!startup_timeout_hint("custom").contains("npx"));
        assert!(failure_hint("uvx", "Failed to download package")
            .unwrap()
            .contains("包下载失败"));
        assert!(
            failure_hint("uvx", "demo was not found in the package registry")
                .unwrap()
                .contains("包不存在")
        );
    }

    #[test]
    fn package_download_failure_is_not_reported_as_missing_runtime() {
        let hint = failure_hint(
            "npx",
            "npm ERR! code E404\nnpm ERR! 404 Not Found - GET https://registry.npmjs.org/demo",
        )
        .unwrap();
        assert!(hint.contains("包"));
        assert!(!hint.contains("找不到 Node.js / npx 可执行文件"));

        let network = failure_hint(
            "npx",
            "npm ERR! code ENOTFOUND\nnpm ERR! network request failed",
        )
        .unwrap();
        assert!(network.contains("下载失败"));

        let docker = failure_hint(
            "docker",
            "error during connect: docker daemon is not running",
        )
        .unwrap();
        assert!(docker.contains("Docker"));
        assert!(docker.contains("服务尚未启动"));

        let missing = failure_hint("uvx", "'uvx' 不是内部或外部命令，也不是可运行的程序").unwrap();
        assert!(missing.contains("找不到 uv / uvx"));
        assert!(missing.contains("重新检测"));
        // 不再要求用户重启应用。
        assert!(!missing.contains("重启 BLS-OPS"));

        assert!(failure_hint("npx", "MCP 进程握手超时").is_none());

        // npm 报某个文件不存在（ENOENT）不是"没装 Node"。
        assert!(failure_hint(
            "npx",
            "npm ERR! Error: ENOENT: no such file or directory, open 'C:\\tmp\\package.json'"
        )
        .is_none());
        // 真正的 spawn 失败才算。
        assert!(failure_hint("npx", "Error: spawn npx ENOENT")
            .unwrap()
            .contains("找不到 Node.js / npx"));
    }

    #[test]
    fn diagnostics_redact_credentials() {
        let redacted = redact_logs(
            "Starting demo\nAuthorization: Bearer sk-123456\nAPI_KEY=abc123\nlistening on 3000",
        );
        assert!(!redacted.contains("sk-123456"));
        assert!(!redacted.contains("abc123"));
        assert!(redacted.contains("listening on 3000"));
        assert!(redacted.contains("Starting demo"));
    }

    #[test]
    fn requests_follow_declared_capabilities() {
        let tools_only = capability_requests(&json!({
            "capabilities": { "tools": {} }
        }));
        assert_eq!(
            tools_only
                .iter()
                .map(|(method, _)| method.as_str())
                .collect::<Vec<_>>(),
            vec!["tools/list"]
        );

        let all = capability_requests(&json!({
            "capabilities": { "tools": {}, "resources": {}, "prompts": {} }
        }));
        assert_eq!(
            all.iter()
                .map(|(method, _)| method.as_str())
                .collect::<Vec<_>>(),
            vec!["tools/list", "resources/list", "prompts/list"]
        );

        // 没有 capabilities 的旧服务：只探测 tools，保持兼容。
        let legacy = capability_requests(&json!({}));
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].0, "tools/list");
    }
}

async fn parse_http_response(response: reqwest::Response) -> Result<Result<Value, String>> {
    let status = response.status();
    let is_sse = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("text/event-stream"));
    let text = response.text().await.context("读取 MCP 响应失败")?;
    if !status.is_success() && text.trim().is_empty() {
        return Ok(Err(format!("MCP HTTP {}", status.as_u16())));
    }
    let value = if is_sse {
        text.lines()
            .filter_map(|line| line.trim().strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
            .find(|value| value.get("id").is_some())
            .or_else(|| serde_json::from_str::<Value>(text.trim()).ok())
    } else {
        serde_json::from_str::<Value>(text.trim()).ok()
    };
    let Some(value) = value else {
        return Ok(Err(format!(
            "MCP 返回了无法解析的响应（HTTP {}）",
            status.as_u16()
        )));
    };
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("MCP 返回错误");
        return Ok(Err(format!("{message}（HTTP {}）", status.as_u16())));
    }
    Ok(Ok(value.get("result").cloned().unwrap_or(Value::Null)))
}
