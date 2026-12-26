/// 探测远端服务并登记到 `ServiceRegistry`，返回后端核验后的结构化条目。
pub async fn discover_services_live(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    task_id: &str,
    workspace_id: Option<&str>,
    server_id: Option<&str>,
    server_name: &str,
    session_id: &str,
    permission_mode: PermissionMode,
    req: &DiscoverServicesRequest,
) -> Vec<ServiceListItem> {
    let now = crate::db::AppDb::now();
    let (kind_filter, text_filter) =
        resolve_discover_scope(req.kind.as_deref(), req.filter.as_deref());
    let matches_filter = |haystack: &str| {
        text_filter.is_empty() || haystack.to_ascii_lowercase().contains(&text_filter)
    };

    let mut out: Vec<ServiceListItem> = Vec::new();
    // 记录宿主机 systemd Nginx（优先保留运行中的单元，避免停用残留单元遮蔽容器 Nginx）
    let mut nginx_systemd_unit: Option<(String, ServiceStatus, String, bool)> = None;
    // 记录全部 Docker 托管的 Nginx/OpenResty/Tengine 容器
    let mut nginx_docker_containers: Vec<crate::docker::ContainerInfo> = Vec::new();
    // 记录宿主机常见 Web / 反向代理 systemd 单元，由对应专用发现器补充配置文件与语法校验能力，避免与通用 systemd 重复。
    let mut caddy_systemd_unit: Option<(String, ServiceStatus, String)> = None;
    let mut apache_systemd_unit: Option<(String, ServiceStatus, String)> = None;
    let mut haproxy_systemd_unit: Option<(String, ServiceStatus, String)> = None;
    let mut traefik_systemd_unit: Option<(String, ServiceStatus, String)> = None;

    // 1. Docker / Compose
    if matches!(kind_filter, "all" | "docker" | "compose" | "nginx") {
        let inventory = containers::list(mgr, session_id).await;
        let metadata = if kind_filter == "nginx" {
            containers::Metadata::default()
        } else {
            containers::metadata(mgr, session_id, &inventory).await
        };
        for container in inventory {
            if is_nginx_container(&container.image, &container.name) {
                nginx_docker_containers.push(container.clone());
            }
            if kind_filter == "nginx" {
                continue;
            }
            let target = metadata.target(&container);
            let kind = target.service_kind();
            if kind_filter == "compose" && kind != ServiceKind::Compose {
                continue;
            }
            let mut summary = match &target {
                ServiceTarget::Compose {
                    project, service, ..
                } => {
                    format!("{project}/{service} · {}", container.image)
                }
                _ => container.image.clone(),
            };
            if !container.ports.trim().is_empty() {
                summary.push_str(&format!(" · {}", container.ports.trim()));
            }
            if !matches_filter(&format!("{} {}", container.name, summary)) {
                continue;
            }
            let status = map_docker_status(&container.state);
            let actions = compute_service_actions(&target, status, permission_mode, true, true);
            out.push(ServiceListItem {
                service_id: registry.next_id("svc"),
                workspace_id: workspace_id.map(str::to_string),
                server_id: server_id.map(str::to_string),
                server_name: server_name.to_string(),
                session_id: session_id.to_string(),
                kind,
                config_paths: metadata.paths(&target),
                ports: containers::ports(&container),
                evidence: containers::evidence(&target),
                name: container.name,
                status,
                status_text: container.status,
                summary,
                target,
                actions,
                verified_at: now,
                from_history: false,
                managed_label: None,
            });
        }
    }

    // 2. systemd
    if matches!(
        kind_filter,
        "all" | "systemd" | "nginx" | "caddy" | "apache" | "haproxy" | "traefik"
    ) {
        if let Ok(mut units) = crate::systemd::collect_services(mgr, session_id).await {
            // 应用/基础设施服务排在底层系统基础单元之前，避免 `kind="all"` 截断时挤掉 mysql/redis/nginx 等真实服务。
            units.sort_by_key(|u| {
                (
                    is_os_plumbing_unit(&u.unit),
                    !(u.is_running() || u.is_failed()),
                    u.unit.clone(),
                )
            });
            let mut systemd_added = 0usize;
            let systemd_cap = if kind_filter == "all" { 45 } else { 80 };
            for unit in units {
                if is_nginx_systemd_unit(&unit.unit) {
                    let st = map_systemd_status(&unit.active, &unit.sub);
                    let running = unit.is_running();
                    let should_replace = match &nginx_systemd_unit {
                        None => true,
                        Some((_, _, _, prev_running)) => !*prev_running && running,
                    };
                    if should_replace {
                        nginx_systemd_unit = Some((
                            unit.unit.clone(),
                            st,
                            format!("{} ({})", unit.active, unit.sub),
                            running,
                        ));
                    }
                }
                if is_caddy_systemd_unit(&unit.unit) && caddy_systemd_unit.is_none() {
                    caddy_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if is_apache_systemd_unit(&unit.unit) && apache_systemd_unit.is_none() {
                    apache_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if is_haproxy_systemd_unit(&unit.unit) && haproxy_systemd_unit.is_none() {
                    haproxy_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if is_traefik_systemd_unit(&unit.unit) && traefik_systemd_unit.is_none() {
                    traefik_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if !matches!(kind_filter, "all" | "systemd") {
                    continue;
                }
                // 默认聚焦运行中、失败或匹配过滤词的服务，避免把 120 个系统内部单元全塞给模型。
                let interesting = unit.is_running()
                    || unit.is_failed()
                    || !text_filter.is_empty()
                    || kind_filter == "systemd";
                if !interesting {
                    continue;
                }
                if !matches_filter(&format!("{} {}", unit.unit, unit.description)) {
                    continue;
                }
                let status = map_systemd_status(&unit.active, &unit.sub);
                let target = ServiceTarget::Systemd {
                    unit: unit.unit.clone(),
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Systemd,
                    name: unit.unit,
                    status,
                    status_text: format!("{} ({})", unit.active, unit.sub),
                    summary: unit.description,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
                    config_paths: Vec::new(),
                    ports: Vec::new(),
                    evidence: Vec::new(),
                    managed_label: None,
                });
                systemd_added += 1;
                if systemd_added >= systemd_cap && text_filter.is_empty() {
                    break;
                }
            }
        }
    }

    // 3. Nginx（同时支持宿主机 systemd / 独立进程 / `/etc/nginx` 站点 与 Docker 托管 Nginx 容器）
    if matches!(kind_filter, "all" | "nginx") {
        // 宿主机 `/etc/nginx` 缺失或为空时不能跳过 Nginx 实例发现（容器部署 Nginx 宿主机常无此目录）。
        let raw_sites = crate::nginx::collect_sites_with_summary(mgr, session_id)
            .await
            .unwrap_or_default();
        let sites: Vec<_> = raw_sites
            .into_iter()
            .filter(|site| !is_nginx_backup_site(&site.name))
            .collect();

        let has_running_systemd_nginx = nginx_systemd_unit
            .as_ref()
            .is_some_and(|(_, _, _, running)| *running);
        let has_running_docker_nginx = nginx_docker_containers.iter().any(|c| c.is_running());

        // 兜底探测非 systemd 托管的宿主机 Nginx 进程（如源码编译 / 宝塔 / 1Panel）
        let host_process_running = if !has_running_systemd_nginx && !has_running_docker_nginx {
            mgr.exec(
                session_id,
                "pgrep -x nginx >/dev/null 2>&1 || pgrep -x openresty >/dev/null 2>&1 || pgrep -x tengine >/dev/null 2>&1",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .is_some_and(|r| r.exit_code == Some(0))
        } else {
            false
        };

        let primary_docker_cid = nginx_docker_containers
            .iter()
            .find(|c| c.is_running())
            .or_else(|| nginx_docker_containers.first())
            .map(|c| c.id.clone());

        // 3a. 宿主机 Nginx 实例（systemd / 宿主机进程 / 仅有宿主机配置站点时）
        let emit_host_instance = has_running_systemd_nginx
            || host_process_running
            || (nginx_systemd_unit.is_some() && nginx_docker_containers.is_empty())
            || (!sites.is_empty() && nginx_docker_containers.is_empty());

        if emit_host_instance {
            let (inst_managed_by, inst_unit, inst_status, inst_status_text, inst_name) =
                if let Some((unit_name, st, st_text, _)) = &nginx_systemd_unit {
                    (
                        "systemd",
                        Some(unit_name.clone()),
                        *st,
                        st_text.clone(),
                        unit_name
                            .strip_suffix(".service")
                            .unwrap_or(unit_name)
                            .to_string(),
                    )
                } else if host_process_running {
                    (
                        "process",
                        None,
                        ServiceStatus::Running,
                        "宿主机进程运行中".to_string(),
                        "nginx".to_string(),
                    )
                } else {
                    (
                        "unknown",
                        None,
                        ServiceStatus::Unknown,
                        "未定位运行实例".to_string(),
                        "nginx".to_string(),
                    )
                };

            let inst_target = ServiceTarget::NginxInstance {
                managed_by: inst_managed_by.to_string(),
                unit: inst_unit,
                container_id: None,
                config_path: Some("/etc/nginx/nginx.conf".to_string()),
            };
            let inst_summary = format!("{} 个站点配置 · /etc/nginx/nginx.conf", sites.len());
            if matches_filter(&format!("nginx {inst_name} {inst_summary}")) {
                let actions =
                    compute_service_actions(&inst_target, inst_status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::NginxInstance,
                    name: inst_name,
                    status: inst_status,
                    status_text: inst_status_text,
                    summary: inst_summary,
                    target: inst_target,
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

        // 3b. Docker 托管的 Nginx 实例：按 `kind="nginx"` 查询时逐一展示（`kind="all"` 已在 Docker/Compose 段落列出，避免重复）
        if kind_filter == "nginx" {
            for container in &nginx_docker_containers {
                let status = map_docker_status(&container.state);
                let ports = if container.ports.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", container.ports.trim())
                };
                let summary = format!("Docker Nginx · {}{ports}", container.image);
                if !matches_filter(&format!("nginx {} {}", container.name, summary)) {
                    continue;
                }
                let inst_target = ServiceTarget::NginxInstance {
                    managed_by: "docker".to_string(),
                    unit: None,
                    container_id: Some(container.id.clone()),
                    config_path: Some("/etc/nginx/nginx.conf".to_string()),
                };
                let actions =
                    compute_service_actions(&inst_target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::NginxInstance,
                    name: container.name.clone(),
                    status,
                    status_text: container.status.clone(),
                    summary,
                    target: inst_target,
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

        // 3c. 宿主机 Nginx 站点配置（绑定到真实管理者：活跃 systemd 优先，其次 Docker Nginx 容器）
        let (site_managed_by, site_unit, site_container_id) = if has_running_systemd_nginx
            || (nginx_systemd_unit.is_some() && primary_docker_cid.is_none())
        {
            (
                "systemd",
                nginx_systemd_unit.as_ref().map(|(u, _, _, _)| u.clone()),
                None,
            )
        } else if primary_docker_cid.is_some() {
            ("docker", None, primary_docker_cid.clone())
        } else {
            ("unknown", None, None)
        };

        for site in sites {
            let domains = if site.server_names.is_empty() {
                site.name.clone()
            } else {
                site.server_names.join(", ")
            };
            let ports = if site.listen_ports.is_empty() {
                String::new()
            } else {
                format!(
                    " :{}",
                    site.listen_ports
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                )
            };
            let summary = format!("{domains}{ports} · {}", site.path);
            if !matches_filter(&format!("nginx {} {}", site.name, summary)) {
                continue;
            }
            let status = if site.enabled {
                ServiceStatus::Enabled
            } else {
                ServiceStatus::Disabled
            };
            let target = ServiceTarget::NginxSite {
                site_name: site.name.clone(),
                config_path: site.path.clone(),
                enabled: site.enabled,
                managed_by: site_managed_by.to_string(),
                unit: site_unit.clone(),
                container_id: site_container_id.clone(),
                server_names: site.server_names,
                listen_ports: site.listen_ports,
            };
            let actions = compute_service_actions(&target, status, permission_mode, true, true);
            out.push(ServiceListItem {
                service_id: registry.next_id("svc"),
                workspace_id: workspace_id.map(str::to_string),
                server_id: server_id.map(str::to_string),
                server_name: server_name.to_string(),
                session_id: session_id.to_string(),
                kind: ServiceKind::NginxSite,
                name: site.name,
                status,
                status_text: if site.enabled {
                    "已启用".to_string()
                } else {
                    "未启用".to_string()
                },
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


kubernetes::discover(mgr,registry,workspace_id,server_id,server_name,session_id,permission_mode,now,kind_filter,&matches_filter,&mut out).await;

runtimes::discover(mgr,registry,workspace_id,server_id,server_name,session_id,permission_mode,now,kind_filter,&matches_filter,&mut out).await;
    // 10. OpenRC（Alpine Linux / Gentoo 服务管理器）
    if matches!(kind_filter, "all" | "openrc") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v rc-status >/dev/null 2>&1 && rc-status -a 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for (svc, state_str, runlevel) in
                parse_openrc_status_lines(&res.stdout).into_iter().take(50)
            {
                let summary = format!("OpenRC · {runlevel}");
                if !matches_filter(&format!("openrc {svc} {summary}")) {
                    continue;
                }
                let status = map_openrc_status(&state_str);
                let target = ServiceTarget::Openrc {
                    service: svc.clone(),
                    runlevel: Some(runlevel),
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Openrc,
                    name: svc,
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

    // 11. Caddy / Apache(httpd) / HAProxy / Traefik（主流 Web 服务器与反向代理，带配置校验与直达配置能力）
    if matches!(kind_filter, "all" | "caddy") {
        let cfg_probe = mgr
            .exec(
                session_id,
                "for p in /etc/caddy/Caddyfile /etc/caddy/caddy.json; do [ -f \"$p\" ] && echo \"$p\" && break; done",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .filter(|p| !p.is_empty());
        if caddy_systemd_unit.is_some() || cfg_probe.is_some() {
            let (unit_name, status, status_text, managed_by) = match &caddy_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "Caddyfile".to_string(),
                    "unknown",
                ),
            };
            let summary = format!(
                "Caddy · {}",
                cfg_probe.as_deref().unwrap_or("/etc/caddy/Caddyfile")
            );
            if matches_filter(&format!("caddy {summary}")) {
                let target = ServiceTarget::Caddy {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    config_path: cfg_probe,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Caddy,
                    name: "caddy".to_string(),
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

    if matches!(kind_filter, "all" | "apache") {
        let probe = mgr
            .exec(
                session_id,
                "bin=$(command -v apache2ctl >/dev/null 2>&1 && echo apache2ctl || (command -v apachectl >/dev/null 2>&1 && echo apachectl || (command -v httpd >/dev/null 2>&1 && echo httpd || true))); cfg=''; for p in /etc/apache2/apache2.conf /etc/httpd/conf/httpd.conf; do [ -f \"$p\" ] && cfg=\"$p\" && break; done; printf '%s|%s' \"$bin\" \"$cfg\"",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .unwrap_or_default();
        let (bin_raw, cfg_raw) = probe.split_once('|').unwrap_or(("", ""));
        let binary = (!bin_raw.is_empty()).then(|| bin_raw.to_string());
        let config_path = (!cfg_raw.is_empty()).then(|| cfg_raw.to_string());
        if apache_systemd_unit.is_some() || config_path.is_some() {
            let (unit_name, status, status_text, managed_by) = match &apache_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "Apache".to_string(),
                    "unknown",
                ),
            };
            let display_name = unit_name
                .as_deref()
                .map(|u| u.trim_end_matches(".service"))
                .unwrap_or("apache")
                .to_string();
            let summary = format!(
                "Apache · {}",
                config_path.as_deref().unwrap_or("httpd.conf")
            );
            if matches_filter(&format!("apache httpd {display_name} {summary}")) {
                let target = ServiceTarget::Apache {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    binary,
                    config_path,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Apache,
                    name: display_name,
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

    if matches!(kind_filter, "all" | "haproxy") {
        let cfg_probe = mgr
            .exec(
                session_id,
                "[ -f /etc/haproxy/haproxy.cfg ] && echo /etc/haproxy/haproxy.cfg",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .filter(|p| !p.is_empty());
        if haproxy_systemd_unit.is_some() || cfg_probe.is_some() {
            let (unit_name, status, status_text, managed_by) = match &haproxy_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "HAProxy".to_string(),
                    "unknown",
                ),
            };
            let summary = format!(
                "HAProxy · {}",
                cfg_probe.as_deref().unwrap_or("/etc/haproxy/haproxy.cfg")
            );
            if matches_filter(&format!("haproxy {summary}")) {
                let target = ServiceTarget::Haproxy {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    config_path: cfg_probe,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Haproxy,
                    name: "haproxy".to_string(),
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

    if matches!(kind_filter, "all" | "traefik") {
        let cfg_probe = mgr
            .exec(
                session_id,
                "for p in /etc/traefik/traefik.yml /etc/traefik/traefik.yaml /etc/traefik/traefik.toml; do [ -f \"$p\" ] && echo \"$p\" && break; done",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .filter(|p| !p.is_empty());
        if traefik_systemd_unit.is_some() || cfg_probe.is_some() {
            let (unit_name, status, status_text, managed_by) = match &traefik_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "Traefik".to_string(),
                    "unknown",
                ),
            };
            let summary = format!(
                "Traefik · {}",
                cfg_probe.as_deref().unwrap_or("/etc/traefik/traefik.yml")
            );
            if matches_filter(&format!("traefik {summary}")) {
                let target = ServiceTarget::Traefik {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    config_path: cfg_probe,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Traefik,
                    name: "traefik".to_string(),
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


schedules::discover(mgr,registry,workspace_id,server_id,server_name,session_id,permission_mode,now,kind_filter,&text_filter,&matches_filter,&mut out).await;
    registry.register_for_task(task_id, out.clone());
    out
}
