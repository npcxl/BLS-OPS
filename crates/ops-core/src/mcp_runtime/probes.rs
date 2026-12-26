use super::*;

pub(super) fn clip(text: String) -> String {
    if text.len() <= OUTPUT_LIMIT {
        return text;
    }
    text.chars().take(OUTPUT_LIMIT).collect()
}

pub(super) fn label_for(id: &str) -> &'static str {
    match id {
        "uv" => "uv",
        "uvx" => "uvx",
        "node" => "Node.js",
        "npx" => "npx",
        "docker" => "Docker",
        _ => "运行环境",
    }
}

pub(super) fn permission_denied(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("permission denied")
        || lower.contains("access is denied")
        || lower.contains("拒绝访问")
        || lower.contains("没有执行权限")
        || lower.contains("eacces")
}

/// 日志里是否出现"Docker 服务未启动"的特征（MCP 启动失败提示复用同一套判断）。
pub fn logs_daemon_unreachable(text: &str) -> bool {
    daemon_unreachable(text)
}

pub(super) fn daemon_unreachable(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("cannot connect to the docker daemon")
        || lower.contains("is the docker daemon running")
        || lower.contains("error during connect")
        || lower.contains("docker_engine")
        || lower.contains("daemon is not running")
        || lower.contains("failed to connect to the docker")
        || lower.contains("connect: no such file or directory")
}

/// 探测一个已知运行时（uv / uvx / node / npx / docker）。
pub async fn probe_runtime(resolver: &Resolver, id: &str) -> RuntimeProbe {
    probe_runtime_with(resolver, id, VERSION_TIMEOUT).await
}

pub(super) async fn probe_runtime_with(
    resolver: &Resolver,
    id: &str,
    budget: Duration,
) -> RuntimeProbe {
    let started = Instant::now();
    let label = label_for(id);
    let Some(program) = resolver.resolve(id) else {
        let mut probe = RuntimeProbe {
            id: id.to_string(),
            label: label.to_string(),
            status: status::MISSING.to_string(),
            path: None,
            version: None,
            source: None,
            message: format!("未安装 {label}"),
            detail: Some(format!("查找范围：{}", resolver.summary())),
            duration_ms: started.elapsed().as_millis() as u64,
        };
        // 单独说明 uv / uvx 的关系：只装了一个不算"全都装好"。
        if id == "uvx" {
            if let Some(uv) = resolver.resolve("uv") {
                probe.message = "未找到 uvx，但已安装 uv".to_string();
                probe.detail = Some(format!(
                    "uv 位于 {}；将用 `uv tool run` 代替 uvx。{}",
                    mask_path(&uv.path.to_string_lossy()),
                    resolver.summary()
                ));
            }
        } else if id == "npx" {
            if let Some(node) = resolver.resolve("node") {
                probe.message = "未找到 npx，但已安装 Node.js".to_string();
                probe.detail = Some(format!(
                    "node 位于 {}；npm/npx 通常与 Node.js 一起安装，请检查安装是否完整。{}",
                    mask_path(&node.path.to_string_lossy()),
                    resolver.summary()
                ));
            }
        }
        return probe;
    };

    if id == "docker" {
        return probe_docker(program, started).await;
    }

    match run(&program, &["--version".to_string()], budget).await {
        Ok(output) if !output.timed_out && output.code == Some(0) => {
            let version = output.first_line();
            let mut detail = format!(
                "检测方式：{} --version；来源：{}；路径：{}",
                label,
                program.source.as_str(),
                mask_path(&program.path.to_string_lossy())
            );
            let mut message = match &version {
                Some(version) => format!("已安装 {label}（{version}）"),
                None => format!("已安装 {label}"),
            };
            if !program.prefix.is_empty() {
                message = format!("{message}，将用 `uv tool run` 代替 uvx");
                detail.push_str("；uvx 缺失，使用 uv tool run 回退");
            }
            if id == "uvx" && is_name(&base_name(&program.path), "uv") {
                detail.push_str("；未找到独立的 uvx");
            }
            RuntimeProbe {
                id: id.to_string(),
                label: label.to_string(),
                status: status::READY.to_string(),
                path: Some(mask_path(&program.path.to_string_lossy())),
                version,
                source: Some(program.source.as_str().to_string()),
                message,
                detail: Some(detail),
                duration_ms: started.elapsed().as_millis() as u64,
            }
        }
        Ok(output) if output.timed_out => RuntimeProbe {
            id: id.to_string(),
            label: label.to_string(),
            status: status::UNKNOWN.to_string(),
            path: Some(mask_path(&program.path.to_string_lossy())),
            version: None,
            source: Some(program.source.as_str().to_string()),
            message: format!("{label} 检测超时，无法确认状态"),
            detail: Some(format!(
                "路径：{}；`{label} --version` 在 {:.1} 秒内没有结束",
                mask_path(&program.path.to_string_lossy()),
                budget.as_secs_f32()
            )),
            duration_ms: started.elapsed().as_millis() as u64,
        },
        Ok(output) => {
            let text = output.combined();
            let denied = permission_denied(&text);
            RuntimeProbe {
                id: id.to_string(),
                label: label.to_string(),
                status: status::UNAVAILABLE.to_string(),
                path: Some(mask_path(&program.path.to_string_lossy())),
                version: None,
                source: Some(program.source.as_str().to_string()),
                message: if denied {
                    format!("找到 {label}，但没有执行权限")
                } else {
                    format!("找到 {label}，但它无法运行")
                },
                detail: Some(format!(
                    "路径：{}；退出码：{}；输出：{}",
                    mask_path(&program.path.to_string_lossy()),
                    output
                        .code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "未知".to_string()),
                    excerpt(&text)
                )),
                duration_ms: started.elapsed().as_millis() as u64,
            }
        }
        Err(error) => RuntimeProbe {
            id: id.to_string(),
            label: label.to_string(),
            status: status::UNAVAILABLE.to_string(),
            path: Some(mask_path(&program.path.to_string_lossy())),
            version: None,
            source: Some(program.source.as_str().to_string()),
            message: if error.kind() == std::io::ErrorKind::PermissionDenied {
                format!("找到 {label}，但没有执行权限")
            } else {
                format!("找到 {label}，但无法启动")
            },
            detail: Some(format!(
                "路径：{}；错误：{error}",
                mask_path(&program.path.to_string_lossy())
            )),
            duration_ms: started.elapsed().as_millis() as u64,
        },
    }
}

