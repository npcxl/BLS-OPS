fn validate_managed_service_ident(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return Err(format!("无效的 {label}"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '@' | '/'))
    {
        return Err(format!("{label}包含非法字符"));
    }
    Ok(trimmed.to_string())
}

/// 对配置文本进行严格脱敏：剥离私钥、环境变量值、密码/令牌/凭据，避免进入详情、模型或历史。
pub fn sanitize_config_text(raw: &str) -> (String, bool) {
    let (masked_keys, mut redacted) = mask_private_keys(raw);
    let mut out_lines = Vec::new();
    for line in masked_keys.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        // systemd Environment= / EnvironmentFile 值隐藏，防止泄露密钥或环境变量值。
        if lower.starts_with("environment=") {
            out_lines.push("Environment=*** (已脱敏)".to_string());
            redacted = true;
            continue;
        }
        if lower.contains("authorization")
            && (lower.contains("bearer ") || lower.contains("basic "))
        {
            out_lines.push("# Authorization header redacted (***)".to_string());
            redacted = true;
            continue;
        }
        let cleaned = redact(line);
        if cleaned != line {
            redacted = true;
        }
        out_lines.push(cleaned);
    }
    let mut joined = out_lines.join("\n");
    if joined.len() > MAX_CONFIG_PREVIEW_BYTES {
        let mut cut = MAX_CONFIG_PREVIEW_BYTES;
        while cut > 0 && !joined.is_char_boundary(cut) {
            cut -= 1;
        }
        joined.truncate(cut);
        joined.push_str("\n…（内容较长，已截断；完整内容可打开远程文件查看）");
    }
    (joined, redacted)
}

/* ------------------------------------------------------------------------- *
 * 后端服务注册表与一次性审批/执行令牌（防重放、防双击、严格归属校验）
 * ------------------------------------------------------------------------- */

#[derive(Debug, Clone)]
struct PendingServiceApprovalRecord {
    approval: ServiceActionApproval,
    target: ServiceTarget,
    plan: AdapterPlan,
    item: ServiceListItem,
    created_at: Instant,
}

#[derive(Debug, Clone)]
struct ReadyExecutionRecord {
    service_id: String,
    session_id: String,
    action: ServiceActionKind,
    target: ServiceTarget,
    plan: AdapterPlan,
    item: ServiceListItem,
    created_at: Instant,
}

#[derive(Default)]
struct ServiceRegistryInner {
    seq: u64,
    /// `service_id` → 后端核验过的完整记录
    by_id: HashMap<String, ServiceListItem>,
    /// `task_id` → 本轮发现并核验过的 `service_id` 集合
    by_task: HashMap<String, Vec<String>>,
    /// 挂起中的单次确认记录（按 `approval_id`）
    approvals: HashMap<String, PendingServiceApprovalRecord>,
    /// Full 模式下免逐条确认的单次执行令牌
    tokens: HashMap<String, ReadyExecutionRecord>,
}

#[derive(Clone, Default)]
pub struct ServiceRegistry {
    inner: Arc<Mutex<ServiceRegistryInner>>,
}

impl ServiceRegistry {
    fn prune_locked(inner: &mut ServiceRegistryInner) {
        let ttl = Duration::from_secs(APPROVAL_SECONDS + 60);
        inner
            .approvals
            .retain(|_, rec| rec.created_at.elapsed() < ttl);
        inner
            .tokens
            .retain(|_, rec| rec.created_at.elapsed() < Duration::from_secs(120));
        if inner.by_id.len() > MAX_REGISTRY_SERVICES {
            let mut entries: Vec<(String, i64)> = inner
                .by_id
                .iter()
                .map(|(k, v)| (k.clone(), v.verified_at))
                .collect();
            entries.sort_by_key(|(_, ts)| *ts);
            let drop_count = inner.by_id.len() - MAX_REGISTRY_SERVICES;
            for (id, _) in entries.into_iter().take(drop_count) {
                inner.by_id.remove(&id);
            }
        }
    }

    pub fn next_id(&self, prefix: &str) -> String {
        let mut inner = self.inner.lock().unwrap();
        inner.seq += 1;
        format!("{prefix}_{:02}", inner.seq)
    }

