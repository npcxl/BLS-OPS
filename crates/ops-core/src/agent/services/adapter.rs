use super::*;
#[derive(Debug, Clone)]
pub enum AdapterExecution {
    Capability(Capability),
    ValidatedCommand(String),
}

#[derive(Debug, Clone)]
pub struct AdapterPlan {
    pub execution: AdapterExecution,
    pub display_command: String,
    pub risk: ToolRisk,
    pub summary: String,
    pub impact: String,
}

pub(super) fn validate_k8s_ident(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 253 {
        return Err(format!("无效的 Kubernetes {label}"));
    }
    if trimmed.starts_with('-')
        || trimmed.chars().any(|c| {
            !c.is_ascii_alphanumeric() && c != '-' && c != '_' && c != '.' && c != '/' && c != ':'
        })
    {
        return Err(format!("Kubernetes {label} 包含不允许的字符"));
    }
    Ok(trimmed.to_string())
}

pub(super) fn validate_compose_ident(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(format!("无效的 Compose {label}"));
    }
    if trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '_' && c != '.')
    {
        return Err(format!("Compose {label} 包含不允许的字符"));
    }
    Ok(trimmed.to_string())
}

/// 适配器：将「已核验服务目标 + 操作枚举」编译为唯一受控命令。
/// 绝不接受来自模型或前端的自由命令字符串。
pub fn build_adapter_action(
    target: &ServiceTarget,
    action: ServiceActionKind,
    lang: Lang,
) -> Result<AdapterPlan, String> {
    let risk = action_risk(target, action);
    match (target, action) {
        (
            ServiceTarget::Docker {
                container_id,
                container_name,
                ..
            },
            ServiceActionKind::Restart | ServiceActionKind::Stop | ServiceActionKind::Start,
        ) => {
            validate_container(container_id).map_err(|e| e.to_string())?;
            let ca = match action {
                ServiceActionKind::Restart => ContainerAction::Restart,
                ServiceActionKind::Stop => ContainerAction::Stop,
                ServiceActionKind::Start => ContainerAction::Start,
                _ => unreachable!(),
            };
            let cap = Capability::ContainerAction {
                action: ca,
                container: container_id.clone(),
            };
            let display = cap.command().map_err(|e| e.to_string())?;
            let summary = match lang {
                Lang::Zh => format!("{} Docker 容器 {}", action.label(lang), container_name),
                Lang::En => format!("{} Docker container {}", action.label(lang), container_name),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止容器 {container_name}，依赖该容器的请求会中断。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops container {container_name}; traffic served by it will be interrupted.")
                }
                (ServiceActionKind::Restart, Lang::Zh) => {
                    format!("将重启容器 {container_name}，期间服务会短暂不可用。")
                }
                (ServiceActionKind::Restart, Lang::En) => {
                    format!(
                        "Restarts container {container_name}; service will be briefly unavailable."
                    )
                }
                (_, Lang::Zh) => format!("将启动容器 {container_name}。"),
                (_, Lang::En) => format!("Starts container {container_name}."),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::Capability(cap),
                display_command: display,
                risk,
                summary,
                impact,
            })
        }
        (
            ServiceTarget::Compose {
                project,
                service,
                container_id,
                ..
            },
            ServiceActionKind::Restart | ServiceActionKind::Stop | ServiceActionKind::Start,
        ) => {
            let ca = match action {
                ServiceActionKind::Restart => ContainerAction::Restart,
                ServiceActionKind::Stop => ContainerAction::Stop,
                ServiceActionKind::Start => ContainerAction::Start,
                _ => unreachable!(),
            };
            let (execution, display_command) =
                if let Some(cid) = container_id.as_deref().filter(|v| !v.trim().is_empty()) {
                    validate_container(cid).map_err(|e| e.to_string())?;
                    let cap = Capability::ContainerAction {
                        action: ca,
                        container: cid.to_string(),
                    };
                    let cmd = cap.command().map_err(|e| e.to_string())?;
                    (AdapterExecution::Capability(cap), cmd)
                } else {
                    let proj = validate_compose_ident(project, "project")?;
                    let svc = validate_compose_ident(service, "service")?;
                    let sub = match action {
                        ServiceActionKind::Restart => "restart",
                        ServiceActionKind::Stop => "stop",
                        ServiceActionKind::Start => "start",
                        _ => unreachable!(),
                    };
                    let cmd = format!(
                        "docker compose -p {} {} {}",
                        shell_quote(&proj),
                        sub,
                        shell_quote(&svc)
                    );
                    (AdapterExecution::ValidatedCommand(cmd.clone()), cmd)
                };
            let label = format!("{project}/{service}");
            let summary = match lang {
                Lang::Zh => format!("{} Compose 服务 {}", action.label(lang), label),
                Lang::En => format!("{} Compose service {}", action.label(lang), label),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止 Compose 服务 {label}。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops Compose service {label}.")
                }
                (_, Lang::Zh) => format!("将对 Compose 服务 {label} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on Compose service {label}.", action.label(lang)),
            };
            Ok(AdapterPlan {
                execution,
                display_command,
                risk,
                summary,
                impact,
            })
        }
        (
            ServiceTarget::Systemd { unit },
            ServiceActionKind::Restart
            | ServiceActionKind::Stop
            | ServiceActionKind::Start
            | ServiceActionKind::Reload,
        ) => {
            validate_unit(unit).map_err(|e| e.to_string())?;
            let sa = match action {
                ServiceActionKind::Restart => ServiceAction::Restart,
                ServiceActionKind::Stop => ServiceAction::Stop,
                ServiceActionKind::Start => ServiceAction::Start,
                ServiceActionKind::Reload => ServiceAction::Reload,
                _ => unreachable!(),
            };
            let cap = Capability::ServiceAction {
                action: sa,
                unit: unit.clone(),
            };
            let display = cap.command().map_err(|e| e.to_string())?;
            let summary = match lang {
                Lang::Zh => format!("{} systemd 服务 {}", action.label(lang), unit),
                Lang::En => format!("{} systemd service {}", action.label(lang), unit),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止系统服务 {unit}，依赖该服务的连接会断开。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops systemd unit {unit}; active connections may be dropped.")
                }
                (ServiceActionKind::Reload, Lang::Zh) => {
                    format!("将向 {unit} 发送重载信号以应用最新配置。")
                }
                (ServiceActionKind::Reload, Lang::En) => {
                    format!("Reloads configuration for systemd unit {unit}.")
                }
                (_, Lang::Zh) => format!("将对系统服务 {unit} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on systemd unit {unit}.", action.label(lang)),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::Capability(cap),
                display_command: display,
                risk,
                summary,
                impact,
            })
        }
        (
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
            },
            ServiceActionKind::TestConfig,
        ) => {
            let _ = unit;
            let (execution, display_command) = if managed_by == "docker" {
                let cid = container_id
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| {
                        "未定位到 Nginx 对应的 Docker 容器，无法执行容器内 nginx -t".to_string()
                    })?;
                validate_container(cid).map_err(|e| e.to_string())?;
                let cmd = format!("docker exec -- {} nginx -t", shell_quote(cid));
                (AdapterExecution::ValidatedCommand(cmd.clone()), cmd)
            } else {
                let cap = Capability::NginxTest;
                let display = cap.command().map_err(|e| e.to_string())?;
                (AdapterExecution::Capability(cap), display)
            };
            Ok(AdapterPlan {
                execution,
                display_command,
                risk: ToolRisk::Read,
                summary: match lang {
                    Lang::Zh => "校验 Nginx 配置语法".to_string(),
                    Lang::En => "Test Nginx configuration syntax".to_string(),
                },
                impact: match lang {
                    Lang::Zh => "只读检查 nginx -t，不改动运行中的服务。".to_string(),
                    Lang::En => "Read-only nginx -t syntax check; does not alter running services."
                        .to_string(),
                },
            })
        }
        (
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
            },
            ServiceActionKind::Reload
            | ServiceActionKind::Restart
            | ServiceActionKind::Stop
            | ServiceActionKind::Start,
        ) => {
            if managed_by == "systemd" {
                let u = unit
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| {
                        "未定位到 Nginx 对应的 systemd unit，禁止执行写操作".to_string()
                    })?;
                validate_unit(u).map_err(|e| e.to_string())?;
                let cap = match action {
                    ServiceActionKind::Reload => Capability::NginxReload,
                    ServiceActionKind::Restart => Capability::ServiceAction {
                        action: ServiceAction::Restart,
                        unit: u.to_string(),
                    },
                    ServiceActionKind::Stop => Capability::ServiceAction {
                        action: ServiceAction::Stop,
                        unit: u.to_string(),
                    },
                    ServiceActionKind::Start => Capability::ServiceAction {
                        action: ServiceAction::Start,
                        unit: u.to_string(),
                    },
                    _ => unreachable!(),
                };
                let display = cap.command().map_err(|e| e.to_string())?;
                let summary = match lang {
                    Lang::Zh => format!("{} Nginx 实例（{}）", action.label(lang), u),
                    Lang::En => format!("{} Nginx instance ({})", action.label(lang), u),
                };
                let impact = match (action, lang) {
                    (ServiceActionKind::Stop, Lang::Zh) => {
                        format!("将停止整个 Nginx 服务（{u}），影响其代理的全部站点。")
                    }
                    (ServiceActionKind::Stop, Lang::En) => {
                        format!("Stops the Nginx service ({u}), affecting all proxied sites.")
                    }
                    (ServiceActionKind::Reload, Lang::Zh) => {
                        format!("先校验配置再重载 Nginx（{u}），影响所有由其加载的站点配置。")
                    }
                    (ServiceActionKind::Reload, Lang::En) => {
                        format!("Reloads Nginx ({u}), applying configuration across hosted sites.")
                    }
                    (ServiceActionKind::Start, Lang::Zh) => {
                        format!("将启动 Nginx 服务（{u}）。")
                    }
                    (ServiceActionKind::Start, Lang::En) => {
                        format!("Starts the Nginx service ({u}).")
                    }
                    (_, Lang::Zh) => {
                        format!("将重启整个 Nginx 服务（{u}），所有站点连接会短暂中断。")
                    }
                    (_, Lang::En) => {
                        format!("Restarts Nginx ({u}); all hosted sites will briefly disconnect.")
                    }
                };
                Ok(AdapterPlan {
                    execution: AdapterExecution::Capability(cap),
                    display_command: display,
                    risk,
                    summary,
                    impact,
                })
            } else if managed_by == "docker" {
                let cid = container_id
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| {
                        "未定位到 Nginx 对应的 Docker 容器，禁止执行写操作".to_string()
                    })?;
                validate_container(cid).map_err(|e| e.to_string())?;
                let (execution, display_command) = if action == ServiceActionKind::Reload {
                    let q = shell_quote(cid);
                    let cmd = format!(
                        "docker exec -- {q} nginx -t && docker exec -- {q} nginx -s reload"
                    );
                    (AdapterExecution::ValidatedCommand(cmd.clone()), cmd)
                } else {
                    let ca = match action {
                        ServiceActionKind::Restart => ContainerAction::Restart,
                        ServiceActionKind::Stop => ContainerAction::Stop,
                        ServiceActionKind::Start => ContainerAction::Start,
                        _ => unreachable!(),
                    };
                    let cap = Capability::ContainerAction {
                        action: ca,
                        container: cid.to_string(),
                    };
                    let display = cap.command().map_err(|e| e.to_string())?;
                    (AdapterExecution::Capability(cap), display)
                };
                let summary = match lang {
                    Lang::Zh => format!("{} Nginx 容器", action.label(lang)),
                    Lang::En => format!("{} Nginx container", action.label(lang)),
                };
                let impact = match (action, lang) {
                    (ServiceActionKind::Reload, Lang::Zh) => {
                        "将在容器内校验配置并执行 nginx -s reload，影响该容器代理的全部站点。".to_string()
                    }
                    (ServiceActionKind::Reload, Lang::En) => {
                        "Validates config and reloads Nginx inside the container for all hosted sites.".to_string()
                    }
                    (_, Lang::Zh) => {
                        "将操作承载该站点的 Nginx 容器，影响其代理的全部站点。".to_string()
                    }
                    (_, Lang::En) => {
                        "Operates on the Nginx container serving this site, affecting all its sites.".to_string()
                    }
                };
                Ok(AdapterPlan {
                    execution,
                    display_command,
                    risk,
                    summary,
                    impact,
                })
            } else {
                Err("未定位到可受控管理的 Nginx 运行实例，该操作不受支持".to_string())
            }
        }
        (
            ServiceTarget::K8s {
                context,
                namespace,
                resource_kind,
                resource_name,
            },
            ServiceActionKind::Restart,
        ) => {
            if !is_k8s_restartable_kind(resource_kind) {
                return Err(format!(
                    "Kubernetes 资源类型 {resource_kind} 不支持滚动重启"
                ));
            }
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
            let cmd = format!(
                "kubectl {ctx_flag}rollout restart {}/{} -n {}",
                shell_quote(&rk),
                shell_quote(&rn),
                shell_quote(&ns)
            );
            let summary = match lang {
                Lang::Zh => format!("滚动重启 Kubernetes {resource_kind} {ns}/{rn}"),
                Lang::En => format!("Rollout restart Kubernetes {resource_kind} {ns}/{rn}"),
            };
            let impact = match lang {
                Lang::Zh => format!("将触发 {ns}/{rn} 滚动重启 Pod，按控制器策略逐步替换副本。"),
                Lang::En => format!("Triggers a rolling restart of {ns}/{rn} pods."),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk: ToolRisk::Write,
                summary,
                impact,
            })
        }
        (ServiceTarget::K8s { .. }, ServiceActionKind::Stop) => {
            Err("Kubernetes 工作负载不支持「停止」操作（不会默认删除资源或缩容至 0）".to_string())
        }
        (
            ServiceTarget::Supervisor { program, .. },
            ServiceActionKind::Restart | ServiceActionKind::Stop | ServiceActionKind::Start,
        ) => {
            let prog = validate_managed_service_ident(program, "Supervisor 程序名")?;
            let sub = match action {
                ServiceActionKind::Restart => "restart",
                ServiceActionKind::Stop => "stop",
                ServiceActionKind::Start => "start",
                _ => unreachable!(),
            };
            let cmd = format!("supervisorctl {sub} -- {}", shell_quote(&prog));
            let summary = match lang {
                Lang::Zh => format!("{} Supervisor 服务 {}", action.label(lang), prog),
                Lang::En => format!("{} Supervisor service {}", action.label(lang), prog),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止 Supervisor 托管程序 {prog}。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops Supervisor program {prog}.")
                }
                (_, Lang::Zh) => format!(
                    "将对 Supervisor 托管程序 {prog} 执行{}。",
                    action.label(lang)
                ),
                (_, Lang::En) => {
                    format!("Runs {} on Supervisor program {prog}.", action.label(lang))
                }
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk,
                summary,
                impact,
            })
        }
        (
            ServiceTarget::Pm2 { app_name, .. },
            ServiceActionKind::Restart
            | ServiceActionKind::Reload
            | ServiceActionKind::Stop
            | ServiceActionKind::Start,
        ) => {
            let app = validate_managed_service_ident(app_name, "PM2 应用名")?;
            let sub = match action {
                ServiceActionKind::Restart => "restart",
                ServiceActionKind::Reload => "reload",
                ServiceActionKind::Stop => "stop",
                ServiceActionKind::Start => "start",
                _ => unreachable!(),
            };
            let cmd = format!("pm2 {sub} {}", shell_quote(&app));
            let summary = match lang {
                Lang::Zh => format!("{} PM2 应用 {}", action.label(lang), app),
                Lang::En => format!("{} PM2 app {}", action.label(lang), app),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => format!("将停止 PM2 应用 {app}。"),
                (ServiceActionKind::Stop, Lang::En) => format!("Stops PM2 app {app}."),
                (ServiceActionKind::Reload, Lang::Zh) => format!("将零停机重载 PM2 应用 {app}。"),
                (ServiceActionKind::Reload, Lang::En) => format!("Reloads PM2 app {app}."),
                (_, Lang::Zh) => format!("将对 PM2 应用 {app} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on PM2 app {app}.", action.label(lang)),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk,
                summary,
                impact,
            })
        }
        (
            ServiceTarget::Podman {
                container_id,
                container_name,
                ..
            },
            ServiceActionKind::Restart | ServiceActionKind::Stop | ServiceActionKind::Start,
        ) => {
            validate_container(container_id).map_err(|e| e.to_string())?;
            let sub = match action {
                ServiceActionKind::Restart => "restart",
                ServiceActionKind::Stop => "stop",
                ServiceActionKind::Start => "start",
                _ => unreachable!(),
            };
            let cmd = format!("podman {sub} {}", shell_quote(container_id));
            let summary = match lang {
                Lang::Zh => format!("{} Podman 容器 {}", action.label(lang), container_name),
                Lang::En => format!("{} Podman container {}", action.label(lang), container_name),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止 Podman 容器 {container_name}。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops Podman container {container_name}.")
                }
                (_, Lang::Zh) => format!(
                    "将对 Podman 容器 {container_name} 执行{}。",
                    action.label(lang)
                ),
                (_, Lang::En) => format!(
                    "Runs {} on Podman container {container_name}.",
                    action.label(lang)
                ),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk,
                summary,
                impact,
            })
        }
        (ServiceTarget::Swarm { service_name, .. }, ServiceActionKind::Restart) => {
            let name = validate_managed_service_ident(service_name, "Swarm 服务名")?;
            let cmd = format!("docker service update --force {}", shell_quote(&name));
            let summary = match lang {
                Lang::Zh => format!("滚动重启 Docker Swarm 服务 {name}"),
                Lang::En => format!("Force-update Docker Swarm service {name}"),
            };
            let impact = match lang {
                Lang::Zh => format!("将触发 Swarm 服务 {name} 按更新策略滚动重建任务副本。"),
                Lang::En => format!("Triggers a rolling task update for Swarm service {name}."),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk: ToolRisk::Write,
                summary,
                impact,
            })
        }
        (
            ServiceTarget::Openrc { service, .. },
            ServiceActionKind::Restart
            | ServiceActionKind::Reload
            | ServiceActionKind::Stop
            | ServiceActionKind::Start,
        ) => {
            let svc = validate_managed_service_ident(service, "OpenRC 服务名")?;
            let sub = match action {
                ServiceActionKind::Restart => "restart",
                ServiceActionKind::Reload => "reload",
                ServiceActionKind::Stop => "stop",
                ServiceActionKind::Start => "start",
                _ => unreachable!(),
            };
            let cmd = format!("rc-service {} {sub}", shell_quote(&svc));
            let summary = match lang {
                Lang::Zh => format!("{} OpenRC 服务 {svc}", action.label(lang)),
                Lang::En => format!("{} OpenRC service {svc}", action.label(lang)),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => format!("将停止 OpenRC 服务 {svc}。"),
                (ServiceActionKind::Stop, Lang::En) => format!("Stops OpenRC service {svc}."),
                (_, Lang::Zh) => format!("将对 OpenRC 服务 {svc} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on OpenRC service {svc}.", action.label(lang)),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk,
                summary,
                impact,
            })
        }
        (
            ServiceTarget::SystemdTimer { timer, .. },
            ServiceActionKind::Restart | ServiceActionKind::Stop | ServiceActionKind::Start,
        ) => {
            validate_unit(timer).map_err(|e| e.to_string())?;
            let sa = match action {
                ServiceActionKind::Restart => ServiceAction::Restart,
                ServiceActionKind::Stop => ServiceAction::Stop,
                ServiceActionKind::Start => ServiceAction::Start,
                _ => unreachable!(),
            };
            let cap = Capability::ServiceAction {
                action: sa,
                unit: timer.clone(),
            };
            let display = cap.command().map_err(|e| e.to_string())?;
            let summary = match lang {
                Lang::Zh => format!("{} systemd 定时器 {timer}", action.label(lang)),
                Lang::En => format!("{} systemd timer {timer}", action.label(lang)),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止定时器 {timer}，暂停后续计划触发。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops timer {timer}, pausing scheduled runs.")
                }
                (_, Lang::Zh) => format!("将对定时器 {timer} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on timer {timer}.", action.label(lang)),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::Capability(cap),
                display_command: display,
                risk,
                summary,
                impact,
            })
        }
        (ServiceTarget::Caddy { config_path, .. }, ServiceActionKind::TestConfig) => {
            let path = config_path
                .as_deref()
                .filter(|p| p.starts_with('/'))
                .ok_or_else(|| "缺少 Caddy 配置文件路径".to_string())?;
            let cmd = format!("caddy validate --config {}", shell_quote(path));
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk: ToolRisk::Read,
                summary: match lang {
                    Lang::Zh => format!("校验 Caddy 配置 {path}"),
                    Lang::En => format!("Validate Caddy config {path}"),
                },
                impact: match lang {
                    Lang::Zh => "只读语法校验，不改动线上运行状态。".to_string(),
                    Lang::En => "Read-only syntax validation; no live state change.".to_string(),
                },
            })
        }
        (ServiceTarget::Apache { binary, .. }, ServiceActionKind::TestConfig) => {
            let bin = match binary.as_deref() {
                Some("apache2ctl") => "apache2ctl -t",
                Some("httpd") => "httpd -t",
                _ => "apachectl -t",
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(bin.to_string()),
                display_command: bin.to_string(),
                risk: ToolRisk::Read,
                summary: match lang {
                    Lang::Zh => "校验 Apache 配置语法".to_string(),
                    Lang::En => "Test Apache configuration syntax".to_string(),
                },
                impact: match lang {
                    Lang::Zh => "只读语法校验，不改动线上运行状态。".to_string(),
                    Lang::En => "Read-only syntax validation; no live state change.".to_string(),
                },
            })
        }
        (ServiceTarget::Haproxy { config_path, .. }, ServiceActionKind::TestConfig) => {
            let path = config_path
                .as_deref()
                .filter(|p| p.starts_with('/'))
                .unwrap_or("/etc/haproxy/haproxy.cfg");
            let cmd = format!("haproxy -c -f {}", shell_quote(path));
            Ok(AdapterPlan {
                execution: AdapterExecution::ValidatedCommand(cmd.clone()),
                display_command: cmd,
                risk: ToolRisk::Read,
                summary: match lang {
                    Lang::Zh => format!("校验 HAProxy 配置 {path}"),
                    Lang::En => format!("Validate HAProxy config {path}"),
                },
                impact: match lang {
                    Lang::Zh => "只读语法校验，不改动线上运行状态。".to_string(),
                    Lang::En => "Read-only syntax validation; no live state change.".to_string(),
                },
            })
        }
        (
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
            },
            ServiceActionKind::Restart
            | ServiceActionKind::Reload
            | ServiceActionKind::Stop
            | ServiceActionKind::Start,
        ) => {
            if managed_by != "systemd" {
                return Err("该服务未由 systemd 托管，不支持此操作".to_string());
            }
            let u = unit
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| "缺少 systemd unit 名称".to_string())?;
            validate_unit(u).map_err(|e| e.to_string())?;
            let sa = match action {
                ServiceActionKind::Restart => ServiceAction::Restart,
                ServiceActionKind::Reload => ServiceAction::Reload,
                ServiceActionKind::Stop => ServiceAction::Stop,
                ServiceActionKind::Start => ServiceAction::Start,
                _ => unreachable!(),
            };
            let cap = Capability::ServiceAction {
                action: sa,
                unit: u.to_string(),
            };
            let display = cap.command().map_err(|e| e.to_string())?;
            let summary = match lang {
                Lang::Zh => format!("{}服务 {u}", action.label(lang)),
                Lang::En => format!("{} service {u}", action.label(lang)),
            };
            let impact = match (action, lang) {
                (ServiceActionKind::Stop, Lang::Zh) => {
                    format!("将停止 {u}，经由该服务的流量会中断。")
                }
                (ServiceActionKind::Stop, Lang::En) => {
                    format!("Stops {u}; traffic routed through it will be interrupted.")
                }
                (ServiceActionKind::Reload, Lang::Zh) => format!("将平滑重载 {u} 的配置。"),
                (ServiceActionKind::Reload, Lang::En) => format!("Reloads configuration for {u}."),
                (_, Lang::Zh) => format!("将对 {u} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on {u}.", action.label(lang)),
            };
            Ok(AdapterPlan {
                execution: AdapterExecution::Capability(cap),
                display_command: display,
                risk,
                summary,
                impact,
            })
        }
        _ => Err("当前服务类型不支持该操作".to_string()),
    }
}
