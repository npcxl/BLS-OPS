fn protocol_rank(version: &str) -> Option<u8> {
    match version.trim() {
        "2024-11-05" => Some(1),
        "2025-03-26" => Some(2),
        "2025-06-18" => Some(3),
        _ => None,
    }
}

/// 协商版本必须是我们认识的；HTTP 还必须支持 Streamable HTTP。
fn validate_protocol(transport: &str, init: &Value) -> Result<String> {
    let version = init
        .get("protocolVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow!("服务没有返回 protocolVersion，无法确认协议版本"))?;
    let rank =
        protocol_rank(version).ok_or_else(|| anyhow!("服务协商到不支持的协议版本 {version}"))?;
    if transport == "http" && rank < 2 {
        return Err(anyhow!(
            "服务协商到 {version}：这是旧版 HTTP+SSE 传输，当前客户端只支持 Streamable HTTP（{HTTP_MIN_PROTOCOL} 及以上）；请改用 stdio 或升级服务。"
        ));
    }
    Ok(version.to_string())
}

async fn session<F>(
    config: &McpServerConfig,
    plan: F,
    request_timeout: Duration,
) -> Result<SessionOutput>
where
    F: Fn(&Value) -> Vec<(String, Value)>,
{
    // 进入传输层前统一从钥匙串补全令牌；调用方传进来的配置里没有明文。
    let mut owned = config.clone();
    resolve_secrets(&mut owned);
    let config = &owned;
    match config.transport.as_str() {
        "http" => http_session(config, &plan, request_timeout).await,
        _ => stdio_session(config, &plan, request_timeout).await,
    }
}

fn initialize_params() -> Value {
    json!({
        "protocolVersion": CLIENT_PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": { "name": "BLS-OPS", "version": env!("CARGO_PKG_VERSION") }
    })
}

async fn stdio_session<F>(
    config: &McpServerConfig,
    plan: &F,
    request_timeout: Duration,
) -> Result<SessionOutput>
where
    F: Fn(&Value) -> Vec<(String, Value)> + ?Sized,
{
    /*
     * 启动必须用与「运行环境检测」同一套解析：市场显示 uvx 就绪时，这里也用
     * 同一个绝对路径启动，而不是再交给应用启动时继承的旧 PATH。
     *
     * Windows 上 `npx` / `uvx` 往往是 `.cmd` shim，CreateProcess 不会按 PATHEXT
     * 展开；`launch_command` 只对 `.cmd` / `.bat` 走 `cmd.exe`，`.exe` 直接启动，
     * 参数始终分开传递，路径里的空格和特殊字符不会拼进 shell 字符串。
     */
    let program = crate::mcp_runtime::resolve_program(&config.command).ok_or_else(|| {
        anyhow!(
            "找不到可执行文件：{}\n失败阶段：启动 MCP 进程\n提示：文件可能已被移动或卸载。安装后在 MCP 页点「重新检测」——应用每次都会重新读取用户级与系统级 PATH，不需要重启。\nHint: executable not found: {}. Install it, then use \"Re-check\" in the MCP page; no restart is needed.",
            config.command,
            config.command
        )
    })?;
    let args = program.arguments(&config.args);
    let mut command = crate::mcp_runtime::launch_command(&program, &args);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        /*
         * 必须读 stderr：npx / uvx / Node 启动失败的原因只写在这里。
         * 之前设为 null，界面只能看到"进程提前退出"，用户没法排查。
         * 读取任务做上限截断，避免服务狂刷日志把内存打满。
         */
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Unix / macOS 下让 stdio 子进程自成进程组，关闭时按进程组回收 npx/uvx 拉起的孙子进程。
    #[cfg(unix)]
    command.process_group(0);
    // 子进程可能再拉起 node / python / docker：把补全后的 PATH 一并交给它。
    command.env("PATH", crate::mcp_runtime::child_path());
    for item in &config.env {
        if !item.name.trim().is_empty() {
            command.env(&item.name, &item.value);
        }
    }
    let mut child = command.spawn().map_err(|error| {
        let reason = match error.kind() {
            std::io::ErrorKind::NotFound => "可执行文件不存在或已被移动",
            std::io::ErrorKind::PermissionDenied => "没有执行权限",
            _ => "系统拒绝启动",
        };
        anyhow!(
            "启动 MCP 服务失败：{} {}\n失败阶段：启动 MCP 进程\n原因：{}（{}）\n提示：在 MCP 页点「重新检测」确认运行环境路径。",
            crate::mcp_runtime::mask_path(&program.path.to_string_lossy()),
            args.join(" "),
            reason,
            error
        )
    })?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("MCP 进程没有 stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("MCP 进程没有 stdout"))?;
    let mut input = stdin;
    let mut lines = BufReader::new(stdout).lines();
    // 非 JSON 的 stdout 行（有些启动脚本把日志写到 stdout）也留给错误提示。
    let mut stdout_log = String::new();
    let stderr_pipe = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut captured = String::new();
        if let Some(stderr) = stderr_pipe {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if captured.len() >= 8 * 1024 {
                    continue;
                }
                captured.push_str(&line);
                captured.push('\n');
            }
        }
        captured
    });

    // 失败时告诉用户卡在哪一步：启动进程 / 初始化握手 / 读取能力。
    let mut stage = "初始化握手";
    let result = async {
        let mut next_id = 1u64;
        write_rpc(&mut input, next_id, "initialize", initialize_params()).await?;
        /*
         * 握手单独给预算：`npx -y` 第一次要下载运行时包，服务自己还要连集群 /
         * 远端目标，冷启动就贴着 25 秒。后续 `tools/list` 仍按原预算。
         */
        let init = read_response(
            &mut lines,
            next_id,
            request_timeout.max(HANDSHAKE_TIMEOUT),
            &mut stdout_log,
            "initialize",
        )
        .await?
        .map_err(|error| anyhow!(error))?;
        validate_protocol("stdio", &init)?;
        stage = "读取服务能力";
        // initialized 通知（没有 id，不需要等响应）。
        let notification = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        input
            .write_all(format!("{notification}\n").as_bytes())
            .await
            .context("向 MCP 进程写通知失败")?;
        input.flush().await.ok();

        let mut out = Vec::new();
        for (method, params) in plan(&init) {
            next_id += 1;
            write_rpc(&mut input, next_id, &method, params).await?;
            let response = read_response(
                &mut lines,
                next_id,
                request_timeout,
                &mut stdout_log,
                &method,
            )
            .await?;
            out.push((method, response));
        }
        Ok::<_, anyhow::Error>(SessionOutput {
            initialize: init,
            results: out,
        })
    }
    .await;

    // 进程若已自己退出，先把退出码取出来；提前退出正是最常见的失败。
    let exit_status = child.try_wait().ok().flatten();
    // `cmd /C npx` 会再起 node：只杀 cmd 会留下孤儿子进程，Windows 上按树杀。
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .output();
    }
    let _ = child.kill().await;
    let stderr_text = timeout(Duration::from_secs(2), stderr_task)
        .await
        .ok()
        .and_then(|joined| joined.ok())
        .unwrap_or_default();
    let mut logs = stdout_log;
    if !stderr_text.trim().is_empty() {
        if !logs.trim().is_empty() {
            logs.push('\n');
        }
        logs.push_str(&stderr_text);
    }

    result.map_err(|error| {
        let mut message = format!("{}\n失败阶段：{stage}", error);
        if let Some(status) = exit_status {
            message.push_str(&format!(
                "\n进程退出码：{}",
                status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "未知".to_string())
            ));
        }
        let tail = logs.trim();
        if !tail.is_empty() {
            // 诊断信息可能被服务自己打印的日志带出令牌，展示前先做掩码。
            let tail: String = redact_logs(&tail.chars().take(4000).collect::<String>());
            message.push_str("\n启动日志：\n");
            message.push_str(&tail);
        }
        if let Some(hint) = failure_hint(&config.command, tail) {
            message.push('\n');
            message.push_str(&hint);
        }
        anyhow!(message)
    })
}