    pub fn register_for_task(&self, task_id: &str, items: Vec<ServiceListItem>) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        let mut ids = Vec::with_capacity(items.len());
        for item in items {
            ids.push(item.service_id.clone());
            inner.by_id.insert(item.service_id.clone(), item);
        }
        let entry = inner.by_task.entry(task_id.to_string()).or_default();
        for id in ids {
            if !entry.contains(&id) {
                entry.push(id);
            }
        }
    }

    pub fn upsert_verified(&self, item: ServiceListItem) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        inner.by_id.insert(item.service_id.clone(), item);
    }

    pub fn get(&self, service_id: &str) -> Option<ServiceListItem> {
        let inner = self.inner.lock().unwrap();
        inner.by_id.get(service_id).cloned()
    }

    /// 校验模型在 `show_service_list` 中提交的 `serviceIds`：
    /// 仅返回本轮任务（或同工作区已核验）的真实记录；未核验 ID 全部剔除并单独返回。
    pub fn resolve_for_display(
        &self,
        task_id: &str,
        workspace_id: Option<&str>,
        requested_ids: &[String],
    ) -> (Vec<ServiceListItem>, Vec<String>) {
        let inner = self.inner.lock().unwrap();
        let task_ids: HashSet<&str> = inner
            .by_task
            .get(task_id)
            .map(|list| list.iter().map(String::as_str).collect())
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let mut valid = Vec::new();
        let mut rejected = Vec::new();
        for raw_id in requested_ids {
            let id = raw_id.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                continue;
            }
            let Some(item) = inner.by_id.get(id) else {
                rejected.push(id.to_string());
                continue;
            };
            let belongs_to_task = task_ids.contains(id);
            let belongs_to_workspace = workspace_id
                .zip(item.workspace_id.as_deref())
                .map(|(a, b)| a == b)
                .unwrap_or(false);
            if !belongs_to_task && !belongs_to_workspace {
                rejected.push(id.to_string());
                continue;
            }
            valid.push(item.clone());
        }
        (valid, rejected)
    }

    pub fn store_approval(
        &self,
        approval: ServiceActionApproval,
        target: ServiceTarget,
        plan: AdapterPlan,
        item: ServiceListItem,
    ) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        inner.approvals.insert(
            approval.approval_id.clone(),
            PendingServiceApprovalRecord {
                approval,
                target,
                plan,
                item,
                created_at: Instant::now(),
            },
        );
    }

    pub fn take_approval(
        &self,
        approval_id: &str,
    ) -> Option<(
        ServiceActionApproval,
        ServiceTarget,
        AdapterPlan,
        ServiceListItem,
    )> {
        let mut inner = self.inner.lock().unwrap();
        inner
            .approvals
            .remove(approval_id)
            .map(|r| (r.approval, r.target, r.plan, r.item))
    }

    pub fn store_ready_token(
        &self,
        token: String,
        service_id: String,
        session_id: String,
        action: ServiceActionKind,
        target: ServiceTarget,
        plan: AdapterPlan,
        item: ServiceListItem,
    ) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        inner.tokens.insert(
            token,
            ReadyExecutionRecord {
                service_id,
                session_id,
                action,
                target,
                plan,
                item,
                created_at: Instant::now(),
            },
        );
    }

    pub fn take_ready_token(
        &self,
        token: &str,
    ) -> Option<(
        String,
        String,
        ServiceActionKind,
        ServiceTarget,
        AdapterPlan,
        ServiceListItem,
    )> {
        let mut inner = self.inner.lock().unwrap();
        inner.tokens.remove(token).map(|r| {
            (
                r.service_id,
                r.session_id,
                r.action,
                r.target,
                r.plan,
                r.item,
            )
        })
    }
}

/* ------------------------------------------------------------------------- *
 * 实时只读发现、复查与详情读取（复用 docker / systemd / nginx / k8s 既有能力）
 * ------------------------------------------------------------------------- */

fn map_docker_status(state: &str) -> ServiceStatus {
    match state.to_ascii_lowercase().as_str() {
        "running" => ServiceStatus::Running,
        "restarting" => ServiceStatus::Restarting,
        "exited" | "created" | "paused" => ServiceStatus::Stopped,
        "dead" => ServiceStatus::Failed,
        _ => ServiceStatus::Unknown,
    }
}

