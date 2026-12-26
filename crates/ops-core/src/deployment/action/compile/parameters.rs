use super::*;

// -- 计划字典路径用到的解析助手 ------------------------------------------------

pub(super) fn params_of(node: &PlanNode) -> Result<serde_json::Value> {
    serde_json::from_str(&node.params_json)
        .map_err(|error| anyhow!("节点 {} 的参数不是 JSON：{error}", node.node_key))
}

pub(super) fn require_service<'a>(
    ctx: &'a CompileContext<'_>,
    name: &Option<String>,
) -> Result<&'a ServiceUnit> {
    let name = name
        .as_deref()
        .ok_or_else(|| anyhow!("这个计划节点必须声明 service 参数"))?;
    ctx.service(name)
}

pub(super) fn archive_format(kind: ArtifactKind) -> Result<ArchiveFormat> {
    match kind {
        ArtifactKind::Zip => Ok(ArchiveFormat::Zip),
        ArtifactKind::Tar => Ok(ArchiveFormat::Tar),
        ArtifactKind::TarGz => Ok(ArchiveFormat::TarGz),
        other => Err(anyhow!("{other:?} 不是归档，不能解包")),
    }
}

pub(super) fn docker_image_of(service: &ServiceUnit) -> Result<(String, String)> {
    match &service.runtime {
        ServiceRuntime::DockerImage { image, tag, .. } => Ok((image.clone(), tag.clone())),
        other => Err(anyhow!(
            "服务 {} 的运行方式不是镜像（{other:?}），不能拉取镜像",
            service.name
        )),
    }
}

pub(super) fn container_name(service: &ServiceUnit) -> Result<String> {
    match &service.runtime {
        ServiceRuntime::DockerImage { container_name, .. } => Ok(container_name.clone()),
        other => Err(anyhow!(
            "服务 {} 不是容器形态（{other:?}），无法等待容器健康",
            service.name
        )),
    }
}

/// 镜像标签：`<命名空间>/<服务名>:<版本标签>`（版本标签已被校验为单段名字）。
pub(super) fn image_tag(ctx: &CompileContext<'_>, service_name: &str) -> String {
    format!(
        "{}/{}:{}",
        ctx.image_namespace.trim_matches('/'),
        service_name,
        ctx.version_label
    )
}