fn startup_timeout_hint(command: &str) -> &'static str {
    match runtime_label(command) {
        "uv / uvx" | "Node.js / npx" => {
            "\n首次启动可能需要下载依赖包。请检查网络或代理后重试，无需重新添加连接。"
        }
        "Docker" => "\n首次启动可能需要拉取镜像。请检查 Docker 服务与镜像仓库连接后重试。",
        _ => "\n请检查本地服务能否启动并响应初始化请求，然后重试。",
    }
}

/// 把命令归类成用户能理解的名字（绝对路径也能正确归类）。
fn runtime_label(command: &str) -> &'static str {
    // 不能只用 `Path::file_name`：它按**当前平台**的分隔符切分，macOS / Linux 上
    // `C:\Users\me\.local\bin\uvx.exe` 会整串留下，于是被判成"本地运行环境"。
    // 配置可能来自 Windows 机器（同步 / 粘贴），两种分隔符都要认。
    let name = command
        .trim()
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty())
        .unwrap_or_default()
        .to_lowercase();
    let name = name
        .trim_end_matches(".exe")
        .trim_end_matches(".cmd")
        .trim_end_matches(".bat");
    if name.starts_with("uv") {
        "uv / uvx"
    } else if matches!(name, "node" | "npx" | "npm" | "pnpm" | "yarn" | "bun") {
        "Node.js / npx"
    } else if name.starts_with("docker") {
        "Docker"
    } else {
        "本地运行环境"
    }
}

