use super::*;
pub(super) async fn nginx_detail(
    mgr: &SshSessionManager,
    item: &ServiceListItem,
    session_id: &str,
    now: i64,
) -> Result<ServiceDetailPayload, String> {
    let (status, status_text, sections) = match &item.target {
        ServiceTarget::NginxSite {
            site_name,
            config_path,
            enabled,
            managed_by,
            unit,
            server_names,
            listen_ports,
            ..
        } => {
            let mut config_items = Vec::new();
            if require_nginx_path(config_path).is_ok() {
                let raw = crate::nginx::read_config(mgr, session_id, config_path)
                    .await
                    .ok();
                let (content, redacted) = match raw {
                    Some(text) => {
                        let (c, r) = sanitize_config_text(&text);
                        (Some(c), r)
                    }
                    None => (None, false),
                };
                config_items.push(ServiceDetailConfigItem {
                    label: format!("站点配置 ({site_name})"),
                    path: config_path.clone(),
                    source: Some("Nginx site".to_string()),
                    readable: true,
                    content,
                    redacted,
                    state: Some("ok".to_string()),
                });
            }
            config_items.push(ServiceDetailConfigItem {
                label: "主配置".to_string(),
                path: "/etc/nginx/nginx.conf".to_string(),
                source: Some("Nginx main".to_string()),
                readable: true,
                content: None,
                redacted: false,
                state: Some("unread".to_string()),
            });

            let test_res = crate::nginx::test_config(mgr, session_id).await.ok();
            let overview = vec![
                ServiceDetailField {
                    label: "站点名称".to_string(),
                    value: site_name.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "域名".to_string(),
                    value: if server_names.is_empty() {
                        "未声明".to_string()
                    } else {
                        server_names.join(", ")
                    },
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "托管方式".to_string(),
                    value: match unit {
                        Some(u) => format!("{managed_by} ({u})"),
                        None => managed_by.clone(),
                    },
                    state: Some("ok".to_string()),
                    mono: true,
                },
            ];
            let runtime = vec![
                ServiceDetailField {
                    label: "站点状态".to_string(),
                    value: if *enabled { "已启用" } else { "未启用" }.to_string(),
                    state: Some("ok".to_string()),
                    mono: false,
                },
                ServiceDetailField {
                    label: "nginx -t".to_string(),
                    value: match test_res {
                        Some(ref r) if r.success => "语法正常".to_string(),
                        Some(_) => "存在语法错误".to_string(),
                        None => "未读取".to_string(),
                    },
                    state: Some(if test_res.is_some() { "ok" } else { "unread" }.to_string()),
                    mono: false,
                },
            ];
            let ports: Vec<ServiceDetailField> = listen_ports
                .iter()
                .map(|p| ServiceDetailField {
                    label: "监听端口".to_string(),
                    value: p.to_string(),
                    state: Some("ok".to_string()),
                    mono: true,
                })
                .collect();

            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: overview,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Runtime,
                    title: "运行状态".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: runtime,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Ports,
                    title: "端口".to_string(),
                    state: Some(if ports.is_empty() {
                        "unavailable".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: None,
                    fields: ports,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::ConfigFiles,
                    title: "配置".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        ServiceTarget::NginxInstance {
            managed_by,
            unit,
            container_id,
            config_path,
        } => {
            if managed_by == "docker" {
                if let Some(cid) = container_id.as_deref().filter(|v| !v.trim().is_empty()) {
                    validate_container(cid).map_err(|e| e.to_string())?;
                    let cfg = crate::docker::inspect_container(mgr, session_id, cid)
                        .await
                        .map_err(|e| e.to_string())?;
                    let st = map_docker_status(&cfg.state);
                    let test_out = mgr
                        .exec(
                            session_id,
                            &format!("docker exec -- {} nginx -t 2>&1", shell_quote(cid)),
                            Duration::from_secs(8),
                        )
                        .await
                        .ok();
                    let overview = vec![
                        ServiceDetailField {
                            label: "托管方式".to_string(),
                            value: format!("docker ({})", cfg.name),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "镜像".to_string(),
                            value: cfg.image.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                    ];
                    let runtime = vec![
                        ServiceDetailField {
                            label: "运行状态".to_string(),
                            value: cfg.state.clone(),
                            state: Some("ok".to_string()),
                            mono: false,
                        },
                        ServiceDetailField {
                            label: "nginx -t".to_string(),
                            value: match test_out.as_ref() {
                                Some(r) if r.exit_code == Some(0) => "语法正常".to_string(),
                                Some(_) => "存在语法错误".to_string(),
                                None => "未读取".to_string(),
                            },
                            state: Some(
                                if test_out.is_some() { "ok" } else { "unread" }.to_string(),
                            ),
                            mono: false,
                        },
                    ];
                    let ports: Vec<ServiceDetailField> = cfg
                        .ports
                        .iter()
                        .map(|p| ServiceDetailField {
                            label: p.container_port.clone(),
                            value: if p.host_port.is_empty() {
                                "容器内部".to_string()
                            } else {
                                p.host_port.clone()
                            },
                            state: Some("ok".to_string()),
                            mono: true,
                        })
                        .collect();
                    let mut config_items = Vec::new();
                    let mounts: Vec<ServiceDetailField> = cfg
                        .mounts
                        .iter()
                        .map(|m| {
                            if (m.destination.contains("/etc/nginx") || m.source.ends_with(".conf"))
                                && m.source.starts_with('/')
                            {
                                config_items.push(ServiceDetailConfigItem {
                                    label: format!("挂载配置 ({})", m.destination),
                                    path: m.source.clone(),
                                    source: Some("Docker mount".to_string()),
                                    readable: true,
                                    content: None,
                                    redacted: false,
                                    state: Some("unread".to_string()),
                                });
                            }
                            ServiceDetailField {
                                label: m.kind.clone(),
                                value: format!("{} → {}", m.source, m.destination),
                                state: Some("ok".to_string()),
                                mono: true,
                            }
                        })
                        .collect();
                    // 对单个挂载的 .conf 文件按需做脱敏预览（不读取整个目录）
                    for item_cfg in &mut config_items {
                        if item_cfg.path.ends_with(".conf") {
                            if let Ok(raw) = run_capability(
                                mgr,
                                session_id,
                                &Capability::ReadFile {
                                    path: item_cfg.path.clone(),
                                },
                            )
                            .await
                            {
                                let (clean, red) = sanitize_config_text(&raw);
                                item_cfg.content = Some(clean);
                                item_cfg.redacted = red;
                                item_cfg.state = Some("ok".to_string());
                            }
                        }
                    }
                    let sections = vec![
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Overview,
                            title: "概览".to_string(),
                            state: Some("ok".to_string()),
                            reason: None,
                            fields: overview,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Runtime,
                            title: "运行状态".to_string(),
                            state: Some("ok".to_string()),
                            reason: None,
                            fields: runtime,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Ports,
                            title: "端口".to_string(),
                            state: Some(
                                if ports.is_empty() {
                                    "unavailable"
                                } else {
                                    "ok"
                                }
                                .to_string(),
                            ),
                            reason: ports.is_empty().then(|| "未暴露宿主机端口".to_string()),
                            fields: ports,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Mounts,
                            title: "挂载".to_string(),
                            state: Some(
                                if mounts.is_empty() {
                                    "unavailable"
                                } else {
                                    "ok"
                                }
                                .to_string(),
                            ),
                            reason: mounts.is_empty().then(|| "无卷或绑定挂载".to_string()),
                            fields: mounts,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::ConfigFiles,
                            title: "配置".to_string(),
                            state: Some(
                                if config_items.is_empty() {
                                    "unread"
                                } else {
                                    "ok"
                                }
                                .to_string(),
                            ),
                            reason: config_items.is_empty().then(|| {
                                "Nginx 配置位于容器内部，未检测到宿主机挂载配置文件".to_string()
                            }),
                            fields: Vec::new(),
                            items: config_items,
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Logs,
                            title: "日志".to_string(),
                            state: Some("ok".to_string()),
                            reason: None,
                            fields: vec![ServiceDetailField {
                                label: "来源".to_string(),
                                value: format!("docker logs {}", cfg.name),
                                state: Some("ok".to_string()),
                                mono: true,
                            }],
                            items: Vec::new(),
                        },
                    ];
                    return Ok(ServiceDetailPayload {
                        schema_type: SERVICE_DETAIL_SCHEMA.to_string(),
                        service_id: item.service_id.clone(),
                        workspace_id: item.workspace_id.clone(),
                        server_id: item.server_id.clone(),
                        server_name: item.server_name.clone(),
                        session_id: session_id.to_string(),
                        name: cfg.name,
                        kind: item.kind,
                        status: st,
                        status_text: cfg.state,
                        fetched_at: now,
                        sections,
                    });
                }
            }
            let main_path = config_path
                .clone()
                .unwrap_or_else(|| "/etc/nginx/nginx.conf".to_string());
            let raw = if require_nginx_path(&main_path).is_ok() {
                crate::nginx::read_config(mgr, session_id, &main_path)
                    .await
                    .ok()
            } else {
                None
            };
            let (content, redacted) = match raw {
                Some(text) => {
                    let (c, r) = sanitize_config_text(&text);
                    (Some(c), r)
                }
                None => (None, false),
            };
            let test_res = crate::nginx::test_config(mgr, session_id).await.ok();
            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![
                        ServiceDetailField {
                            label: "托管方式".to_string(),
                            value: match unit {
                                Some(u) => format!("{managed_by} ({u})"),
                                None => managed_by.clone(),
                            },
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "nginx -t".to_string(),
                            value: match test_res {
                                Some(ref r) if r.success => "语法正常".to_string(),
                                Some(_) => "存在语法错误".to_string(),
                                None => "未读取".to_string(),
                            },
                            state: Some(
                                if test_res.is_some() { "ok" } else { "unread" }.to_string(),
                            ),
                            mono: false,
                        },
                    ],
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::ConfigFiles,
                    title: "配置".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: Vec::new(),
                    items: vec![ServiceDetailConfigItem {
                        label: "主配置".to_string(),
                        path: main_path,
                        source: Some("Nginx main".to_string()),
                        readable: true,
                        content,
                        redacted,
                        state: Some("ok".to_string()),
                    }],
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        _ => return Err("服务类型不匹配".into()),
    };
    finish_detail(item, session_id, now, status, status_text, sections)
}
