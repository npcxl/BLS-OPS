//! 超能模式的结构化服务列表（`service-list.v1`）、服务详情（`service-detail.v1`）与受控动作适配层。
//!
//! ## 安全与归属边界
//! 1. 模型只调用只读发现工具获得后端核验过的 `serviceId`，随后用 `show_service_list`
//!    引用这些 `serviceId`；模型**不提供**命令、可执行 URL、权限或审批状态。
//! 2. 每条服务记录显式绑定 `workspaceId`、`serverId`、`serverName`、`sessionId` 与类型化目标
//!    （Docker 容器 ID / Compose 项目+服务 / systemd unit / K8s 上下文+命名空间+资源类型+名称 / Nginx 实例或站点）。
//! 3. 所有写操作（重启/停止/启动/重载）统一由适配器映射为固定能力或严格白名单命令，
//!    并按当前 `PermissionMode` 经过权限判定、确认卡与执行后只读复查。
//! 4. 详情读取强制脱敏：环境变量值、凭据、令牌、私钥绝不进入详情、模型上下文或历史。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::changes::mask_private_keys;
use super::protocol::{redact, Lang, ToolRisk, APPROVAL_SECONDS};
use super::runner::PermissionMode;
use crate::remote::{run_capability, run_on_linux};
use crate::safe::{
    require_nginx_path, shell_quote, validate_container, validate_unit, Capability,
    ContainerAction, ServiceAction,
};
use crate::ssh::SshSessionManager;

pub const SERVICE_LIST_SCHEMA: &str = "service-list.v1";
pub const SERVICE_DETAIL_SCHEMA: &str = "service-detail.v1";

const MAX_CONFIG_PREVIEW_BYTES: usize = 24 * 1024;
const MAX_REGISTRY_SERVICES: usize = 1500;

/* ------------------------------------------------------------------------- *
 * 类型化服务身份、列表与详情协议
 * ------------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    Docker,
    Compose,
    Systemd,
    K8s,
    NginxInstance,
    NginxSite,
    Supervisor,
    Pm2,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStatus {
    Running,
    Stopped,
    Failed,
    Restarting,
    Degraded,
    Enabled,
    Disabled,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceActionKind {
    Detail,
    Restart,
    Stop,
    Start,
    Reload,
    TestConfig,
    ViewConfig,
    ViewLogs,
}

impl ServiceActionKind {
    pub fn is_mutating(self) -> bool {
        matches!(
            self,
            ServiceActionKind::Restart
                | ServiceActionKind::Stop
                | ServiceActionKind::Start
                | ServiceActionKind::Reload
        )
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (ServiceActionKind::Detail, Lang::Zh) => "详情",
            (ServiceActionKind::Detail, Lang::En) => "Details",
            (ServiceActionKind::Restart, Lang::Zh) => "重启",
            (ServiceActionKind::Restart, Lang::En) => "Restart",
            (ServiceActionKind::Stop, Lang::Zh) => "停止",
            (ServiceActionKind::Stop, Lang::En) => "Stop",
            (ServiceActionKind::Start, Lang::Zh) => "启动",
            (ServiceActionKind::Start, Lang::En) => "Start",
            (ServiceActionKind::Reload, Lang::Zh) => "重载配置",
            (ServiceActionKind::Reload, Lang::En) => "Reload",
            (ServiceActionKind::TestConfig, Lang::Zh) => "校验配置",
            (ServiceActionKind::TestConfig, Lang::En) => "Test config",
            (ServiceActionKind::ViewConfig, Lang::Zh) => "查看配置",
            (ServiceActionKind::ViewConfig, Lang::En) => "View config",
            (ServiceActionKind::ViewLogs, Lang::Zh) => "查看日志",
            (ServiceActionKind::ViewLogs, Lang::En) => "View logs",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionSpec {
    pub action: ServiceActionKind,
    /// `read` / `write` / `danger`
    pub risk: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
}

/// 服务真实目标（强类型，按资源类型区分，禁止携带模型任意命令）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServiceTarget {
    #[serde(rename_all = "camelCase")]
    Docker {
        container_id: String,
        container_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Compose {
        project: String,
        service: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        working_dir: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        config_files: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    Systemd { unit: String },
    #[serde(rename_all = "camelCase")]
    K8s {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<String>,
        namespace: String,
        resource_kind: String,
        resource_name: String,
    },
    #[serde(rename_all = "camelCase")]
    NginxInstance {
        /// `systemd` / `docker` / `process` / `unknown`
        managed_by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    NginxSite {
        site_name: String,
        config_path: String,
        enabled: bool,
        /// `systemd` / `docker` / `process` / `unknown`
        managed_by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container_id: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        server_names: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        listen_ports: Vec<u32>,
    },
    #[serde(rename_all = "camelCase")]
    Supervisor {
        program: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Pm2 {
        app_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pm_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exec_path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Unknown {
        identifier: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

impl ServiceTarget {
    pub fn service_kind(&self) -> ServiceKind {
        match self {
            ServiceTarget::Docker { .. } => ServiceKind::Docker,
            ServiceTarget::Compose { .. } => ServiceKind::Compose,
            ServiceTarget::Systemd { .. } => ServiceKind::Systemd,
            ServiceTarget::K8s { .. } => ServiceKind::K8s,
            ServiceTarget::NginxInstance { .. } => ServiceKind::NginxInstance,
            ServiceTarget::NginxSite { .. } => ServiceKind::NginxSite,
            ServiceTarget::Supervisor { .. } => ServiceKind::Supervisor,
            ServiceTarget::Pm2 { .. } => ServiceKind::Pm2,
            ServiceTarget::Unknown { .. } => ServiceKind::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceListItem {
    pub service_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub server_name: String,
    pub session_id: String,
    pub kind: ServiceKind,
    pub name: String,
    pub status: ServiceStatus,
    pub status_text: String,
    pub summary: String,
    pub target: ServiceTarget,
    pub actions: Vec<ServiceActionSpec>,
    pub verified_at: i64,
    #[serde(default)]
    pub from_history: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceListPayload {
    #[serde(rename = "type")]
    pub schema_type: String,
    pub list_id: String,
    pub task_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub server_name: String,
    pub session_id: String,
    pub items: Vec<ServiceListItem>,
    pub verified_at: i64,
}

/// 模型调用 `show_service_list` 的入参（支持 `service-list.v1`）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowServiceListRequest {
    #[serde(rename = "type", default)]
    pub schema_type: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, alias = "service_ids")]
    pub service_ids: Vec<String>,
}

/// 模型调用 `discover_services` 的入参。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverServicesRequest {
    /// `all` / `docker` / `compose` / `systemd` / `nginx` / `k8s`
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub filter: Option<String>,
}

/* ------------------------------------------------------------------------- *
 * 右侧服务详情协议（`service-detail.v1`）
 * ------------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceDetailSectionKind {
    Overview,
    Runtime,
    Ports,
    Mounts,
    ConfigFiles,
    Dependencies,
    Logs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDetailField {
    pub label: String,
    pub value: String,
    /// `ok` / `unread` / `unavailable`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default)]
    pub mono: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDetailConfigItem {
    pub label: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub readable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default)]
    pub redacted: bool,
    /// `ok` / `unread` / `unavailable`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDetailSection {
    pub kind: ServiceDetailSectionKind,
    pub title: String,
    /// `ok` / `unread` / `unavailable`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<ServiceDetailField>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ServiceDetailConfigItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceDetailPayload {
    #[serde(rename = "type")]
    pub schema_type: String,
    pub service_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub server_name: String,
    pub session_id: String,
    pub name: String,
    pub kind: ServiceKind,
    pub status: ServiceStatus,
    pub status_text: String,
    pub fetched_at: i64,
    pub sections: Vec<ServiceDetailSection>,
}

/* ------------------------------------------------------------------------- *
 * 动作准备 / 审批 / 执行结果协议
 * ------------------------------------------------------------------------- */

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionApproval {
    pub approval_id: String,
    pub service_id: String,
    pub service_name: String,
    pub service_kind: ServiceKind,
    pub server: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub session_id: String,
    pub action: ServiceActionKind,
    pub risk: String,
    pub command: String,
    pub summary: String,
    pub impact: String,
    pub deadline: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServiceActionDecision {
    #[serde(rename_all = "camelCase")]
    Blocked { reason: String, message: String },
    #[serde(rename_all = "camelCase")]
    Confirm { approval: ServiceActionApproval },
    #[serde(rename_all = "camelCase")]
    Ready {
        execution_token: String,
        summary: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionResult {
    /// `succeeded` / `failed` / `unverified` / `denied`
    pub state: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_item: Option<ServiceListItem>,
    pub detail_invalidated: bool,
}

/* ------------------------------------------------------------------------- *
 * 纯函数：能力矩阵计算 + 固定适配器命令生成 + 严格脱敏
 * ------------------------------------------------------------------------- */

fn is_critical_service_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".service").unwrap_or(&lower);
    matches!(
        stem,
        "ssh"
            | "sshd"
            | "systemd-journald"
            | "systemd-networkd"
            | "networkmanager"
            | "networking"
            | "docker"
            | "containerd"
            | "kubelet"
            | "firewalld"
            | "ufw"
            | "iptables"
            | "nftables"
    )
}

fn action_risk(target: &ServiceTarget, action: ServiceActionKind) -> ToolRisk {
    if !action.is_mutating() {
        return ToolRisk::Read;
    }
    match action {
        ServiceActionKind::Stop => match target {
            ServiceTarget::Systemd { unit } if is_critical_service_name(unit) => ToolRisk::Danger,
            ServiceTarget::NginxInstance { .. } | ServiceTarget::NginxSite { .. } => {
                ToolRisk::Danger
            }
            _ => ToolRisk::Danger,
        },
        ServiceActionKind::Restart => match target {
            ServiceTarget::Systemd { unit } if is_critical_service_name(unit) => ToolRisk::Danger,
            _ => ToolRisk::Write,
        },
        ServiceActionKind::Start | ServiceActionKind::Reload => ToolRisk::Write,
        _ => ToolRisk::Read,
    }
}

fn mutating_gate(
    mode: PermissionMode,
    connected: bool,
    verified: bool,
) -> (bool, Option<String>) {
    if !verified {
        return (false, Some("history_unverified".to_string()));
    }
    if !connected {
        return (false, Some("disconnected".to_string()));
    }
    if mode.is_read_only() {
        return (false, Some("read_only".to_string()));
    }
    (true, None)
}

fn push_action(
    out: &mut Vec<ServiceActionSpec>,
    target: &ServiceTarget,
    action: ServiceActionKind,
    mode: PermissionMode,
    connected: bool,
    verified: bool,
) {
    let risk = action_risk(target, action);
    let (enabled, disabled_reason) = if action.is_mutating() {
        mutating_gate(mode, connected, verified)
    } else if action == ServiceActionKind::Detail {
        (true, None)
    } else if !connected {
        (false, Some("disconnected".to_string()))
    } else {
        (true, None)
    };
    out.push(ServiceActionSpec {
        action,
        risk: risk.as_str().to_string(),
        enabled,
        disabled_reason,
    });
}

/// K8s 支持 `rollout restart` 的控制器类型（不含裸 Pod，且绝不支持把停止映射为 delete/scale 0）。
fn is_k8s_restartable_kind(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "deployment" | "deployments" | "statefulset" | "statefulsets" | "daemonset" | "daemonsets"
    )
}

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
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
                push_action(&mut actions, target, ServiceActionKind::ViewLogs, mode, connected, verified);
            }
        }
        ServiceTarget::Compose {
            project,
            service,
            container_id,
            working_dir,
            config_files,
        } => {
            if container_id.as_deref().is_some_and(|v| !v.trim().is_empty())
                || (!project.trim().is_empty() && !service.trim().is_empty())
            {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
                if !config_files.is_empty()
                    || working_dir.as_deref().is_some_and(|v| !v.trim().is_empty())
                {
                    push_action(&mut actions, target, ServiceActionKind::ViewConfig, mode, connected, verified);
                }
                push_action(&mut actions, target, ServiceActionKind::ViewLogs, mode, connected, verified);
            }
        }
        ServiceTarget::Systemd { unit } => {
            if !unit.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Reload, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
                push_action(&mut actions, target, ServiceActionKind::ViewConfig, mode, connected, verified);
                push_action(&mut actions, target, ServiceActionKind::ViewLogs, mode, connected, verified);
            }
        }
        ServiceTarget::NginxInstance {
            managed_by,
            unit,
            container_id,
            config_path,
        } => {
            if config_path.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                push_action(&mut actions, target, ServiceActionKind::ViewConfig, mode, connected, verified);
            }
            push_action(&mut actions, target, ServiceActionKind::TestConfig, mode, connected, verified);
            if managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(&mut actions, target, ServiceActionKind::Reload, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
            } else if managed_by == "docker"
                && container_id.as_deref().is_some_and(|c| !c.trim().is_empty())
            {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(&mut actions, target, ServiceActionKind::Reload, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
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
                push_action(&mut actions, target, ServiceActionKind::ViewConfig, mode, connected, verified);
            }
            push_action(&mut actions, target, ServiceActionKind::TestConfig, mode, connected, verified);
            if (managed_by == "systemd" && unit.as_deref().is_some_and(|u| !u.trim().is_empty()))
                || (managed_by == "docker"
                    && container_id.as_deref().is_some_and(|c| !c.trim().is_empty()))
            {
                push_action(&mut actions, target, ServiceActionKind::Reload, mode, connected, verified);
                push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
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
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
                if is_k8s_restartable_kind(resource_kind)
                    || resource_kind.eq_ignore_ascii_case("pod")
                {
                    push_action(&mut actions, target, ServiceActionKind::ViewLogs, mode, connected, verified);
                }
            }
        }
        ServiceTarget::Supervisor { program, .. } => {
            if !program.trim().is_empty() {
                if matches!(status, ServiceStatus::Running | ServiceStatus::Restarting) {
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
                push_action(&mut actions, target, ServiceActionKind::ViewConfig, mode, connected, verified);
                push_action(&mut actions, target, ServiceActionKind::ViewLogs, mode, connected, verified);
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
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Reload, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Stop, mode, connected, verified);
                } else {
                    push_action(&mut actions, target, ServiceActionKind::Start, mode, connected, verified);
                    push_action(&mut actions, target, ServiceActionKind::Restart, mode, connected, verified);
                }
                if cwd.as_deref().is_some_and(|v| !v.trim().is_empty())
                    || exec_path.as_deref().is_some_and(|v| !v.trim().is_empty())
                {
                    push_action(&mut actions, target, ServiceActionKind::ViewConfig, mode, connected, verified);
                }
                push_action(&mut actions, target, ServiceActionKind::ViewLogs, mode, connected, verified);
            }
        }
        ServiceTarget::Unknown { .. } => {
            // 未知服务仅保留只读详情入口，绝不提供写操作。
        }
    }

    actions
}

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