/// 服务名规范化成 compose 项目名（`[A-Za-z0-9._-]`）。
pub(super) fn project_name(ctx: &CompileContext<'_>) -> String {
    let raw = ctx.image_namespace.trim_matches('/');
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "blsops".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 部署时总要有的工具（按服务形态推导，不猜）。
pub(super) fn required_tools_for(ctx: &CompileContext<'_>) -> Vec<RequiredTool> {
    let mut tools: BTreeSet<RequiredTool> = BTreeSet::new();
    tools.insert(RequiredTool::Sha256Sum);
    for service in ctx
        .services
        .iter()
        .filter(|service| service.status != "disabled")
    {
        match &service.runtime {
            ServiceRuntime::DockerImage { .. } | ServiceRuntime::DockerCompose { .. } => {
                tools.insert(RequiredTool::Docker);
                tools.insert(RequiredTool::DockerCompose);
            }
            ServiceRuntime::SystemdUnit { .. } => {
                tools.insert(RequiredTool::Systemctl);
            }
            ServiceRuntime::StaticNginx { .. } => {
                tools.insert(RequiredTool::Nginx);
            }
            ServiceRuntime::NativeProcess { .. } | ServiceRuntime::External { .. } => {}
        }
    }
    if ctx
        .domains
        .iter()
        .any(|binding| binding.ssl_mode == crate::deployment::model::SslMode::Acme)
    {
        tools.insert(RequiredTool::Certbot);
        tools.insert(RequiredTool::Curl);
    }
    if ctx.artifacts.iter().any(|artifact| {
        matches!(
            artifact.kind,
            ArtifactKind::Zip | ArtifactKind::Tar | ArtifactKind::TarGz
        )
    }) {
        tools.insert(RequiredTool::Unzip);
        tools.insert(RequiredTool::Tar);
    }
    tools.into_iter().collect()
}

/// 服务级 provision 动作（按运行方式分流）。
pub(super) fn provision_actions(
    service: &ServiceUnit,
    ctx: &CompileContext<'_>,
) -> Result<Vec<DeploymentAction>> {
    match &service.runtime {
        ServiceRuntime::SystemdUnit { unit } => Ok(vec![DeploymentAction::RestartSystemdUnit(
            RestartSystemdUnitInput { unit: unit.clone() },
        )]),
        ServiceRuntime::DockerCompose {
            compose_path,
            project_name,
            service: compose_service,
        } => Ok(vec![DeploymentAction::ComposeUp(ComposeUpInput {
            compose_path: compose_path.clone(),
            project_name: project_name.clone(),
            services: vec![compose_service.clone()],
        })]),
        ServiceRuntime::DockerImage { .. } => {
            let mut actions: Vec<DeploymentAction> = Vec::new();
            if let Some(specs) = compose_specs_opt(ctx) {
                actions.push(DeploymentAction::WriteComposeFile(WriteComposeFileInput {
                    compose_path: layout::compose_path(&ctx.deploy_root),
                    project_name: project_name(ctx),
                    services: specs,
                    internal_network: format!("{}-internal", project_name(ctx)),
                }));
            }
            actions.push(DeploymentAction::ComposeUp(ComposeUpInput {
                compose_path: layout::compose_path(&ctx.deploy_root),
                project_name: project_name(ctx),
                services: vec![service.name.clone()],
            }));
            Ok(actions)
        }
        ServiceRuntime::StaticNginx { site_name, .. } => {
            let site = nginx_site_for(service, ctx)?;
            let config_path = layout::nginx_site_path(site_name);
            Ok(vec![
                DeploymentAction::BackupNginxConfig(BackupNginxConfigInput {
                    config_path: config_path.clone(),
                }),
                DeploymentAction::WriteNginxConfig(WriteNginxConfigInput {
                    config_path,
                    site,
                    enable_site: true,
                }),
            ])
        }
        ServiceRuntime::NativeProcess { .. } => Err(anyhow!(
            "服务 {} 是原生进程形态：本版本不创建 systemd 单元（那需要写单元文件与提权），\
             请先在服务器上准备好单元文件并把运行方式改成 systemd，或改用容器形态",
            service.name
        )),
        ServiceRuntime::External { endpoint } => Err(anyhow!(
            "服务 {} 是外部托管（{endpoint}），不该出现在部署工作流里",
            service.name
        )),
    }
}

pub(super) fn stop_target(service: &ServiceUnit) -> Result<StopTarget> {
    Ok(match &service.runtime {
        ServiceRuntime::DockerImage { container_name, .. } => StopTarget::Container {
            container: container_name.clone(),
        },
        ServiceRuntime::SystemdUnit { unit } => StopTarget::SystemdUnit { unit: unit.clone() },
        ServiceRuntime::DockerCompose {
            compose_path,
            project_name,
            ..
        } => StopTarget::ComposeStack {
            compose_path: compose_path.clone(),
            project_name: project_name.clone(),
        },
        other => {
            return Err(anyhow!(
                "服务 {} 的运行方式不支持停止（{other:?}）",
                service.name
            ))
        }
    })
}

/// 运行时配置条目（来自 P5.0 的 `ConfigDefinition`）。
pub(super) fn config_entries(
    ctx: &CompileContext<'_>,
    service_unit_id: &str,
) -> Vec<RuntimeConfigEntry> {
    ctx.configs
        .iter()
        .filter(|config| {
            config.service_unit_id.as_deref() == Some(service_unit_id)
                || config.service_unit_id.is_none()
        })
        .map(|config| RuntimeConfigEntry {
            key: config.key.clone(),
            value: if config.secret || config.source_kind == ConfigSourceKind::SecretRef {
                None
            } else {
                config.default_value.clone()
            },
            secret: config.secret || config.source_kind == ConfigSourceKind::SecretRef,
            secret_ref_id: if config.source_kind == ConfigSourceKind::SecretRef {
                config.source_ref.clone()
            } else {
                None
            },
            required: config.required,
        })
        .collect()
}

/// Compose 编排里的服务名（容器形态才进栈）。
pub(super) fn compose_service_names(ctx: &CompileContext<'_>) -> Vec<String> {
    ctx.services
        .iter()
        .filter(|service| {
            service.status != "disabled"
                && matches!(
                    service.runtime,
                    ServiceRuntime::DockerImage { .. } | ServiceRuntime::DockerCompose { .. }
                )
        })
        .map(|service| service.name.clone())
        .collect()
}

/// Compose 文件放哪：镜像形态用我们生成的文件，compose 形态用用户自己的。
pub(super) fn compose_path_for(ctx: &CompileContext<'_>) -> String {
    ctx.services
        .iter()
        .find_map(|service| match &service.runtime {
            ServiceRuntime::DockerCompose { compose_path, .. } => Some(compose_path.clone()),
            _ => None,
        })
        .unwrap_or_else(|| layout::compose_path(&ctx.deploy_root))
}

pub(super) fn compose_specs_opt(ctx: &CompileContext<'_>) -> Option<Vec<ComposeServiceSpec>> {
    compose_specs(ctx).ok().filter(|specs| !specs.is_empty())
}

/// 由服务定义生成 Compose 规格。
///
/// **只暴露必要端口**：只有 Web / Gateway / Static 角色的服务才发布宿主机端口，
/// 其余一律 `internal_only`（后端之间通过内部网络用服务名互联）。
pub(super) fn compose_specs(ctx: &CompileContext<'_>) -> Result<Vec<ComposeServiceSpec>> {
    use crate::deployment::model::ServiceRole as Role;
    let mut specs: Vec<ComposeServiceSpec> = Vec::new();
    for service in ctx.services.iter().filter(|service| {
        service.status != "disabled"
            && matches!(service.runtime, ServiceRuntime::DockerImage { .. })
    }) {
        let ServiceRuntime::DockerImage {
            image, tag, ports, ..
        } = &service.runtime
        else {
            continue;
        };
        let publishes = matches!(role_of(service), Role::Web | Role::Gateway | Role::Static);
        let publish_ports = if publishes { ports.clone() } else { Vec::new() };
        let env_file = layout::runtime_env_file(&ctx.deploy_root, &service.name);
        let has_config = ctx
            .configs
            .iter()
            .any(|config| config.service_unit_id.as_deref() == Some(service.id.as_str()));
        specs.push(ComposeServiceSpec {
            name: service.name.clone(),
            image: Some(format!("{image}:{tag}")),
            build_context: None,
            dockerfile: None,
            publish_ports,
            expose_ports: ports.iter().map(|mapping| mapping.container_port).collect(),
            env_file: if has_config { Some(env_file) } else { None },
            depends_on: Vec::new(),
            healthcheck_path: ctx
                .facts_for(&service.id)
                .and_then(|facts| facts.health_target.clone())
                .filter(|target| target.starts_with('/')),
            networks: Vec::new(),
            internal_only: !publishes,
        });
    }
    if specs.is_empty() {
        return Err(anyhow!("没有容器形态的服务，无法生成 Compose 文件"));
    }
    Ok(specs)
}

pub(super) fn role_of(service: &ServiceUnit) -> crate::deployment::model::ServiceRole {
    service.role
}

/// Nginx 站点规格（静态站点 / 反代）。
pub(super) fn nginx_site_for(
    service: &ServiceUnit,
    ctx: &CompileContext<'_>,
) -> Result<NginxSiteSpec> {
    let site_name = match &service.runtime {
        ServiceRuntime::StaticNginx { site_name, .. } => site_name.clone(),
        // 反代站点：用项目名 + 服务名生成一个稳定、可读的站点名。
        _ => format!("{}-{}", project_name(ctx), sanitize_slug(&service.name)),
    };
    let binding = ctx
        .domains
        .iter()
        .find(|binding| binding.service_unit_id.as_deref() == Some(service.id.as_str()))
        .or_else(|| ctx.domains.first())
        .ok_or_else(|| {
            anyhow!(
                "站点 {} 没有绑定任何域名，无法生成 Nginx 配置",
                service.name
            )
        })?;
    // 静态站点直接从 current 软链读文件：切换版本 = 切软链，不需要改 Nginx。
    let root = match &service.runtime {
        ServiceRuntime::StaticNginx { root, .. } => root.clone(),
        _ => format!("{}/public", layout::current_link(&ctx.deploy_root)),
    };
    // 反代目标：优先用识别出来的端口，其次用服务运行方式里的端口。
    let proxy_pass = match &service.runtime {
        ServiceRuntime::StaticNginx { .. } => None,
        _ => {
            let ports = ctx.ports_of(service);
            ports
                .first()
                .map(|mapping| format!("127.0.0.1:{}", mapping.host_port))
        }
    };
    Ok(NginxSiteSpec {
        site_name,
        server_names: vec![binding.domain.clone()],
        listen_port: binding.listen_port,
        path_prefix: binding.path_prefix.clone(),
        // 校验要求"静态根目录"与"反向代理"二选一。
        root: if proxy_pass.is_none() {
            Some(root)
        } else {
            None
        },
        proxy_pass,
        ssl_certificate: None,
        ssl_certificate_key: None,
        client_max_body_size_mb: None,
    })
}

pub(super) fn sanitize_slug(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

pub(super) fn primary_domain<'a>(ctx: &CompileContext<'a>) -> Option<&'a DomainBinding> {
    ctx.domains.first()
}

