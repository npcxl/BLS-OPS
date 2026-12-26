use super::*;
/// 对单条服务执行只读复查（历史记录启用写操作前、写操作执行完成后）。
pub async fn reverify_service_live(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    item: &ServiceListItem,
    session_id: &str,
    permission_mode: PermissionMode,
) -> Result<ServiceListItem, String> {
    if !mgr.is_connected(session_id).await {
        return Err("目标服务器连接已断开，请先重新连接".to_string());
    }
    let now = crate::db::AppDb::now();
    let (status, status_text, next_target) = match &item.target {
        ServiceTarget::Docker { container_id, .. } => {
            validate_container(container_id).map_err(|e| e.to_string())?;
            let cfg = crate::docker::inspect_container(mgr, session_id, container_id)
                .await
                .map_err(|e| e.to_string())?;
            let st = map_docker_status(&cfg.state);
            (st, cfg.state, item.target.clone())
        }
        ServiceTarget::Compose {
            container_id: Some(cid),
            ..
        } => {
            validate_container(cid).map_err(|e| e.to_string())?;
            let cfg = crate::docker::inspect_container(mgr, session_id, cid)
                .await
                .map_err(|e| e.to_string())?;
            let st = map_docker_status(&cfg.state);
            (st, cfg.state, item.target.clone())
        }
        ServiceTarget::Systemd { unit } => {
            validate_unit(unit).map_err(|e| e.to_string())?;
            let raw = run_on_linux(
                mgr,
                session_id,
                &Capability::SystemdShowUnits {
                    units: vec![unit.clone()],
                },
            )
            .await
            .map_err(|e| e.to_string())?;
            let status_out = mgr
                .exec(
                    session_id,
                    &format!(
                        "systemctl show {} -p ActiveState,SubState --no-pager",
                        shell_quote(unit)
                    ),
                    Duration::from_secs(10),
                )
                .await
                .map_err(|e| e.to_string())?;
            let _ = raw;
            let mut active = "unknown".to_string();
            let mut sub = "unknown".to_string();
            for line in status_out.stdout.lines() {
                if let Some(v) = line.strip_prefix("ActiveState=") {
                    active = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("SubState=") {
                    sub = v.trim().to_string();
                }
            }
            let st = map_systemd_status(&active, &sub);
            (st, format!("{active} ({sub})"), item.target.clone())
        }
        ServiceTarget::NginxInstance {
            managed_by,
            unit,
            container_id,
            ..
        }
        | ServiceTarget::NginxSite {
            managed_by,
            unit,
            container_id,
            ..
        } => {
            if managed_by == "systemd" {
                if let Some(u) = unit.as_deref() {
                    validate_unit(u).map_err(|e| e.to_string())?;
                    let status_out = mgr
                        .exec(
                            session_id,
                            &format!(
                                "systemctl show {} -p ActiveState,SubState --no-pager",
                                shell_quote(u)
                            ),
                            Duration::from_secs(10),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    let mut active = "unknown".to_string();
                    let mut sub = "unknown".to_string();
                    for line in status_out.stdout.lines() {
                        if let Some(v) = line.strip_prefix("ActiveState=") {
                            active = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("SubState=") {
                            sub = v.trim().to_string();
                        }
                    }
                    let st = map_systemd_status(&active, &sub);
                    (st, format!("{active} ({sub})"), item.target.clone())
                } else {
                    (item.status, item.status_text.clone(), item.target.clone())
                }
            } else if managed_by == "docker" {
                if let Some(cid) = container_id.as_deref() {
                    validate_container(cid).map_err(|e| e.to_string())?;
                    let cfg = crate::docker::inspect_container(mgr, session_id, cid)
                        .await
                        .map_err(|e| e.to_string())?;
                    (
                        map_docker_status(&cfg.state),
                        cfg.state,
                        item.target.clone(),
                    )
                } else {
                    (item.status, item.status_text.clone(), item.target.clone())
                }
            } else {
                let test = crate::nginx::test_config(mgr, session_id)
                    .await
                    .map_err(|e| e.to_string())?;
                (
                    if test.success {
                        item.status
                    } else {
                        ServiceStatus::Failed
                    },
                    if test.success {
                        "配置校验通过".to_string()
                    } else {
                        "配置校验失败".to_string()
                    },
                    item.target.clone(),
                )
            }
        }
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
                .map_err(|e| format!("解析 Kubernetes 状态失败：{e}"))?;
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
            (st, st_text, item.target.clone())
        }
        ServiceTarget::Supervisor { program, .. } => {
            let prog = validate_managed_service_ident(program, "Supervisor 程序名")?;
            let res = mgr
                .exec(
                    session_id,
                    &format!("supervisorctl status -- {} 2>/dev/null", shell_quote(&prog)),
                    Duration::from_secs(8),
                )
                .await
                .map_err(|e| e.to_string())?;
            if let Some((_, state_str, _)) = parse_supervisor_status_lines(&res.stdout)
                .into_iter()
                .next()
            {
                (
                    map_supervisor_status(&state_str),
                    state_str,
                    item.target.clone(),
                )
            } else {
                (
                    ServiceStatus::Unknown,
                    "unknown".to_string(),
                    item.target.clone(),
                )
            }
        }
        ServiceTarget::Pm2 { app_name, .. } => {
            let app = validate_managed_service_ident(app_name, "PM2 应用名")?;
            let res = mgr
                .exec(session_id, "pm2 jlist 2>/dev/null", Duration::from_secs(8))
                .await
                .map_err(|e| e.to_string())?;
            let mut found: Option<(ServiceStatus, String)> = None;
            if let Ok(Value::Array(apps)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for entry in apps {
                    if entry.get("name").and_then(Value::as_str) == Some(app.as_str()) {
                        let raw = entry
                            .pointer("/pm2_env/status")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        found = Some((map_pm2_status(raw), raw.to_string()));
                        break;
                    }
                }
            }
            match found {
                Some((st, st_text)) => (st, st_text, item.target.clone()),
                None => (
                    ServiceStatus::Stopped,
                    "not found".to_string(),
                    item.target.clone(),
                ),
            }
        }
        ServiceTarget::Podman { container_id, .. } => {
            validate_container(container_id).map_err(|e| e.to_string())?;
            let res = mgr
                .exec(
                    session_id,
                    &format!(
                        "podman inspect {} --format '{{{{.State.Status}}}}' 2>/dev/null",
                        shell_quote(container_id)
                    ),
                    Duration::from_secs(8),
                )
                .await
                .map_err(|e| e.to_string())?;
            let raw = res.stdout.trim();
            if raw.is_empty() {
                (
                    ServiceStatus::Unknown,
                    "unknown".to_string(),
                    item.target.clone(),
                )
            } else {
                (map_docker_status(raw), raw.to_string(), item.target.clone())
            }
        }
        ServiceTarget::Swarm { service_name, .. } => {
            let name = validate_managed_service_ident(service_name, "Swarm 服务名")?;
            let res = mgr
                .exec(
                    session_id,
                    &format!(
                        "docker service ls --filter name={} --format '{{{{.Name}}}}|{{{{.Replicas}}}}' 2>/dev/null",
                        shell_quote(&name)
                    ),
                    Duration::from_secs(8),
                )
                .await
                .map_err(|e| e.to_string())?;
            let mut matched: Option<String> = None;
            for line in res.stdout.lines() {
                if let Some((n, rep)) = line.split_once('|') {
                    if n.trim() == name {
                        matched = Some(rep.trim().to_string());
                        break;
                    }
                }
            }
            match matched {
                Some(rep) => (map_swarm_replicas(&rep), rep, item.target.clone()),
                None => (
                    ServiceStatus::Unknown,
                    "unknown".to_string(),
                    item.target.clone(),
                ),
            }
        }
        ServiceTarget::Openrc { service, .. } => {
            let svc = validate_managed_service_ident(service, "OpenRC 服务名")?;
            let res = mgr
                .exec(
                    session_id,
                    &format!("rc-service {} status 2>&1", shell_quote(&svc)),
                    Duration::from_secs(8),
                )
                .await
                .map_err(|e| e.to_string())?;
            let lower = res.stdout.to_ascii_lowercase();
            let (st, text) = if lower.contains("started") {
                (ServiceStatus::Running, "started".to_string())
            } else if lower.contains("crashed") {
                (ServiceStatus::Failed, "crashed".to_string())
            } else if lower.contains("stopped") {
                (ServiceStatus::Stopped, "stopped".to_string())
            } else {
                (ServiceStatus::Unknown, res.stdout.trim().to_string())
            };
            (st, text, item.target.clone())
        }
        ServiceTarget::SystemdTimer { timer, .. } => {
            validate_unit(timer).map_err(|e| e.to_string())?;
            let res = mgr
                .exec(
                    session_id,
                    &format!(
                        "systemctl show {} -p ActiveState -p SubState --value 2>/dev/null",
                        shell_quote(timer)
                    ),
                    Duration::from_secs(8),
                )
                .await
                .map_err(|e| e.to_string())?;
            let mut lines = res.stdout.lines();
            let active = lines.next().unwrap_or("unknown").trim();
            let sub = lines.next().unwrap_or("unknown").trim();
            (
                map_systemd_status(active, sub),
                format!("{active} ({sub})"),
                item.target.clone(),
            )
        }
        ServiceTarget::Caddy {
            managed_by, unit, ..
        }
        | ServiceTarget::Apache {
            managed_by, unit, ..
        }
        | ServiceTarget::Haproxy {
            managed_by, unit, ..
        }
        | ServiceTarget::Traefik {
            managed_by, unit, ..
        } if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) => {
            let u = unit.as_deref().unwrap();
            validate_unit(u).map_err(|e| e.to_string())?;
            let res = mgr
                .exec(
                    session_id,
                    &format!(
                        "systemctl show {} -p ActiveState -p SubState --value 2>/dev/null",
                        shell_quote(u)
                    ),
                    Duration::from_secs(8),
                )
                .await
                .map_err(|e| e.to_string())?;
            let mut lines = res.stdout.lines();
            let active = lines.next().unwrap_or("unknown").trim();
            let sub = lines.next().unwrap_or("unknown").trim();
            (
                map_systemd_status(active, sub),
                format!("{active} ({sub})"),
                item.target.clone(),
            )
        }
        _ => (item.status, item.status_text.clone(), item.target.clone()),
    };

    let actions = compute_service_actions(&next_target, status, permission_mode, true, true);
    let updated = ServiceListItem {
        session_id: session_id.to_string(),
        status,
        status_text,
        target: next_target,
        actions,
        verified_at: now,
        from_history: false,
        config_paths: Vec::new(),
        ports: Vec::new(),
        evidence: Vec::new(),
        managed_label: None,
        ..item.clone()
    };
    registry.upsert_verified(updated.clone());
    Ok(updated)
}

/// 纯函数：从 `kubectl get ... -o json` 提取安全脱敏的 `service-detail.v1` sections。
/// 严格白名单：绝不读取 `env` / `envFrom` / `Secret` 数据或凭据。
pub fn k8s_detail_sections_from_json(
    value: &Value,
    context: Option<&str>,
    namespace: &str,
    resource_kind: &str,
    resource_name: &str,
) -> Vec<ServiceDetailSection> {
    let mut overview_fields = vec![
        ServiceDetailField {
            label: "资源类型".to_string(),
            value: resource_kind.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        },
        ServiceDetailField {
            label: "命名空间".to_string(),
            value: namespace.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        },
        ServiceDetailField {
            label: "资源名称".to_string(),
            value: resource_name.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        },
    ];
    if let Some(ctx) = context {
        overview_fields.push(ServiceDetailField {
            label: "集群上下文".to_string(),
            value: ctx.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        });
    }

    let desired = value
        .pointer("/spec/replicas")
        .and_then(Value::as_i64)
        .or_else(|| {
            value
                .pointer("/status/desiredNumberScheduled")
                .and_then(Value::as_i64)
        })
        .map(|v| v.to_string());
    let ready = value
        .pointer("/status/readyReplicas")
        .and_then(Value::as_i64)
        .or_else(|| value.pointer("/status/numberReady").and_then(Value::as_i64))
        .map(|v| v.to_string());
    let phase = value
        .pointer("/status/phase")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut runtime_fields = Vec::new();
    if let Some(p) = phase {
        runtime_fields.push(ServiceDetailField {
            label: "阶段".to_string(),
            value: p,
            state: Some("ok".to_string()),
            mono: false,
        });
    }
    if let (Some(r), Some(d)) = (ready, desired) {
        runtime_fields.push(ServiceDetailField {
            label: "副本状态".to_string(),
            value: format!("{r} / {d} Ready"),
            state: Some("ok".to_string()),
            mono: true,
        });
    }
    if let Some(svc_name) = value.pointer("/spec/serviceName").and_then(Value::as_str) {
        if !svc_name.is_empty() {
            overview_fields.push(ServiceDetailField {
                label: "无头服务".to_string(),
                value: svc_name.to_string(),
                state: Some("ok".to_string()),
                mono: true,
            });
        }
    }
    if let Some(schedule) = value.pointer("/spec/schedule").and_then(Value::as_str) {
        runtime_fields.push(ServiceDetailField {
            label: "调度周期".to_string(),
            value: schedule.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        });
    }
    if let Some(suspend) = value.pointer("/spec/suspend").and_then(Value::as_bool) {
        runtime_fields.push(ServiceDetailField {
            label: "暂停状态".to_string(),
            value: if suspend { "已暂停" } else { "运行中" }.to_string(),
            state: Some("ok".to_string()),
            mono: false,
        });
    }
    if let Some(last_sched) = value
        .pointer("/status/lastScheduleTime")
        .and_then(Value::as_str)
    {
        runtime_fields.push(ServiceDetailField {
            label: "最近调度".to_string(),
            value: last_sched.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        });
    }
    if resource_kind.eq_ignore_ascii_case("job") {
        let active = value
            .pointer("/status/active")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let succeeded = value
            .pointer("/status/succeeded")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let failed = value
            .pointer("/status/failed")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        runtime_fields.push(ServiceDetailField {
            label: "任务统计".to_string(),
            value: format!("active={active} · succeeded={succeeded} · failed={failed}"),
            state: Some("ok".to_string()),
            mono: true,
        });
    }
    if resource_kind.eq_ignore_ascii_case("service") {
        if let Some(svc_type) = value.pointer("/spec/type").and_then(Value::as_str) {
            runtime_fields.push(ServiceDetailField {
                label: "服务类型".to_string(),
                value: svc_type.to_string(),
                state: Some("ok".to_string()),
                mono: true,
            });
        }
        if let Some(cip) = value.pointer("/spec/clusterIP").and_then(Value::as_str) {
            runtime_fields.push(ServiceDetailField {
                label: "ClusterIP".to_string(),
                value: cip.to_string(),
                state: Some("ok".to_string()),
                mono: true,
            });
        }
    }
    if resource_kind.eq_ignore_ascii_case("ingress") {
        if let Some(cls) = value
            .pointer("/spec/ingressClassName")
            .and_then(Value::as_str)
        {
            runtime_fields.push(ServiceDetailField {
                label: "IngressClass".to_string(),
                value: cls.to_string(),
                state: Some("ok".to_string()),
                mono: true,
            });
        }
    }
    if let Some(created) = value
        .pointer("/metadata/creationTimestamp")
        .and_then(Value::as_str)
    {
        runtime_fields.push(ServiceDetailField {
            label: "创建时间".to_string(),
            value: created.to_string(),
            state: Some("ok".to_string()),
            mono: true,
        });
    }

    let containers = value
        .pointer("/spec/template/spec/containers")
        .or_else(|| value.pointer("/spec/jobTemplate/spec/template/spec/containers"))
        .or_else(|| value.pointer("/spec/containers"))
        .and_then(Value::as_array);
    let mut port_fields = Vec::new();
    let mut mount_fields = Vec::new();
    let mut config_items = Vec::new();

    if resource_kind.eq_ignore_ascii_case("service") {
        if let Some(ports) = value.pointer("/spec/ports").and_then(Value::as_array) {
            for p in ports {
                let port = p.get("port").and_then(Value::as_u64).unwrap_or(0);
                let target_port = p
                    .get("targetPort")
                    .map(|v| match v {
                        Value::Number(n) => n.to_string(),
                        Value::String(s) => s.clone(),
                        _ => String::new(),
                    })
                    .unwrap_or_default();
                let proto = p.get("protocol").and_then(Value::as_str).unwrap_or("TCP");
                let node_port = p
                    .get("nodePort")
                    .and_then(Value::as_u64)
                    .map(|np| format!(" (NodePort {np})"))
                    .unwrap_or_default();
                let pname = p
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("port");
                port_fields.push(ServiceDetailField {
                    label: pname.to_string(),
                    value: format!("{port} -> {target_port}/{proto}{node_port}"),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
        }
    }
    if resource_kind.eq_ignore_ascii_case("ingress") {
        if let Some(rules) = value.pointer("/spec/rules").and_then(Value::as_array) {
            for r in rules {
                let host = r.get("host").and_then(Value::as_str).unwrap_or("*");
                if let Some(paths) = r.pointer("/http/paths").and_then(Value::as_array) {
                    for p in paths {
                        let path = p.get("path").and_then(Value::as_str).unwrap_or("/");
                        let backend_svc = p
                            .pointer("/backend/service/name")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let backend_port = p
                            .pointer("/backend/service/port/number")
                            .and_then(Value::as_u64)
                            .map(|n| n.to_string())
                            .or_else(|| {
                                p.pointer("/backend/service/port/name")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .unwrap_or_default();
                        port_fields.push(ServiceDetailField {
                            label: format!("{host}{path}"),
                            value: if backend_port.is_empty() {
                                backend_svc.to_string()
                            } else {
                                format!("{backend_svc}:{backend_port}")
                            },
                            state: Some("ok".to_string()),
                            mono: true,
                        });
                    }
                }
            }
        }
    }

    if let Some(list) = containers {
        for c in list {
            let cname = c.get("name").and_then(Value::as_str).unwrap_or("container");
            if let Some(img) = c.get("image").and_then(Value::as_str) {
                runtime_fields.push(ServiceDetailField {
                    label: format!("镜像 ({cname})"),
                    value: img.to_string(),
                    state: Some("ok".to_string()),
                    mono: true,
                });
            }
            if let Some(ports) = c.get("ports").and_then(Value::as_array) {
                for p in ports {
                    if let Some(cp) = p.get("containerPort").and_then(Value::as_u64) {
                        let proto = p.get("protocol").and_then(Value::as_str).unwrap_or("TCP");
                        port_fields.push(ServiceDetailField {
                            label: cname.to_string(),
                            value: format!("{cp}/{proto}"),
                            state: Some("ok".to_string()),
                            mono: true,
                        });
                    }
                }
            }
            if let Some(mounts) = c.get("volumeMounts").and_then(Value::as_array) {
                for m in mounts {
                    let name = m.get("name").and_then(Value::as_str).unwrap_or("");
                    let path = m.get("mountPath").and_then(Value::as_str).unwrap_or("");
                    if !path.is_empty() {
                        mount_fields.push(ServiceDetailField {
                            label: if name.is_empty() {
                                cname.to_string()
                            } else {
                                name.to_string()
                            },
                            value: path.to_string(),
                            state: Some("ok".to_string()),
                            mono: true,
                        });
                    }
                }
            }
        }
    }

    // 仅记录引用的 ConfigMap 名称（绝不读取 Secret 内容或环境变量值）。
    let volumes = value
        .pointer("/spec/template/spec/volumes")
        .or_else(|| value.pointer("/spec/volumes"))
        .and_then(Value::as_array);
    if let Some(vols) = volumes {
        for v in vols {
            if let Some(cm) = v.pointer("/configMap/name").and_then(Value::as_str) {
                config_items.push(ServiceDetailConfigItem {
                    label: format!("ConfigMap: {cm}"),
                    path: format!("k8s://{namespace}/configmap/{cm}"),
                    source: Some("Kubernetes ConfigMap".to_string()),
                    readable: false,
                    content: None,
                    redacted: false,
                    state: Some("unread".to_string()),
                });
            }
        }
    }

    vec![
        ServiceDetailSection {
            kind: ServiceDetailSectionKind::Overview,
            title: "概览".to_string(),
            state: Some("ok".to_string()),
            reason: None,
            fields: overview_fields,
            items: Vec::new(),
        },
        ServiceDetailSection {
            kind: ServiceDetailSectionKind::Runtime,
            title: "运行状态".to_string(),
            state: Some(if runtime_fields.is_empty() {
                "unavailable".to_string()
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
            reason: port_fields.is_empty().then(|| "未声明容器端口".to_string()),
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
            reason: mount_fields.is_empty().then(|| "无卷挂载".to_string()),
            fields: mount_fields,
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
            reason: config_items
                .is_empty()
                .then(|| "环境变量与 Secret 已按安全策略隐藏，未读取额外配置".to_string()),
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
                value: format!("kubectl logs -n {namespace} {resource_kind}/{resource_name}"),
                state: Some("ok".to_string()),
                mono: true,
            }],
            items: Vec::new(),
        },
    ]
}

pub(super) fn is_readable_config_filename(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        ".conf",
        ".cnf",
        ".ini",
        ".yaml",
        ".yml",
        ".toml",
        ".json",
        ".cfg",
        ".properties",
        ".xml",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

/// 从容器绑定挂载中发现宿主机配置文件并做只读脱敏预览（限 4 份，跳过私钥/敏感文件名）。
pub(super) async fn collect_mounted_config_items(
    mgr: &SshSessionManager,
    session_id: &str,
    mounts: &[crate::docker::ContainerMount],
) -> Vec<ServiceDetailConfigItem> {
    let mut items = Vec::new();
    for m in mounts {
        if items.len() >= 4 {
            break;
        }
        if !m.source.starts_with('/') {
            continue;
        }
        let lower_src = m.source.to_ascii_lowercase();
        let lower_dst = m.destination.to_ascii_lowercase();
        if lower_src.contains("secret")
            || lower_src.contains("password")
            || lower_src.ends_with(".key")
            || lower_src.ends_with(".pem")
            || lower_src.ends_with(".env")
        {
            continue;
        }
        let looks_like_config = is_readable_config_filename(&m.source)
            || lower_dst.contains("/etc/")
            || lower_dst.contains("/conf")
            || lower_dst.contains("/config");
        if !looks_like_config {
            continue;
        }
        let mut content = None;
        let mut redacted = false;
        let mut state = "unread".to_string();
        if is_readable_config_filename(&m.source) {
            if let Ok(raw) = run_capability(
                mgr,
                session_id,
                &Capability::ReadFile {
                    path: m.source.clone(),
                },
            )
            .await
            {
                let (clean, red) = sanitize_config_text(&raw);
                content = Some(clean);
                redacted = red;
                state = "ok".to_string();
            }
        }
        items.push(ServiceDetailConfigItem {
            label: format!("挂载配置 ({})", m.destination),
            path: m.source.clone(),
            source: Some("Docker mount".to_string()),
            readable: true,
            content,
            redacted,
            state: Some(state),
        });
    }
    items
}

pub(super) async fn existing_config_paths(
    mgr: &SshSessionManager,
    session_id: &str,
    candidate_paths: &[String],
) -> HashSet<String> {
    let mut existing_paths: HashSet<String> = HashSet::new();
    if !candidate_paths.is_empty() {
        let quoted: Vec<String> = candidate_paths.iter().map(|p| shell_quote(p)).collect();
        let probe_cmd = format!(
            "for p in {}; do [ -f \"$p\" ] && printf '%s\\n' \"$p\"; done",
            quoted.join(" ")
        );
        if let Ok(res) = mgr
            .exec(session_id, &probe_cmd, Duration::from_secs(6))
            .await
        {
            for line in res.stdout.lines() {
                let p = line.trim();
                if !p.is_empty() {
                    existing_paths.insert(p.to_string());
                }
            }
        }
    }
    existing_paths
}

pub(super) fn compose_config_path(path: &str, working_dir: Option<&str>) -> Option<String> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    if path.starts_with('/') {
        return Some(path.to_owned());
    }
    let base =
        working_dir.filter(|base| base.starts_with('/') && !base.chars().any(char::is_control))?;
    Some(crate::ssh::posix_join(base, path))
}