pub(super) async fn probe_docker(program: ResolvedProgram, started: Instant) -> RuntimeProbe {
    let path_text = mask_path(&program.path.to_string_lossy());
    let cli = run(&program, &["--version".to_string()], VERSION_TIMEOUT).await;
    match &cli {
        Ok(output) if !output.timed_out && output.code == Some(0) => {}
        Ok(output) if output.timed_out => {
            return RuntimeProbe {
                id: "docker".to_string(),
                label: "Docker".to_string(),
                status: status::UNKNOWN.to_string(),
                path: Some(path_text.clone()),
                version: None,
                source: Some(program.source.as_str().to_string()),
                message: "Docker 检测超时，无法确认状态".to_string(),
                detail: Some(format!(
                    "`docker --version` 在 {} 秒内没有结束",
                    VERSION_TIMEOUT.as_secs()
                )),
                duration_ms: started.elapsed().as_millis() as u64,
            };
        }
        Ok(output) => {
            let text = output.combined();
            return RuntimeProbe {
                id: "docker".to_string(),
                label: "Docker".to_string(),
                status: status::UNAVAILABLE.to_string(),
                path: Some(path_text.clone()),
                version: None,
                source: Some(program.source.as_str().to_string()),
                message: if permission_denied(&text) {
                    "找到 Docker，但没有执行权限".to_string()
                } else {
                    "找到 Docker，但它无法运行".to_string()
                },
                detail: Some(format!(
                    "`docker --version` 退出码 {}；输出：{}",
                    output
                        .code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "未知".to_string()),
                    excerpt(&text)
                )),
                duration_ms: started.elapsed().as_millis() as u64,
            };
        }
        Err(error) => {
            return RuntimeProbe {
                id: "docker".to_string(),
                label: "Docker".to_string(),
                status: status::UNAVAILABLE.to_string(),
                path: Some(path_text.clone()),
                version: None,
                source: Some(program.source.as_str().to_string()),
                message: "找到 Docker，但无法启动".to_string(),
                detail: Some(format!("{error}")),
                duration_ms: started.elapsed().as_millis() as u64,
            };
        }
    }

    let cli_version = cli.ok().and_then(|output| output.first_line());
    match run(
        &program,
        &[
            "info".to_string(),
            "--format".to_string(),
            "{{.ServerVersion}}".to_string(),
        ],
        DOCKER_INFO_TIMEOUT,
    )
    .await
    {
        Ok(output) if !output.timed_out && output.code == Some(0) => {
            let server = output.first_line();
            RuntimeProbe {
                id: "docker".to_string(),
                label: "Docker".to_string(),
                status: status::READY.to_string(),
                path: Some(path_text.clone()),
                version: server.clone().or(cli_version.clone()),
                source: Some(program.source.as_str().to_string()),
                message: match &server {
                    Some(version) => format!("Docker 已就绪（服务 {version}）"),
                    None => "Docker 已就绪".to_string(),
                },
                detail: Some(format!(
                    "CLI：{}；服务：{}；路径：{path_text}；来源：{}",
                    cli_version.as_deref().unwrap_or("未知"),
                    server.as_deref().unwrap_or("未知"),
                    program.source.as_str()
                )),
                duration_ms: started.elapsed().as_millis() as u64,
            }
        }
        Ok(output) if output.timed_out => RuntimeProbe {
            id: "docker".to_string(),
            label: "Docker".to_string(),
            status: status::UNKNOWN.to_string(),
            path: Some(path_text.clone()),
            version: cli_version,
            source: Some(program.source.as_str().to_string()),
            message: "Docker 服务状态检测超时，无法确认".to_string(),
            detail: Some(format!(
                "`docker info` 在 {} 秒内没有返回；CLI 路径：{path_text}",
                DOCKER_INFO_TIMEOUT.as_secs()
            )),
            duration_ms: started.elapsed().as_millis() as u64,
        },
        Ok(output) => {
            let text = output.combined();
            let stopped = daemon_unreachable(&text);
            let denied = permission_denied(&text);
            RuntimeProbe {
                id: "docker".to_string(),
                label: "Docker".to_string(),
                status: if stopped {
                    status::NOT_RUNNING.to_string()
                } else {
                    status::UNAVAILABLE.to_string()
                },
                path: Some(path_text.clone()),
                version: cli_version,
                source: Some(program.source.as_str().to_string()),
                message: if stopped {
                    "Docker 已安装，但服务尚未启动".to_string()
                } else if denied {
                    "Docker 服务在运行，但当前用户没有访问权限".to_string()
                } else {
                    "Docker 已安装，但服务不可用".to_string()
                },
                detail: Some(format!(
                    "`docker info` 退出码 {}；输出：{}",
                    output
                        .code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "未知".to_string()),
                    excerpt(&text)
                )),
                duration_ms: started.elapsed().as_millis() as u64,
            }
        }
        Err(error) => RuntimeProbe {
            id: "docker".to_string(),
            label: "Docker".to_string(),
            status: status::UNAVAILABLE.to_string(),
            path: Some(path_text),
            version: cli_version,
            source: Some(program.source.as_str().to_string()),
            message: "Docker 已安装，但服务不可用".to_string(),
            detail: Some(format!("`docker info` 启动失败：{error}")),
            duration_ms: started.elapsed().as_millis() as u64,
        },
    }
}