/// 启动日志里的凭据掩码：保留键名，值一律变成 `***`。
///
/// 只处理"看起来像凭据"的行，避免把普通堆栈改得看不懂。
fn redact_logs(logs: &str) -> String {
    const KEYS: [&str; 10] = [
        "authorization",
        "bearer ",
        "api_key",
        "apikey",
        "api-key",
        "access_token",
        "token",
        "password",
        "secret",
        "credential",
    ];
    logs.lines()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            if !KEYS.iter().any(|key| lower.contains(key)) {
                return line.to_string();
            }
            // `KEY=value` → `KEY=***`
            if let Some(index) = line.find('=') {
                return format!("{}=***", &line[..index]);
            }
            // `Authorization: Bearer xxx` → `Authorization: ***`
            if let Some(index) = line.find(':') {
                return format!("{}: ***", &line[..index]);
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 根据失败日志给出下一步。
///
/// 关键点：**只有**"命令本身不可执行"才算运行环境缺失。npm 的 404、网络
/// 不可达、Docker 服务没起、MCP 自己握手失败都要分开说，不能统一报"没装"。
fn failure_hint(command: &str, logs: &str) -> Option<String> {
    let lower = logs.to_ascii_lowercase();
    let runtime = runtime_label(command);
    if crate::mcp_runtime::logs_daemon_unreachable(logs) {
        return Some(
            "提示：Docker 已安装，但服务尚未启动。请先启动 Docker Desktop / dockerd，再点「重试」。\n\
             Hint: Docker is installed but the service is not running. Start Docker, then retry."
                .to_string(),
        );
    }
    if lower.contains("pull access denied")
        || lower.contains("manifest unknown")
        || lower.contains("no such image")
        || lower.contains("failed to pull")
        || lower.contains("error pulling image")
    {
        return Some(
            "提示：Docker 镜像拉取失败，请检查镜像名、网络或镜像仓库凭据。\n\
             Hint: Pulling the Docker image failed. Check the image name, network, or registry credentials."
                .to_string(),
        );
    }
    /*
     * 只认"进程根本起不来"的特征。`ENOENT` 单独出现时更可能是 npm 在抱怨
     * 某个文件不存在（包本身有问题），不能当成运行环境缺失。
     */
    if lower.contains("not recognized")
        || lower.contains("command not found")
        || (lower.contains("enoent") && lower.contains("spawn"))
        || logs.contains("不是内部或外部命令")
        || lower.contains("找不到可执行文件")
    {
        return Some(format!(
            "提示：找不到 {runtime} 可执行文件（已在应用 PATH、用户级 PATH、系统级 PATH 和常见安装位置中查找）。安装后在 MCP 页点「重新检测」，不需要重启应用。\n\
             Hint: {runtime} executable not found. Install it, then use \"Re-check\" in the MCP page; no restart is needed."
        ));
    }
    if lower.contains("e404")
        || lower.contains("404 not found")
        || lower.contains("etarget")
        || lower.contains("no matching version")
        || lower.contains("was not found in the package registry")
    {
        return Some(
            "提示：MCP 包不存在或版本不可用，请核对包名和版本；这是包的问题，不是运行环境缺失。\n\
             Hint: The MCP package or version does not exist. This is a package problem, not a missing runtime."
                .to_string(),
        );
    }
    if lower.contains("enotfound")
        || lower.contains("eai_again")
        || lower.contains("etimedout")
        || lower.contains("econnrefused")
        || lower.contains("getaddrinfo")
        || lower.contains("network request failed")
        || lower.contains("failed to download")
        || lower.contains("dns error")
        || lower.contains("下不到")
    {
        return Some(
            "提示：MCP 包下载失败，请检查网络或代理后重试。\n\
             Hint: Downloading the MCP package failed. Check the network or proxy, then retry."
                .to_string(),
        );
    }
    if lower.contains("permission denied") || lower.contains("eacces") || logs.contains("拒绝访问")
    {
        return Some(
            "提示：当前用户没有执行权限或访问 Docker 的权限，请检查文件权限／用户组。\n\
             Hint: Permission denied. Check the file permissions or Docker group membership."
                .to_string(),
        );
    }
    None
}

async fn http_session<F>(
    config: &McpServerConfig,
    plan: &F,
    request_timeout: Duration,
) -> Result<SessionOutput>
where
    F: Fn(&Value) -> Vec<(String, Value)> + ?Sized,
{
    let client = reqwest::Client::builder()
        .timeout(request_timeout)
        .build()
        .context("创建 MCP HTTP 客户端失败")?;
    let mut headers = reqwest::header::HeaderMap::new();
    for item in &config.headers {
        // 只有名字、没有值的项是"已删除的令牌"或未填写的模板字段，不发送。
        if item.name.trim().is_empty() || item.value.is_empty() {
            continue;
        }
        headers.insert(
            reqwest::header::HeaderName::from_bytes(item.name.trim().as_bytes())
                .with_context(|| format!("非法 Header 名称：{}", item.name))?,
            reqwest::header::HeaderValue::from_str(&item.value)
                .with_context(|| format!("非法 Header 值：{}", item.name))?,
        );
    }
    let post = |id: Option<u64>,
                method: &str,
                params: Value,
                session: Option<&str>,
                protocol: Option<&str>| {
        let mut body = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            body["id"] = json!(id);
        }
        let mut request = client
            .post(&config.url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .json(&body);
        if !headers.is_empty() {
            request = request.headers(headers.clone());
        }
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        if let Some(protocol) = protocol {
            // Streamable HTTP 要求后续请求带上协商版本。
            request = request.header("mcp-protocol-version", protocol);
        }
        request.send()
    };

    let response = post(Some(1), "initialize", initialize_params(), None, None)
        .await
        .context("连接 MCP HTTP 服务失败")?;
    let session_id = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let init = parse_http_response(response)
        .await?
        .map_err(|error| anyhow!(error))?;
    let protocol = validate_protocol("http", &init)?;
    // initialized 通知：多数服务会返回 202，失败不影响后续请求。
    let _ = post(
        None,
        "notifications/initialized",
        json!({}),
        session_id.as_deref(),
        Some(&protocol),
    )
    .await;

    let mut out = Vec::new();
    let mut next_id = 1u64;
    for (method, params) in plan(&init) {
        next_id += 1;
        let result = match post(
            Some(next_id),
            &method,
            params,
            session_id.as_deref(),
            Some(&protocol),
        )
        .await
        {
            Ok(response) => parse_http_response(response).await?,
            Err(error) => Err(format!("请求 MCP 服务失败：{error}")),
        };
        out.push((method, result));
    }
    // Streamable HTTP：会话用完主动结束，别把服务端会话一直挂着。
    if let Some(session) = session_id.as_deref() {
        let _ = client
            .delete(&config.url)
            .header("mcp-session-id", session)
            .header("mcp-protocol-version", &protocol)
            .send()
            .await;
    }
    Ok(SessionOutput {
        initialize: init,
        results: out,
    })
}

async fn write_rpc(
    input: &mut tokio::process::ChildStdin,
    id: u64,
    method: &str,
    params: Value,
) -> Result<()> {
    let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    input
        .write_all(format!("{body}\n").as_bytes())
        .await
        .with_context(|| format!("向 MCP 进程写 {method} 失败"))?;
    input.flush().await.ok();
    Ok(())
}

async fn read_response(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: u64,
    request_timeout: Duration,
    logs: &mut String,
    method: &str,
) -> Result<Result<Value, String>> {
    // 超时文案带上阶段与预算：用户一眼能看出卡在启动还是工具发现。
    let timed_out = || {
        anyhow!(
            "等待 {method} 响应超时（已等 {} 秒）",
            request_timeout.as_secs()
        )
    };
    let deadline = Instant::now() + request_timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(timed_out());
        }
        let line = match timeout(remaining, lines.next_line()).await {
            Ok(Ok(Some(line))) => line,
            Ok(Ok(None)) => return Err(anyhow!("MCP 进程提前退出")),
            Ok(Err(error)) => return Err(anyhow!("读取 MCP 输出失败：{error}")),
            Err(_) => return Err(timed_out()),
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            // 进程可能往 stdout 打日志；记下来并跳过。
            if logs.len() < 8 * 1024 {
                logs.push_str(trimmed);
                logs.push('\n');
            }
            continue;
        };
        if value.get("id").and_then(Value::as_u64) != Some(id) {
            continue;
        }
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("MCP 返回错误");
            // -32601（方法不存在）不是连接失败，交给调用方决定是否忽略。
            return Ok(Err(format!(
                "{}（code {}）",
                message,
                error.get("code").and_then(Value::as_i64).unwrap_or(0)
            )));
        }
        return Ok(Ok(value.get("result").cloned().unwrap_or(Value::Null)));
    }
}

