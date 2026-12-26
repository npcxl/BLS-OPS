use super::*;

pub(super) fn collect_ports(candidates: &[ServiceCandidate]) -> Vec<PortGuess> {
    let mut out: Vec<PortGuess> = Vec::new();
    for candidate in candidates {
        for mapping in &candidate.ports {
            if out.iter().any(|guess| guess.port == mapping.host_port) {
                continue;
            }
            out.push(PortGuess {
                port: mapping.host_port,
                protocol: "tcp".to_string(),
                evidence: format!("来自服务候选 {}（请确认）", candidate.name),
            });
        }
    }
    out
}

pub(super) fn collect_env_keys(
    view: &View<'_>,
    candidates: &[ServiceCandidate],
) -> Vec<EnvKeyGuess> {
    let mut out: Vec<EnvKeyGuess> = Vec::new();
    let mut push = |key: &str, evidence: String| {
        if key.is_empty() || out.iter().any(|guess| guess.key == key) {
            return;
        }
        out.push(EnvKeyGuess {
            key: key.to_string(),
            required: false,
            secret_like: secret_like_key(key),
            evidence,
        });
    };

    // 1) `.env` 文件里的键名（只有名字，值不读）。
    for (path, text) in &view.texts {
        let lower = basename(path).to_ascii_lowercase();
        if !(lower == ".env" || lower.starts_with(".env")) {
            continue;
        }
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, _)) = line.split_once('=') {
                let key = key.trim().trim_start_matches("export ").trim();
                if is_env_key(key) {
                    push(key, path.clone());
                }
            }
        }
    }

    // 2) compose / 配置里的 `${VAR}`。
    for (path, text) in &view.texts {
        let mut rest = text.as_str();
        while let Some(position) = rest.find("${") {
            rest = &rest[position + 2..];
            let end = rest.find('}').unwrap_or(rest.len());
            let key = &rest[..end];
            if is_env_key(key) {
                push(key, path.clone());
            }
        }
    }

    // 3) 候选自身的 env_keys。
    for candidate in candidates {
        for key in &candidate.env_keys {
            if is_env_key(key) {
                push(key, format!("docker-compose（{}）", candidate.name));
            }
        }
    }

    out.truncate(64);
    out
}

pub(super) fn is_env_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

pub(super) fn detect_dependencies(view: &View<'_>) -> Vec<DependencyGuess> {
    let mut out: Vec<DependencyGuess> = Vec::new();
    let mut push = |name: &str, kind: DependencyKind, evidence: String| {
        if out.iter().any(|guess| guess.name == name) {
            return;
        }
        out.push(DependencyGuess {
            name: name.to_string(),
            kind,
            evidence,
        });
    };

    for entry in view.entries {
        let lower = entry.lower_path();
        let name = entry.lower_name();
        if !name.starts_with(".env") && !lower.contains(".env") {
            continue;
        }
        let Some(text) = view.text(&entry.path) else {
            continue;
        };
        for (needle, dependency, kind) in [
            ("postgres", "postgresql", DependencyKind::Database),
            ("mysql", "mysql", DependencyKind::Database),
            ("mongodb", "mongodb", DependencyKind::Database),
            ("redis", "redis", DependencyKind::Cache),
            ("rabbitmq", "rabbitmq", DependencyKind::Queue),
            ("kafka", "kafka", DependencyKind::Queue),
            ("elasticsearch", "elasticsearch", DependencyKind::Search),
            ("s3", "object-storage", DependencyKind::ObjectStorage),
            ("smtp", "smtp", DependencyKind::Mail),
        ] {
            if text.to_ascii_lowercase().contains(needle) {
                push(dependency, kind, entry.path.clone());
            }
        }
    }

    for (path, text) in &view.texts {
        let lower = basename(path).to_ascii_lowercase();
        if !lower.starts_with("docker-compose") && !lower.starts_with("compose") {
            continue;
        }
        let parsed = parse_compose(text);
        for service in &parsed.services {
            if let Some((description, _)) = service.external_kind {
                let kind = match description {
                    "database" => DependencyKind::Database,
                    "cache" => DependencyKind::Cache,
                    "message broker" => DependencyKind::Queue,
                    _ => DependencyKind::Other,
                };
                push(&service.name, kind, path.clone());
            }
        }
    }

    out
}

