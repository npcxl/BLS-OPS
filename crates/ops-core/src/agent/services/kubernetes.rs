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
    // 4. Kubernetes（兼容标准 kubectl 与单机 k3s 的 `k3s kubectl`；不强依赖集群级 `get nodes` 权限）
    if matches!(kind_filter, "all" | "k8s") {
        let kube_probe = mgr
            .exec(
                session_id,
                "if command -v kubectl >/dev/null 2>&1 && kubectl config current-context >/dev/null 2>&1; then printf 'kubectl\\t'; kubectl config current-context 2>/dev/null || echo '__default__'; elif command -v k3s >/dev/null 2>&1; then printf 'k3s kubectl\\t'; k3s kubectl config current-context 2>/dev/null || echo '__default__'; elif command -v kubectl >/dev/null 2>&1; then printf 'kubectl\\t__default__\\n'; else exit 1; fi",
                Duration::from_secs(6),
            )
            .await
            .ok()
            .filter(|r| r.exit_code == Some(0));

        if let Some(probe) = kube_probe {
            let (kube_cmd, context) = parse_kube_probe(&probe.stdout);

            // 优先读取工作负载控制器（Deployment/StatefulSet/DaemonSet），无全集群权限时回退当前命名空间
            let mut workloads_items: Vec<Value> = Vec::new();
            for cmd in [
                format!("{kube_cmd} get deployments,statefulsets,daemonsets --all-namespaces -o json 2>/dev/null"),
                format!("{kube_cmd} get deployments,statefulsets,daemonsets -o json 2>/dev/null"),
            ] {
                if let Ok(res) = mgr.exec(session_id, &cmd, Duration::from_secs(12)).await {
                    if let Ok(json) = serde_json::from_str::<Value>(&res.stdout) {
                        if let Some(items) = json.get("items").and_then(Value::as_array) {
                            if !items.is_empty() {
                                workloads_items = items.clone();
                                break;
                            }
                        }
                    }
                }
            }

            let mut k8s_workloads_added = 0usize;
            for item in workloads_items.iter().take(60) {
                let rk = item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("Deployment")
                    .to_string();
                let ns = item
                    .pointer("/metadata/namespace")
                    .and_then(Value::as_str)
                    .unwrap_or("default")
                    .to_string();
                let rn = item
                    .pointer("/metadata/name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if rn.is_empty() {
                    continue;
                }
                let desired = item
                    .pointer("/spec/replicas")
                    .and_then(Value::as_i64)
                    .or_else(|| {
                        item.pointer("/status/desiredNumberScheduled")
                            .and_then(Value::as_i64)
                    })
                    .unwrap_or(1);
                let ready = item
                    .pointer("/status/readyReplicas")
                    .and_then(Value::as_i64)
                    .or_else(|| item.pointer("/status/numberReady").and_then(Value::as_i64))
                    .unwrap_or(0);
                let status = map_k8s_status(ready, desired, None);
                let summary = format!("{rk} · {ns} · {ready}/{desired} ready");
                if !matches_filter(&format!("k8s {ns}/{rn} {summary}")) {
                    continue;
                }
                let target = ServiceTarget::K8s {
                    context: context.clone(),
                    namespace: ns.clone(),
                    resource_kind: rk.clone(),
                    resource_name: rn.clone(),
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::K8s,
                    name: format!("{ns}/{rn}"),
                    status,
                    status_text: format!("{ready}/{desired} Ready"),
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
                k8s_workloads_added += 1;
            }

            // 按 `kind="k8s"` 查询或无控制器工作负载时，补充枚举 Pod、CronJob、Job、Service、Ingress（严格只读/安全动作）
            if kind_filter == "k8s" || k8s_workloads_added == 0 {
                let mut pod_items: Vec<Value> = Vec::new();
                for cmd in [
                    format!("{kube_cmd} get pods --all-namespaces -o json 2>/dev/null"),
                    format!("{kube_cmd} get pods -o json 2>/dev/null"),
                ] {
                    if let Ok(res) = mgr.exec(session_id, &cmd, Duration::from_secs(12)).await {
                        if let Ok(json) = serde_json::from_str::<Value>(&res.stdout) {
                            if let Some(items) = json.get("items").and_then(Value::as_array) {
                                if !items.is_empty() {
                                    pod_items = items.clone();
                                    break;
                                }
                            }
                        }
                    }
                }
                for pod in pod_items.iter().take(40) {
                    let ns = pod
                        .pointer("/metadata/namespace")
                        .and_then(Value::as_str)
                        .unwrap_or("default")
                        .to_string();
                    let rn = pod
                        .pointer("/metadata/name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if rn.is_empty() {
                        continue;
                    }
                    let phase = pod.pointer("/status/phase").and_then(Value::as_str);
                    let waiting_reason = pod
                        .pointer("/status/containerStatuses")
                        .and_then(Value::as_array)
                        .and_then(|arr| {
                            arr.iter().find_map(|cs| {
                                cs.pointer("/state/waiting/reason").and_then(Value::as_str)
                            })
                        });
                    let effective_phase = waiting_reason.or(phase);
                    let status = map_k8s_status(0, 1, effective_phase);
                    let status_text = effective_phase.unwrap_or("Unknown").to_string();
                    let summary = format!("Pod · {ns} · {status_text}");
                    if !matches_filter(&format!("k8s pod {ns}/{rn} {summary}")) {
                        continue;
                    }
                    let target = ServiceTarget::K8s {
                        context: context.clone(),
                        namespace: ns.clone(),
                        resource_kind: "Pod".to_string(),
                        resource_name: rn.clone(),
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::K8s,
                        name: format!("{ns}/{rn}"),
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

                // 补充枚举 CronJob / Job / Service / Ingress（按需只读展示）
                let mut extra_k8s_items: Vec<Value> = Vec::new();
                for cmd in [
                    format!("{kube_cmd} get cronjobs,jobs,services,ingresses --all-namespaces -o json 2>/dev/null"),
                    format!("{kube_cmd} get cronjobs,jobs,services,ingresses -o json 2>/dev/null"),
                ] {
                    if let Ok(res) = mgr.exec(session_id, &cmd, Duration::from_secs(12)).await {
                        if let Ok(json) = serde_json::from_str::<Value>(&res.stdout) {
                            if let Some(items) = json.get("items").and_then(Value::as_array) {
                                if !items.is_empty() {
                                    extra_k8s_items = items.clone();
                                    break;
                                }
                            }
                        }
                    }
                }
                for item in extra_k8s_items.iter().take(60) {
                    let rk = item
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let ns = item
                        .pointer("/metadata/namespace")
                        .and_then(Value::as_str)
                        .unwrap_or("default")
                        .to_string();
                    let rn = item
                        .pointer("/metadata/name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if rk.is_empty() || rn.is_empty() {
                        continue;
                    }
                    // 过滤默认内置 kubernetes Service 避免噪音
                    if rk.eq_ignore_ascii_case("service") && ns == "default" && rn == "kubernetes" {
                        continue;
                    }
                    let (status, status_text, summary) = match rk.to_ascii_lowercase().as_str() {
                        "cronjob" => {
                            let suspend = item
                                .pointer("/spec/suspend")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let sched = item
                                .pointer("/spec/schedule")
                                .and_then(Value::as_str)
                                .unwrap_or("*");
                            let st = if suspend {
                                ServiceStatus::Disabled
                            } else {
                                ServiceStatus::Enabled
                            };
                            let st_text = if suspend { "已暂停" } else { "已启用" }.to_string();
                            (st, st_text, format!("CronJob · {ns} · {sched}"))
                        }
                        "job" => {
                            let active = item
                                .pointer("/status/active")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let succeeded = item
                                .pointer("/status/succeeded")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let failed = item
                                .pointer("/status/failed")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let (st, st_text) = if active > 0 {
                                (ServiceStatus::Running, format!("Running ({active})"))
                            } else if failed > 0 && succeeded == 0 {
                                (ServiceStatus::Failed, format!("Failed ({failed})"))
                            } else if succeeded > 0 {
                                (ServiceStatus::Enabled, format!("Succeeded ({succeeded})"))
                            } else {
                                (ServiceStatus::Unknown, "Pending".to_string())
                            };
                            (
                                st,
                                st_text,
                                format!("Job · {ns} · ok={succeeded} fail={failed}"),
                            )
                        }
                        "service" => {
                            let svc_type = item
                                .pointer("/spec/type")
                                .and_then(Value::as_str)
                                .unwrap_or("ClusterIP");
                            let cip = item
                                .pointer("/spec/clusterIP")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let ports: Vec<String> = item
                                .pointer("/spec/ports")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|p| p.get("port").and_then(Value::as_u64))
                                        .map(|p| p.to_string())
                                        .collect()
                                })
                                .unwrap_or_default();
                            let port_str = if ports.is_empty() {
                                String::new()
                            } else {
                                format!(" · :{}", ports.join(","))
                            };
                            (
                                ServiceStatus::Running,
                                svc_type.to_string(),
                                format!("Service · {ns} · {cip}{port_str}"),
                            )
                        }
                        "ingress" => {
                            let hosts: Vec<String> = item
                                .pointer("/spec/rules")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|r| r.get("host").and_then(Value::as_str))
                                        .map(str::to_string)
                                        .collect()
                                })
                                .unwrap_or_default();
                            let host_str = if hosts.is_empty() {
                                "*".to_string()
                            } else {
                                hosts.join(", ")
                            };
                            (
                                ServiceStatus::Enabled,
                                "已启用".to_string(),
                                format!("Ingress · {ns} · {host_str}"),
                            )
                        }
                        _ => continue,
                    };
                    if !matches_filter(&format!("k8s {rk} {ns}/{rn} {summary}")) {
                        continue;
                    }
                    let target = ServiceTarget::K8s {
                        context: context.clone(),
                        namespace: ns.clone(),
                        resource_kind: rk.clone(),
                        resource_name: rn.clone(),
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::K8s,
                        name: format!("{ns}/{rn}"),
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
}
