use super::*;
pub(super) async fn processes_detail(
    mgr: &SshSessionManager,
    item: &ServiceListItem,
    session_id: &str,
    now: i64,
) -> Result<ServiceDetailPayload, String> {
    let (status, status_text, sections) = match &item.target {
        ServiceTarget::K8s {
            context,
            namespace,
            resource_kind,
            resource_name,
        } => {
            let ns = validate_k8s_ident(namespace, "namespace")?;
            let rk = validate_k8s_ident(resource_kind, "kind")?.to_ascii_lowercase();
            let rn = validate_k8s_ident(resource_name, "name")?;
            let ctx_flag = match context.as_deref().filter(|v| !v.trim().is_empty()) {
                Some(ctx) => format!(
                    "--context {} ",
                    shell_quote(&validate_k8s_ident(ctx, "context")?)
                ),
                None => String::new(),
            };
            let res = mgr
                .exec(
                    session_id,
                    &k8s_get_resource_command(&ctx_flag, &rk, &rn, &ns),
                    Duration::from_secs(12),
                )
                .await
                .map_err(|e| e.to_string())?;
            let json: Value = serde_json::from_str(&res.stdout)
                .map_err(|e| format!("解析 Kubernetes 资源详情失败：{e}"))?;
            let phase = json.pointer("/status/phase").and_then(Value::as_str);
            let desired = json
                .pointer("/spec/replicas")
                .and_then(Value::as_i64)
                .unwrap_or(1);
            let ready = json
                .pointer("/status/readyReplicas")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let st = map_k8s_status(ready, desired, phase);
            let st_text = phase
                .map(str::to_string)
                .unwrap_or_else(|| format!("{ready}/{desired} Ready"));
            let sections =
                k8s_detail_sections_from_json(&json, context.as_deref(), &ns, resource_kind, &rn);
            (st, st_text, sections)
        }
        ServiceTarget::Supervisor {
            program,
            config_path,
        } => {
            let prog = validate_managed_service_ident(program, "Supervisor 程序名")?;
            let status_res = mgr
                .exec(
                    session_id,
                    &format!("supervisorctl status -- {} 2>/dev/null", shell_quote(&prog)),
                    Duration::from_secs(8),
                )
                .await
                .ok();
            let (st, st_text, detail_line) = status_res
                .as_ref()
                .and_then(|r| parse_supervisor_status_lines(&r.stdout).into_iter().next())
                .map(|(_, s, d)| (map_supervisor_status(&s), s, d))
                .unwrap_or_else(|| (item.status, item.status_text.clone(), String::new()));

            // 定位包含 [program:<name>] 的 Supervisor 配置文件
            let mut found_path = config_path.clone();
            if found_path.is_none() {
                let prog_base = prog.split(':').next().unwrap_or(&prog);
                let grep_cmd = format!(
                    "grep -rlF {} /etc/supervisor/conf.d /etc/supervisord.d /etc/supervisord.conf /etc/supervisor/supervisord.conf 2>/dev/null | head -n 1",
                    shell_quote(&format!("[program:{prog_base}]"))
                );
                if let Ok(r) = mgr
                    .exec(session_id, &grep_cmd, Duration::from_secs(6))
                    .await
                {
                    let p = r.stdout.trim();
                    if p.starts_with('/') {
                        found_path = Some(p.to_string());
                    }
                }
            }
            let mut config_items = Vec::new();
            if let Some(ref path) = found_path {
                let raw = run_capability(
                    mgr,
                    session_id,
                    &Capability::ReadFile { path: path.clone() },
                )
                .await
                .ok();
                let (content, redacted) = match raw {
                    Some(text) => {
                        let (c, r) = sanitize_config_text(&text);
                        (Some(c), r)
                    }
                    None => (None, false),
                };
                let cfg_state = if content.is_some() { "ok" } else { "unread" }.to_string();
                config_items.push(ServiceDetailConfigItem {
                    label: format!("Supervisor 配置 ({prog})"),
                    path: path.clone(),
                    source: Some("Supervisor".to_string()),
                    readable: true,
                    content,
                    redacted,
                    state: Some(cfg_state),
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
                            label: "程序名".to_string(),
                            value: prog.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "托管方式".to_string(),
                            value: "Supervisor".to_string(),
                            state: Some("ok".to_string()),
                            mono: false,
                        },
                    ],
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Runtime,
                    title: "运行状态".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![
                        ServiceDetailField {
                            label: "状态".to_string(),
                            value: st_text.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "进程信息".to_string(),
                            value: if detail_line.is_empty() {
                                "—".to_string()
                            } else {
                                detail_line
                            },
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
                        .then(|| "未在常见 Supervisor 目录定位到程序配置文件".to_string()),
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
                        value: format!("supervisorctl tail -100 {prog}"),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                },
            ];
            (st, st_text, sections)
        }
        ServiceTarget::Pm2 {
            app_name,
            pm_id,
            exec_path,
            cwd,
        } => {
            let app = validate_managed_service_ident(app_name, "PM2 应用名")?;
            let mut st = item.status;
            let mut st_text = item.status_text.clone();
            let mut exec_mode = String::new();
            let mut live_exec_path = exec_path.clone();
            let mut live_cwd = cwd.clone();
            if let Ok(res) = mgr
                .exec(session_id, "pm2 jlist 2>/dev/null", Duration::from_secs(8))
                .await
            {
                if let Ok(Value::Array(apps)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                    for entry in apps {
                        if entry.get("name").and_then(Value::as_str) == Some(app.as_str()) {
                            let raw = entry
                                .pointer("/pm2_env/status")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown");
                            st = map_pm2_status(raw);
                            st_text = raw.to_string();
                            exec_mode = entry
                                .pointer("/pm2_env/exec_mode")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if live_exec_path.is_none() {
                                live_exec_path = entry
                                    .pointer("/pm2_env/pm_exec_path")
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                            }
                            if live_cwd.is_none() {
                                live_cwd = entry
                                    .pointer("/pm2_env/pm_cwd")
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                            }
                            break;
                        }
                    }
                }
            }

            let mut config_items = Vec::new();
            if let Some(ref dir) = live_cwd {
                if dir.starts_with('/') {
                    for fname in [
                        "ecosystem.config.js",
                        "ecosystem.config.cjs",
                        "ecosystem.config.mjs",
                        "ecosystem.config.json",
                        "package.json",
                    ] {
                        let candidate = crate::ssh::posix_join(dir, fname);
                        if let Ok(raw) = run_capability(
                            mgr,
                            session_id,
                            &Capability::ReadFile {
                                path: candidate.clone(),
                            },
                        )
                        .await
                        {
                            let (clean, red) = sanitize_config_text(&raw);
                            config_items.push(ServiceDetailConfigItem {
                                label: format!("PM2 配置 ({fname})"),
                                path: candidate,
                                source: Some("PM2 cwd".to_string()),
                                readable: true,
                                content: Some(clean),
                                redacted: red,
                                state: Some("ok".to_string()),
                            });
                            if config_items.len() >= 2 {
                                break;
                            }
                        }
                    }
                }
            }
            let mut overview = vec![ServiceDetailField {
                label: "应用名称".to_string(),
                value: app.clone(),
                state: Some("ok".to_string()),
                mono: true,
            }];
            if let Some(id) = pm_id {
                overview.push(ServiceDetailField {
                    label: "PM2 ID".to_string(),
                    value: id.to_string(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            if let Some(ref p) = live_exec_path {
                overview.push(ServiceDetailField {
                    label: "入口脚本".to_string(),
                    value: p.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            if let Some(ref dir) = live_cwd {
                overview.push(ServiceDetailField {
                    label: "工作目录".to_string(),
                    value: dir.clone(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            let mut runtime = vec![ServiceDetailField {
                label: "状态".to_string(),
                value: st_text.clone(),
                state: Some("ok".to_string()),
                mono: true,
            }];
            if !exec_mode.is_empty() {
                runtime.push(ServiceDetailField {
                    label: "运行模式".to_string(),
                    value: exec_mode,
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
                    state: Some(
                        if config_items.is_empty() {
                            "unread"
                        } else {
                            "ok"
                        }
                        .to_string(),
                    ),
                    reason: config_items.is_empty().then(|| {
                        "安全摘要已隐藏环境变量；工作目录中未检测到 ecosystem.config.*".to_string()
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
                        value: format!("pm2 logs {app} --lines 100 --nostream"),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                },
            ];
            (st, st_text, sections)
        }
        ServiceTarget::Podman {
            container_id,
            container_name,
            image,
        } => {
            validate_container(container_id).map_err(|e| e.to_string())?;
            let res = mgr
                .exec(
                    session_id,
                    &format!("podman inspect {} 2>/dev/null", shell_quote(container_id)),
                    Duration::from_secs(10),
                )
                .await
                .ok();
            let parsed = res.as_ref().and_then(|r| {
                serde_json::from_str::<Value>(r.stdout.trim())
                    .ok()
                    .and_then(|v| v.as_array().and_then(|a| a.first()).cloned())
            });
            let state_raw = parsed
                .as_ref()
                .and_then(|v| v.pointer("/State/Status").and_then(Value::as_str))
                .unwrap_or("unknown")
                .to_string();
            let live_image = parsed
                .as_ref()
                .and_then(|v| v.pointer("/ImageName").and_then(Value::as_str))
                .map(str::to_string)
                .or_else(|| image.clone())
                .unwrap_or_else(|| "-".to_string());
            let st = map_docker_status(&state_raw);
            let mut mount_fields = Vec::new();
            if let Some(mounts) = parsed
                .as_ref()
                .and_then(|v| v.pointer("/Mounts").and_then(Value::as_array))
            {
                for m in mounts {
                    let src = m.get("Source").and_then(Value::as_str).unwrap_or("");
                    let dst = m.get("Destination").and_then(Value::as_str).unwrap_or("");
                    if !dst.is_empty() {
                        mount_fields.push(ServiceDetailField {
                            label: if src.is_empty() {
                                "mount".to_string()
                            } else {
                                src.to_string()
                            },
                            value: dst.to_string(),
                            state: Some("ok".to_string()),
                            mono: true,
                        });
                    }
                }
            }
            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![
                        ServiceDetailField {
                            label: "容器名称".to_string(),
                            value: container_name.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "容器 ID".to_string(),
                            value: container_id.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "镜像".to_string(),
                            value: live_image,
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                    ],
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Runtime,
                    title: "运行状态".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![ServiceDetailField {
                        label: "状态".to_string(),
                        value: state_raw.clone(),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Mounts,
                    title: "挂载".to_string(),
                    state: Some(
                        if mount_fields.is_empty() {
                            "unavailable"
                        } else {
                            "ok"
                        }
                        .to_string(),
                    ),
                    reason: mount_fields
                        .is_empty()
                        .then(|| "无卷或绑定挂载".to_string()),
                    fields: mount_fields,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Logs,
                    title: "日志".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![ServiceDetailField {
                        label: "来源".to_string(),
                        value: format!("podman logs --tail 100 {container_name}"),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                },
            ];
            (st, state_raw, sections)
        }
        ServiceTarget::Swarm {
            service_id,
            service_name,
            image,
            mode,
        } => {
            let name = validate_managed_service_ident(service_name, "Swarm 服务名")?;
            let inspect = mgr
                .exec(
                    session_id,
                    &format!("docker service inspect {} 2>/dev/null", shell_quote(&name)),
                    Duration::from_secs(10),
                )
                .await
                .ok()
                .and_then(|r| {
                    serde_json::from_str::<Value>(r.stdout.trim())
                        .ok()
                        .and_then(|v| v.as_array().and_then(|a| a.first()).cloned())
                });
            let mut port_fields = Vec::new();
            if let Some(ports) = inspect
                .as_ref()
                .and_then(|v| v.pointer("/Endpoint/Ports").and_then(Value::as_array))
            {
                for p in ports {
                    let pub_p = p.get("PublishedPort").and_then(Value::as_u64).unwrap_or(0);
                    let tgt_p = p.get("TargetPort").and_then(Value::as_u64).unwrap_or(0);
                    let proto = p.get("Protocol").and_then(Value::as_str).unwrap_or("tcp");
                    if tgt_p > 0 {
                        port_fields.push(ServiceDetailField {
                            label: format!("{proto}"),
                            value: format!("{pub_p} -> {tgt_p}/{proto}"),
                            state: Some("ok".to_string()),
                            mono: true,
                        });
                    }
                }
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
                            value: service_name.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "标识".to_string(),
                            value: service_id.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "运行模式".to_string(),
                            value: mode.clone().unwrap_or_else(|| "replicated".to_string()),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "镜像".to_string(),
                            value: image.clone().unwrap_or_else(|| "-".to_string()),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                    ],
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Ports,
                    title: "端口".to_string(),
                    state: Some(
                        if port_fields.is_empty() {
                            "unavailable"
                        } else {
                            "ok"
                        }
                        .to_string(),
                    ),
                    reason: port_fields
                        .is_empty()
                        .then(|| "未暴露宿主机端口".to_string()),
                    fields: port_fields,
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Logs,
                    title: "日志".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![ServiceDetailField {
                        label: "来源".to_string(),
                        value: format!("docker service logs --tail 100 {name}"),
                        state: Some("ok".to_string()),
                        mono: true,
                    }],
                    items: Vec::new(),
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
        _ => return Err("服务类型不匹配".into()),
    };
    finish_detail(item, session_id, now, status, status_text, sections)
}