/// 并行探测所有运行环境。每次调用都重新读 PATH / 注册表，所以装完环境后
/// "重新检测"就能看到最新结果，不需要重启应用。
pub async fn probe_all() -> RuntimeReport {
    let resolver = Resolver::system();
    let (uv, uvx, node, npx, docker) = tokio::join!(
        probe_runtime(&resolver, "uv"),
        probe_runtime(&resolver, "uvx"),
        probe_runtime(&resolver, "node"),
        probe_runtime(&resolver, "npx"),
        probe_runtime(&resolver, "docker"),
    );
    let runtimes = vec![uv, uvx, node, npx, docker];
    let mut statuses = Map::new();
    for probe in &runtimes {
        statuses.insert(probe.id.clone(), Value::String(probe.status.clone()));
    }
    RuntimeReport {
        checked_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_secs())
            .unwrap_or(0),
        statuses: Value::Object(statuses),
        runtimes,
    }
}

/// 探测用户自定义的命令（可能是绝对路径，也可能是裸命令名）。
///
/// 只对已知的运行时执行 `--version`：未知程序不在这里启动，避免"检测"变成
/// 启动用户没有授权的服务。
pub async fn probe_command(command: &str) -> CommandProbe {
    let started = Instant::now();
    let resolver = Resolver::system();
    let probe = |status: &str,
                 path: Option<String>,
                 version: Option<String>,
                 message: String,
                 detail: String,
                 elapsed: u64| CommandProbe {
        command: command.to_string(),
        resolved: path.is_some(),
        status: status.to_string(),
        path,
        version,
        message,
        detail: Some(detail),
        duration_ms: elapsed,
    };

    let Some(program) = resolver.resolve(command) else {
        return probe(
            status::MISSING,
            None,
            None,
            format!("找不到可执行文件：{command}"),
            format!("查找范围：{}", resolver.summary()),
            started.elapsed().as_millis() as u64,
        );
    };
    let path_text = mask_path(&program.path.to_string_lossy());
    let base = base_name(&program.path);
    let known = [
        "uv", "uvx", "node", "npx", "npm", "pnpm", "yarn", "bun", "docker", "python", "python3",
        "py",
    ];
    if !known.iter().any(|name| base.starts_with(name)) {
        return probe(
            status::READY,
            Some(path_text.clone()),
            None,
            format!("已找到可执行文件：{command}"),
            format!("路径：{path_text}；未执行版本探测（避免启动未知程序）"),
            started.elapsed().as_millis() as u64,
        );
    }
    match run(&program, &["--version".to_string()], VERSION_TIMEOUT).await {
        Ok(output) if !output.timed_out && output.code == Some(0) => probe(
            status::READY,
            Some(path_text.clone()),
            output.first_line(),
            format!("已找到并确认可运行：{command}"),
            format!("路径：{path_text}；退出码 0"),
            started.elapsed().as_millis() as u64,
        ),
        Ok(output) if output.timed_out => probe(
            status::UNKNOWN,
            Some(path_text.clone()),
            None,
            format!("{command} 检测超时，无法确认状态"),
            format!(
                "路径：{path_text}；`--version` 在 {} 秒内没有结束",
                VERSION_TIMEOUT.as_secs()
            ),
            started.elapsed().as_millis() as u64,
        ),
        Ok(output) => {
            let text = output.combined();
            probe(
                status::UNAVAILABLE,
                Some(path_text.clone()),
                None,
                if permission_denied(&text) {
                    format!("找到 {command}，但没有执行权限")
                } else {
                    format!("找到 {command}，但它无法运行")
                },
                format!(
                    "路径：{path_text}；退出码：{}；输出：{}",
                    output
                        .code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "未知".to_string()),
                    excerpt(&text)
                ),
                started.elapsed().as_millis() as u64,
            )
        }
        Err(error) => probe(
            status::UNAVAILABLE,
            Some(path_text.clone()),
            None,
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                format!("找到 {command}，但没有执行权限")
            } else {
                format!("找到 {command}，但无法启动")
            },
            format!("路径：{path_text}；错误：{error}"),
            started.elapsed().as_millis() as u64,
        ),
    }
}

