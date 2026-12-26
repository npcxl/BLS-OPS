use super::*;
pub(super) async fn other_detail(
    mgr: &SshSessionManager,
    item: &ServiceListItem,
    session_id: &str,
    now: i64,
) -> Result<ServiceDetailPayload, String> {
    let (status, status_text, sections) = match &item.target {
        ServiceTarget::Helm {
            release,
            namespace,
            chart,
            app_version,
            revision,
        } => {
            let rel = validate_k8s_ident(release, "release")?;
            let ns = validate_k8s_ident(namespace, "namespace")?;
            let values_raw = mgr
                .exec(
                    session_id,
                    &format!(
                        "helm get values {} -n {} -o yaml 2>/dev/null | head -c {MAX_CONFIG_PREVIEW_BYTES}",
                        shell_quote(&rel),
                        shell_quote(&ns)
                    ),
                    Duration::from_secs(10),
                )
                .await
                .ok()
                .map(|r| r.stdout)
                .unwrap_or_default();
            let mut config_items = Vec::new();
            if !values_raw.trim().is_empty() {
                let (sanitized, redacted) = sanitize_config_text(&values_raw);
                config_items.push(ServiceDetailConfigItem {
                    label: format!("Helm values ({rel})"),
                    path: format!("helm://{ns}/{rel}/values.yaml"),
                    source: Some("Helm Release".to_string()),
                    readable: true,
                    content: Some(sanitized),
                    redacted,
                    state: Some("ok".to_string()),
                });
            }
            let mut overview = vec![
                ServiceDetailField {
                    label: "Release".to_string(),
                    value: rel.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "命名空间".to_string(),
                    value: ns.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
            ];
            if let Some(ch) = chart {
                overview.push(ServiceDetailField {
                    label: "Chart".to_string(),
                    value: ch.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            if let Some(av) = app_version {
                overview.push(ServiceDetailField {
                    label: "应用版本".to_string(),
                    value: av.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            if let Some(rev) = revision {
                overview.push(ServiceDetailField {
                    label: "修订版本".to_string(),
                    value: rev.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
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
                        "未检测到用户自定义 Helm values（使用 Chart 默认配置）".to_string()
                    }),
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        ServiceTarget::Openrc { service, runlevel } => {
            let svc = validate_managed_service_ident(service, "OpenRC 服务名")?;
            let conf_path = format!("/etc/conf.d/{svc}");
            let conf_raw = mgr
                .exec(
                    session_id,
                    &format!(
                        "[ -f {p} ] && head -c {MAX_CONFIG_PREVIEW_BYTES} {p} 2>/dev/null",
                        p = shell_quote(&conf_path)
                    ),
                    Duration::from_secs(6),
                )
                .await
                .ok()
                .map(|r| r.stdout)
                .unwrap_or_default();
            let mut config_items = Vec::new();
            if !conf_raw.trim().is_empty() {
                let (sanitized, redacted) = sanitize_config_text(&conf_raw);
                config_items.push(ServiceDetailConfigItem {
                    label: format!("conf.d/{svc}"),
                    path: conf_path,
                    source: Some("OpenRC".to_string()),
                    readable: true,
                    content: Some(sanitized),
                    redacted,
                    state: Some("ok".to_string()),
                });
            }
            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![
                        ServiceDetailField {
                            label: "服务名".to_string(),
                            value: svc,
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "运行级别".to_string(),
                            value: runlevel.clone().unwrap_or_else(|| "default".to_string()),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                    ],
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
                    reason: config_items
                        .is_empty()
                        .then(|| "未检测到 /etc/conf.d 配置文件".to_string()),
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        ServiceTarget::SystemdTimer { timer, activates } => {
            validate_unit(timer).map_err(|e| e.to_string())?;
            let cat_raw = mgr
                .exec(
                    session_id,
                    &format!(
                        "systemctl cat {} 2>/dev/null | head -c {MAX_CONFIG_PREVIEW_BYTES}",
                        shell_quote(timer)
                    ),
                    Duration::from_secs(6),
                )
                .await
                .ok()
                .map(|r| r.stdout)
                .unwrap_or_default();
            let mut config_items = Vec::new();
            if !cat_raw.trim().is_empty() {
                let (sanitized, redacted) = sanitize_config_text(&cat_raw);
                config_items.push(ServiceDetailConfigItem {
                    label: timer.clone(),
                    path: format!("systemd://{timer}"),
                    source: Some("systemd Timer".to_string()),
                    readable: true,
                    content: Some(sanitized),
                    redacted,
                    state: Some("ok".to_string()),
                });
            }
            let mut fields = vec![ServiceDetailField {
                label: "Unit".to_string(),
                value: timer.clone(),
                state: Some("ok".to_string()),
                mono: true,
            }];
            if let Some(act) = activates {
                fields.push(ServiceDetailField {
                    label: "触发服务".to_string(),
                    value: act.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields,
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
                    reason: None,
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        ServiceTarget::Cron {
            name,
            schedule,
            source_path,
        } => {
            let mut config_items = Vec::new();
            if let Some(path) = source_path.as_deref().filter(|p| p.starts_with('/')) {
                if let Ok(res) = mgr
                    .exec(
                        session_id,
                        &format!(
                            "head -c {MAX_CONFIG_PREVIEW_BYTES} {} 2>/dev/null",
                            shell_quote(path)
                        ),
                        Duration::from_secs(6),
                    )
                    .await
                {
                    if !res.stdout.trim().is_empty() {
                        let (sanitized, redacted) = sanitize_config_text(&res.stdout);
                        config_items.push(ServiceDetailConfigItem {
                            label: path.rsplit('/').next().unwrap_or(path).to_string(),
                            path: path.to_string(),
                            source: Some("Cron".to_string()),
                            readable: true,
                            content: Some(sanitized),
                            redacted,
                            state: Some("ok".to_string()),
                        });
                    }
                }
            }
            let mut fields = vec![
                ServiceDetailField {
                    label: "标识".to_string(),
                    value: name.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "调度周期".to_string(),
                    value: schedule.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
            ];
            if let Some(path) = source_path {
                fields.push(ServiceDetailField {
                    label: "主配置".to_string(),
                    value: path.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields,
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
                    reason: config_items
                        .is_empty()
                        .then(|| "用户级 crontab 规则，可通过 crontab -l 查看完整条目".to_string()),
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        ServiceTarget::Caddy {
            managed_by,
            unit,
            config_path,
        }
        | ServiceTarget::Apache {
            managed_by,
            unit,
            config_path,
            ..
        }
        | ServiceTarget::Haproxy {
            managed_by,
            unit,
            config_path,
        }
        | ServiceTarget::Traefik {
            managed_by,
            unit,
            config_path,
        } => {
            let mut config_items = Vec::new();
            if let Some(path) = config_path.as_deref().filter(|p| p.starts_with('/')) {
                if let Ok(res) = mgr
                    .exec(
                        session_id,
                        &format!(
                            "head -c {MAX_CONFIG_PREVIEW_BYTES} {} 2>/dev/null",
                            shell_quote(path)
                        ),
                        Duration::from_secs(6),
                    )
                    .await
                {
                    if !res.stdout.trim().is_empty() {
                        let (sanitized, redacted) = sanitize_config_text(&res.stdout);
                        config_items.push(ServiceDetailConfigItem {
                            label: path.rsplit('/').next().unwrap_or(path).to_string(),
                            path: path.to_string(),
                            source: Some("主配置".to_string()),
                            readable: true,
                            content: Some(sanitized),
                            redacted,
                            state: Some("ok".to_string()),
                        });
                    }
                }
            }
            let mut overview = vec![ServiceDetailField {
                label: "托管方式".to_string(),
                value: managed_by.clone(),
                state: Some("ok".to_string()),
                mono: true,
            }];
            if let Some(u) = unit {
                overview.push(ServiceDetailField {
                    label: "Unit".to_string(),
                    value: u.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            if let Some(p) = config_path {
                overview.push(ServiceDetailField {
                    label: "主配置".to_string(),
                    value: p.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let mut sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: overview,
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
                    reason: config_items
                        .is_empty()
                        .then(|| "未读取到主配置文件内容".to_string()),
                    fields: Vec::new(),
                    items: config_items,
                },
            ];
            if let Some(u) = unit {
                sections.push(ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Logs,
                    title: "日志".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![ServiceDetailField {
                        label: "来源".to_string(),
                        value: format!("journalctl -u {u} -n 100 --no-pager"),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                });
            }
            (item.status, item.status_text.clone(), sections)
        }
        ServiceTarget::Unknown { identifier, detail } => {
            let mut overview_fields = vec![
                ServiceDetailField {
                    label: "标识".to_string(),
                    value: identifier.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                },
                ServiceDetailField {
                    label: "运行方式".to_string(),
                    value: item
                        .managed_label
                        .clone()
                        .unwrap_or_else(|| "待确认".to_string()),
                    state: Some("ok".to_string()),
                    mono: false,
                },
                ServiceDetailField {
                    label: "说明".to_string(),
                    value: detail.clone().unwrap_or_else(|| {
                        if !item.summary.trim().is_empty() {
                            item.summary.clone()
                        } else {
                            "通过通用工具发现的服务，可在核实管理方式后执行操作".to_string()
                        }
                    }),
                    state: Some("ok".to_string()),
                    mono: false,
                },
            ];
            if !item.evidence.is_empty() {
                overview_fields.push(ServiceDetailField {
                    label: "验证来源".to_string(),
                    value: item.evidence.join(" · "),
                    state: Some("ok".to_string()),
                    mono: false,
                });
            }

            let mut sections = vec![ServiceDetailSection {
                kind: ServiceDetailSectionKind::Overview,
                title: "概览".to_string(),
                state: Some("ok".to_string()),
                reason: None,
                fields: overview_fields,
                items: Vec::new(),
            }];

            if !item.ports.is_empty() {
                sections.push(ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Ports,
                    title: "监听端口".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: item
                        .ports
                        .iter()
                        .enumerate()
                        .map(|(idx, port)| ServiceDetailField {
                            label: format!("端口 {}", idx + 1),
                            value: port.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        })
                        .collect(),
                    items: Vec::new(),
                });
            }

            let mut config_items = Vec::new();
            for path in item.config_paths.iter().take(6) {
                let Some(safe_path) = sanitize_candidate_config_path(path) else {
                    continue;
                };
                let cmd = format!(
                    "[ -f {} ] && head -c {} {}",
                    shell_quote(&safe_path),
                    MAX_CONFIG_PREVIEW_BYTES,
                    shell_quote(&safe_path)
                );
                let label = std::path::Path::new(&safe_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&safe_path)
                    .to_string();
                match mgr.exec(session_id, &cmd, Duration::from_secs(6)).await {
                    Ok(res) if res.exit_code == Some(0) => {
                        let (clean, redacted) = sanitize_config_text(&res.stdout);
                        config_items.push(ServiceDetailConfigItem {
                            label,
                            path: safe_path,
                            source: Some("已核验配置".to_string()),
                            readable: true,
                            content: Some(clean),
                            redacted,
                            state: Some("ok".to_string()),
                        });
                    }
                    _ => {
                        config_items.push(ServiceDetailConfigItem {
                            label,
                            path: safe_path,
                            source: Some("已记录路径".to_string()),
                            readable: false,
                            content: None,
                            redacted: false,
                            state: Some("unread".to_string()),
                        });
                    }
                }
            }

            sections.push(ServiceDetailSection {
                kind: ServiceDetailSectionKind::ConfigFiles,
                title: "配置".to_string(),
                state: Some(if config_items.is_empty() {
                    "unread".to_string()
                } else {
                    "ok".to_string()
                }),
                reason: if config_items.is_empty() {
                    Some("尚未确认配置文件路径，可点击「检查」继续调查".to_string())
                } else {
                    None
                },
                fields: Vec::new(),
                items: config_items,
            });
            (item.status, item.status_text.clone(), sections)
        }
        _ => return Err("服务类型不匹配".into()),
    };
    finish_detail(item, session_id, now, status, status_text, sections)
}
