use super::*;
/// 由后端根据真实资源类型、状态、连接状态与权限计算该服务支持的操作。
pub fn compute_service_actions(
    target: &ServiceTarget,
    status: ServiceStatus,
    mode: PermissionMode,
    connected: bool,
    verified: bool,
) -> Vec<ServiceActionSpec> {
    let mut actions = Vec::new();
    push_action(
        &mut actions,
        target,
        ServiceActionKind::Detail,
        mode,
        connected,
        verified,
    );

    match target {
        ServiceTarget::Docker { container_id, .. } => {
            if !container_id.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Compose {
            project,
            service,
            container_id,
            working_dir,
            config_files,
        } => {
            if container_id
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
                || (!project.trim().is_empty() && !service.trim().is_empty())
            {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                if !config_files.is_empty()
                    || working_dir.as_deref().is_some_and(|v| !v.trim().is_empty())
                {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::ViewConfig,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Systemd { unit } => {
            if !unit.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::NginxInstance {
            managed_by,
            unit,
            container_id,
            config_path,
        } => {
            if config_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
            }
            push_action(
                &mut actions,
                target,
                ServiceActionKind::TestConfig,
                mode,
                connected,
                verified,
            );
            if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
            } else if managed_by == "docker"
                && container_id
                    .as_deref()
                    .is_some_and(|c| !c.trim().is_empty())
            {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                }
            }
        }
        ServiceTarget::NginxSite {
            config_path,
            managed_by,
            unit,
            container_id,
            ..
        } => {
            if !config_path.trim().is_empty() {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
            }
            push_action(
                &mut actions,
                target,
                ServiceActionKind::TestConfig,
                mode,
                connected,
                verified,
            );
            if (managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()))
                || (managed_by == "docker"
                    && container_id
                        .as_deref()
                        .is_some_and(|c| !c.trim().is_empty()))
            {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::Reload,
                    mode,
                    connected,
                    verified,
                );
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::Restart,
                    mode,
                    connected,
                    verified,
                );
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::Stop,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::K8s {
            resource_kind,
            resource_name,
            namespace,
            ..
        } => {
            if !namespace.trim().is_empty() && !resource_name.trim().is_empty() {
                if is_k8s_restartable_kind(resource_kind) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                if is_k8s_restartable_kind(resource_kind)
                    || resource_kind.eq_ignore_ascii_case("pod")
                {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::ViewLogs,
                        mode,
                        connected,
                        verified,
                    );
                }
            }
        }
        ServiceTarget::Supervisor { program, .. } => {
            if !program.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Pm2 {
            app_name,
            exec_path,
            cwd,
            ..
        } => {
            if !app_name.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                if cwd.as_deref().is_some_and(|v| !v.trim().is_empty())
                    || exec_path.as_deref().is_some_and(|v| !v.trim().is_empty())
                {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::ViewConfig,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Podman { container_id, .. } => {
            if !container_id.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Swarm { service_name, .. } => {
            if !service_name.trim().is_empty() {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::Restart,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Helm { .. } => {
            // Helm Release 仅提供只读详情（绝不暴露破坏性 uninstall）。
        }
        ServiceTarget::Openrc { service, .. } => {
            if !service.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
            }
        }
        ServiceTarget::SystemdTimer { timer, .. } => {
            if !timer.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Enabled) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                }
            }
        }
        ServiceTarget::Cron { source_path, .. } => {
            if source_path.as_deref().is_some_and(|p| p.starts_with('/')) {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Caddy {
            managed_by,
            unit,
            config_path,
        } => {
            if config_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::TestConfig,
                    mode,
                    connected,
                    verified,
                );
            }
            if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Apache {
            managed_by,
            unit,
            config_path,
            ..
        } => {
            if config_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
            }
            push_action(
                &mut actions,
                target,
                ServiceActionKind::TestConfig,
                mode,
                connected,
                verified,
            );
            if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Haproxy {
            managed_by,
            unit,
            config_path,
        } => {
            if config_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::TestConfig,
                    mode,
                    connected,
                    verified,
                );
            }
            if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Reload,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Traefik {
            managed_by,
            unit,
            config_path,
        } => {
            if config_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewConfig,
                    mode,
                    connected,
                    verified,
                );
            }
            if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Stop,
                        mode,
                        connected,
                        verified,
                    );
                } else {
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Start,
                        mode,
                        connected,
                        verified,
                    );
                    push_action(
                        &mut actions,
                        target,
                        ServiceActionKind::Restart,
                        mode,
                        connected,
                        verified,
                    );
                }
                push_action(
                    &mut actions,
                    target,
                    ServiceActionKind::ViewLogs,
                    mode,
                    connected,
                    verified,
                );
            }
        }
        ServiceTarget::Unknown { .. } => {
            // 未知服务仅保留只读详情入口，绝不提供写操作。
        }
    }

    actions
}