fn map_systemd_status(active: &str, sub: &str) -> ServiceStatus {
    match (active, sub) {
        ("active", "running") | ("active", "exited") => ServiceStatus::Running,
        ("activating", _) | ("reloading", _) => ServiceStatus::Restarting,
        ("failed", _) | (_, "failed") => ServiceStatus::Failed,
        ("inactive", _) | ("deactivating", _) => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

fn map_k8s_status(ready: i64, desired: i64, phase: Option<&str>) -> ServiceStatus {
    if let Some(p) = phase {
        return match p {
            "Running" => ServiceStatus::Running,
            "Pending" => ServiceStatus::Restarting,
            "Failed" | "CrashLoopBackOff" => ServiceStatus::Failed,
            "Succeeded" => ServiceStatus::Stopped,
            _ => ServiceStatus::Unknown,
        };
    }
    if desired == 0 {
        ServiceStatus::Stopped
    } else if ready >= desired {
        ServiceStatus::Running
    } else if ready > 0 {
        ServiceStatus::Degraded
    } else {
        ServiceStatus::Failed
    }
}

/// 归一模型传入的 `discover_services.kind`，兼容常见别名，避免返回 0 条。
pub fn normalize_discover_kind(raw: Option<&str>) -> &'static str {
    let normalized = raw.unwrap_or("all").trim().to_ascii_lowercase();
    match normalized.as_str() {
        "" | "all" | "*" | "any" | "service" | "services" | "everything" => "all",
        "docker" | "container" | "containers" => "docker",
        "compose" | "docker-compose" | "docker_compose" | "stack" | "stacks" => "compose",
        "podman" => "podman",
        "swarm" | "docker-swarm" | "docker_swarm" => "swarm",
        "systemd" | "system" | "unit" | "units" | "daemon" | "daemons" => "systemd",
        "timer" | "timers" | "systemd-timer" | "systemd_timer" => "timer",
        "openrc" | "rc" | "rc-service" => "openrc",
        "cron" | "crontab" | "schedule" | "scheduled" => "cron",
        "nginx" | "openresty" | "tengine" | "web" | "site" | "sites" | "vhost" | "vhosts" => {
            "nginx"
        }
        "caddy" => "caddy",
        "apache" | "apache2" | "httpd" => "apache",
        "haproxy" => "haproxy",
        "traefik" => "traefik",
        "k8s" | "kubernetes" | "kube" | "pod" | "pods" | "workload" | "workloads"
        | "deployment" | "deployments" | "deploy" | "statefulset" | "statefulsets" | "sts"
        | "daemonset" | "daemonsets" | "ds" | "cronjob" | "cronjobs" | "cj" | "job" | "jobs"
        | "ingress" | "ingresses" | "ing" | "svc" => "k8s",
        "helm" | "chart" | "charts" | "release" | "releases" => "helm",
        "supervisor" | "supervisord" => "supervisor",
        "pm2" | "node" => "pm2",
        _ => "all",
    }
}

/// 解析 `discover_services` 的 `(kind, filter)`：
/// 若模型把具体服务名（如 `mysql`、`redis`）传进 `kind` 且 `filter` 为空，
/// 自动转为 `("all", "<service>")` 跨全量服务管理器精准检索，而不是返回无关列表。
pub fn resolve_discover_scope(kind: Option<&str>, filter: Option<&str>) -> (&'static str, String) {
    let raw_kind = kind.unwrap_or("").trim().to_ascii_lowercase();
    let raw_filter = filter.unwrap_or("").trim().to_ascii_lowercase();
    let normalized = normalize_discover_kind(kind);
    let is_known_category = matches!(
        raw_kind.as_str(),
        "" | "all"
            | "*"
            | "any"
            | "service"
            | "services"
            | "everything"
            | "docker"
            | "container"
            | "containers"
            | "compose"
            | "docker-compose"
            | "docker_compose"
            | "stack"
            | "stacks"
            | "podman"
            | "swarm"
            | "docker-swarm"
            | "docker_swarm"
            | "systemd"
            | "system"
            | "unit"
            | "units"
            | "daemon"
            | "daemons"
            | "timer"
            | "timers"
            | "systemd-timer"
            | "systemd_timer"
            | "openrc"
            | "rc"
            | "rc-service"
            | "cron"
            | "crontab"
            | "schedule"
            | "scheduled"
            | "nginx"
            | "openresty"
            | "tengine"
            | "web"
            | "site"
            | "sites"
            | "vhost"
            | "vhosts"
            | "caddy"
            | "apache"
            | "apache2"
            | "httpd"
            | "haproxy"
            | "traefik"
            | "k8s"
            | "kubernetes"
            | "kube"
            | "pod"
            | "pods"
            | "workload"
            | "workloads"
            | "deployment"
            | "deployments"
            | "deploy"
            | "statefulset"
            | "statefulsets"
            | "sts"
            | "daemonset"
            | "daemonsets"
            | "ds"
            | "cronjob"
            | "cronjobs"
            | "cj"
            | "job"
            | "jobs"
            | "ingress"
            | "ingresses"
            | "ing"
            | "svc"
            | "helm"
            | "chart"
            | "charts"
            | "release"
            | "releases"
            | "supervisor"
            | "supervisord"
            | "pm2"
            | "node"
    );
    if !is_known_category && raw_filter.is_empty() && !raw_kind.is_empty() {
        ("all", raw_kind)
    } else {
        (normalized, raw_filter)
    }
}

/// 纯函数：解析 OpenRC `rc-status -a` 输出为 `(service, status, runlevel)`。
pub fn parse_openrc_status_lines(raw: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut runlevel = "default".to_string();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Runlevel:") {
            runlevel = rest.trim().to_string();
            continue;
        }
        if let (Some(lb), Some(rb)) = (trimmed.rfind('['), trimmed.rfind(']')) {
            if rb > lb {
                let svc = trimmed[..lb].trim();
                let st = trimmed[lb + 1..rb].trim();
                if !svc.is_empty() && !st.is_empty() && !svc.contains(' ') {
                    out.push((svc.to_string(), st.to_string(), runlevel.clone()));
                }
            }
        }
    }
    out
}