fn validate_k8s_ident(value: &str, label: &str) -> Result<String, String> {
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

fn validate_compose_ident(value: &str, label: &str) -> Result<String, String> {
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
                    format!("Restarts container {container_name}; service will be briefly unavailable.")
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
            let (execution, display_command) = if let Some(cid) =
                container_id.as_deref().filter(|v| !v.trim().is_empty())
            {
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
                    .ok_or_else(|| "未定位到 Nginx 对应的 Docker 容器，无法执行容器内 nginx -t".to_string())?;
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
                    Lang::En => "Read-only nginx -t syntax check; does not alter running services.".to_string(),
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
                    .ok_or_else(|| "未定位到 Nginx 对应的 systemd unit，禁止执行写操作".to_string())?;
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
                    .ok_or_else(|| "未定位到 Nginx 对应的 Docker 容器，禁止执行写操作".to_string())?;
                validate_container(cid).map_err(|e| e.to_string())?;
                let (execution, display_command) = if action == ServiceActionKind::Reload {
                    let q = shell_quote(cid);
                    let cmd = format!("docker exec -- {q} nginx -t && docker exec -- {q} nginx -s reload");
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
                Some(ctx) => format!("--context {} ", shell_quote(&validate_k8s_ident(ctx, "context")?)),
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
        (ServiceTarget::K8s { .. }, ServiceActionKind::Stop) => Err(
            "Kubernetes 工作负载不支持「停止」操作（不会默认删除资源或缩容至 0）".to_string(),
        ),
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
                (_, Lang::Zh) => format!("将对 Supervisor 托管程序 {prog} 执行{}。", action.label(lang)),
                (_, Lang::En) => format!("Runs {} on Supervisor program {prog}.", action.label(lang)),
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
        _ => Err("当前服务类型不支持该操作".to_string()),
    }
}

fn validate_managed_service_ident(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.starts_with('-') {
        return Err(format!("无效的 {label}"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '@' | '/'))
    {
        return Err(format!("{label}包含非法字符"));
    }
    Ok(trimmed.to_string())
}

/// 对配置文本进行严格脱敏：剥离私钥、环境变量值、密码/令牌/凭据，避免进入详情、模型或历史。
pub fn sanitize_config_text(raw: &str) -> (String, bool) {
    let (masked_keys, mut redacted) = mask_private_keys(raw);
    let mut out_lines = Vec::new();
    for line in masked_keys.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        // systemd Environment= / EnvironmentFile 值隐藏，防止泄露密钥或环境变量值。
        if lower.starts_with("environment=") {
            out_lines.push("Environment=*** (已脱敏)".to_string());
            redacted = true;
            continue;
        }
        if lower.contains("authorization")
            && (lower.contains("bearer ") || lower.contains("basic "))
        {
            out_lines.push("# Authorization header redacted (***)".to_string());
            redacted = true;
            continue;
        }
        let cleaned = redact(line);
        if cleaned != line {
            redacted = true;
        }
        out_lines.push(cleaned);
    }
    let mut joined = out_lines.join("\n");
    if joined.len() > MAX_CONFIG_PREVIEW_BYTES {
        let mut cut = MAX_CONFIG_PREVIEW_BYTES;
        while cut > 0 && !joined.is_char_boundary(cut) {
            cut -= 1;
        }
        joined.truncate(cut);
        joined.push_str("\n…（内容较长，已截断；完整内容可打开远程文件查看）");
    }
    (joined, redacted)
}

/* ------------------------------------------------------------------------- *
 * 后端服务注册表与一次性审批/执行令牌（防重放、防双击、严格归属校验）
 * ------------------------------------------------------------------------- */

#[derive(Debug, Clone)]
struct PendingServiceApprovalRecord {
    approval: ServiceActionApproval,
    target: ServiceTarget,
    plan: AdapterPlan,
    item: ServiceListItem,
    created_at: Instant,
}

#[derive(Debug, Clone)]
struct ReadyExecutionRecord {
    service_id: String,
    session_id: String,
    action: ServiceActionKind,
    target: ServiceTarget,
    plan: AdapterPlan,
    item: ServiceListItem,
    created_at: Instant,
}

#[derive(Default)]
struct ServiceRegistryInner {
    seq: u64,
    /// `service_id` → 后端核验过的完整记录
    by_id: HashMap<String, ServiceListItem>,
    /// `task_id` → 本轮发现并核验过的 `service_id` 集合
    by_task: HashMap<String, Vec<String>>,
    /// 挂起中的单次确认记录（按 `approval_id`）
    approvals: HashMap<String, PendingServiceApprovalRecord>,
    /// Full 模式下免逐条确认的单次执行令牌
    tokens: HashMap<String, ReadyExecutionRecord>,
}

#[derive(Clone, Default)]
pub struct ServiceRegistry {
    inner: Arc<Mutex<ServiceRegistryInner>>,
}

impl ServiceRegistry {
    fn prune_locked(inner: &mut ServiceRegistryInner) {
        let ttl = Duration::from_secs(APPROVAL_SECONDS + 60);
        inner
            .approvals
            .retain(|_, rec| rec.created_at.elapsed() < ttl);
        inner
            .tokens
            .retain(|_, rec| rec.created_at.elapsed() < Duration::from_secs(120));
        if inner.by_id.len() > MAX_REGISTRY_SERVICES {
            let mut entries: Vec<(String, i64)> = inner
                .by_id
                .iter()
                .map(|(k, v)| (k.clone(), v.verified_at))
                .collect();
            entries.sort_by_key(|(_, ts)| *ts);
            let drop_count = inner.by_id.len() - MAX_REGISTRY_SERVICES;
            for (id, _) in entries.into_iter().take(drop_count) {
                inner.by_id.remove(&id);
            }
        }
    }

    pub fn next_id(&self, prefix: &str) -> String {
        let mut inner = self.inner.lock().unwrap();
        inner.seq += 1;
        format!("{prefix}_{:02}", inner.seq)
    }

    pub fn register_for_task(&self, task_id: &str, items: Vec<ServiceListItem>) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        let mut ids = Vec::with_capacity(items.len());
        for item in items {
            ids.push(item.service_id.clone());
            inner.by_id.insert(item.service_id.clone(), item);
        }
        let entry = inner.by_task.entry(task_id.to_string()).or_default();
        for id in ids {
            if !entry.contains(&id) {
                entry.push(id);
            }
        }
    }

    pub fn upsert_verified(&self, item: ServiceListItem) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        inner.by_id.insert(item.service_id.clone(), item);
    }

    pub fn get(&self, service_id: &str) -> Option<ServiceListItem> {
        let inner = self.inner.lock().unwrap();
        inner.by_id.get(service_id).cloned()
    }

    /// 校验模型在 `show_service_list` 中提交的 `serviceIds`：
    /// 仅返回本轮任务（或同工作区已核验）的真实记录；未核验 ID 全部剔除并单独返回。
    pub fn resolve_for_display(
        &self,
        task_id: &str,
        workspace_id: Option<&str>,
        requested_ids: &[String],
    ) -> (Vec<ServiceListItem>, Vec<String>) {
        let inner = self.inner.lock().unwrap();
        let task_ids: HashSet<&str> = inner
            .by_task
            .get(task_id)
            .map(|list| list.iter().map(String::as_str).collect())
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let mut valid = Vec::new();
        let mut rejected = Vec::new();
        for raw_id in requested_ids {
            let id = raw_id.trim();
            if id.is_empty() || !seen.insert(id.to_string()) {
                continue;
            }
            let Some(item) = inner.by_id.get(id) else {
                rejected.push(id.to_string());
                continue;
            };
            let belongs_to_task = task_ids.contains(id);
            let belongs_to_workspace = workspace_id
                .zip(item.workspace_id.as_deref())
                .map(|(a, b)| a == b)
                .unwrap_or(false);
            if !belongs_to_task && !belongs_to_workspace {
                rejected.push(id.to_string());
                continue;
            }
            valid.push(item.clone());
        }
        (valid, rejected)
    }

    pub fn store_approval(
        &self,
        approval: ServiceActionApproval,
        target: ServiceTarget,
        plan: AdapterPlan,
        item: ServiceListItem,
    ) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        inner.approvals.insert(
            approval.approval_id.clone(),
            PendingServiceApprovalRecord {
                approval,
                target,
                plan,
                item,
                created_at: Instant::now(),
            },
        );
    }

    pub fn take_approval(
        &self,
        approval_id: &str,
    ) -> Option<(ServiceActionApproval, ServiceTarget, AdapterPlan, ServiceListItem)> {
        let mut inner = self.inner.lock().unwrap();
        inner
            .approvals
            .remove(approval_id)
            .map(|r| (r.approval, r.target, r.plan, r.item))
    }

    pub fn store_ready_token(
        &self,
        token: String,
        service_id: String,
        session_id: String,
        action: ServiceActionKind,
        target: ServiceTarget,
        plan: AdapterPlan,
        item: ServiceListItem,
    ) {
        let mut inner = self.inner.lock().unwrap();
        Self::prune_locked(&mut inner);
        inner.tokens.insert(
            token,
            ReadyExecutionRecord {
                service_id,
                session_id,
                action,
                target,
                plan,
                item,
                created_at: Instant::now(),
            },
        );
    }

    pub fn take_ready_token(
        &self,
        token: &str,
    ) -> Option<(
        String,
        String,
        ServiceActionKind,
        ServiceTarget,
        AdapterPlan,
        ServiceListItem,
    )> {
        let mut inner = self.inner.lock().unwrap();
        inner.tokens.remove(token).map(|r| {
            (
                r.service_id,
                r.session_id,
                r.action,
                r.target,
                r.plan,
                r.item,
            )
        })
    }
}

