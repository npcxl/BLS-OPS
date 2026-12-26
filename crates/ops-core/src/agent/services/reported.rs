use super::*;
pub fn parse_reported_status(raw: Option<&str>) -> (ServiceStatus, &'static str) {
    match raw.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "running" | "active" | "up" | "online" | "运行中" => (ServiceStatus::Running, "运行中"),
        "stopped" | "inactive" | "exited" | "dead" | "已停止" => {
            (ServiceStatus::Stopped, "已停止")
        }
        "failed" | "error" | "crashed" | "异常" | "失败" => (ServiceStatus::Failed, "异常"),
        "restarting" | "activating" | "重启中" => (ServiceStatus::Restarting, "重启中"),
        "degraded" | "partial" | "降级" => (ServiceStatus::Degraded, "降级"),
        "enabled" | "已启用" => (ServiceStatus::Enabled, "已启用"),
        "disabled" | "已禁用" => (ServiceStatus::Disabled, "已禁用"),
        "detected" | "process" | "检测到进程" => (ServiceStatus::Running, "检测到进程"),
        _ => (ServiceStatus::Unknown, "待确认"),
    }
}

/// 严格校验 AI 上报的配置路径：仅接受绝对 POSIX 文件路径，拒绝相对路径、上级目录跳转与控制字符。
pub fn sanitize_candidate_config_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with('/')
        || trimmed.len() > 512
        || trimmed.contains("..")
        || trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '\n' | '\r' | '\0' | '`' | '$' | ';' | '|'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

pub(super) fn clean_short_list(
    items: &[String],
    max_items: usize,
    max_chars: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for raw in items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clipped: String = trimmed.chars().take(max_chars).collect();
        if !out.contains(&clipped) {
            out.push(clipped);
        }
        if out.len() >= max_items {
            break;
        }
    }
    out
}

/// 测试/离线环境使用：按纯规则校验结构化目标并注册 AI 上报的通用服务（不做远端 SSH 验证）。
pub fn register_reported_services_offline(
    registry: &ServiceRegistry,
    task_id: &str,
    workspace_id: Option<&str>,
    server_id: Option<&str>,
    server_name: &str,
    session_id: &str,
    permission_mode: PermissionMode,
    inputs: &[ReportedServiceInput],
) -> Vec<ServiceListItem> {
    let now = crate::db::AppDb::now();
    let mut items = Vec::new();
    for input in inputs.iter().take(40) {
        let name = input.name.trim();
        if name.is_empty() {
            continue;
        }
        let (status, default_text) = parse_reported_status(input.status.as_deref());
        let status_text = input
            .status_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_text)
            .chars()
            .take(48)
            .collect::<String>();
        let mut config_paths: Vec<String> = Vec::new();
        for p in &input.config_paths {
            if let Some(clean) = sanitize_candidate_config_path(p) {
                if !config_paths.contains(&clean) {
                    config_paths.push(clean);
                }
                if config_paths.len() >= 8 {
                    break;
                }
            }
        }
        let ports = clean_short_list(&input.ports, 8, 48);
        let evidence = clean_short_list(&input.evidence, 6, 80);
        let (target, managed_label) = resolve_reported_target_static(name, input);
        let kind = target.service_kind();
        let actions = compute_service_actions(&target, status, permission_mode, true, true);
        let summary = input
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(180).collect::<String>())
            .unwrap_or_else(|| {
                if !ports.is_empty() {
                    format!("监听 {}", ports.join("、"))
                } else {
                    status_text.clone()
                }
            });
        items.push(ServiceListItem {
            service_id: registry.next_id("svc"),
            workspace_id: workspace_id.map(str::to_string),
            server_id: server_id.map(str::to_string),
            server_name: server_name.to_string(),
            session_id: session_id.to_string(),
            kind,
            name: name.chars().take(120).collect(),
            status,
            status_text,
            summary,
            target,
            actions,
            verified_at: now,
            from_history: false,
            config_paths,
            ports,
            evidence,
            managed_label,
        });
    }
    if !items.is_empty() {
        registry.register_for_task(task_id, items.clone());
    }
    items
}

