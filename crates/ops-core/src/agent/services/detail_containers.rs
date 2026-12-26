use super::*;
pub(super) async fn containers_detail(
    mgr: &SshSessionManager,
    item: &ServiceListItem,
    session_id: &str,
    now: i64,
) -> Result<ServiceDetailPayload, String> {
    let (status, status_text, sections) = match &item.target {
        ServiceTarget::Docker { container_id, .. } => {
            validate_container(container_id).map_err(|e| e.to_string())?;
            let cfg = crate::docker::inspect_container(mgr, session_id, container_id)
                .await
                .map_err(|e| e.to_string())?;
            let st = map_docker_status(&cfg.state);
            let short_id: String = cfg.id.chars().take(12).collect();
            let mut overview = vec![
                ServiceDetailField {
                    label: "容器名称".to_string(),
                    value: cfg.name.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "容器 ID".to_string(),
                    value: short_id,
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
            if !cfg.working_dir.is_empty() {
                overview.push(ServiceDetailField {
                    label: "工作目录".to_string(),
                    value: cfg.working_dir.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let mut runtime = vec![
                ServiceDetailField {
                    label: "运行状态".to_string(),
                    value: cfg.state.clone(),
                    state: Some("ok".to_string()),
                    mono: false,
                },
                ServiceDetailField {
                    label: "重启策略".to_string(),
                    value: if cfg.restart_policy.is_empty() {
                        "无".to_string()
                    } else {
                        cfg.restart_policy.clone()
                    },
                    state: Some("ok".to_string()),
                    mono: true,
                },
            ];
            if let Some(health) = cfg.health.as_deref().filter(|s| !s.is_empty()) {
                runtime.push(ServiceDetailField {
                    label: "健康检查".to_string(),
                    value: health.to_string(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let ports: Vec<ServiceDetailField> = cfg
                .ports
                .iter()
                .map(|p| ServiceDetailField {
                    label: p.container_port.clone(),
                    value: if !p.host_ip.is_empty() && !p.host_port.is_empty() {
                        format!("{}:{} -> {}", p.host_ip, p.host_port, p.container_port)
                    } else if !p.host_port.is_empty() {
                        format!("{} -> {}", p.host_port, p.container_port)
                    } else {
                        "仅容器内部暴露".to_string()
                    },
                    state: Some("ok".to_string()),
                    mono: true,
                })
                .collect();
            let mounts: Vec<ServiceDetailField> = cfg
                .mounts
                .iter()
                .map(|m| ServiceDetailField {
                    label: format!("{} ({})", m.kind, if m.read_only { "ro" } else { "rw" }),
                    value: format!("{} → {}", m.source, m.destination),
                    state: Some("ok".to_string()),
                    mono: true,
                })
                .collect();
            let config_items = collect_mounted_config_items(mgr, session_id, &cfg.mounts).await;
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
                    reason: ports.is_empty().then(|| "未暴露宿主机端口".to_string()),
                    fields: ports,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Mounts,
                    title: "挂载".to_string(),
                    state: Some(if mounts.is_empty() {
                        "unavailable".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: mounts.is_empty().then(|| "无卷或绑定挂载".to_string()),
                    fields: mounts,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::ConfigFiles,
                    title: "配置".to_string(),
                    state: Some(if config_items.is_empty() {
                        "unread".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: config_items.is_empty().then(|| {
                        "安全摘要已隐藏环境变量与启动命令；未检测到宿主机挂载配置文件".to_string()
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
            (st, cfg.state, sections)
        }
        ServiceTarget::Compose {
            project,
            service,
            container_id,
            working_dir,
            config_files,
        } => {
            let mut config_items = Vec::new();
            for path in containers::compose_files(config_files, working_dir.as_deref()) {
                let resolved = compose_config_path(&path, None);
                let preview = match &resolved {
                    Some(path) => run_capability(
                        mgr,
                        session_id,
                        &Capability::ReadFile { path: path.clone() },
                    )
                    .await
                    .ok(),
                    None => None,
                };
                let state = if preview.is_some() {
                    "ok"
                } else if item.config_paths.contains(&path) {
                    "unread"
                } else {
                    "unavailable"
                };
                let (content, redacted) = match preview {
                    Some(raw) => {
                        let (clean, red) = sanitize_config_text(&raw);
                        (Some(clean), red)
                    }
                    None => (None, false),
                };
                config_items.push(ServiceDetailConfigItem {
                    label: "Compose 配置".to_string(),
                    path: resolved.unwrap_or(path),
                    source: Some(format!("Compose ({project})")),
                    readable: content.is_some(),
                    content,
                    redacted,
                    state: Some(state.to_string()),
                });
            }
            let mut overview = vec![
                ServiceDetailField {
                    label: "Compose 项目".to_string(),
                    value: project.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "服务名".to_string(),
                    value: service.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
            ];
            if let Some(wd) = working_dir {
                overview.push(ServiceDetailField {
                    label: "项目目录".to_string(),
                    value: wd.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let mut status = item.status;
            let mut status_text = item.status_text.clone();
            let mut runtime_fields = Vec::new();
            let mut port_fields = Vec::new();
            let mut mount_fields = Vec::new();
            if let Some(cid) = container_id.as_deref() {
                if validate_container(cid).is_ok() {
                    if let Ok(cfg) = crate::docker::inspect_container(mgr, session_id, cid).await {
                        status = map_docker_status(&cfg.state);
                        status_text = cfg.state.clone();
                        runtime_fields.push(ServiceDetailField {
                            label: "运行状态".to_string(),
                            value: cfg.state,
                            state: Some("ok".to_string()),
                            mono: false,
                        });
                        runtime_fields.push(ServiceDetailField {
                            label: "镜像".to_string(),
                            value: cfg.image,
                            state: Some("ok".to_string()),
                            mono: true,
                        });
                        for p in cfg.ports {
                            port_fields.push(ServiceDetailField {
                                label: p.container_port.clone(),
                                value: if p.host_port.is_empty() {
                                    "容器内部".to_string()
                                } else {
                                    p.host_port
                                },
                                state: Some("ok".to_string()),
                                mono: true,
                            });
                        }
                        let mounted_cfgs =
                            collect_mounted_config_items(mgr, session_id, &cfg.mounts).await;
                        for mc in mounted_cfgs {
                            if !config_items.iter().any(|existing| existing.path == mc.path) {
                                config_items.push(mc);
                            }
                        }
                        for m in cfg.mounts {
                            mount_fields.push(ServiceDetailField {
                                label: m.kind,
                                value: format!("{} → {}", m.source, m.destination),
                                state: Some("ok".to_string()),
                                mono: true,
                            });
                        }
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
                    state: Some(if runtime_fields.is_empty() {
                        "unread".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: None,
                    fields: runtime_fields,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Ports,
                    title: "端口".to_string(),
                    state: Some(if port_fields.is_empty() {
                        "unavailable".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: None,
                    fields: port_fields,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Mounts,
                    title: "挂载".to_string(),
                    state: Some(if mount_fields.is_empty() {
                        "unavailable".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: None,
                    fields: mount_fields,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::ConfigFiles,
                    title: "配置".to_string(),
                    state: Some(if config_items.iter().any(|item| item.readable) {
                        "ok".to_string()
                    } else {
                        "unread".to_string()
                    }),
                    reason: None,
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            (status, status_text, sections)
        }
        ServiceTarget::Systemd { unit } => {
            validate_unit(unit).map_err(|e| e.to_string())?;
            let show = mgr
                .exec(
                    session_id,
                    &format!(
                        "systemctl show {} -p Id,Description,LoadState,ActiveState,SubState,UnitFileState,FragmentPath,DropInPaths,WorkingDirectory,MainPID,Requires,Wants,After --no-pager",
                        shell_quote(unit)
                    ),
                    Duration::from_secs(10),
                )
                .await
                .map_err(|e| e.to_string())?;
            let mut props: HashMap<String, String> = HashMap::new();
            for line in show.stdout.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    props.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            let active = props
                .get("ActiveState")
                .cloned()
                .unwrap_or_else(|| "unknown".to_string());
            let sub = props
                .get("SubState")
                .cloned()
                .unwrap_or_else(|| "unknown".to_string());
            let st = map_systemd_status(&active, &sub);
            let st_text = format!("{active} ({sub})");

            let mut overview = vec![ServiceDetailField {
                label: "Unit".to_string(),
                value: unit.clone(),
                state: Some("ok".to_string()),
                mono: true,
            }];
            if let Some(desc) = props.get("Description").filter(|s| !s.is_empty()) {
                overview.push(ServiceDetailField {
                    label: "说明".to_string(),
                    value: desc.clone(),
                    state: Some("ok".to_string()),
                    mono: false,
                });
            }
            if let Some(wd) = props.get("WorkingDirectory").filter(|s| !s.is_empty()) {
                overview.push(ServiceDetailField {
                    label: "工作目录".to_string(),
                    value: wd.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }

            let runtime = vec![
                ServiceDetailField {
                    label: "运行状态".to_string(),
                    value: st_text.clone(),
                    state: Some("ok".to_string()),
                    mono: false,
                },
                ServiceDetailField {
                    label: "开机自启".to_string(),
                    value: props
                        .get("UnitFileState")
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .unwrap_or_else(|| "未知".to_string()),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "主进程 PID".to_string(),
                    value: props
                        .get("MainPID")
                        .filter(|s| !s.is_empty() && *s != "0")
                        .cloned()
                        .unwrap_or_else(|| "未运行".to_string()),
                    state: Some("ok".to_string()),
                    mono: true,
                },
            ];

            let mut config_items = Vec::new();
            if let Some(fp) = props.get("FragmentPath").filter(|s| s.starts_with('/')) {
                let preview =
                    run_capability(mgr, session_id, &Capability::ReadFile { path: fp.clone() })
                        .await
                        .ok()
                        .filter(|s| !s.trim().is_empty());
                let (content, redacted) = match preview {
                    Some(raw) => {
                        let (clean, red) = sanitize_config_text(&raw);
                        (Some(clean), red)
                    }
                    None => (None, false),
                };
                config_items.push(ServiceDetailConfigItem {
                    label: "Unit 定义文件".to_string(),
                    path: fp.clone(),
                    source: Some("systemd FragmentPath".to_string()),
                    readable: true,
                    content,
                    redacted,
                    state: Some("ok".to_string()),
                });
            }
            if let Some(dropins) = props.get("DropInPaths").filter(|s| !s.is_empty()) {
                for path in dropins.split_whitespace().filter(|p| p.starts_with('/')) {
                    config_items.push(ServiceDetailConfigItem {
                        label: "Drop-in 覆写".to_string(),
                        path: path.to_string(),
                        source: Some("systemd DropIn".to_string()),
                        readable: true,
                        content: None,
                        redacted: false,
                        state: Some("unread".to_string()),
                    });
                }
            }

            let mut dep_fields = Vec::new();
            for key in ["Requires", "Wants", "After"] {
                if let Some(val) = props.get(key).filter(|s| !s.is_empty()) {
                    dep_fields.push(ServiceDetailField {
                        label: key.to_string(),
                        value: val.clone(),
                        state: Some("ok".to_string()),
                        mono: true,
                    });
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
                    kind: ServiceDetailSectionKind::ConfigFiles,
                    title: "配置".to_string(),
                    state: Some(if config_items.is_empty() {
                        "unavailable".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: None,
                    fields: Vec::new(),
                    items: config_items,
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Dependencies,
                    title: "依赖".to_string(),
                    state: Some(if dep_fields.is_empty() {
                        "unavailable".to_string()
                    } else {
                        "ok".to_string()
                    }),
                    reason: None,
                    fields: dep_fields,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Logs,
                    title: "日志".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![ServiceDetailField {
                        label: "journald".to_string(),
                        value: format!("journalctl -u {unit}"),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                },
            ];
            (st, st_text, sections)
        }
        _ => return Err("服务类型不匹配".into()),
    };
    finish_detail(item, session_id, now, status, status_text, sections)
}