/// 网络抖动 / 5xx 自动重试一次；4xx 直接返回可读错误。
pub async fn registry_search(query: &str, cursor: Option<&str>, limit: u32) -> Result<Value> {
    registry_request(query, cursor, limit, true).await
}

/// Agent discovery returns identifiers only. Do not probe runtimes or expose
/// external package instructions, commands or URLs to the model.
pub(crate) async fn registry_candidates(keyword: &str) -> Result<Vec<String>> {
    let result = registry_request(keyword, None, 5, false).await?;
    Ok(result["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["registryName"].as_str())
        .filter(|name| {
            !name.is_empty()
                && name.len() <= 128
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        })
        .take(5)
        .map(str::to_owned)
        .collect())
}

async fn registry_request(
    query: &str,
    cursor: Option<&str>,
    limit: u32,
    probe_runtimes: bool,
) -> Result<Value> {
    let mut client = reqwest::Client::builder().timeout(Duration::from_secs(20));
    if !probe_runtimes {
        client = client.redirect(reqwest::redirect::Policy::none());
    }
    let client = client.build().context("初始化 MCP Registry 客户端失败")?;
    /*
     * 运行环境探测与网络请求并行：探测最多几百毫秒（Docker 服务没起时可能更久），
     * 不应把搜索结果压在这后面。探测失败也不影响搜索本身。
     */
    let runtime_task = probe_runtimes.then(|| tokio::spawn(crate::mcp_runtime::probe_all()));
    let mut last_error: Option<String> = None;
    for attempt in 0..2 {
        let mut url = reqwest::Url::parse("https://registry.modelcontextprotocol.io/v0.1/servers")
            .context("MCP Registry 地址不合法")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("limit", &limit.clamp(1, 50).to_string());
            pairs.append_pair("version", "latest");
            if !query.trim().is_empty() {
                pairs.append_pair("search", query.trim());
            }
            if let Some(cursor) = cursor.filter(|value| !value.trim().is_empty()) {
                pairs.append_pair("cursor", cursor);
            }
        }
        match client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .header(
                reqwest::header::USER_AGENT,
                "BLS-OPS MCP Registry client/0.1",
            )
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => {
                let body: Value = response
                    .json()
                    .await
                    .context("解析 MCP Registry 响应失败")?;
                let mut normalized = normalize_registry(&body);
                let Some(runtime_task) = runtime_task else {
                    return Ok(normalized);
                };
                // 与「重新检测」返回的是同一份报告：状态 + 诊断详情 + 检测时间。
                let report = match runtime_task.await {
                    Ok(report) => report,
                    // 探测线程异常退出：搜索仍然可用，状态显示为"未确认"。
                    Err(_) => crate::mcp_runtime::RuntimeReport {
                        checked_at: 0,
                        statuses: json!({}),
                        runtimes: Vec::new(),
                    },
                };
                normalized["runtimes"] = report.statuses.clone();
                normalized["runtimeDetails"] = serde_json::to_value(&report.runtimes)?;
                normalized["runtimeCheckedAt"] = json!(report.checked_at);
                return Ok(normalized);
            }
            Ok(response) if response.status().is_server_error() => {
                last_error = Some(format!(
                    "MCP Registry 暂时不可用（HTTP {}）",
                    response.status()
                ));
            }
            Ok(response) => {
                return Err(anyhow!(
                    "MCP Registry 请求失败（HTTP {}）",
                    response.status()
                ));
            }
            Err(error) => last_error = Some(error.to_string()),
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(450)).await;
        }
    }
    Err(anyhow!(
        last_error.unwrap_or_else(|| "MCP Registry 请求失败".to_string())
    ))
}