pub(super) fn resolve_reported_target_static(
    name: &str,
    input: &ReportedServiceInput,
) -> (ServiceTarget, Option<String>) {
    let target_type = input
        .target
        .as_ref()
        .and_then(|t| t.r#type.as_deref())
        .or(input.kind.as_deref())
        .unwrap_or("unknown")
        .trim()
        .to_ascii_lowercase();
    let t = input.target.as_ref();

    match target_type.as_str() {
        "systemd" => {
            if let Some(unit) = t
                .and_then(|v| v.unit.as_deref())
                .and_then(|u| validate_unit(u).ok())
            {
                return (
                    ServiceTarget::Systemd {
                        unit: unit.to_string(),
                    },
                    Some("systemd".to_string()),
                );
            }
        }
        "docker" => {
            if let Some(cid) = t
                .and_then(|v| v.container_id.as_deref())
                .and_then(|id| validate_container(id).ok())
            {
                let cname = t
                    .and_then(|v| v.container_name.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(name)
                    .to_string();
                return (
                    ServiceTarget::Docker {
                        container_id: cid.to_string(),
                        container_name: cname,
                        image: None,
                    },
                    Some("Docker".to_string()),
                );
            }
        }
        "k8s" | "kubernetes" | "k3s" => {
            if let (Some(ns), Some(rk), Some(rn)) = (
                t.and_then(|v| v.namespace.as_deref())
                    .and_then(|v| validate_k8s_ident(v, "namespace").ok()),
                t.and_then(|v| v.resource_kind.as_deref())
                    .and_then(|v| validate_k8s_ident(v, "kind").ok()),
                t.and_then(|v| v.resource_name.as_deref())
                    .and_then(|v| validate_k8s_ident(v, "name").ok()),
            ) {
                let context = t
                    .and_then(|v| v.context.as_deref())
                    .and_then(|c| validate_k8s_ident(c, "context").ok());
                return (
                    ServiceTarget::K8s {
                        context,
                        namespace: ns,
                        resource_kind: rk,
                        resource_name: rn,
                    },
                    Some("Kubernetes".to_string()),
                );
            }
        }
        "supervisor" => {
            if let Some(program) = t
                .and_then(|v| v.program.as_deref())
                .and_then(|p| validate_managed_service_ident(p, "program").ok())
            {
                return (
                    ServiceTarget::Supervisor {
                        program,
                        config_path: input
                            .config_paths
                            .first()
                            .and_then(|p| sanitize_candidate_config_path(p)),
                    },
                    Some("Supervisor".to_string()),
                );
            }
        }
        "pm2" => {
            if let Some(app_name) = t
                .and_then(|v| v.app_name.as_deref())
                .and_then(|p| validate_managed_service_ident(p, "pm2").ok())
            {
                return (
                    ServiceTarget::Pm2 {
                        app_name,
                        pm_id: None,
                        exec_path: None,
                        cwd: None,
                    },
                    Some("PM2".to_string()),
                );
            }
        }
        "process" => {
            return (
                ServiceTarget::Unknown {
                    identifier: t
                        .and_then(|v| v.identifier.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(name)
                        .to_string(),
                    detail: t
                        .and_then(|v| v.detail.clone())
                        .or_else(|| input.summary.clone()),
                },
                Some("进程 · 待确认".to_string()),
            );
        }
        _ => {}
    }

    let label = match target_type.as_str() {
        "" | "unknown" | "other" | "systemd" | "docker" | "k8s" | "kubernetes" | "k3s"
        | "supervisor" | "pm2" => Some("待确认".to_string()),
        "binary" => Some("二进制 · 待确认".to_string()),
        "script" => Some("脚本 · 待确认".to_string()),
        other => Some(other.chars().take(24).collect()),
    };
    (
        ServiceTarget::Unknown {
            identifier: t
                .and_then(|v| v.identifier.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(name)
                .to_string(),
            detail: t
                .and_then(|v| v.detail.clone())
                .or_else(|| input.summary.clone()),
        },
        label,
    )
}

/// 实时核验并注册 AI 通过通用工具自主探索发现的服务。
///
/// 安全与真实性边界：
/// - 若模型声明了可执行目标（systemd / docker / k8s），后端必须在当前 SSH 会话上实测存在才
///   放行对应类型化操作按钮；否则安全降级为 `ServiceTarget::Unknown`（仅详情 + 检查）。
/// - `configPaths` 逐条在当前服务器上做 `[ -f <path> ]` 实测存在性校验，不存在的路径不作为
///   可点击远程文件入口透出。
#[allow(clippy::too_many_arguments)]
pub async fn verify_reported_services_live(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    task_id: &str,
    workspace_id: Option<&str>,
    server_id: Option<&str>,
    server_name: &str,
    session_id: &str,
    permission_mode: PermissionMode,
    inputs: &[ReportedServiceInput],
) -> Vec<ServiceListItem> {
    let now = crate::db::AppDb::now();
    // 批量核验所有候选配置路径是否真实存在于当前服务器（单次 SSH 往返）。
    let mut candidate_paths = Vec::new();
    for input in inputs.iter().take(40) {
        for raw in input.config_paths.iter().take(8) {
            if let Some(clean) = sanitize_candidate_config_path(raw) {
                if !candidate_paths.contains(&clean) && candidate_paths.len() < 48 {
                    candidate_paths.push(clean);
                }
            }
        }
    }
    let existing_paths = existing_config_paths(mgr, session_id, &candidate_paths).await;
    // Resolve explicitly reported containers in one read-only batch, even when the
    // report only supplied a container name. Never bind an ambiguous target.
    let reports = &inputs[..inputs.len().min(40)];
    let mut inventory = Vec::new();
    if reports.iter().any(containers::is_container) {
        inventory = containers::list(mgr, session_id).await;
        inventory.retain(|container| reports.iter().any(|r| containers::matches(r, container)));
    }
    let metadata = containers::metadata(mgr, session_id, &inventory).await;

    let mut items = Vec::new();
    for input in inputs.iter().take(40) {
        let name = input.name.trim();
        if name.is_empty() {
            continue;
        }
        let (mut status, default_text) = parse_reported_status(input.status.as_deref());
        let mut status_text = input
            .status_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_text)
            .chars()
            .take(48)
            .collect::<String>();

        let mut config_paths: Vec<String> = input
            .config_paths
            .iter()
            .filter_map(|p| sanitize_candidate_config_path(p))
            .filter(|p| existing_paths.contains(p))
            .take(8)
            .collect();
        let mut ports = clean_short_list(&input.ports, 8, 48);
        let mut evidence = clean_short_list(&input.evidence, 6, 80);

        let (static_target, static_label) = resolve_reported_target_static(name, input);
        let (target, managed_label) = match static_target {
            ServiceTarget::Systemd { unit } => {
                let check_cmd = format!(
                    "systemctl show -p LoadState,ActiveState,SubState {} 2>/dev/null",
                    shell_quote(&unit)
                );
                let verified = mgr
                    .exec(session_id, &check_cmd, Duration::from_secs(5))
                    .await
                    .ok()
                    .filter(|r| r.exit_code == Some(0))
                    .and_then(|r| {
                        let mut load_state = "";
                        let mut active_state = "";
                        let mut sub_state = "";
                        for line in r.stdout.lines() {
                            if let Some(v) = line.strip_prefix("LoadState=") {
                                load_state = v.trim();
                            } else if let Some(v) = line.strip_prefix("ActiveState=") {
                                active_state = v.trim();
                            } else if let Some(v) = line.strip_prefix("SubState=") {
                                sub_state = v.trim();
                            }
                        }
                        if load_state.is_empty() || load_state == "not-found" {
                            None
                        } else {
                            Some((active_state.to_string(), sub_state.to_string()))
                        }
                    });
                if let Some((active, sub)) = verified {
                    status = map_systemd_status(&active, &sub);
                    status_text = format!("{active} ({sub})");
                    (ServiceTarget::Systemd { unit }, Some("systemd".to_string()))
                } else {
                    (
                        ServiceTarget::Unknown {
                            identifier: name.to_string(),
                            detail: input.summary.clone(),
                        },
                        Some("待确认".to_string()),
                    )
                }
            }
            _ if containers::is_container(input) => {
                if let Some((container, target)) = containers::resolve(input, &inventory, &metadata)
                {
                    status = map_docker_status(&container.state);
                    status_text = container.status.clone();
                    let observed_ports = containers::ports(container);
                    if !observed_ports.is_empty() {
                        ports = observed_ports;
                    }
                    for path in metadata.paths(&target) {
                        if !config_paths.contains(&path) {
                            config_paths.push(path);
                        }
                    }
                    for source in containers::evidence(&target) {
                        if !evidence.contains(&source) {
                            evidence.push(source);
                        }
                    }
                    let label = if matches!(target, ServiceTarget::Compose { .. }) {
                        "Compose"
                    } else {
                        "Docker"
                    };
                    (target, Some(label.to_string()))
                } else {
                    (
                        ServiceTarget::Unknown {
                            identifier: name.to_string(),
                            detail: input.summary.clone(),
                        },
                        Some("待确认".to_string()),
                    )
                }
            }
            ServiceTarget::K8s {
                context,
                namespace,
                resource_kind,
                resource_name,
            } => {
                let ctx_flag = match context.as_deref().filter(|v| !v.trim().is_empty()) {
                    Some(ctx) => format!("--context {} ", shell_quote(ctx)),
                    None => String::new(),
                };
                let rk_lower = resource_kind.to_ascii_lowercase();
                let check_cmd =
                    k8s_get_resource_command(&ctx_flag, &rk_lower, &resource_name, &namespace);
                let ok = mgr
                    .exec(session_id, &check_cmd, Duration::from_secs(8))
                    .await
                    .ok()
                    .is_some_and(|r| r.exit_code == Some(0) && !r.stdout.trim().is_empty());
                if ok {
                    (
                        ServiceTarget::K8s {
                            context,
                            namespace,
                            resource_kind,
                            resource_name,
                        },
                        Some("Kubernetes".to_string()),
                    )
                } else {
                    (
                        ServiceTarget::Unknown {
                            identifier: name.to_string(),
                            detail: input.summary.clone(),
                        },
                        Some("待确认".to_string()),
                    )
                }
            }
            other => (other, static_label),
        };

        let kind = target.service_kind();
        let actions = compute_service_actions(&target, status, permission_mode, true, true);
        let summary = input
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(180).collect::<String>())
            .unwrap_or_else(|| {
                if !ports.is_empty() {
                    format!("监听 {}", ports.join("、"))
                } else {
                    status_text.clone()
                }
            });

        items.push(ServiceListItem {
            service_id: registry.next_id("svc"),
            workspace_id: workspace_id.map(str::to_string),
            server_id: server_id.map(str::to_string),
            server_name: server_name.to_string(),
            session_id: session_id.to_string(),
            kind,
            name: name.chars().take(120).collect(),
            status,
            status_text,
            summary,
            target,
            actions,
            verified_at: now,
            from_history: false,
            config_paths,
            ports,
            evidence,
            managed_label,
        });
    }

    if !items.is_empty() {
        registry.register_for_task(task_id, items.clone());
    }
    items
}

/// 执行已验证的适配器计划，并在结束后执行只读状态复查。
pub async fn execute_adapter_plan(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    session_id: &str,
    plan: &AdapterPlan,
    item: &ServiceListItem,
    permission_mode: PermissionMode,
) -> ServiceActionResult {
    if !mgr.is_connected(session_id).await {
        return ServiceActionResult {
            state: "unverified".to_string(),
            message: "服务器连接已断开，操作未执行或结果待核实".to_string(),
            updated_item: None,
            detail_invalidated: false,
        };
    }

    let exec_result: Result<String, String> = match &plan.execution {
        AdapterExecution::Capability(cap) => run_capability(mgr, session_id, cap)
            .await
            .map_err(|e| e.to_string()),
        AdapterExecution::ValidatedCommand(cmd) => mgr
            .exec(session_id, cmd, Duration::from_secs(60))
            .await
            .map(|r| {
                if r.exit_code == Some(0) {
                    Ok(r.stdout)
                } else {
                    Err(if r.stderr.trim().is_empty() {
                        format!(
                            "退出码 {}",
                            r.exit_code
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "未知".to_string())
                        )
                    } else {
                        r.stderr.trim().to_string()
                    })
                }
            })
            .unwrap_or_else(|e| Err(e.to_string())),
    };

    match exec_result {
        Ok(_) => {
            // 执行完成后只读复查目标真实状态；若复查失败/断线则标记「结果待核实」。
            match reverify_service_live(mgr, registry, item, session_id, permission_mode).await {
                /*
                 * 命令退出码 0 不等于动作成功：重启后立刻崩掉的服务、被 OOM
                 * 杀掉的容器都会走到这里。状态是 `failed` 时不能报「已完成」，
                 * 只保留真实状态并标成「结果待核实」，让人自己决定下一步。
                 */
                Ok(fresh) if fresh.status == ServiceStatus::Failed => ServiceActionResult {
                    state: "unverified".to_string(),
                    message: format!(
                        "{}已执行，但复查显示服务异常（当前状态：{}）",
                        plan.summary, fresh.status_text
                    ),
                    updated_item: Some(fresh),
                    detail_invalidated: true,
                },
                Ok(fresh) => ServiceActionResult {
                    state: "succeeded".to_string(),
                    message: format!("{}完成（当前状态：{}）", plan.summary, fresh.status_text),
                    updated_item: Some(fresh),
                    detail_invalidated: true,
                },
                Err(reason) => ServiceActionResult {
                    state: "unverified".to_string(),
                    message: format!("命令已发出但状态复查失败（结果待核实）：{reason}"),
                    updated_item: None,
                    detail_invalidated: true,
                },
            }
        }
        Err(err) => {
            if !mgr.is_connected(session_id).await {
                return ServiceActionResult {
                    state: "unverified".to_string(),
                    message: format!("执行期间连接中断（结果待核实）：{err}"),
                    updated_item: None,
                    detail_invalidated: true,
                };
            }
            let fresh = reverify_service_live(mgr, registry, item, session_id, permission_mode)
                .await
                .ok();
            ServiceActionResult {
                state: "failed".to_string(),
                message: format!("{}失败：{err}", plan.summary),
                updated_item: fresh,
                detail_invalidated: true,
            }
        }
    }
}