pub(super) fn acme_email(ctx: &CompileContext<'_>) -> String {
    // 没有配置邮箱时用一个明确无效的占位 —— certbot 会拒绝，用户会被要求补填。
    // 与其编一个 fake@example.com 让 CA 发提醒到黑洞，不如让这一步显式失败。
    ctx.configs
        .iter()
        .find(|config| config.key == "ACME_EMAIL")
        .and_then(|config| config.default_value.clone())
        .unwrap_or_else(|| "acme@invalid".to_string())
}

/// 健康检查目标：优先识别结果，其次节点参数。
pub(super) fn health_target(
    ctx: &CompileContext<'_>,
    service: &ServiceUnit,
    params: &serde_json::Value,
) -> Result<String> {
    if let Some(facts) = ctx.facts_for(&service.id) {
        if let Some(target) = facts.health_target.clone() {
            return Ok(target);
        }
    }
    params
        .get("path")
        .or_else(|| params.get("target"))
        .and_then(|value| value.as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            anyhow!(
                "服务 {} 没有健康检查目标（识别结果与节点参数里都没有）",
                service.name
            )
        })
}

pub(super) fn http_health_url(
    service: &ServiceUnit,
    target: &str,
    ctx: &CompileContext<'_>,
) -> String {
    if target.starts_with("http://") || target.starts_with("https://") {
        return target.to_string();
    }
    // 域名绑定优先（本机 Nginx 已就位时这就是真实入口）。
    if let Some(binding) = ctx
        .domains
        .iter()
        .find(|binding| binding.service_unit_id.as_deref() == Some(service.id.as_str()))
        .or_else(|| ctx.domains.first())
    {
        let scheme = if binding.ssl_mode == crate::deployment::model::SslMode::None {
            "http"
        } else {
            "https"
        };
        let port = if binding.listen_port == 80 || binding.listen_port == 443 {
            String::new()
        } else {
            format!(":{}", binding.listen_port)
        };
        return format!("{scheme}://{}{port}{target}", binding.domain);
    }
    format!("http://127.0.0.1{target}")
}

pub(super) fn tcp_health_port(
    target: &str,
    ctx: &CompileContext<'_>,
    service: &ServiceUnit,
) -> Result<u16> {
    if let Some((_, port)) = target.rsplit_once(':') {
        if let Ok(port) = port.parse::<u16>() {
            return Ok(port);
        }
    }
    ctx.ports_of(service)
        .first()
        .map(|mapping| mapping.host_port)
        .ok_or_else(|| anyhow!("服务 {} 没有可检查的端口", service.name))
}

/// 回滚目标版本标签：`current` 软链的上一版由发布目录里的邻居决定，
/// 编译期无法知道，因此交给解释阶段（这里用 `previous` 占位，执行器会用
/// 真实的上一版覆盖它）。**不允许静默猜一个不存在的目录。**
pub(super) fn previous_version_label(_ctx: &CompileContext<'_>) -> String {
    "previous".to_string()
}