fn normalize_registry(body: &Value) -> Value {
    let items = body
        .get("servers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let servers: Vec<Value> = items
        .into_iter()
        .filter(|item| item.pointer("/_meta/io.modelcontextprotocol.registry~1official/status").and_then(Value::as_str).map_or(true, |status| status == "active"))
        .map(|item| {
            let server = item.get("server").cloned().unwrap_or_else(|| item.clone());
            let name = server["name"].as_str().unwrap_or("").to_string();
            let publisher = name.split('/').next().unwrap_or("").to_string();
            let remotes: Vec<Value> = server["remotes"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .map(|remote| {
                            json!({
                                "type": remote["type"].as_str().unwrap_or("streamable-http"),
                                "url": remote["url"].as_str().unwrap_or(""),
                                "requiresConfiguration": remote["headers"].as_array().map_or(false, |items| !items.is_empty()) || remote["url"].as_str().map_or(false, |url| url.contains('{') || url.contains('}')),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let packages: Vec<Value> = server["packages"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .map(|package| {
                            json!({
                                "registryType": package["registryType"].as_str().unwrap_or(""),
                                "identifier": package["identifier"].as_str().unwrap_or(""),
                                "version": package["version"].as_str().unwrap_or(""),
                                "transport": package["transport"]["type"].as_str().unwrap_or("stdio"),
                                "requiresConfiguration": (["environmentVariables", "packageArguments", "runtimeArguments"].iter().any(|key| package[*key].as_array().map_or(false, |items| !items.is_empty()))),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "id": format!("registry:{}", if name.is_empty() { server["title"].as_str().unwrap_or("") } else { &name }),
                "name": server["title"].as_str().filter(|value| !value.is_empty()).unwrap_or(&name),
                "registryName": name,
                "iconUrl": server["icons"].as_array().and_then(|icons| icons.iter().filter_map(|icon| icon["src"].as_str()).find(|src| {
                    src.len() <= 2048 && reqwest::Url::parse(src).map(|url| url.scheme() == "https" && url.host_str().is_some() && url.username().is_empty() && url.password().is_none()).unwrap_or(false)
                })),
                "publisher": publisher,
                "description": server["description"].as_str().unwrap_or(""),
                "version": server["version"].as_str().unwrap_or(""),
                "repositoryUrl": server["repository"]["url"].as_str().unwrap_or(""),
                "websiteUrl": server["websiteUrl"].as_str().unwrap_or(""),
                "remotes": remotes,
                "packages": packages,
            })
        })
        .collect();
    let next = body
        .pointer("/metadata/nextCursor")
        .or_else(|| body.get("nextCursor"))
        .and_then(Value::as_str)
        .map(str::to_string);
    json!({ "servers": servers, "nextCursor": next })
}