/// 诊断里展示路径时脱敏：家目录 → `~`，用户名 → `<user>`。
pub fn mask_path(raw: &str) -> String {
    let mut out = raw.to_string();
    if let Some(home) = dirs::home_dir() {
        let home = home.to_string_lossy().to_string();
        if home.len() > 3 {
            out = out.replace(&home, "~");
            let home = home.replace('/', "\\");
            out = out.replace(&home, "~");
        }
    }
    for key in ["USERNAME", "USER"] {
        if let Ok(name) = std::env::var(key) {
            if name.len() >= 3 {
                out = out
                    .replace(&format!("Users\\{name}"), "Users\\<user>")
                    .replace(&format!("Users/{name}"), "Users/<user>")
                    .replace(&format!("/home/{name}"), "/home/<user>");
            }
        }
    }
    out
}

pub(super) fn excerpt(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "（无输出）".to_string();
    }
    trimmed
        .lines()
        .take(3)
        .collect::<Vec<_>>()
        .join(" / ")
        .chars()
        .take(300)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bls-mcp-runtime-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 写一个能跑的假程序，返回路径。Windows 用 `.cmd`，其它平台用带执行位的脚本。
    fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        #[cfg(windows)]
        {
            let path = dir.join(format!("{name}.cmd"));
            let text = format!("@echo off\r\n{body}\r\n");
            std::fs::write(&path, text).unwrap();
            path
        }
        #[cfg(not(windows))]
        {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            path
        }
    }

    /// Windows 文件系统不区分大小写，`uvx.CMD` 与 `uvx.cmd` 是同一个文件。
    #[track_caller]
    fn assert_same_path(left: &Path, right: &Path) {
        #[cfg(windows)]
        assert!(
            left.to_string_lossy()
                .eq_ignore_ascii_case(&right.to_string_lossy()),
            "{} != {}",
            left.display(),
            right.display()
        );
        #[cfg(not(windows))]
        assert_eq!(left, right);
    }

    fn search_dirs(list: &[(&Path, Source)]) -> Vec<SearchDir> {
        list.iter()
            .map(|(path, source)| SearchDir {
                path: path.to_path_buf(),
                source: *source,
            })
            .collect()
    }

    #[test]
    fn path_lists_keep_source_and_drop_empty_entries() {
        let separator = if cfg!(windows) { ";" } else { ":" };
        let raw = format!("{sep}a{sep}{sep}b{sep}", sep = separator);
        let dirs = split_path_list(&raw, Source::UserPath);
        assert_eq!(dirs.len(), 2);
        assert!(dirs.iter().all(|dir| dir.source == Source::UserPath));
    }

    #[test]
    fn uvx_can_be_found_outside_the_process_path() {
        let bin = temp_dir("uvx-outside-path");
        let uvx = write_script(&bin, "uvx", "echo uvx 0.13.10");
        let empty = temp_dir("empty");
        let resolver = Resolver::from_dirs(search_dirs(&[
            (&empty, Source::ProcessPath),
            (&bin, Source::UserPath),
        ]));
        let found = resolver.resolve("uvx").expect("uvx should be found");
        assert_same_path(&found.path, &uvx);
        assert_eq!(found.source, Source::UserPath);
        #[cfg(windows)]
        assert!(found.via_cmd);
    }

    #[cfg(windows)]
    #[test]
    fn resolves_dot_cmd_shim_and_uses_executable_path() {
        let bin = temp_dir("npx-shim");
        let npx = write_script(&bin, "npx", "echo 10.9.0");
        let _ = std::fs::write(bin.join("npx"), "").unwrap();
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
        let found = resolver.resolve("npx").expect("npx.cmd should be found");
        assert_same_path(&found.path, &npx);
        assert!(found.via_cmd);
        // `.cmd` 必须经 cmd.exe：程序名是 cmd，真正的路径在命令行里，且被引号包住。
        let command = launch_command(&found, &["--version".to_string()]);
        assert_eq!(command.as_std().get_program(), "cmd");
        let line = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(line
            .to_lowercase()
            .contains(&npx.to_string_lossy().to_lowercase()));
        assert!(line.contains("--version"));
    }

    #[test]
    fn paths_with_spaces_are_resolved_and_quoted() {
        let bin = temp_dir("uv env with space").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let uvx = write_script(&bin, "uvx", "echo uvx 0.13.10");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::CommonDir)]));
        let found = resolver.resolve("uvx").expect("uvx under spaced path");
        assert_same_path(&found.path, &uvx);
        #[cfg(windows)]
        {
            let line = windows_command_line(&found.path, &["--version".to_string()]);
            assert!(line.starts_with('"'));
            assert!(line.contains("uv env with space"));
        }
    }

    #[tokio::test]
    async fn probe_ready_reports_version_and_path() {
        let bin = temp_dir("probe-ready");
        write_script(&bin, "uvx", "echo uvx 0.13.10");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::UserPath)]));
        let probe = probe_runtime(&resolver, "uvx").await;
        assert_eq!(probe.status, status::READY);
        assert_eq!(probe.version.as_deref(), Some("uvx 0.13.10"));
        assert!(probe.path.unwrap().contains("uvx"));
    }

    #[tokio::test]
    async fn probe_missing_is_not_unavailable() {
        let empty = temp_dir("probe-missing");
        let resolver = Resolver::from_dirs(search_dirs(&[(&empty, Source::ProcessPath)]));
        let probe = probe_runtime(&resolver, "uvx").await;
        assert_eq!(probe.status, status::MISSING);
        assert!(probe.detail.unwrap().contains("查找范围"));
    }

    #[tokio::test]
    async fn probe_nonzero_exit_is_unavailable() {
        let bin = temp_dir("probe-nonzero");
        write_script(&bin, "uvx", "exit 3");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
        let probe = probe_runtime(&resolver, "uvx").await;
        assert_eq!(probe.status, status::UNAVAILABLE);
        assert!(probe.message.contains("无法运行"));
        assert!(probe.detail.unwrap().contains("退出码"));
    }

    #[tokio::test]
    async fn probe_timeout_is_unknown_not_missing() {
        let bin = temp_dir("probe-timeout");
        #[cfg(windows)]
        write_script(&bin, "uvx", "ping -n 4 127.0.0.1 >nul 2>nul");
        #[cfg(not(windows))]
        write_script(&bin, "uvx", "sleep 3");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
        // 200ms 预算，避免等真实超时；状态必须是"未确认"，不能是"未安装"。
        let probe = probe_runtime_with(&resolver, "uvx", Duration::from_millis(200)).await;
        assert_eq!(probe.status, status::UNKNOWN);
        assert!(probe.message.contains("超时"));
    }

    #[tokio::test]
    async fn docker_cli_without_daemon_is_not_running() {
        let bin = temp_dir("docker-stopped");
        write_script(
            &bin,
            "docker",
            r#"if "%1"=="--version" (echo Docker version 27.0.0 & exit /b 0)
echo error during connect: This error may indicate that the docker daemon is not running. 1>&2
exit /b 1"#,
        );
        #[cfg(not(windows))]
        write_script(
            &bin,
            "docker",
            r#"if [ "$1" = "--version" ]; then echo "Docker version 27.0.0"; exit 0; fi
echo "error during connect: This error may indicate that the docker daemon is not running." >&2
exit 1"#,
        );
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
        let probe = probe_runtime(&resolver, "docker").await;
        assert_eq!(probe.status, status::NOT_RUNNING);
        assert!(probe.message.contains("服务尚未启动"));
    }

    #[tokio::test]
    async fn custom_absolute_path_is_respected() {
        let bin = temp_dir("custom-absolute");
        let script = write_script(&bin, "my-mcp", "echo custom");
        let resolver = Resolver::from_dirs(search_dirs(&[(
            &temp_dir("custom-unused"),
            Source::ProcessPath,
        )]));
        let found = resolver
            .resolve(&script.to_string_lossy())
            .expect("absolute path must resolve");
        assert_same_path(&found.path, &script);
        assert_eq!(found.source, Source::Custom);
    }

    #[test]
    fn quoted_absolute_path_is_accepted() {
        let bin = temp_dir("quoted-path");
        let script = write_script(&bin, "uvx", "echo uvx 0.13.10");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
        let quoted = format!("\"{}\"", script.to_string_lossy());
        let found = resolver.resolve(&quoted).expect("quoted absolute path");
        assert_same_path(&found.path, &script);
        assert_eq!(found.source, Source::Custom);
    }

    #[test]
    fn absolute_path_without_extension_gets_pathext() {
        #[cfg(windows)]
        {
            let bin = temp_dir("no-ext");
            let exe = write_script(&bin, "uvx", "echo uvx 0.13.10");
            let raw = bin.join("uvx");
            let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
            let found = resolver
                .resolve(&raw.to_string_lossy())
                .expect("should complete with PATHEXT");
            assert_same_path(&found.path, &exe);
        }
    }

    #[tokio::test]
    async fn uvx_falls_back_to_uv_tool_run() {
        let bin = temp_dir("uv-fallback");
        let uv = write_script(&bin, "uv", "echo uv 0.13.10");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::UserPath)]));
        let found = resolver.resolve("uvx").expect("uvx falls back to uv");
        assert_same_path(&found.path, &uv);
        assert_eq!(found.prefix, vec!["tool".to_string(), "run".to_string()]);
        let args = found.arguments(&["demo-mcp".to_string()]);
        assert_eq!(args, vec!["tool", "run", "demo-mcp"]);
        let probe = probe_runtime(&resolver, "uvx").await;
        assert_eq!(probe.status, status::READY);
        assert!(probe.message.contains("uv tool run"));
    }

    #[tokio::test]
    async fn custom_command_probe_reports_missing_and_ready() {
        let bin = temp_dir("custom-probe");
        let script = write_script(&bin, "uvx", "echo uvx 0.13.10");
        let missing = probe_command("definitely-not-a-real-binary-xyz").await;
        assert_eq!(missing.status, status::MISSING);
        assert!(!missing.resolved);
        let ready = probe_command(&script.to_string_lossy()).await;
        assert_eq!(ready.status, status::READY);
        assert!(ready.resolved);
        assert_eq!(ready.version.as_deref(), Some("uvx 0.13.10"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn existing_but_not_executable_is_unavailable() {
        use std::os::unix::fs::PermissionsExt;
        let bin = temp_dir("no-exec-permission");
        let path = bin.join("uvx");
        std::fs::write(&path, "#!/bin/sh\necho uvx 0.13.10\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::ProcessPath)]));
        let probe = probe_runtime(&resolver, "uvx").await;
        assert_eq!(probe.status, status::UNAVAILABLE);
        assert!(probe.message.contains("权限"));
    }

    #[test]
    fn mask_path_hides_home_and_user_name() {
        let home = dirs::home_dir().unwrap().to_string_lossy().to_string();
        let masked = mask_path(&format!("{home}/.local/bin/uvx"));
        assert!(!masked.contains(&home));
        assert!(masked.starts_with('~'));
    }

    /// 复现线上故障：进程 PATH 里没有 `~/.local/bin`，但用户级 PATH 有。
    #[test]
    fn user_level_path_is_used_when_process_path_misses_it() {
        let Some(home) = dirs::home_dir() else {
            return;
        };
        let uvx =
            home.join(".local")
                .join("bin")
                .join(if cfg!(windows) { "uvx.exe" } else { "uvx" });
        if !uvx.is_file() {
            // 本机没装 uv（CI）时跳过，不把测试变成环境依赖。
            return;
        }
        let process_only = std::env::var_os("PATH")
            .map(|raw| split_path_list(&raw.to_string_lossy(), Source::ProcessPath))
            .map(Resolver::from_dirs)
            .unwrap_or_else(|| Resolver::from_dirs(Vec::new()));
        if process_only.resolve("uvx").is_some() {
            // 当前进程 PATH 已经包含它，说明不是这条回归的场景。
            return;
        }
        let found = Resolver::system()
            .resolve("uvx")
            .expect("用户级 PATH 里的 uvx 必须能找到");
        assert_same_path(&found.path, &uvx);
        assert_eq!(found.source, Source::UserPath);
    }

    /// 装完运行环境后不需要重启应用：重新解析就能看到新文件。
    #[test]
    fn newly_installed_binary_is_visible_without_restart() {
        let bin = temp_dir("late-install");
        let resolver = Resolver::from_dirs(search_dirs(&[(&bin, Source::UserPath)]));
        assert!(resolver.resolve("uvx").is_none());
        write_script(&bin, "uvx", "echo uvx 0.13.10");
        assert!(resolver.resolve("uvx").is_some());
    }

    #[tokio::test]
    #[ignore]
    async fn diagnostic_report() {
        let report = probe_all().await;
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }

    #[test]
    fn child_path_contains_search_dirs() {
        let resolver = Resolver::system();
        let path = resolver.search_path();
        assert!(!path.is_empty());
        #[cfg(windows)]
        assert!(path.to_string_lossy().contains(';'));
    }
}