// -- 检查项 -----------------------------------------------------------------

pub(super) fn build_checks(
    view: &View<'_>,
    services: &[ServiceCandidate],
    truncated: bool,
    scan_truncated: bool,
) -> Vec<InspectionCheck> {
    let mut checks = Vec::new();

    let low_confidence: Vec<&ServiceCandidate> = services
        .iter()
        .filter(|service| service.confidence < 70)
        .collect();
    checks.push(InspectionCheck {
        id: CHECK_RUNTIME.to_string(),
        label: "Runtime recognised".to_string(),
        state: if low_confidence.len() == services.len() && !services.is_empty() {
            CheckState::Unknown
        } else if low_confidence.is_empty() {
            CheckState::Ready
        } else {
            CheckState::Unknown
        },
        detail: if low_confidence.is_empty() {
            format!(
                "{} runtime candidate(s) with clear evidence.",
                services.len()
            )
        } else {
            format!(
                "{} of {} runtime candidate(s) need confirmation: {}",
                low_confidence.len(),
                services.len(),
                low_confidence
                    .iter()
                    .map(|service| service.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        },
    });

    let has_entry = services.iter().any(|service| match &service.runtime {
        ServiceRuntime::DockerCompose { .. } => true,
        ServiceRuntime::External { .. } => true,
        ServiceRuntime::StaticNginx { .. } => true,
        ServiceRuntime::SystemdUnit { .. } => true,
        ServiceRuntime::DockerImage { .. } => true,
        ServiceRuntime::NativeProcess { entry, .. } => !entry.trim().is_empty(),
    });
    checks.push(InspectionCheck {
        id: CHECK_ENTRY.to_string(),
        label: "Entry point located".to_string(),
        state: if has_entry {
            CheckState::Ready
        } else {
            CheckState::Unknown
        },
        detail: if has_entry {
            "Every candidate carries a typed entry point.".to_string()
        } else {
            "No entry point was found; confirm it manually before deploying.".to_string()
        },
    });

    let ports: BTreeSet<u16> = services
        .iter()
        .flat_map(|service| service.ports.iter().map(|mapping| mapping.host_port))
        .collect();
    checks.push(InspectionCheck {
        id: CHECK_PORT.to_string(),
        label: "Ports identified".to_string(),
        state: if ports.is_empty() {
            CheckState::Unknown
        } else {
            CheckState::Ready
        },
        detail: if ports.is_empty() {
            "No port was declared; nothing will be published until you set one.".to_string()
        } else {
            format!(
                "Declared ports: {}",
                ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        },
    });

    let env_keys = collect_env_keys(view, services);
    let secret_like = env_keys.iter().filter(|guess| guess.secret_like).count();
    checks.push(InspectionCheck {
        id: CHECK_ENV.to_string(),
        label: "Environment keys".to_string(),
        state: if env_keys.is_empty() {
            CheckState::Unknown
        } else {
            CheckState::Ready
        },
        detail: if env_keys.is_empty() {
            "No environment key was found (values are never read).".to_string()
        } else {
            format!(
                "{} key name(s) discovered, {} of them look secret-like.",
                env_keys.len(),
                secret_like
            )
        },
    });

    checks.push(InspectionCheck {
        id: CHECK_SECRETS.to_string(),
        label: "Sensitive content".to_string(),
        state: if scan_truncated {
            CheckState::Unknown
        } else {
            CheckState::Ready
        },
        detail: if scan_truncated {
            "The secret scan hit its budget and stopped early; treat the result as partial."
                .to_string()
        } else {
            "Secret scan covered the text files inside the artifact.".to_string()
        },
    });

    checks.push(InspectionCheck {
        id: CHECK_COVERAGE.to_string(),
        label: "Inventory coverage".to_string(),
        state: if truncated {
            CheckState::Unknown
        } else {
            CheckState::Ready
        },
        detail: if truncated {
            "The inventory was truncated by a limit; some files were never inspected.".to_string()
        } else {
            format!("{} entr(ies) inspected in full.", view.entries.len())
        },
    });

    checks
}

pub(super) fn open_questions(
    view: &View<'_>,
    services: &[ServiceCandidate],
    artifact_kind: ArtifactKind,
) -> Vec<String> {
    let mut questions = Vec::new();
    if services
        .iter()
        .any(|service| matches!(service.runtime, ServiceRuntime::StaticNginx { .. }))
    {
        questions.push(
            "Confirm the absolute nginx site root under the environment deploy root.".to_string(),
        );
    }
    if services.iter().any(|service| {
        matches!(service.runtime, ServiceRuntime::NativeProcess { .. })
            && matches!(
                service.service_kind,
                ServiceKind::NodeProcess | ServiceKind::PythonVenv
            )
    }) {
        questions.push(
            "Confirm the entry script / module and the process manager (systemd unit name)."
                .to_string(),
        );
    }
    if services
        .iter()
        .any(|service| matches!(service.service_kind, ServiceKind::DockerImage))
        && artifact_kind == ArtifactKind::Dockerfile
    {
        questions.push(
            "Confirm the image name and tag: the image is built in a later stage, never during import."
                .to_string(),
        );
    }
    if services
        .iter()
        .any(|service| matches!(service.service_kind, ServiceKind::ExternalManaged))
    {
        questions.push(
            "Externally managed dependencies are declared and health-checked only; they are never deployed by this tool."
                .to_string(),
        );
    }
    if view.entries.is_empty() {
        questions.push("The artifact contains no file at all.".to_string());
    }
    questions
}

// -- 命名 -------------------------------------------------------------------

/// 服务名 / 站点名 / 容器名的安全化：只留小写字母数字与 `-`。
pub fn sanitize_name(value: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    let trimmed = if trimmed.len() > 48 {
        &trimmed[..48]
    } else {
        trimmed.as_str()
    };
    let trimmed = trimmed.trim_matches('-');
    if trimmed.is_empty() {
        "service".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn role_for(name: &str, image: Option<&str>, external: bool) -> ServiceRole {
    let haystack = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        image.unwrap_or("").to_ascii_lowercase()
    );
    if haystack.contains("nginx") || haystack.contains("traefik") || haystack.contains("caddy") {
        return ServiceRole::Gateway;
    }
    if external {
        if haystack.contains("redis")
            || haystack.contains("memcached")
            || haystack.contains("valkey")
        {
            return ServiceRole::Cache;
        }
        return ServiceRole::Database;
    }
    if haystack.contains("worker") || haystack.contains("consumer") {
        return ServiceRole::Worker;
    }
    if haystack.contains("cron") || haystack.contains("scheduler") {
        return ServiceRole::Scheduler;
    }
    if haystack.contains("web") || haystack.contains("front") {
        return ServiceRole::Web;
    }
    if haystack.contains("api") || haystack.contains("server") || haystack.contains("app") {
        return ServiceRole::Api;
    }
    ServiceRole::Other
}

// -- 极简 JSON / Dockerfile / Compose 解析 ----------------------------------

/// 从 `package.json` 的 `scripts` 对象里读出**脚本名**（键名）。
///
/// 刻意只取键名、不取脚本内容：`"build": "vite build --mode prod"` 里的
/// 值本身就是一条命令行片段，把它存进模型等于给"自由命令"开了一个口子
/// （P5.0 的铁律）。键名（`build`）是受校验的短标识，可以安全地进模型。
pub fn json_script_names(text: &str) -> Vec<String> {
    let Some(start) = text.find("\"scripts\"") else {
        return Vec::new();
    };
    let Some(open) = text[start..].find('{') else {
        return Vec::new();
    };
    let body = &text[start + open..];
    let bytes = body.as_bytes();
    let mut names: Vec<String> = Vec::new();
    let mut depth = 0usize;
    let mut index = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut current = String::new();
    let mut closed_at_top = false;

    while index < bytes.len() {
        let ch = bytes[index] as char;
        if in_string {
            if escaped {
                escaped = false;
                if depth == 1 {
                    current.push(ch);
                }
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
                closed_at_top = depth == 1;
            } else if depth == 1 {
                current.push(ch);
            }
            index += 1;
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                current.clear();
                closed_at_top = false;
            }
            '{' => {
                depth += 1;
                closed_at_top = false;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                closed_at_top = false;
                if depth == 0 {
                    break;
                }
            }
            ':' => {
                if depth == 1 && closed_at_top && is_identifier(&current) {
                    names.push(current.clone());
                }
                closed_at_top = false;
                current.clear();
            }
            ',' | '[' | ']' => {
                closed_at_top = false;
                current.clear();
            }
            _ => {}
        }
        index += 1;
    }
    names
}

/// Dockerfile 的 `EXPOSE` 端口。
pub fn dockerfile_expose(text: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        let Some(rest) = lower.strip_prefix("expose") else {
            continue;
        };
        for token in rest.split_whitespace() {
            let digits: String = token.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            if let Ok(port) = digits.parse::<u16>() {
                if port > 0 && !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    ports
}

/// compose 里解析出来的一个服务。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComposeService {
    pub name: String,
    pub image: Option<String>,
    /// `(宿主机端口, 容器端口)`。
    pub ports: Vec<(u16, u16)>,
    pub depends_on: Vec<String>,
    pub env_keys: Vec<String>,
    /// `Some((描述, 默认端口))` = 外部托管（数据库 / 缓存 / 队列）。
    pub external_kind: Option<(&'static str, u16)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComposeParse {
    pub services: Vec<ComposeService>,
}

/// 解析 compose 的 `services:` 段：服务名 / 镜像 / 端口 / 依赖 / 环境变量名。
///
/// 刻意只做这几件事 —— 这是"提示器"不是 YAML 引擎。缩进歧义一律跳过，
/// 绝不猜：猜错的代价是给用户一份看起来专业、实则错误的部署建议。
pub fn parse_compose(text: &str) -> ComposeParse {
    let mut result = ComposeParse::default();
    let mut in_services = false;
    let mut services_indent = 0usize;
    let mut current: Option<ComposeService> = None;
    let mut block_indent = 0usize;
    let mut ports_indent: Option<usize> = None;
    let mut depends_indent: Option<usize> = None;
    let mut env_indent: Option<usize> = None;

    for raw_line in text.lines() {
        let code = match raw_line.find('#') {
            Some(position) => &raw_line[..position],
            None => raw_line,
        };
        if code.trim().is_empty() {
            continue;
        }
        let indent = code.len() - code.trim_start().len();
        let trimmed = code.trim();

        if !in_services {
            if trimmed == "services:" {
                in_services = true;
                services_indent = indent;
            }
            continue;
        }
        if indent <= services_indent {
            break;
        }
        if current.is_none() {
            block_indent = indent;
        }
        if indent == block_indent {
            if let Some(name) = trimmed.strip_suffix(':') {
                if let Some(finished) = current.take() {
                    result.services.push(finished);
                }
                current = Some(ComposeService {
                    name: name.trim().to_string(),
                    ..ComposeService::default()
                });
                ports_indent = None;
                depends_indent = None;
                env_indent = None;
                continue;
            }
        }
        let Some(service) = current.as_mut() else {
            continue;
        };
        if let Some(value) = trimmed.strip_prefix("image:") {
            service.image = Some(value.trim().trim_matches(['"', '\'']).to_string());
            continue;
        }
        if trimmed.starts_with("ports:") {
            ports_indent = Some(indent);
            depends_indent = None;
            env_indent = None;
            continue;
        }
        if let Some(value) = trimmed.strip_prefix("depends_on:") {
            depends_indent = Some(indent);
            ports_indent = None;
            env_indent = None;
            for name in value
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split(',')
            {
                let name = name.trim().trim_matches(['"', '\'']);
                if is_identifier(name)
                    && !service.depends_on.iter().any(|existing| existing == name)
                {
                    service.depends_on.push(name.to_string());
                }
            }
            continue;
        }
        if trimmed.starts_with("environment:") {
            env_indent = Some(indent);
            ports_indent = None;
            depends_indent = None;
            continue;
        }
        if let Some(value) = trimmed.strip_prefix("- ") {
            let value = value.trim().trim_matches(['"', '\'']);
            if ports_indent.is_some_and(|start| indent > start) {
                if let Some(pair) = parse_port_mapping(value) {
                    if !service.ports.contains(&pair) {
                        service.ports.push(pair);
                    }
                }
                continue;
            }
            if depends_indent.is_some_and(|start| indent > start) {
                if is_identifier(value) && !service.depends_on.iter().any(|name| name == value) {
                    service.depends_on.push(value.to_string());
                }
                continue;
            }
            if env_indent.is_some_and(|start| indent > start) {
                if let Some((key, _)) = value.split_once('=') {
                    let key = key.trim();
                    if is_env_key(key) && !service.env_keys.iter().any(|existing| existing == key) {
                        service.env_keys.push(key.to_string());
                    }
                }
            }
            continue;
        }
        // `KEY: value` 形式的 environment（映射写法）。
        if env_indent.is_some_and(|start| indent > start) {
            if let Some((key, _)) = trimmed.split_once(':') {
                let key = key.trim();
                if is_env_key(key) && !service.env_keys.iter().any(|existing| existing == key) {
                    service.env_keys.push(key.to_string());
                }
            }
        }
    }
    if let Some(finished) = current.take() {
        result.services.push(finished);
    }

    for service in result.services.iter_mut() {
        let haystack = format!(
            "{} {}",
            service.name.to_ascii_lowercase(),
            service
                .image
                .clone()
                .unwrap_or_default()
                .to_ascii_lowercase()
        );
        service.external_kind = if haystack.contains("postgres")
            || haystack.contains("mysql")
            || haystack.contains("mariadb")
            || haystack.contains("mongo")
            || haystack.contains("clickhouse")
        {
            Some(("database", 5432))
        } else if haystack.contains("redis")
            || haystack.contains("memcached")
            || haystack.contains("valkey")
        {
            Some(("cache", 6379))
        } else if haystack.contains("rabbitmq")
            || haystack.contains("kafka")
            || haystack.contains("nats")
        {
            Some(("message broker", 5672))
        } else {
            None
        };
        if let Some((_, port)) = service.external_kind {
            if service.ports.is_empty() {
                service.ports.push((port, port));
            }
        }
    }
    result
}

pub(super) fn parse_port_mapping(value: &str) -> Option<(u16, u16)> {
    let body = value.split('/').next().unwrap_or(value);
    let parts: Vec<&str> = body.split(':').collect();
    let (host, container) = match parts.as_slice() {
        [single] => (single.to_string(), single.to_string()),
        [host, container] => (host.to_string(), container.to_string()),
        [_, host, container] => (host.to_string(), container.to_string()),
        _ => return None,
    };
    let host = last_number(&host)?;
    let container = last_number(&container)?;
    if host == 0 || container == 0 {
        return None;
    }
    Some((host, container))
}

/// 取字符串末尾的连续数字（`${PORT:-8080}` → 8080，`8080-8090` → 8090 的头部）。
pub(super) fn last_number(value: &str) -> Option<u16> {
    let head = value.split('-').next().unwrap_or(value);
    let digits: String = head.chars().filter(|ch| ch.is_ascii_digit()).collect();
    digits.parse::<u16>().ok()
}

pub(super) fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}