/* ------------------------------------------------------------------------- *
 * 实时只读发现、复查与详情读取（复用 docker / systemd / nginx / k8s 既有能力）
 * ------------------------------------------------------------------------- */

fn map_docker_status(state: &str) -> ServiceStatus {
    match state.to_ascii_lowercase().as_str() {
        "running" => ServiceStatus::Running,
        "restarting" => ServiceStatus::Restarting,
        "exited" | "created" | "paused" => ServiceStatus::Stopped,
        "dead" => ServiceStatus::Failed,
        _ => ServiceStatus::Unknown,
    }
}

fn map_systemd_status(active: &str, sub: &str) -> ServiceStatus {
    match (active, sub) {
        ("active", "running") | ("active", "exited") => ServiceStatus::Running,
        ("activating", _) | ("reloading", _) => ServiceStatus::Restarting,
        ("failed", _) | (_, "failed") => ServiceStatus::Failed,
        ("inactive", _) | ("deactivating", _) => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

fn map_k8s_status(ready: i64, desired: i64, phase: Option<&str>) -> ServiceStatus {
    if let Some(p) = phase {
        return match p {
            "Running" => ServiceStatus::Running,
            "Pending" => ServiceStatus::Restarting,
            "Failed" | "CrashLoopBackOff" => ServiceStatus::Failed,
            "Succeeded" => ServiceStatus::Stopped,
            _ => ServiceStatus::Unknown,
        };
    }
    if desired == 0 {
        ServiceStatus::Stopped
    } else if ready >= desired {
        ServiceStatus::Running
    } else if ready > 0 {
        ServiceStatus::Degraded
    } else {
        ServiceStatus::Failed
    }
}

/// 归一模型传入的 `discover_services.kind`，兼容常见别名，避免返回 0 条。
pub fn normalize_discover_kind(raw: Option<&str>) -> &'static str {
    let normalized = raw.unwrap_or("all").trim().to_ascii_lowercase();
    match normalized.as_str() {
        "" | "all" | "*" | "any" | "service" | "services" | "everything" => "all",
        "docker" | "container" | "containers" => "docker",
        "compose" | "docker-compose" | "docker_compose" | "stack" | "stacks" => "compose",
        "systemd" | "system" | "unit" | "units" | "daemon" | "daemons" => "systemd",
        "nginx" | "openresty" | "tengine" | "web" | "site" | "sites" | "vhost" | "vhosts" => {
            "nginx"
        }
        "k8s" | "kubernetes" | "kube" | "pod" | "pods" | "workload" | "workloads"
        | "deployment" | "deployments" => "k8s",
        "supervisor" | "supervisord" => "supervisor",
        "pm2" | "node" => "pm2",
        _ => "all",
    }
}

/// 解析 `discover_services` 的 `(kind, filter)`：
/// 若模型把具体服务名（如 `mysql`、`redis`、`caddy`）传进 `kind` 且 `filter` 为空，
/// 自动转为 `("all", "<service>")` 跨全量服务管理器精准检索，而不是返回无关列表。
pub fn resolve_discover_scope(kind: Option<&str>, filter: Option<&str>) -> (&'static str, String) {
    let raw_kind = kind.unwrap_or("").trim().to_ascii_lowercase();
    let raw_filter = filter.unwrap_or("").trim().to_ascii_lowercase();
    let normalized = normalize_discover_kind(kind);
    let is_known_category = matches!(
        raw_kind.as_str(),
        "" | "all"
            | "*"
            | "any"
            | "service"
            | "services"
            | "everything"
            | "docker"
            | "container"
            | "containers"
            | "compose"
            | "docker-compose"
            | "docker_compose"
            | "stack"
            | "stacks"
            | "systemd"
            | "system"
            | "unit"
            | "units"
            | "daemon"
            | "daemons"
            | "nginx"
            | "openresty"
            | "tengine"
            | "web"
            | "site"
            | "sites"
            | "vhost"
            | "vhosts"
            | "k8s"
            | "kubernetes"
            | "kube"
            | "pod"
            | "pods"
            | "workload"
            | "workloads"
            | "deployment"
            | "deployments"
            | "supervisor"
            | "supervisord"
            | "pm2"
            | "node"
    );
    if !is_known_category && raw_filter.is_empty() && !raw_kind.is_empty() {
        ("all", raw_kind)
    } else {
        (normalized, raw_filter)
    }
}

fn is_os_plumbing_unit(unit: &str) -> bool {
    let u = unit.trim().to_ascii_lowercase();
    u.starts_with("systemd-")
        || u.starts_with("getty@")
        || u.starts_with("serial-getty@")
        || u.starts_with("user@")
        || u.starts_with("dbus")
        || u.starts_with("polkit")
        || u.starts_with("udisks")
        || u.starts_with("upower")
        || u.starts_with("ModemManager".to_ascii_lowercase().as_str())
        || u.starts_with("wpa_supplicant")
        || u.starts_with("networkmanager-wait-online")
        || u.starts_with("irqbalance")
        || u.starts_with("multipathd")
        || u.starts_with("snapd")
        || u.starts_with("unattended-upgrades")
        || u.starts_with("cloud-init")
}

fn map_supervisor_status(raw: &str) -> ServiceStatus {
    match raw.trim().to_ascii_uppercase().as_str() {
        "RUNNING" => ServiceStatus::Running,
        "STARTING" => ServiceStatus::Restarting,
        "FATAL" | "BACKOFF" => ServiceStatus::Failed,
        "STOPPED" | "STOPPING" | "EXITED" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

fn map_pm2_status(raw: &str) -> ServiceStatus {
    match raw.trim().to_ascii_lowercase().as_str() {
        "online" => ServiceStatus::Running,
        "launching" | "stopping" | "waiting restart" => ServiceStatus::Restarting,
        "errored" => ServiceStatus::Failed,
        "stopped" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

/// 纯函数：解析 `supervisorctl status` 输出行。
pub fn parse_supervisor_status_lines(raw: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("error:") || trimmed.contains("no such file") {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let upper = state.to_ascii_uppercase();
        if !matches!(
            upper.as_str(),
            "RUNNING" | "STOPPED" | "STARTING" | "STOPPING" | "FATAL" | "BACKOFF" | "EXITED" | "UNKNOWN"
        ) {
            continue;
        }
        let detail = parts.collect::<Vec<_>>().join(" ");
        out.push((name.to_string(), upper, detail));
    }
    out
}

fn is_nginx_container(image: &str, name: &str) -> bool {
    let img = image.to_ascii_lowercase();
    let nm = name.to_ascii_lowercase();
    ["nginx", "openresty", "tengine"]
        .iter()
        .any(|kw| img.contains(kw) || nm.contains(kw))
}

fn is_nginx_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.trim().to_ascii_lowercase().as_str(),
        "nginx.service" | "openresty.service" | "tengine.service"
    )
}

fn is_nginx_backup_site(site_name: &str) -> bool {
    let lower = site_name.to_ascii_lowercase();
    lower.contains(".bls-bak.")
        || lower.contains(".bls-bak-")
        || lower.ends_with(".bak")
        || lower.ends_with(".backup")
        || lower.ends_with('~')
}

/// 探测远端服务并登记到 `ServiceRegistry`，返回后端核验后的结构化条目。
pub async fn discover_services_live(
    mgr: &SshSessionManager,
    registry: &ServiceRegistry,
    task_id: &str,
    workspace_id: Option<&str>,
    server_id: Option<&str>,
    server_name: &str,
    session_id: &str,
    permission_mode: PermissionMode,
    req: &DiscoverServicesRequest,
) -> Vec<ServiceListItem> {
    let now = crate::db::AppDb::now();
    let (kind_filter, text_filter) =
        resolve_discover_scope(req.kind.as_deref(), req.filter.as_deref());
    let matches_filter = |haystack: &str| {
        text_filter.is_empty() || haystack.to_ascii_lowercase().contains(&text_filter)
    };

    let mut out: Vec<ServiceListItem> = Vec::new();
    // 记录宿主机 systemd Nginx（优先保留运行中的单元，避免停用残留单元遮蔽容器 Nginx）
    let mut nginx_systemd_unit: Option<(String, ServiceStatus, String, bool)> = None;
    // 记录全部 Docker 托管的 Nginx/OpenResty/Tengine 容器
    let mut nginx_docker_containers: Vec<crate::docker::ContainerInfo> = Vec::new();

    // 1. Docker / Compose
    if matches!(kind_filter, "all" | "docker" | "compose" | "nginx") {
        if let Ok(snapshot) = crate::docker::collect_snapshot(mgr, session_id).await {
            if snapshot.available {
                // 批量 inspect 提取 Compose labels（静默忽略单次失败，退回 docker ps）。
                let mut compose_map: HashMap<String, (String, String, Option<String>, Vec<String>)> =
                    HashMap::new();
                if kind_filter != "nginx" {
                    for chunk in snapshot.containers.chunks(20) {
                        let ids: Vec<String> = chunk.iter().map(|c| c.id.clone()).collect();
                        if let Ok(raw) = run_on_linux(
                            mgr,
                            session_id,
                            &Capability::DockerInspectMany { containers: ids },
                        )
                        .await
                        {
                            for line in raw.lines() {
                                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                                    continue;
                                };
                                let Some(cid) = v.get("Id").and_then(Value::as_str) else {
                                    continue;
                                };
                                let labels = v.pointer("/Config/Labels").and_then(Value::as_object);
                                let project = labels
                                    .and_then(|m| m.get("com.docker.compose.project"))
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                                let service = labels
                                    .and_then(|m| m.get("com.docker.compose.service"))
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                                if let (Some(p), Some(s)) = (project, service) {
                                    let wd = labels
                                        .and_then(|m| m.get("com.docker.compose.project.working_dir"))
                                        .and_then(Value::as_str)
                                        .map(str::to_string);
                                    let files = labels
                                        .and_then(|m| m.get("com.docker.compose.project.config_files"))
                                        .and_then(Value::as_str)
                                        .map(|raw| {
                                            raw.split(':')
                                                .map(str::trim)
                                                .filter(|p| !p.is_empty())
                                                .map(str::to_string)
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    compose_map.insert(cid.to_string(), (p, s, wd, files));
                                }
                            }
                        }
                    }
                }

                for container in snapshot.containers {
                    if is_nginx_container(&container.image, &container.name) {
                        nginx_docker_containers.push(container.clone());
                    }
                    if kind_filter == "nginx" {
                        continue;
                    }
                    let status = map_docker_status(&container.state);
                    let compose = compose_map.get(&container.id);
                    if kind_filter == "compose" && compose.is_none() {
                        continue;
                    }
                    let (kind, target, summary) = if let Some((project, service, wd, files)) =
                        compose
                    {
                        let ports = if container.ports.trim().is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", container.ports.trim())
                        };
                        (
                            ServiceKind::Compose,
                            ServiceTarget::Compose {
                                project: project.clone(),
                                service: service.clone(),
                                container_id: Some(container.id.clone()),
                                working_dir: wd.clone(),
                                config_files: files.clone(),
                            },
                            format!("{project}/{service} · {}{ports}", container.image),
                        )
                    } else {
                        let ports = if container.ports.trim().is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", container.ports.trim())
                        };
                        (
                            ServiceKind::Docker,
                            ServiceTarget::Docker {
                                container_id: container.id.clone(),
                                container_name: container.name.clone(),
                                image: Some(container.image.clone()),
                            },
                            format!("{}{ports}", container.image),
                        )
                    };
                    if !matches_filter(&format!("{} {}", container.name, summary)) {
                        continue;
                    }
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind,
                        name: container.name,
                        status,
                        status_text: container.status,
                        summary,
                        target,
                        actions,
                        verified_at: now,
                        from_history: false,
                    });
                }
            }
        }
    }

    // 2. systemd
    if matches!(kind_filter, "all" | "systemd" | "nginx") {
        if let Ok(mut units) = crate::systemd::collect_services(mgr, session_id).await {
            // 应用/基础设施服务排在底层系统基础单元之前，避免 `kind="all"` 截断时挤掉 mysql/redis/nginx 等真实服务。
            units.sort_by_key(|u| {
                (
                    is_os_plumbing_unit(&u.unit),
                    !(u.is_running() || u.is_failed()),
                    u.unit.clone(),
                )
            });
            let mut systemd_added = 0usize;
            let systemd_cap = if kind_filter == "all" { 45 } else { 80 };
            for unit in units {
                if is_nginx_systemd_unit(&unit.unit) {
                    let st = map_systemd_status(&unit.active, &unit.sub);
                    let running = unit.is_running();
                    let should_replace = match &nginx_systemd_unit {
                        None => true,
                        Some((_, _, _, prev_running)) => !*prev_running && running,
                    };
                    if should_replace {
                        nginx_systemd_unit = Some((
                            unit.unit.clone(),
                            st,
                            format!("{} ({})", unit.active, unit.sub),
                            running,
                        ));
                    }
                }
                if kind_filter == "nginx" {
                    continue;
                }
                // 默认聚焦运行中、失败或匹配过滤词的服务，避免把 120 个系统内部单元全塞给模型。
                let interesting = unit.is_running()
                    || unit.is_failed()
                    || !text_filter.is_empty()
                    || kind_filter == "systemd";
                if !interesting {
                    continue;
                }
                if !matches_filter(&format!("{} {}", unit.unit, unit.description)) {
                    continue;
                }
                let status = map_systemd_status(&unit.active, &unit.sub);
                let target = ServiceTarget::Systemd {
                    unit: unit.unit.clone(),
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Systemd,
                    name: unit.unit,
                    status,
                    status_text: format!("{} ({})", unit.active, unit.sub),
                    summary: unit.description,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
                });
                systemd_added += 1;
                if systemd_added >= systemd_cap && text_filter.is_empty() {
                    break;
                }
            }
        }
    }

    // 3. Nginx（同时支持宿主机 systemd / 独立进程 / `/etc/nginx` 站点 与 Docker 托管 Nginx 容器）
    if matches!(kind_filter, "all" | "nginx") {
        // 宿主机 `/etc/nginx` 缺失或为空时不能跳过 Nginx 实例发现（容器部署 Nginx 宿主机常无此目录）。
        let raw_sites = crate::nginx::collect_sites_with_summary(mgr, session_id)
            .await
            .unwrap_or_default();
        let sites: Vec<_> = raw_sites
            .into_iter()
            .filter(|site| !is_nginx_backup_site(&site.name))
            .collect();

        let has_running_systemd_nginx = nginx_systemd_unit
            .as_ref()
            .is_some_and(|(_, _, _, running)| *running);
        let has_running_docker_nginx = nginx_docker_containers.iter().any(|c| c.is_running());

        // 兜底探测非 systemd 托管的宿主机 Nginx 进程（如源码编译 / 宝塔 / 1Panel）
        let host_process_running = if !has_running_systemd_nginx && !has_running_docker_nginx {
            mgr.exec(
                session_id,
                "pgrep -x nginx >/dev/null 2>&1 || pgrep -x openresty >/dev/null 2>&1 || pgrep -x tengine >/dev/null 2>&1",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .is_some_and(|r| r.exit_code == Some(0))
        } else {
            false
        };

        let primary_docker_cid = nginx_docker_containers
            .iter()
            .find(|c| c.is_running())
            .or_else(|| nginx_docker_containers.first())
            .map(|c| c.id.clone());

        // 3a. 宿主机 Nginx 实例（systemd / 宿主机进程 / 仅有宿主机配置站点时）
        let emit_host_instance = has_running_systemd_nginx
            || host_process_running
            || (nginx_systemd_unit.is_some() && nginx_docker_containers.is_empty())
            || (!sites.is_empty() && nginx_docker_containers.is_empty());

        if emit_host_instance {
            let (inst_managed_by, inst_unit, inst_status, inst_status_text, inst_name) =
                if let Some((unit_name, st, st_text, _)) = &nginx_systemd_unit {
                    (
                        "systemd",
                        Some(unit_name.clone()),
                        *st,
                        st_text.clone(),
                        unit_name
                            .strip_suffix(".service")
                            .unwrap_or(unit_name)
                            .to_string(),
                    )
                } else if host_process_running {
                    (
                        "process",
                        None,
                        ServiceStatus::Running,
                        "宿主机进程运行中".to_string(),
                        "nginx".to_string(),
                    )
                } else {
                    (
                        "unknown",
                        None,
                        ServiceStatus::Unknown,
                        "未定位运行实例".to_string(),
                        "nginx".to_string(),
                    )
                };

            let inst_target = ServiceTarget::NginxInstance {
                managed_by: inst_managed_by.to_string(),
                unit: inst_unit,
                container_id: None,
                config_path: Some("/etc/nginx/nginx.conf".to_string()),
            };
            let inst_summary = format!("{} 个站点配置 · /etc/nginx/nginx.conf", sites.len());
            if matches_filter(&format!("nginx {inst_name} {inst_summary}")) {
                let actions = compute_service_actions(
                    &inst_target,
                    inst_status,
                    permission_mode,
                    true,
                    true,
                );
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::NginxInstance,
                    name: inst_name,
                    status: inst_status,
                    status_text: inst_status_text,
                    summary: inst_summary,
                    target: inst_target,
                    actions,
                    verified_at: now,
                    from_history: false,
                });
            }
        }

        // 3b. Docker 托管的 Nginx 实例：按 `kind="nginx"` 查询时逐一展示（`kind="all"` 已在 Docker/Compose 段落列出，避免重复）
        if kind_filter == "nginx" {
            for container in &nginx_docker_containers {
                let status = map_docker_status(&container.state);
                let ports = if container.ports.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", container.ports.trim())
                };
                let summary = format!("Docker Nginx · {}{ports}", container.image);
                if !matches_filter(&format!("nginx {} {}", container.name, summary)) {
                    continue;
                }
                let inst_target = ServiceTarget::NginxInstance {
                    managed_by: "docker".to_string(),
                    unit: None,
                    container_id: Some(container.id.clone()),
                    config_path: Some("/etc/nginx/nginx.conf".to_string()),
                };
                let actions =
                    compute_service_actions(&inst_target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::NginxInstance,
                    name: container.name.clone(),
                    status,
                    status_text: container.status.clone(),
                    summary,
                    target: inst_target,
                    actions,
                    verified_at: now,
                    from_history: false,
                });
            }
        }

        // 3c. 宿主机 Nginx 站点配置（绑定到真实管理者：活跃 systemd 优先，其次 Docker Nginx 容器）
        let (site_managed_by, site_unit, site_container_id) = if has_running_systemd_nginx
            || (nginx_systemd_unit.is_some() && primary_docker_cid.is_none())
        {
            (
                "systemd",
                nginx_systemd_unit.as_ref().map(|(u, _, _, _)| u.clone()),
                None,
            )
        } else if primary_docker_cid.is_some() {
            ("docker", None, primary_docker_cid.clone())
        } else {
            ("unknown", None, None)
        };

        for site in sites {
            let domains = if site.server_names.is_empty() {
                site.name.clone()
            } else {
                site.server_names.join(", ")
            };
            let ports = if site.listen_ports.is_empty() {
                String::new()
            } else {
                format!(
                    " :{}",
                    site.listen_ports
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                )
            };
            let summary = format!("{domains}{ports} · {}", site.path);
            if !matches_filter(&format!("nginx {} {}", site.name, summary)) {
                continue;
            }
            let status = if site.enabled {
                ServiceStatus::Enabled
            } else {
                ServiceStatus::Disabled
            };
            let target = ServiceTarget::NginxSite {
                site_name: site.name.clone(),
                config_path: site.path.clone(),
                enabled: site.enabled,
                managed_by: site_managed_by.to_string(),
                unit: site_unit.clone(),
                container_id: site_container_id.clone(),
                server_names: site.server_names,
                listen_ports: site.listen_ports,
            };
            let actions = compute_service_actions(&target, status, permission_mode, true, true);
            out.push(ServiceListItem {
                service_id: registry.next_id("svc"),
                workspace_id: workspace_id.map(str::to_string),
                server_id: server_id.map(str::to_string),
                server_name: server_name.to_string(),
                session_id: session_id.to_string(),
                kind: ServiceKind::NginxSite,
                name: site.name,
                status,
                status_text: if site.enabled {
                    "已启用".to_string()
                } else {
                    "未启用".to_string()
                },
                summary,
                target,
                actions,
                verified_at: now,
                from_history: false,
            });
        }
    }

    // 4. Kubernetes（不强依赖集群级 `get nodes` 权限，兼容命名空间 RBAC，并支持工作负载与独立 Pod）
    if matches!(kind_filter, "all" | "k8s") {
        let kube_probe = mgr
            .exec(
                session_id,
                "command -v kubectl >/dev/null 2>&1 && (kubectl config current-context 2>/dev/null || echo '__default__')",
                Duration::from_secs(6),
            )
            .await
            .ok()
            .filter(|r| r.exit_code == Some(0));

        if let Some(probe) = kube_probe {
            let ctx_raw = probe.stdout.trim();
            let context = if ctx_raw.is_empty() || ctx_raw == "__default__" {
                None
            } else {
                Some(ctx_raw.to_string())
            };

            // 优先读取工作负载控制器（Deployment/StatefulSet/DaemonSet），无全集群权限时回退当前命名空间
            let mut workloads_items: Vec<Value> = Vec::new();
            for cmd in [
                "kubectl get deployments,statefulsets,daemonsets --all-namespaces -o json 2>/dev/null",
                "kubectl get deployments,statefulsets,daemonsets -o json 2>/dev/null",
            ] {
                if let Ok(res) = mgr.exec(session_id, cmd, Duration::from_secs(12)).await {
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
                    .or_else(|| {
                        item.pointer("/status/numberReady")
                            .and_then(Value::as_i64)
                    })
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
                let actions = compute_service_actions(
                    &target,
                    status,
                    permission_mode,
                    true,
                    true,
                );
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
                });
                k8s_workloads_added += 1;
            }

            // 按 `kind="k8s"` 查询或无控制器工作负载时，补充枚举 Pod（仅只读详情与查看日志，绝不暴露 Restart/Stop）
            if kind_filter == "k8s" || k8s_workloads_added == 0 {
                let mut pod_items: Vec<Value> = Vec::new();
                for cmd in [
                    "kubectl get pods --all-namespaces -o json 2>/dev/null",
                    "kubectl get pods -o json 2>/dev/null",
                ] {
                    if let Ok(res) = mgr.exec(session_id, cmd, Duration::from_secs(12)).await {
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
                    });
                }
            }
        }
    }

    // 5. Supervisor（常见 Python / Go / 后台常驻进程管理器，支持查看配置与重启/启停）
    if matches!(kind_filter, "all" | "supervisor") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v supervisorctl >/dev/null 2>&1 && supervisorctl status 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for (program, state_str, detail) in parse_supervisor_status_lines(&res.stdout) {
                let summary = if detail.is_empty() {
                    format!("Supervisor · {state_str}")
                } else {
                    format!("Supervisor · {detail}")
                };
                if !matches_filter(&format!("supervisor {program} {summary}")) {
                    continue;
                }
                let status = map_supervisor_status(&state_str);
                let target = ServiceTarget::Supervisor {
                    program: program.clone(),
                    config_path: None,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Supervisor,
                    name: program,
                    status,
                    status_text: state_str,
                    summary,
                    target,
                    actions,
                    verified_at: now,
                    from_history: false,
                });
            }
        }
    }

    // 6. PM2（Node.js 进程管理器：只读安全元信息，绝不读取 pm2_env 环境变量密钥）
    if matches!(kind_filter, "all" | "pm2") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v pm2 >/dev/null 2>&1 && pm2 jlist 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            if let Ok(Value::Array(apps)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for app in apps.iter().take(50) {
                    let app_name = app
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if app_name.is_empty() {
                        continue;
                    }
                    let pm_id = app.get("pm_id").and_then(Value::as_i64);
                    let status_raw = app
                        .pointer("/pm2_env/status")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let exec_path = app
                        .pointer("/pm2_env/pm_exec_path")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let cwd = app
                        .pointer("/pm2_env/pm_cwd")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let exec_mode = app
                        .pointer("/pm2_env/exec_mode")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let mut parts = vec!["PM2".to_string()];
                    if !exec_mode.is_empty() {
                        parts.push(exec_mode.to_string());
                    }
                    if let Some(ref path) = exec_path {
                        parts.push(path.clone());
                    }
                    let summary = parts.join(" · ");
                    if !matches_filter(&format!("pm2 {app_name} {summary}")) {
                        continue;
                    }
                    let status = map_pm2_status(status_raw);
                    let target = ServiceTarget::Pm2 {
                        app_name: app_name.clone(),
                        pm_id,
                        exec_path,
                        cwd,
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Pm2,
                        name: app_name,
                        status,
                        status_text: status_raw.to_string(),
                        summary,
                        target,
                        actions,
                        verified_at: now,
                        from_history: false,
                    });
                }
            }
        }
    }

    registry.register_for_task(task_id, out.clone());
    out
}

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
                    (map_docker_status(&cfg.state), cfg.state, item.target.clone())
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
                Some(ctx) => format!("--context {} ", shell_quote(&validate_k8s_ident(ctx, "context")?)),
                None => String::new(),
            };
            let res = mgr
                .exec(
                    session_id,
                    &format!(
                        "kubectl {ctx_flag}get {}/{} -n {} -o json",
                        shell_quote(&rk),
                        shell_quote(&rn),
                        shell_quote(&ns)
                    ),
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
            if let Some((_, state_str, _)) = parse_supervisor_status_lines(&res.stdout).into_iter().next() {
                (map_supervisor_status(&state_str), state_str, item.target.clone())
            } else {
                (ServiceStatus::Unknown, "unknown".to_string(), item.target.clone())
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
                None => (ServiceStatus::Stopped, "not found".to_string(), item.target.clone()),
            }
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
        .map(|v| v.to_string());
    let ready = value
        .pointer("/status/readyReplicas")
        .and_then(Value::as_i64)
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
        .or_else(|| value.pointer("/spec/containers"))
        .and_then(Value::as_array);
    let mut port_fields = Vec::new();
    let mut mount_fields = Vec::new();
    let mut config_items = Vec::new();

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

fn is_readable_config_filename(path: &str) -> bool {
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
async fn collect_mounted_config_items(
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

fn compose_config_path(path: &str, working_dir: Option<&str>) -> Option<String> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    if path.starts_with('/') {
        return Some(path.to_owned());
    }
    let base = working_dir
        .filter(|base| base.starts_with('/') && !base.chars().any(char::is_control))?;
    Some(crate::ssh::posix_join(base, path))
}

/// 按需读取单条服务的 `service-detail.v1` 结构化详情（严格脱敏）。
pub async fn fetch_service_detail_live(
    mgr: &SshSessionManager,
    item: &ServiceListItem,
    session_id: &str,
) -> Result<ServiceDetailPayload, String> {
    if !mgr.is_connected(session_id).await {
        return Err("目标服务器连接已断开，无法读取实时详情".to_string());
    }
    let now = crate::db::AppDb::now();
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
                    reason: config_items
                        .is_empty()
                        .then(|| "安全摘要已隐藏环境变量与启动命令；未检测到宿主机挂载配置文件".to_string()),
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
            for path in config_files {
                let resolved = compose_config_path(path, working_dir.as_deref());
                let preview = match &resolved {
                    Some(path) => {
                        run_capability(mgr, session_id, &Capability::ReadFile { path: path.clone() })
                            .await
                            .ok()
                    }
                    None => None,
                };
                let state = if preview.is_some() {
                    "ok"
                } else if resolved.is_some() {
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
                    path: resolved.unwrap_or_else(|| path.clone()),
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
                    state: Some(if config_items.is_empty() {
                        "unread".to_string()
                    } else {
                        "ok".to_string()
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
                let preview = run_capability(
                    mgr,
                    session_id,
                    &Capability::ReadFile { path: fp.clone() },
                )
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
                            state: Some(if test_out.is_some() { "ok" } else { "unread" }.to_string()),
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
                            state: Some(if ports.is_empty() { "unavailable" } else { "ok" }.to_string()),
                            reason: ports.is_empty().then(|| "未暴露宿主机端口".to_string()),
                            fields: ports,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Mounts,
                            title: "挂载".to_string(),
                            state: Some(if mounts.is_empty() { "unavailable" } else { "ok" }.to_string()),
                            reason: mounts.is_empty().then(|| "无卷或绑定挂载".to_string()),
                            fields: mounts,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::ConfigFiles,
                            title: "配置".to_string(),
                            state: Some(if config_items.is_empty() { "unread" } else { "ok" }.to_string()),
                            reason: config_items
                                .is_empty()
                                .then(|| "Nginx 配置位于容器内部，未检测到宿主机挂载配置文件".to_string()),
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
                            state: Some(if test_res.is_some() { "ok" } else { "unread" }.to_string()),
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
                Some(ctx) => format!("--context {} ", shell_quote(&validate_k8s_ident(ctx, "context")?)),
                None => String::new(),
            };
            let res = mgr
                .exec(
                    session_id,
                    &format!(
                        "kubectl {ctx_flag}get {}/{} -n {} -o json",
                        shell_quote(&rk),
                        shell_quote(&rn),
                        shell_quote(&ns)
                    ),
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
            let sections = k8s_detail_sections_from_json(
                &json,
                context.as_deref(),
                &ns,
                resource_kind,
                &rn,
            );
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
                if let Ok(r) = mgr.exec(session_id, &grep_cmd, Duration::from_secs(6)).await {
                    let p = r.stdout.trim();
                    if p.starts_with('/') {
                        found_path = Some(p.to_string());
                    }
                }
            }
            let mut config_items = Vec::new();
            if let Some(ref path) = found_path {
                let raw = run_capability(mgr, session_id, &Capability::ReadFile { path: path.clone() })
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
                    state: Some(if config_items.is_empty() { "unread" } else { "ok" }.to_string()),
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
            if let Ok(res) = mgr.exec(session_id, "pm2 jlist 2>/dev/null", Duration::from_secs(8)).await {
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
                    state: Some(if config_items.is_empty() { "unread" } else { "ok" }.to_string()),
                    reason: config_items
                        .is_empty()
                        .then(|| "安全摘要已隐藏环境变量；工作目录中未检测到 ecosystem.config.*".to_string()),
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
        ServiceTarget::Unknown { identifier, detail } => {
            let sections = vec![
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::Overview,
                    title: "概览".to_string(),
                    state: Some("ok".to_string()),
                    reason: None,
                    fields: vec![
                        ServiceDetailField {
                            label: "标识".to_string(),
                            value: identifier.clone(),
                            state: Some("ok".to_string()),
                            mono: true,
                        },
                        ServiceDetailField {
                            label: "说明".to_string(),
                            value: detail
                                .clone()
                                .unwrap_or_else(|| "无现成服务适配能力，仅提供只读概览".to_string()),
                            state: Some("ok".to_string()),
                            mono: false,
                        },
                    ],
                    items: Vec::new(),
                },
                ServiceDetailSection {
                    kind: ServiceDetailSectionKind::ConfigFiles,
                    title: "配置".to_string(),
                    state: Some("unavailable".to_string()),
                    reason: Some("该服务类型暂无结构化配置读取适配器".to_string()),
                    fields: Vec::new(),
                    items: Vec::new(),
                },
            ];
            (item.status, item.status_text.clone(), sections)
        }
    };

    Ok(ServiceDetailPayload {
        schema_type: SERVICE_DETAIL_SCHEMA.to_string(),
        service_id: item.service_id.clone(),
        workspace_id: item.workspace_id.clone(),
        server_id: item.server_id.clone(),
        server_name: item.server_name.clone(),
        session_id: session_id.to_string(),
        name: item.name.clone(),
        kind: item.kind,
        status,
        status_text,
        fetched_at: now,
        sections,
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compose_config_path_uses_the_remote_project_directory() {
        assert_eq!(
            compose_config_path("../docker-compose.yml", Some("/opt/nginx/conf")).as_deref(),
            Some("/opt/nginx/docker-compose.yml")
        );
        assert_eq!(compose_config_path("./compose.yaml", None), None);
        assert_eq!(compose_config_path("./compose.yaml", Some("relative/base")), None);
        assert_eq!(compose_config_path("/opt/compose.yaml", None).as_deref(), Some("/opt/compose.yaml"));
    }

    fn sample_item(id: &str, workspace: &str, server: &str, target: ServiceTarget) -> ServiceListItem {
        let kind = target.service_kind();
        let actions = compute_service_actions(
            &target,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
        ServiceListItem {
            service_id: id.to_string(),
            workspace_id: Some(workspace.to_string()),
            server_id: Some(format!("srv-{server}")),
            server_name: server.to_string(),
            session_id: format!("sess-{server}"),
            kind,
            name: "nginx".to_string(),
            status: ServiceStatus::Running,
            status_text: "running".to_string(),
            summary: "test".to_string(),
            target,
            actions,
            verified_at: 1000,
            from_history: false,
        }
    }

    #[test]
    fn capability_matrix_respects_resource_type_and_permission_mode() {
        let docker = ServiceTarget::Docker {
            container_id: "a1b2c3d4e5f6".to_string(),
            container_name: "api".to_string(),
            image: Some("app:latest".to_string()),
        };
        let docker_ask =
            compute_service_actions(&docker, ServiceStatus::Running, PermissionMode::Ask, true, true);
        let kinds: Vec<_> = docker_ask.iter().map(|a| a.action).collect();
        assert_eq!(
            kinds,
            vec![
                ServiceActionKind::Detail,
                ServiceActionKind::Restart,
                ServiceActionKind::Stop,
                ServiceActionKind::ViewLogs
            ]
        );
        assert!(docker_ask.iter().all(|a| a.enabled));

        // 只读模式保留详情，改动操作受限
        let docker_ro = compute_service_actions(
            &docker,
            ServiceStatus::Running,
            PermissionMode::ReadOnly,
            true,
            true,
        );
        assert!(docker_ro[0].enabled);
        assert!(!docker_ro[1].enabled);
        assert_eq!(docker_ro[1].disabled_reason.as_deref(), Some("read_only"));

        // 历史未核验记录禁用写操作
        let docker_hist = compute_service_actions(
            &docker,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            false,
        );
        assert!(docker_hist[0].enabled);
        assert!(!docker_hist[1].enabled);
        assert_eq!(
            docker_hist[1].disabled_reason.as_deref(),
            Some("history_unverified")
        );

        // K8s Deployment 仅支持 Restart + Logs + Detail，严禁 Stop
        let k8s_dep = ServiceTarget::K8s {
            context: Some("prod".to_string()),
            namespace: "default".to_string(),
            resource_kind: "Deployment".to_string(),
            resource_name: "web".to_string(),
        };
        let k8s_dep_actions =
            compute_service_actions(&k8s_dep, ServiceStatus::Running, PermissionMode::Ask, true, true);
        assert!(k8s_dep_actions.iter().any(|a| a.action == ServiceActionKind::Restart));
        assert!(!k8s_dep_actions.iter().any(|a| a.action == ServiceActionKind::Stop));
        assert!(build_adapter_action(&k8s_dep, ServiceActionKind::Stop, Lang::Zh).is_err());

        // K8s 裸 Pod 不提供 Restart 也不提供 Stop
        let k8s_pod = ServiceTarget::K8s {
            context: None,
            namespace: "default".to_string(),
            resource_kind: "Pod".to_string(),
            resource_name: "web-abc".to_string(),
        };
        let k8s_pod_actions =
            compute_service_actions(&k8s_pod, ServiceStatus::Running, PermissionMode::Ask, true, true);
        assert!(!k8s_pod_actions.iter().any(|a| a.action.is_mutating()));

        // Nginx 站点未定位运行实例时只读
        let site_unmanaged = ServiceTarget::NginxSite {
            site_name: "blog".to_string(),
            config_path: "/etc/nginx/conf.d/blog.conf".to_string(),
            enabled: true,
            managed_by: "unknown".to_string(),
            unit: None,
            container_id: None,
            server_names: vec!["blog.example.com".to_string()],
            listen_ports: vec![443],
        };
        let site_actions = compute_service_actions(
            &site_unmanaged,
            ServiceStatus::Enabled,
            PermissionMode::Ask,
            true,
            true,
        );
        assert!(!site_actions.iter().any(|a| a.action.is_mutating()));
        assert!(site_actions.iter().any(|a| a.action == ServiceActionKind::ViewConfig));

        // 未知服务仅保留详情
        let unknown = ServiceTarget::Unknown {
            identifier: "custom-daemon".to_string(),
            detail: None,
        };
        let unknown_actions =
            compute_service_actions(&unknown, ServiceStatus::Running, PermissionMode::Full, true, true);
        assert_eq!(unknown_actions.len(), 1);
        assert_eq!(unknown_actions[0].action, ServiceActionKind::Detail);
    }

    #[test]
    fn registry_rejects_unverified_ids_and_isolates_cross_server_same_name() {
        let reg = ServiceRegistry::default();
        let a = sample_item(
            "svc_01",
            "ws-a",
            "prod-a",
            ServiceTarget::Systemd {
                unit: "nginx.service".to_string(),
            },
        );
        let b = sample_item(
            "svc_02",
            "ws-b",
            "prod-b",
            ServiceTarget::Systemd {
                unit: "nginx.service".to_string(),
            },
        );
        reg.register_for_task("task-a", vec![a]);
        reg.register_for_task("task-b", vec![b]);

        let (valid, rejected) = reg.resolve_for_display(
            "task-a",
            Some("ws-a"),
            &[
                "svc_01".to_string(),
                "svc_02".to_string(),
                "svc_fake".to_string(),
            ],
        );
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].service_id, "svc_01");
        assert_eq!(valid[0].server_name, "prod-a");
        assert_eq!(rejected, vec!["svc_02".to_string(), "svc_fake".to_string()]);
    }

    #[test]
    fn sanitize_config_strips_env_secrets_tokens_and_private_keys() {
        let raw = "\
[Service]
Environment=DB_PASSWORD=supersecret API_KEY=xyz
ExecStart=/usr/sbin/nginx
proxy_set_header Authorization \"Bearer eyJhbGciOiJIUzI1NiJ9.secret\";
-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEAtokenbody
-----END RSA PRIVATE KEY-----
";
        let (clean, redacted) = sanitize_config_text(raw);
        assert!(redacted);
        assert!(!clean.contains("supersecret"));
        assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!clean.contains("MIIEowIBAAKCAQEAtokenbody"));
        assert!(clean.contains("ExecStart=/usr/sbin/nginx"));
    }

    #[test]
    fn k8s_detail_json_never_leaks_env_or_secrets() {
        let raw = json!({
            "kind": "Deployment",
            "metadata": { "name": "api", "namespace": "prod", "creationTimestamp": "2026-01-01T00:00:00Z" },
            "spec": {
                "replicas": 2,
                "template": {
                    "spec": {
                        "containers": [{
                            "name": "api",
                            "image": "registry/api:v1",
                            "env": [{ "name": "JWT_SECRET", "value": "TOP_SECRET_VALUE" }],
                            "ports": [{ "containerPort": 8080, "protocol": "TCP" }],
                            "volumeMounts": [{ "name": "cfg", "mountPath": "/etc/api" }]
                        }],
                        "volumes": [
                            { "name": "cfg", "configMap": { "name": "api-config" } },
                            { "name": "sec", "secret": { "secretName": "api-secret" } }
                        ]
                    }
                }
            },
            "status": { "readyReplicas": 2 }
        });
        let sections = k8s_detail_sections_from_json(&raw, Some("prod-ctx"), "prod", "Deployment", "api");
        let serialized = serde_json::to_string(&sections).unwrap();
        assert!(!serialized.contains("TOP_SECRET_VALUE"));
        assert!(!serialized.contains("JWT_SECRET"));
        assert!(!serialized.contains("api-secret"));
        assert!(serialized.contains("api-config"));
        assert!(serialized.contains("8080/TCP"));
    }

    #[test]
    fn approvals_and_tokens_are_single_use_and_stop_stays_danger_risk() {
        let reg = ServiceRegistry::default();
        let target = ServiceTarget::Docker {
            container_id: "c999".to_string(),
            container_name: "api".to_string(),
            image: Some("nginx:1.25".to_string()),
        };
        let item = sample_item("svc_99", "ws-1", "prod-1", target.clone());

        let stop_plan = build_adapter_action(&target, ServiceActionKind::Stop, Lang::Zh).unwrap();
        assert_eq!(stop_plan.risk, ToolRisk::Danger);

        let approval = ServiceActionApproval {
            approval_id: "svc_apr_1".to_string(),
            service_id: "svc_99".to_string(),
            service_name: "api".to_string(),
            service_kind: ServiceKind::Docker,
            server: "prod-1".to_string(),
            server_id: Some("srv-prod-1".to_string()),
            session_id: "sess-prod-1".to_string(),
            action: ServiceActionKind::Stop,
            risk: "danger".to_string(),
            command: stop_plan.display_command.clone(),
            summary: stop_plan.summary.clone(),
            impact: stop_plan.impact.clone(),
            deadline: 0,
        };
        reg.store_approval(approval, target.clone(), stop_plan.clone(), item.clone());
        assert!(reg.take_approval("svc_apr_1").is_some());
        assert!(reg.take_approval("svc_apr_1").is_none());

        reg.store_ready_token(
            "svc_exec_1".to_string(),
            "svc_99".to_string(),
            "sess-prod-1".to_string(),
            ServiceActionKind::Restart,
            target.clone(),
            stop_plan,
            item,
        );
        assert!(reg.take_ready_token("svc_exec_1").is_some());
        assert!(reg.take_ready_token("svc_exec_1").is_none());

        // Nginx 站点定位到 systemd 实例后支持重载与重启
        let site_managed = ServiceTarget::NginxSite {
            site_name: "shop".to_string(),
            config_path: "/etc/nginx/conf.d/shop.conf".to_string(),
            enabled: true,
            managed_by: "systemd".to_string(),
            unit: Some("nginx.service".to_string()),
            container_id: None,
            server_names: vec!["shop.example.com".to_string()],
            listen_ports: vec![443],
        };
        let managed_actions = compute_service_actions(
            &site_managed,
            ServiceStatus::Enabled,
            PermissionMode::Ask,
            true,
            true,
        );
        assert!(managed_actions.iter().any(|a| a.action == ServiceActionKind::Reload));
        assert!(managed_actions.iter().any(|a| a.action == ServiceActionKind::Restart));
    }

    #[test]
    fn normalize_discover_kind_handles_aliases_and_unknown_values() {
        assert_eq!(normalize_discover_kind(None), "all");
        assert_eq!(normalize_discover_kind(Some("")), "all");
        assert_eq!(normalize_discover_kind(Some("services")), "all");
        assert_eq!(normalize_discover_kind(Some("containers")), "docker");
        assert_eq!(normalize_discover_kind(Some("docker-compose")), "compose");
        assert_eq!(normalize_discover_kind(Some("units")), "systemd");
        assert_eq!(normalize_discover_kind(Some("OpenResty")), "nginx");
        assert_eq!(normalize_discover_kind(Some("sites")), "nginx");
        assert_eq!(normalize_discover_kind(Some("kubernetes")), "k8s");
        assert_eq!(normalize_discover_kind(Some("pods")), "k8s");
        assert_eq!(normalize_discover_kind(Some("unrecognized_kind")), "all");

        assert!(is_nginx_container("docker.m.daocloud.io/library/nginx:1.27-alpine", "bls-nginx"));
        assert!(is_nginx_container("openresty/openresty:alpine", "gateway"));
        assert!(!is_nginx_container("mysql:8.0", "mysql8"));

        assert!(is_nginx_systemd_unit("nginx.service"));
        assert!(is_nginx_systemd_unit("openresty.service"));
        assert!(is_nginx_systemd_unit("tengine.service"));
        assert!(!is_nginx_systemd_unit("mysql.service"));

        assert!(is_nginx_backup_site("bls-ops.conf.bls-bak.1794879879258"));
        assert!(is_nginx_backup_site("ehs-web.conf.bls-bak-1795156942"));
        assert!(is_nginx_backup_site("site.conf.bak"));
        assert!(!is_nginx_backup_site("bls-ops.conf"));
    }

    #[test]
    fn docker_hosted_nginx_instance_and_site_compile_container_commands() {
        let inst = ServiceTarget::NginxInstance {
            managed_by: "docker".to_string(),
            unit: None,
            container_id: Some("abc123def456".to_string()),
            config_path: Some("/etc/nginx/nginx.conf".to_string()),
        };

        // 运行中的 Docker Nginx 实例：Detail + ViewConfig + TestConfig + Reload + Restart + Stop
        let running_actions =
            compute_service_actions(&inst, ServiceStatus::Running, PermissionMode::Ask, true, true);
        let running_kinds: Vec<_> = running_actions.iter().map(|a| a.action).collect();
        assert!(running_kinds.contains(&ServiceActionKind::TestConfig));
        assert!(running_kinds.contains(&ServiceActionKind::Reload));
        assert!(running_kinds.contains(&ServiceActionKind::Restart));
        assert!(running_kinds.contains(&ServiceActionKind::Stop));
        assert!(!running_kinds.contains(&ServiceActionKind::Start));

        // 停止的 Docker Nginx 实例：提供 Start，不提供 Reload/Stop
        let stopped_actions =
            compute_service_actions(&inst, ServiceStatus::Stopped, PermissionMode::Ask, true, true);
        let stopped_kinds: Vec<_> = stopped_actions.iter().map(|a| a.action).collect();
        assert!(stopped_kinds.contains(&ServiceActionKind::Start));
        assert!(!stopped_kinds.contains(&ServiceActionKind::Reload));
        assert!(!stopped_kinds.contains(&ServiceActionKind::Stop));

        // Docker Nginx 的 TestConfig / Reload 必须在容器内执行，而不是宿主机 nginx -t
        let test_plan =
            build_adapter_action(&inst, ServiceActionKind::TestConfig, Lang::Zh).unwrap();
        assert!(test_plan.display_command.contains("docker exec"));
        assert!(test_plan.display_command.contains("nginx -t"));

        let reload_plan =
            build_adapter_action(&inst, ServiceActionKind::Reload, Lang::Zh).unwrap();
        assert!(reload_plan.display_command.contains("docker exec"));
        assert!(reload_plan.display_command.contains("nginx -s reload"));

        let start_plan = build_adapter_action(&inst, ServiceActionKind::Start, Lang::Zh).unwrap();
        assert!(start_plan.display_command.contains("docker start"));

        // Docker 托管的 Nginx 站点（状态为 Enabled，而非 Running）依然支持 Reload / Restart
        let site = ServiceTarget::NginxSite {
            site_name: "app.conf".to_string(),
            config_path: "/etc/nginx/conf.d/app.conf".to_string(),
            enabled: true,
            managed_by: "docker".to_string(),
            unit: None,
            container_id: Some("abc123def456".to_string()),
            server_names: vec!["app.example.com".to_string()],
            listen_ports: vec![443],
        };
        let site_actions =
            compute_service_actions(&site, ServiceStatus::Enabled, PermissionMode::Ask, true, true);
        let site_kinds: Vec<_> = site_actions.iter().map(|a| a.action).collect();
        assert!(site_kinds.contains(&ServiceActionKind::Reload));
        assert!(site_kinds.contains(&ServiceActionKind::Restart));
        assert!(!site_kinds.contains(&ServiceActionKind::Start));
    }

    #[test]
    fn resolve_discover_scope_and_supervisor_pm2_capabilities() {
        // 把具体服务名传进 kind 时自动回落为全管理器关键词过滤
        assert_eq!(
            resolve_discover_scope(Some("mysql"), None),
            ("all", "mysql".to_string())
        );
        assert_eq!(
            resolve_discover_scope(Some("supervisor"), None),
            ("supervisor", String::new())
        );
        assert_eq!(
            resolve_discover_scope(Some("pm2"), Some("api")),
            ("pm2", "api".to_string())
        );

        // systemd 与 Compose 均支持查看配置与重启
        let unit = ServiceTarget::Systemd {
            unit: "mysql.service".to_string(),
        };
        let unit_actions =
            compute_service_actions(&unit, ServiceStatus::Running, PermissionMode::Ask, true, true);
        assert!(unit_actions.iter().any(|a| a.action == ServiceActionKind::ViewConfig));
        assert!(unit_actions.iter().any(|a| a.action == ServiceActionKind::Restart));

        let compose = ServiceTarget::Compose {
            project: "bls".to_string(),
            service: "api".to_string(),
            container_id: Some("a1b2c3d4e5f6".to_string()),
            working_dir: Some("/opt/bls".to_string()),
            config_files: vec!["compose.yaml".to_string()],
        };
        let compose_actions = compute_service_actions(
            &compose,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
        assert!(compose_actions.iter().any(|a| a.action == ServiceActionKind::ViewConfig));
        assert!(compose_actions.iter().any(|a| a.action == ServiceActionKind::Restart));

        // Supervisor 解析、动作与命令校验
        let parsed = parse_supervisor_status_lines(
            "worker:worker_00   RUNNING   pid 1234, uptime 1:02:03\n\
             celery             STOPPED   Dec 01 08:00 AM\n\
             error: ignore me\n",
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "worker:worker_00");
        assert_eq!(parsed[0].1, "RUNNING");

        let sup = ServiceTarget::Supervisor {
            program: "worker:worker_00".to_string(),
            config_path: None,
        };
        let sup_plan = build_adapter_action(&sup, ServiceActionKind::Restart, Lang::Zh).unwrap();
        assert!(sup_plan.display_command.contains("supervisorctl restart"));

        let bad_sup = ServiceTarget::Supervisor {
            program: "worker;rm -rf /".to_string(),
            config_path: None,
        };
        assert!(build_adapter_action(&bad_sup, ServiceActionKind::Restart, Lang::Zh).is_err());

        // PM2 动作与命令校验
        let pm2 = ServiceTarget::Pm2 {
            app_name: "web-api".to_string(),
            pm_id: Some(0),
            exec_path: Some("/srv/app/server.js".to_string()),
            cwd: Some("/srv/app".to_string()),
        };
        let pm2_actions =
            compute_service_actions(&pm2, ServiceStatus::Running, PermissionMode::Ask, true, true);
        assert!(pm2_actions.iter().any(|a| a.action == ServiceActionKind::ViewConfig));
        assert!(pm2_actions.iter().any(|a| a.action == ServiceActionKind::Restart));
        assert!(pm2_actions.iter().any(|a| a.action == ServiceActionKind::Reload));
        let pm2_plan = build_adapter_action(&pm2, ServiceActionKind::Reload, Lang::Zh).unwrap();
        assert!(pm2_plan.display_command.contains("pm2 reload"));
    }
}