fn map_openrc_status(raw: &str) -> ServiceStatus {
    match raw.trim().to_ascii_lowercase().as_str() {
        "started" => ServiceStatus::Running,
        "starting" | "stopping" => ServiceStatus::Restarting,
        "crashed" | "failed" => ServiceStatus::Failed,
        "stopped" | "inactive" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

fn map_helm_status(raw: &str) -> ServiceStatus {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "deployed" => ServiceStatus::Running,
        "failed" => ServiceStatus::Failed,
        s if s.starts_with("pending") => ServiceStatus::Restarting,
        "uninstalled" | "superseded" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

/// 纯函数：解析 Swarm `Replicas` 字段（如 `3/3`、`0/2`、`1/3`）映射为状态。
pub fn map_swarm_replicas(raw: &str) -> ServiceStatus {
    let main = raw.split_whitespace().next().unwrap_or("");
    let Some((cur, des)) = main.split_once('/') else {
        return ServiceStatus::Unknown;
    };
    let (Ok(r), Ok(d)) = (cur.trim().parse::<i64>(), des.trim().parse::<i64>()) else {
        return ServiceStatus::Unknown;
    };
    if d <= 0 {
        ServiceStatus::Stopped
    } else if r >= d {
        ServiceStatus::Running
    } else if r > 0 {
        ServiceStatus::Degraded
    } else {
        ServiceStatus::Failed
    }
}

/// 纯函数：解析标准 cron 行（5 字段或 `@daily` 等快捷表达式）为 `(schedule, command)`。
pub fn parse_cron_entries(raw: &str, has_user_field: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // 跳过环境变量赋值行（如 SHELL=/bin/sh、PATH=...、MAILTO=...）
        if let Some(first_tok) = trimmed.split_whitespace().next() {
            if first_tok.contains('=') {
                continue;
            }
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.first().is_some_and(|t| t.starts_with('@')) {
            let cmd_idx = if has_user_field { 2 } else { 1 };
            if tokens.len() > cmd_idx {
                out.push((tokens[0].to_string(), tokens[cmd_idx..].join(" ")));
            }
        } else {
            let cmd_idx = if has_user_field { 6 } else { 5 };
            if tokens.len() > cmd_idx {
                out.push((tokens[..5].join(" "), tokens[cmd_idx..].join(" ")));
            }
        }
    }
    out
}

fn is_os_plumbing_timer(timer: &str) -> bool {
    let t = timer.trim().to_ascii_lowercase();
    t.starts_with("systemd-")
        || t.starts_with("apt-daily")
        || t.starts_with("dpkg-")
        || t.starts_with("fstrim")
        || t.starts_with("logrotate")
        || t.starts_with("man-db")
        || t.starts_with("e2scrub")
        || t.starts_with("motd-news")
        || t.starts_with("fwupd")
        || t.starts_with("phpsessionclean")
        || t.starts_with("ua-timer")
}

fn is_caddy_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.trim().to_ascii_lowercase().as_str(),
        "caddy.service" | "caddy-api.service"
    )
}

fn is_apache_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.trim().to_ascii_lowercase().as_str(),
        "apache2.service" | "httpd.service"
    )
}

