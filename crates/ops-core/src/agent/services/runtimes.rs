use super::*;
#[allow(clippy::too_many_arguments)]
pub(super) async fn discover(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    workspace_id: Option<&str>,
    server_id: Option<&str>,
    server_name: &str,
    session_id: &str,
    permission_mode: PermissionMode,
    now: i64,
    kind_filter: &str,
    matches_filter: &(impl Fn(&str) -> bool + Sync),
    out: &mut Vec<ServiceListItem>,
) {
    // 5. Supervisor（常见 Python / Go / 后台常驻进程管理器，支持查看配置与重启/启停）
    if matches!(kind_filter, "all" | "supervisor") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v supervisorctl >/dev/null 2>&1 && supervisorctl status 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for (program, state_str, detail) in parse_supervisor_status_lines(&res.stdout) {
                let summary = if detail.is_empty() {
                    format!("Supervisor · {state_str}")
                } else {
                    format!("Supervisor · {detail}")
                };
                if !matches_filter(&format!("supervisor {program} {summary}")) {
                    continue;
                }
                let status = map_supervisor_status(&state_str);
                let target = ServiceTarget::Supervisor {
                    program: program.clone(),
                    config_path: None,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Supervisor,
                    name: program,
                    status,
                    status_text: state_str,
                    summary,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
                    config_paths: Vec::new(),
                    ports: Vec::new(),
                    evidence: Vec::new(),
                    managed_label: None,
                });
            }
        }
    }

    // 6. PM2（Node.js 进程管理器：只读安全元信息，绝不读取 pm2_env 环境变量密钥）
    if matches!(kind_filter, "all" | "pm2") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v pm2 >/dev/null 2>&1 && pm2 jlist 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            if let Ok(Value::Array(apps)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for app in apps.iter().take(50) {
                    let app_name = app
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if app_name.is_empty() {
                        continue;
                    }
                    let pm_id = app.get("pm_id").and_then(Value::as_i64);
                    let status_raw = app
                        .pointer("/pm2_env/status")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let exec_path = app
                        .pointer("/pm2_env/pm_exec_path")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let cwd = app
                        .pointer("/pm2_env/pm_cwd")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let exec_mode = app
                        .pointer("/pm2_env/exec_mode")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let mut parts = vec!["PM2".to_string()];
                    if !exec_mode.is_empty() {
                        parts.push(exec_mode.to_string());
                    }
                    if let Some(ref path) = exec_path {
                        parts.push(path.clone());
                    }
                    let summary = parts.join(" · ");
                    if !matches_filter(&format!("pm2 {app_name} {summary}")) {
                        continue;
                    }
                    let status = map_pm2_status(status_raw);
                    let target = ServiceTarget::Pm2 {
                        app_name: app_name.clone(),
                        pm_id,
                        exec_path,
                        cwd,
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Pm2,
                        name: app_name,
                        status,
                        status_text: status_raw.to_string(),
                        summary,
                        target,
                        actions,
                        verified_at: now,
                        from_history: false,
                        config_paths: Vec::new(),
                        ports: Vec::new(),
                        evidence: Vec::new(),
                        managed_label: None,
                    });
                }
            }
        }
    }

    // 7. Podman（RHEL / Rocky / Alma / Fedora 主流无守护容器运行时）
    if matches!(kind_filter, "all" | "podman") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v podman >/dev/null 2>&1 && podman ps -a --format json 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            if let Ok(Value::Array(containers)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for c in containers.iter().take(60) {
                    let cid = c
                        .get("Id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let cname = c
                        .get("Names")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(Value::as_str)
                        .or_else(|| c.get("Names").and_then(Value::as_str))
                        .unwrap_or(&cid)
                        .trim_start_matches('/')
                        .to_string();
                    if cid.is_empty() || cname.is_empty() {
                        continue;
                    }
                    let state_raw = c.get("State").and_then(Value::as_str).unwrap_or("unknown");
                    let status_text = c
                        .get("Status")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(state_raw)
                        .to_string();
                    let image = c.get("Image").and_then(Value::as_str).map(str::to_string);
                    let summary = format!("Podman · {}", image.as_deref().unwrap_or("container"));
                    if !matches_filter(&format!("podman {cname} {summary}")) {
                        continue;
                    }
                    let status = map_docker_status(state_raw);
                    let target = ServiceTarget::Podman {
                        container_id: cid.to_string(),
                        container_name: cname.clone(),
                        image,
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Podman,
                        name: cname,
                        status,
                        status_text,
                        summary,
                        target,
                        actions,
                        verified_at: now,
                        from_history: false,
                        config_paths: Vec::new(),
                        ports: Vec::new(),
                        evidence: Vec::new(),
                        managed_label: None,
                    });
                }
            }
        }
    }

    // 8. Docker Swarm Services（仅 Swarm 集群管理节点可用，未初始化 Swarm 时静默跳过）
    if matches!(kind_filter, "all" | "swarm" | "docker") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v docker >/dev/null 2>&1 && docker service ls --format '{{json .}}' 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for line in res.stdout.lines().take(50) {
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let sid = v.get("ID").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let sname = v.get("Name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if sid.is_empty() || sname.is_empty() {
                    continue;
                }
                let mode = v.get("Mode").and_then(Value::as_str).map(str::to_string);
                let replicas = v.get("Replicas").and_then(Value::as_str).unwrap_or("0/0");
                let image = v.get("Image").and_then(Value::as_str).map(str::to_string);
                let ports = v.get("Ports").and_then(Value::as_str).unwrap_or("").trim();
                let mut parts = vec!["Swarm".to_string()];
                if let Some(ref m) = mode {
                    parts.push(m.clone());
                }
                if let Some(ref img) = image {
                    parts.push(img.clone());
                }
                if !ports.is_empty() {
                    parts.push(ports.to_string());
                }
                let summary = parts.join(" · ");
                if !matches_filter(&format!("swarm {sname} {summary}")) {
                    continue;
                }
                let status = map_swarm_replicas(replicas);
                let target = ServiceTarget::Swarm {
                    service_id: sid,
                    service_name: sname.clone(),
                    image,
                    mode,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Swarm,
                    name: sname,
                    status,
                    status_text: replicas.to_string(),
                    summary,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
config_paths: Vec::new(),
ports: Vec::new(),
evidence: Vec::new(),
managed_label: None,
                });
            }
        }
    }

    // 9. Helm Releases（K8s 生态常用应用包发布清单，只读）
    if matches!(kind_filter, "all" | "helm" | "k8s") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v helm >/dev/null 2>&1 && helm list -A -o json 2>/dev/null",
                Duration::from_secs(8),
            )
            .await
        {
            if let Ok(Value::Array(releases)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for rel in releases.iter().take(50) {
                    let name = rel
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let ns = rel
                        .get("namespace")
                        .and_then(Value::as_str)
                        .unwrap_or("default")
                        .trim()
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let chart = rel.get("chart").and_then(Value::as_str).map(str::to_string);
                    let app_version = rel
                        .get("app_version")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let revision = rel
                        .get("revision")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let status_raw = rel
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let summary =
                        format!("Helm · {} · {}", ns, chart.as_deref().unwrap_or("chart"));
                    if !matches_filter(&format!("helm {ns}/{name} {summary}")) {
                        continue;
                    }
                    let status = map_helm_status(status_raw);
                    let target = ServiceTarget::Helm {
                        release: name.clone(),
                        namespace: ns.clone(),
                        chart,
                        app_version,
                        revision,
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Helm,
                        name: format!("{ns}/{name}"),
                        status,
                        status_text: status_raw.to_string(),
                        summary,
                        target,
                        actions,
                        verified_at: now,
                        from_history: false,
                        config_paths: Vec::new(),
                        ports: Vec::new(),
                        evidence: Vec::new(),
                        managed_label: None,
                    });
                }
            }
        }
    }
}