fn is_haproxy_systemd_unit(unit: &str) -> bool {
    unit.trim().eq_ignore_ascii_case("haproxy.service")
}

fn is_traefik_systemd_unit(unit: &str) -> bool {
    unit.trim().eq_ignore_ascii_case("traefik.service")
}

fn is_os_plumbing_unit(unit: &str) -> bool {
    let u = unit.trim().to_ascii_lowercase();
    u.starts_with("systemd-")
        || u.starts_with("getty@")
        || u.starts_with("serial-getty@")
        || u.starts_with("user@")
        || u.starts_with("dbus")
        || u.starts_with("polkit")
        || u.starts_with("udisks")
        || u.starts_with("upower")
        || u.starts_with("ModemManager".to_ascii_lowercase().as_str())
        || u.starts_with("wpa_supplicant")
        || u.starts_with("networkmanager-wait-online")
        || u.starts_with("irqbalance")
        || u.starts_with("multipathd")
        || u.starts_with("snapd")
        || u.starts_with("unattended-upgrades")
        || u.starts_with("cloud-init")
}

fn map_supervisor_status(raw: &str) -> ServiceStatus {
    match raw.trim().to_ascii_uppercase().as_str() {
        "RUNNING" => ServiceStatus::Running,
        "STARTING" => ServiceStatus::Restarting,
        "FATAL" | "BACKOFF" => ServiceStatus::Failed,
        "STOPPED" | "STOPPING" | "EXITED" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

fn map_pm2_status(raw: &str) -> ServiceStatus {
    match raw.trim().to_ascii_lowercase().as_str() {
        "online" => ServiceStatus::Running,
        "launching" | "stopping" | "waiting restart" => ServiceStatus::Restarting,
        "errored" => ServiceStatus::Failed,
        "stopped" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

/// 纯函数：解析 `supervisorctl status` 输出行。
pub fn parse_supervisor_status_lines(raw: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("error:") || trimmed.contains("no such file") {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let upper = state.to_ascii_uppercase();
        if !matches!(
            upper.as_str(),
            "RUNNING"
                | "STOPPED"
                | "STARTING"
                | "STOPPING"
                | "FATAL"
                | "BACKOFF"
                | "EXITED"
                | "UNKNOWN"
        ) {
            continue;
        }
        let detail = parts.collect::<Vec<_>>().join(" ");
        out.push((name.to_string(), upper, detail));
    }
    out
}

fn is_nginx_container(image: &str, name: &str) -> bool {
    let img = image.to_ascii_lowercase();
    let nm = name.to_ascii_lowercase();
    ["nginx", "openresty", "tengine"]
        .iter()
        .any(|kw| img.contains(kw) || nm.contains(kw))
}

fn is_nginx_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.trim().to_ascii_lowercase().as_str(),
        "nginx.service" | "openresty.service" | "tengine.service"
    )
}

fn is_nginx_backup_site(site_name: &str) -> bool {
    let lower = site_name.to_ascii_lowercase();
    lower.contains(".bls-bak.")
        || lower.contains(".bls-bak-")
        || lower.ends_with(".bak")
        || lower.ends_with(".backup")
        || lower.ends_with('~')
}
