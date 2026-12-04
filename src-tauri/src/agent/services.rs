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
    Podman,
    Swarm,
    Systemd,
    SystemdTimer,
    Openrc,
    K8s,
    Helm,
    NginxInstance,
    NginxSite,
    Caddy,
    Apache,
    Haproxy,
    Traefik,
    Supervisor,
    Pm2,
    Cron,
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
    Podman {
        container_id: String,
        container_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Swarm {
        service_id: String,
        service_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Helm {
        release: String,
        namespace: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chart: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Openrc {
        service: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runlevel: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SystemdTimer {
        timer: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activates: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Cron {
        name: String,
        schedule: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Caddy {
        managed_by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Apache {
        managed_by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Haproxy {
        managed_by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Traefik {
        managed_by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_path: Option<String>,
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
            ServiceTarget::Podman { .. } => ServiceKind::Podman,
            ServiceTarget::Swarm { .. } => ServiceKind::Swarm,
            ServiceTarget::Systemd { .. } => ServiceKind::Systemd,
            ServiceTarget::SystemdTimer { .. } => ServiceKind::SystemdTimer,
            ServiceTarget::Openrc { .. } => ServiceKind::Openrc,
            ServiceTarget::K8s { .. } => ServiceKind::K8s,
            ServiceTarget::Helm { .. } => ServiceKind::Helm,
            ServiceTarget::NginxInstance { .. } => ServiceKind::NginxInstance,
            ServiceTarget::NginxSite { .. } => ServiceKind::NginxSite,
            ServiceTarget::Caddy { .. } => ServiceKind::Caddy,
            ServiceTarget::Apache { .. } => ServiceKind::Apache,
            ServiceTarget::Haproxy { .. } => ServiceKind::Haproxy,
            ServiceTarget::Traefik { .. } => ServiceKind::Traefik,
            ServiceTarget::Supervisor { .. } => ServiceKind::Supervisor,
            ServiceTarget::Pm2 { .. } => ServiceKind::Pm2,
            ServiceTarget::Cron { .. } => ServiceKind::Cron,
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
    /// 本轮在当前服务器上实测确认存在的配置路径（仅核验通过才作为可点击远程文件入口）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_paths: Vec<String>,
    /// 本轮实测查到的监听端口（如 `80/tcp`、`443/tcp`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
    /// 本条服务状态的核验来源（如 `systemctl show`、`进程启动参数`、`ss -tlnp`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    /// 运行方式展示标签（特别是未知/渐进式识别服务，如「待确认」「检测到进程」）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_label: Option<String>,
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

/// AI 自主探索发现的通用服务目标（由后端按白名单规则二次核验后再绑定可执行目标）。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportedServiceTargetInput {
    /// `systemd` / `docker` / `compose` / `k8s` / `podman` / `supervisor` / `pm2` / `process` / `unknown`
    #[serde(alias = "kind")]
    pub r#type: Option<String>,
    pub unit: Option<String>,
    pub container_id: Option<String>,
    pub container_name: Option<String>,
    pub project: Option<String>,
    pub service: Option<String>,
    pub context: Option<String>,
    pub namespace: Option<String>,
    pub resource_kind: Option<String>,
    pub resource_name: Option<String>,
    pub program: Option<String>,
    pub app_name: Option<String>,
    pub identifier: Option<String>,
    pub detail: Option<String>,
}

/// AI 自主探索后提交的通用服务条目（无需预置专用适配器即可渲染统一服务卡片）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportedServiceInput {
    pub name: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub status_text: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub target: Option<ReportedServiceTargetInput>,
    #[serde(default)]
    pub config_paths: Vec<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// 模型调用 `show_service_list` 的入参（支持 `service-list.v1`）。
///
/// 既可引用本轮 `discover_services` 返回的 `serviceIds`，也可直接提交 AI 通过通用工具
/// 自主调查得到的 `services` 结构化条目（由后端核验目标与配置路径后再注册展示）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowServiceListRequest {
    #[serde(rename = "type", default)]
    pub schema_type: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, alias = "service_ids")]
    pub service_ids: Vec<String>,
    #[serde(default)]
    pub services: Vec<ReportedServiceInput>,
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

fn mutating_gate(mode: PermissionMode, connected: bool, verified: bool) -> (bool, Option<String>) {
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
fn parse_kube_probe(stdout: &str) -> (&'static str, Option<String>) {
    let trimmed = stdout.trim();
    let (bin, ctx_raw) = match trimmed.split_once('\t') {
        Some((bin, ctx)) => (bin.trim(), ctx.trim()),
        None => ("kubectl", trimmed),
    };
    let kube_cmd = if bin == "k3s kubectl" {
        "k3s kubectl"
    } else {
        "kubectl"
    };
    let context = if ctx_raw.is_empty() || ctx_raw == "__default__" {
        None
    } else {
        Some(ctx_raw.to_string())
    };
    (kube_cmd, context)
}

fn k8s_get_resource_command(ctx_flag: &str, rk: &str, rn: &str, ns: &str) -> String {
    let args = format!(
        "{ctx_flag}get {}/{} -n {} -o json",
        shell_quote(rk),
        shell_quote(rn),
        shell_quote(ns)
    );
    format!(
        "if command -v kubectl >/dev/null 2>&1 && kubectl config current-context >/dev/null 2>&1; then kubectl {args}; elif command -v k3s >/dev/null 2>&1; then k3s kubectl {args}; else kubectl {args}; fi"
    )
}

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
    ) -> Option<(
        ServiceActionApproval,
        ServiceTarget,
        AdapterPlan,
        ServiceListItem,
    )> {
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
        "podman" => "podman",
        "swarm" | "docker-swarm" | "docker_swarm" => "swarm",
        "systemd" | "system" | "unit" | "units" | "daemon" | "daemons" => "systemd",
        "timer" | "timers" | "systemd-timer" | "systemd_timer" => "timer",
        "openrc" | "rc" | "rc-service" => "openrc",
        "cron" | "crontab" | "schedule" | "scheduled" => "cron",
        "nginx" | "openresty" | "tengine" | "web" | "site" | "sites" | "vhost" | "vhosts" => {
            "nginx"
        }
        "caddy" => "caddy",
        "apache" | "apache2" | "httpd" => "apache",
        "haproxy" => "haproxy",
        "traefik" => "traefik",
        "k8s" | "kubernetes" | "kube" | "pod" | "pods" | "workload" | "workloads"
        | "deployment" | "deployments" | "deploy" | "statefulset" | "statefulsets" | "sts"
        | "daemonset" | "daemonsets" | "ds" | "cronjob" | "cronjobs" | "cj" | "job" | "jobs"
        | "ingress" | "ingresses" | "ing" | "svc" => "k8s",
        "helm" | "chart" | "charts" | "release" | "releases" => "helm",
        "supervisor" | "supervisord" => "supervisor",
        "pm2" | "node" => "pm2",
        _ => "all",
    }
}

/// 解析 `discover_services` 的 `(kind, filter)`：
/// 若模型把具体服务名（如 `mysql`、`redis`）传进 `kind` 且 `filter` 为空，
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
            | "podman"
            | "swarm"
            | "docker-swarm"
            | "docker_swarm"
            | "systemd"
            | "system"
            | "unit"
            | "units"
            | "daemon"
            | "daemons"
            | "timer"
            | "timers"
            | "systemd-timer"
            | "systemd_timer"
            | "openrc"
            | "rc"
            | "rc-service"
            | "cron"
            | "crontab"
            | "schedule"
            | "scheduled"
            | "nginx"
            | "openresty"
            | "tengine"
            | "web"
            | "site"
            | "sites"
            | "vhost"
            | "vhosts"
            | "caddy"
            | "apache"
            | "apache2"
            | "httpd"
            | "haproxy"
            | "traefik"
            | "k8s"
            | "kubernetes"
            | "kube"
            | "pod"
            | "pods"
            | "workload"
            | "workloads"
            | "deployment"
            | "deployments"
            | "deploy"
            | "statefulset"
            | "statefulsets"
            | "sts"
            | "daemonset"
            | "daemonsets"
            | "ds"
            | "cronjob"
            | "cronjobs"
            | "cj"
            | "job"
            | "jobs"
            | "ingress"
            | "ingresses"
            | "ing"
            | "svc"
            | "helm"
            | "chart"
            | "charts"
            | "release"
            | "releases"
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

/// 纯函数：解析 OpenRC `rc-status -a` 输出为 `(service, status, runlevel)`。
pub fn parse_openrc_status_lines(raw: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut runlevel = "default".to_string();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Runlevel:") {
            runlevel = rest.trim().to_string();
            continue;
        }
        if let (Some(lb), Some(rb)) = (trimmed.rfind('['), trimmed.rfind(']')) {
            if rb > lb {
                let svc = trimmed[..lb].trim();
                let st = trimmed[lb + 1..rb].trim();
                if !svc.is_empty() && !st.is_empty() && !svc.contains(' ') {
                    out.push((svc.to_string(), st.to_string(), runlevel.clone()));
                }
            }
        }
    }
    out
}

fn map_openrc_status(raw: &str) -> ServiceStatus {
    match raw.trim().to_ascii_lowercase().as_str() {
        "started" => ServiceStatus::Running,
        "starting" | "stopping" => ServiceStatus::Restarting,
        "crashed" | "failed" => ServiceStatus::Failed,
        "stopped" | "inactive" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

fn map_helm_status(raw: &str) -> ServiceStatus {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "deployed" => ServiceStatus::Running,
        "failed" => ServiceStatus::Failed,
        s if s.starts_with("pending") => ServiceStatus::Restarting,
        "uninstalled" | "superseded" => ServiceStatus::Stopped,
        _ => ServiceStatus::Unknown,
    }
}

/// 纯函数：解析 Swarm `Replicas` 字段（如 `3/3`、`0/2`、`1/3`）映射为状态。
pub fn map_swarm_replicas(raw: &str) -> ServiceStatus {
    let main = raw.split_whitespace().next().unwrap_or("");
    let Some((cur, des)) = main.split_once('/') else {
        return ServiceStatus::Unknown;
    };
    let (Ok(r), Ok(d)) = (cur.trim().parse::<i64>(), des.trim().parse::<i64>()) else {
        return ServiceStatus::Unknown;
    };
    if d <= 0 {
        ServiceStatus::Stopped
    } else if r >= d {
        ServiceStatus::Running
    } else if r > 0 {
        ServiceStatus::Degraded
    } else {
        ServiceStatus::Failed
    }
}

/// 纯函数：解析标准 cron 行（5 字段或 `@daily` 等快捷表达式）为 `(schedule, command)`。
pub fn parse_cron_entries(raw: &str, has_user_field: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // 跳过环境变量赋值行（如 SHELL=/bin/sh、PATH=...、MAILTO=...）
        if let Some(first_tok) = trimmed.split_whitespace().next() {
            if first_tok.contains('=') {
                continue;
            }
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.first().is_some_and(|t| t.starts_with('@')) {
            let cmd_idx = if has_user_field { 2 } else { 1 };
            if tokens.len() > cmd_idx {
                out.push((tokens[0].to_string(), tokens[cmd_idx..].join(" ")));
            }
        } else {
            let cmd_idx = if has_user_field { 6 } else { 5 };
            if tokens.len() > cmd_idx {
                out.push((tokens[..5].join(" "), tokens[cmd_idx..].join(" ")));
            }
        }
    }
    out
}

fn is_os_plumbing_timer(timer: &str) -> bool {
    let t = timer.trim().to_ascii_lowercase();
    t.starts_with("systemd-")
        || t.starts_with("apt-daily")
        || t.starts_with("dpkg-")
        || t.starts_with("fstrim")
        || t.starts_with("logrotate")
        || t.starts_with("man-db")
        || t.starts_with("e2scrub")
        || t.starts_with("motd-news")
        || t.starts_with("fwupd")
        || t.starts_with("phpsessionclean")
        || t.starts_with("ua-timer")
}

fn is_caddy_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.trim().to_ascii_lowercase().as_str(),
        "caddy.service" | "caddy-api.service"
    )
}

fn is_apache_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.trim().to_ascii_lowercase().as_str(),
        "apache2.service" | "httpd.service"
    )
}

fn is_haproxy_systemd_unit(unit: &str) -> bool {
    unit.trim().eq_ignore_ascii_case("haproxy.service")
}

fn is_traefik_systemd_unit(unit: &str) -> bool {
    unit.trim().eq_ignore_ascii_case("traefik.service")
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
            "RUNNING"
                | "STOPPED"
                | "STARTING"
                | "STOPPING"
                | "FATAL"
                | "BACKOFF"
                | "EXITED"
                | "UNKNOWN"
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
    // 记录宿主机常见 Web / 反向代理 systemd 单元，由对应专用发现器补充配置文件与语法校验能力，避免与通用 systemd 重复。
    let mut caddy_systemd_unit: Option<(String, ServiceStatus, String)> = None;
    let mut apache_systemd_unit: Option<(String, ServiceStatus, String)> = None;
    let mut haproxy_systemd_unit: Option<(String, ServiceStatus, String)> = None;
    let mut traefik_systemd_unit: Option<(String, ServiceStatus, String)> = None;

    // 1. Docker / Compose
    if matches!(kind_filter, "all" | "docker" | "compose" | "nginx") {
        if let Ok(snapshot) = crate::docker::collect_snapshot(mgr, session_id).await {
            if snapshot.available {
                // 批量 inspect 提取 Compose labels（静默忽略单次失败，退回 docker ps）。
                let mut compose_map: HashMap<
                    String,
                    (String, String, Option<String>, Vec<String>),
                > = HashMap::new();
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
                                        .and_then(|m| {
                                            m.get("com.docker.compose.project.working_dir")
                                        })
                                        .and_then(Value::as_str)
                                        .map(str::to_string);
                                    let files = labels
                                        .and_then(|m| {
                                            m.get("com.docker.compose.project.config_files")
                                        })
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
                    let (kind, target, summary) =
                        if let Some((project, service, wd, files)) = compose {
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
                        config_paths: Vec::new(),
                        ports: Vec::new(),
                        evidence: Vec::new(),
                        managed_label: None,
                    });
                }
            }
        }
    }

    // 2. systemd
    if matches!(
        kind_filter,
        "all" | "systemd" | "nginx" | "caddy" | "apache" | "haproxy" | "traefik"
    ) {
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
                if is_caddy_systemd_unit(&unit.unit) && caddy_systemd_unit.is_none() {
                    caddy_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if is_apache_systemd_unit(&unit.unit) && apache_systemd_unit.is_none() {
                    apache_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if is_haproxy_systemd_unit(&unit.unit) && haproxy_systemd_unit.is_none() {
                    haproxy_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if is_traefik_systemd_unit(&unit.unit) && traefik_systemd_unit.is_none() {
                    traefik_systemd_unit = Some((
                        unit.unit.clone(),
                        map_systemd_status(&unit.active, &unit.sub),
                        format!("{} ({})", unit.active, unit.sub),
                    ));
                    if kind_filter != "systemd" {
                        continue;
                    }
                }
                if !matches!(kind_filter, "all" | "systemd") {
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
                    config_paths: Vec::new(),
                    ports: Vec::new(),
                    evidence: Vec::new(),
                    managed_label: None,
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
                let actions =
                    compute_service_actions(&inst_target, inst_status, permission_mode, true, true);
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
                    config_paths: Vec::new(),
                    ports: Vec::new(),
                    evidence: Vec::new(),
                    managed_label: None,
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
                    config_paths: Vec::new(),
                    ports: Vec::new(),
                    evidence: Vec::new(),
                    managed_label: None,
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
                config_paths: Vec::new(),
                ports: Vec::new(),
                evidence: Vec::new(),
                managed_label: None,
            });
        }
    }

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
                    config_paths: Vec::new(),
                    ports: Vec::new(),
                    evidence: Vec::new(),
                    managed_label: None,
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
                        config_paths: Vec::new(),
                        ports: Vec::new(),
                        evidence: Vec::new(),
                        managed_label: None,
                    });
                }
            }
        }
    }

    // 7. Podman（RHEL / Rocky / Alma / Fedora 主流无守护容器运行时）
    if matches!(kind_filter, "all" | "podman") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v podman >/dev/null 2>&1 && podman ps -a --format json 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            if let Ok(Value::Array(containers)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for c in containers.iter().take(60) {
                    let cid = c
                        .get("Id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let cname = c
                        .get("Names")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(Value::as_str)
                        .or_else(|| c.get("Names").and_then(Value::as_str))
                        .unwrap_or(&cid)
                        .trim_start_matches('/')
                        .to_string();
                    if cid.is_empty() || cname.is_empty() {
                        continue;
                    }
                    let state_raw = c.get("State").and_then(Value::as_str).unwrap_or("unknown");
                    let status_text = c
                        .get("Status")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(state_raw)
                        .to_string();
                    let image = c.get("Image").and_then(Value::as_str).map(str::to_string);
                    let summary = format!("Podman · {}", image.as_deref().unwrap_or("container"));
                    if !matches_filter(&format!("podman {cname} {summary}")) {
                        continue;
                    }
                    let status = map_docker_status(state_raw);
                    let target = ServiceTarget::Podman {
                        container_id: cid.to_string(),
                        container_name: cname.clone(),
                        image,
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Podman,
                        name: cname,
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

    // 8. Docker Swarm Services（仅 Swarm 集群管理节点可用，未初始化 Swarm 时静默跳过）
    if matches!(kind_filter, "all" | "swarm" | "docker") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v docker >/dev/null 2>&1 && docker service ls --format '{{json .}}' 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for line in res.stdout.lines().take(50) {
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let sid = v.get("ID").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let sname = v.get("Name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if sid.is_empty() || sname.is_empty() {
                    continue;
                }
                let mode = v.get("Mode").and_then(Value::as_str).map(str::to_string);
                let replicas = v.get("Replicas").and_then(Value::as_str).unwrap_or("0/0");
                let image = v.get("Image").and_then(Value::as_str).map(str::to_string);
                let ports = v.get("Ports").and_then(Value::as_str).unwrap_or("").trim();
                let mut parts = vec!["Swarm".to_string()];
                if let Some(ref m) = mode {
                    parts.push(m.clone());
                }
                if let Some(ref img) = image {
                    parts.push(img.clone());
                }
                if !ports.is_empty() {
                    parts.push(ports.to_string());
                }
                let summary = parts.join(" · ");
                if !matches_filter(&format!("swarm {sname} {summary}")) {
                    continue;
                }
                let status = map_swarm_replicas(replicas);
                let target = ServiceTarget::Swarm {
                    service_id: sid,
                    service_name: sname.clone(),
                    image,
                    mode,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Swarm,
                    name: sname,
                    status,
                    status_text: replicas.to_string(),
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

    // 9. Helm Releases（K8s 生态常用应用包发布清单，只读）
    if matches!(kind_filter, "all" | "helm" | "k8s") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v helm >/dev/null 2>&1 && helm list -A -o json 2>/dev/null",
                Duration::from_secs(8),
            )
            .await
        {
            if let Ok(Value::Array(releases)) = serde_json::from_str::<Value>(res.stdout.trim()) {
                for rel in releases.iter().take(50) {
                    let name = rel
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let ns = rel
                        .get("namespace")
                        .and_then(Value::as_str)
                        .unwrap_or("default")
                        .trim()
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }
                    let chart = rel.get("chart").and_then(Value::as_str).map(str::to_string);
                    let app_version = rel
                        .get("app_version")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let revision = rel
                        .get("revision")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let status_raw = rel
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let summary =
                        format!("Helm · {} · {}", ns, chart.as_deref().unwrap_or("chart"));
                    if !matches_filter(&format!("helm {ns}/{name} {summary}")) {
                        continue;
                    }
                    let status = map_helm_status(status_raw);
                    let target = ServiceTarget::Helm {
                        release: name.clone(),
                        namespace: ns.clone(),
                        chart,
                        app_version,
                        revision,
                    };
                    let actions =
                        compute_service_actions(&target, status, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Helm,
                        name: format!("{ns}/{name}"),
                        status,
                        status_text: status_raw.to_string(),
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

    // 10. OpenRC（Alpine Linux / Gentoo 服务管理器）
    if matches!(kind_filter, "all" | "openrc") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v rc-status >/dev/null 2>&1 && rc-status -a 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for (svc, state_str, runlevel) in
                parse_openrc_status_lines(&res.stdout).into_iter().take(50)
            {
                let summary = format!("OpenRC · {runlevel}");
                if !matches_filter(&format!("openrc {svc} {summary}")) {
                    continue;
                }
                let status = map_openrc_status(&state_str);
                let target = ServiceTarget::Openrc {
                    service: svc.clone(),
                    runlevel: Some(runlevel),
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Openrc,
                    name: svc,
                    status,
                    status_text: state_str,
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

    // 11. Caddy / Apache(httpd) / HAProxy / Traefik（主流 Web 服务器与反向代理，带配置校验与直达配置能力）
    if matches!(kind_filter, "all" | "caddy") {
        let cfg_probe = mgr
            .exec(
                session_id,
                "for p in /etc/caddy/Caddyfile /etc/caddy/caddy.json; do [ -f \"$p\" ] && echo \"$p\" && break; done",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .filter(|p| !p.is_empty());
        if caddy_systemd_unit.is_some() || cfg_probe.is_some() {
            let (unit_name, status, status_text, managed_by) = match &caddy_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "Caddyfile".to_string(),
                    "unknown",
                ),
            };
            let summary = format!(
                "Caddy · {}",
                cfg_probe.as_deref().unwrap_or("/etc/caddy/Caddyfile")
            );
            if matches_filter(&format!("caddy {summary}")) {
                let target = ServiceTarget::Caddy {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    config_path: cfg_probe,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Caddy,
                    name: "caddy".to_string(),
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

    if matches!(kind_filter, "all" | "apache") {
        let probe = mgr
            .exec(
                session_id,
                "bin=$(command -v apache2ctl >/dev/null 2>&1 && echo apache2ctl || (command -v apachectl >/dev/null 2>&1 && echo apachectl || (command -v httpd >/dev/null 2>&1 && echo httpd || true))); cfg=''; for p in /etc/apache2/apache2.conf /etc/httpd/conf/httpd.conf; do [ -f \"$p\" ] && cfg=\"$p\" && break; done; printf '%s|%s' \"$bin\" \"$cfg\"",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .unwrap_or_default();
        let (bin_raw, cfg_raw) = probe.split_once('|').unwrap_or(("", ""));
        let binary = (!bin_raw.is_empty()).then(|| bin_raw.to_string());
        let config_path = (!cfg_raw.is_empty()).then(|| cfg_raw.to_string());
        if apache_systemd_unit.is_some() || config_path.is_some() {
            let (unit_name, status, status_text, managed_by) = match &apache_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "Apache".to_string(),
                    "unknown",
                ),
            };
            let display_name = unit_name
                .as_deref()
                .map(|u| u.trim_end_matches(".service"))
                .unwrap_or("apache")
                .to_string();
            let summary = format!(
                "Apache · {}",
                config_path.as_deref().unwrap_or("httpd.conf")
            );
            if matches_filter(&format!("apache httpd {display_name} {summary}")) {
                let target = ServiceTarget::Apache {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    binary,
                    config_path,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Apache,
                    name: display_name,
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

    if matches!(kind_filter, "all" | "haproxy") {
        let cfg_probe = mgr
            .exec(
                session_id,
                "[ -f /etc/haproxy/haproxy.cfg ] && echo /etc/haproxy/haproxy.cfg",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .filter(|p| !p.is_empty());
        if haproxy_systemd_unit.is_some() || cfg_probe.is_some() {
            let (unit_name, status, status_text, managed_by) = match &haproxy_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "HAProxy".to_string(),
                    "unknown",
                ),
            };
            let summary = format!(
                "HAProxy · {}",
                cfg_probe.as_deref().unwrap_or("/etc/haproxy/haproxy.cfg")
            );
            if matches_filter(&format!("haproxy {summary}")) {
                let target = ServiceTarget::Haproxy {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    config_path: cfg_probe,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Haproxy,
                    name: "haproxy".to_string(),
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

    if matches!(kind_filter, "all" | "traefik") {
        let cfg_probe = mgr
            .exec(
                session_id,
                "for p in /etc/traefik/traefik.yml /etc/traefik/traefik.yaml /etc/traefik/traefik.toml; do [ -f \"$p\" ] && echo \"$p\" && break; done",
                Duration::from_secs(4),
            )
            .await
            .ok()
            .map(|r| r.stdout.trim().to_string())
            .filter(|p| !p.is_empty());
        if traefik_systemd_unit.is_some() || cfg_probe.is_some() {
            let (unit_name, status, status_text, managed_by) = match &traefik_systemd_unit {
                Some((u, st, st_txt)) => (Some(u.clone()), *st, st_txt.clone(), "systemd"),
                None => (
                    None,
                    ServiceStatus::Unknown,
                    "Traefik".to_string(),
                    "unknown",
                ),
            };
            let summary = format!(
                "Traefik · {}",
                cfg_probe.as_deref().unwrap_or("/etc/traefik/traefik.yml")
            );
            if matches_filter(&format!("traefik {summary}")) {
                let target = ServiceTarget::Traefik {
                    managed_by: managed_by.to_string(),
                    unit: unit_name,
                    config_path: cfg_probe,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Traefik,
                    name: "traefik".to_string(),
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

    // 12. systemd Timers（定时任务单元：过滤系统内置维护定时器，聚焦业务定时任务）
    if matches!(kind_filter, "timer" | "cron") || (kind_filter == "all" && !text_filter.is_empty())
    {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "command -v systemctl >/dev/null 2>&1 && systemctl list-units --type=timer --all --no-legend --no-pager 2>/dev/null",
                Duration::from_secs(6),
            )
            .await
        {
            for line in res.stdout.lines().take(50) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 4 {
                    continue;
                }
                let unit = cols[0].trim_start_matches('●').trim();
                if !unit.ends_with(".timer") {
                    continue;
                }
                if is_os_plumbing_timer(unit) && text_filter.is_empty() {
                    continue;
                }
                let active = cols[2];
                let sub = cols[3];
                let desc = if cols.len() > 4 { cols[4..].join(" ") } else { String::new() };
                let activates = Some(unit.trim_end_matches(".timer").to_string() + ".service");
                let summary = if desc.is_empty() {
                    format!("Timer · {}", activates.as_deref().unwrap_or(""))
                } else {
                    desc
                };
                if !matches_filter(&format!("timer {unit} {summary}")) {
                    continue;
                }
                let status = map_systemd_status(active, sub);
                let target = ServiceTarget::SystemdTimer {
                    timer: unit.to_string(),
                    activates,
                };
                let actions = compute_service_actions(&target, status, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::SystemdTimer,
                    name: unit.to_string(),
                    status,
                    status_text: format!("{active} ({sub})"),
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

    // 13. Cron Jobs（按需查询 `cron` / `timer` 或关键词命中时枚举 /etc/cron.d 与当前用户 crontab，只读）
    if matches!(kind_filter, "cron" | "timer") {
        if let Ok(res) = mgr
            .exec(
                session_id,
                "crontab -l 2>/dev/null; echo '__BLS_CROND__'; for f in /etc/cron.d/*; do [ -f \"$f\" ] && echo \"__FILE__:$f\" && cat \"$f\" 2>/dev/null; done",
                Duration::from_secs(6),
            )
            .await
        {
            let (user_raw, crond_raw) = res.stdout.split_once("__BLS_CROND__").unwrap_or((&res.stdout, ""));
            let mut cron_count = 0usize;
            for (idx, (schedule, cmd_text)) in parse_cron_entries(user_raw, false).into_iter().enumerate() {
                if cron_count >= 30 {
                    break;
                }
                let name = format!("crontab #{}", idx + 1);
                let summary = format!("{schedule} · {cmd_text}");
                if !matches_filter(&format!("cron {name} {summary}")) {
                    continue;
                }
                let target = ServiceTarget::Cron {
                    name: name.clone(),
                    schedule,
                    source_path: None,
                };
                let actions = compute_service_actions(&target, ServiceStatus::Enabled, permission_mode, true, true);
                out.push(ServiceListItem {
                    service_id: registry.next_id("svc"),
                    workspace_id: workspace_id.map(str::to_string),
                    server_id: server_id.map(str::to_string),
                    server_name: server_name.to_string(),
                    session_id: session_id.to_string(),
                    kind: ServiceKind::Cron,
                    name,
                    status: ServiceStatus::Enabled,
                    status_text: "已启用".to_string(),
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
                cron_count += 1;
            }
            let mut current_file: Option<String> = None;
            let mut file_buf = String::new();
            let flush_crond = |file: &str,
                               buf: &str,
                               cron_count: &mut usize,
                               out: &mut Vec<ServiceListItem>| {
                let base = file.rsplit('/').next().unwrap_or(file);
                for (idx, (schedule, cmd_text)) in parse_cron_entries(buf, true).into_iter().enumerate() {
                    if *cron_count >= 40 {
                        break;
                    }
                    let name = if idx == 0 {
                        base.to_string()
                    } else {
                        format!("{base} #{}", idx + 1)
                    };
                    let summary = format!("{schedule} · {cmd_text}");
                    if !matches_filter(&format!("cron {name} {file} {summary}")) {
                        continue;
                    }
                    let target = ServiceTarget::Cron {
                        name: name.clone(),
                        schedule,
                        source_path: Some(file.to_string()),
                    };
                    let actions =
                        compute_service_actions(&target, ServiceStatus::Enabled, permission_mode, true, true);
                    out.push(ServiceListItem {
                        service_id: registry.next_id("svc"),
                        workspace_id: workspace_id.map(str::to_string),
                        server_id: server_id.map(str::to_string),
                        server_name: server_name.to_string(),
                        session_id: session_id.to_string(),
                        kind: ServiceKind::Cron,
                        name,
                        status: ServiceStatus::Enabled,
                        status_text: "已启用".to_string(),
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
                    *cron_count += 1;
                }
            };
            for line in crond_raw.lines() {
                if let Some(path) = line.strip_prefix("__FILE__:") {
                    if let Some(prev) = current_file.take() {
                        flush_crond(&prev, &file_buf, &mut cron_count, &mut out);
                        file_buf.clear();
                    }
                    current_file = Some(path.trim().to_string());
                } else if current_file.is_some() {
                    file_buf.push_str(line);
                    file_buf.push('\n');
                }
            }
            if let Some(prev) = current_file.take() {
                flush_crond(&prev, &file_buf, &mut cron_count, &mut out);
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
    let base =
        working_dir.filter(|base| base.starts_with('/') && !base.chars().any(char::is_control))?;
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
            for path in config_files {
                let resolved = compose_config_path(path, working_dir.as_deref());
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
                            state: Some(
                                if test_out.is_some() { "ok" } else { "unread" }.to_string(),
                            ),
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
                            state: Some(
                                if ports.is_empty() {
                                    "unavailable"
                                } else {
                                    "ok"
                                }
                                .to_string(),
                            ),
                            reason: ports.is_empty().then(|| "未暴露宿主机端口".to_string()),
                            fields: ports,
                            items: Vec::new(),
                        },
                        ServiceDetailSection {
                            kind: ServiceDetailSectionKind::Mounts,
                            title: "挂载".to_string(),
                            state: Some(
                                if mounts.is_empty() {
                                    "unavailable"
                                } else {
                                    "ok"
                                }
                                .to_string(),
                            ),
                            reason: mounts.is_empty().then(|| "无卷或绑定挂载".to_string()),
                            fields: mounts,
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
                                "Nginx 配置位于容器内部，未检测到宿主机挂载配置文件".to_string()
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
                            state: Some(
                                if test_res.is_some() { "ok" } else { "unread" }.to_string(),
                            ),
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
                    Some("尚未确认配置文件路径，可点击「让 AI 核查」继续调查".to_string())
                } else {
                    None
                },
                fields: Vec::new(),
                items: config_items,
            });
            (item.status, item.status_text.clone(), sections)
        }
    };

    let mut sections = sections;
    // 若 AI 探索附带了已核验来源且概览里尚未展示，补充到概览尾部便于溯源。
    if !item.evidence.is_empty() {
        if let Some(overview) = sections
            .iter_mut()
            .find(|sec| sec.kind == ServiceDetailSectionKind::Overview)
        {
            if !overview.fields.iter().any(|f| f.label == "验证来源") {
                overview.fields.push(ServiceDetailField {
                    label: "验证来源".to_string(),
                    value: item.evidence.join(" · "),
                    state: Some("ok".to_string()),
                    mono: false,
                });
            }
        }
    }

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

fn clean_short_list(items: &[String], max_items: usize, max_chars: usize) -> Vec<String> {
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

fn resolve_reported_target_static(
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
///   放行对应类型化操作按钮；否则安全降级为 `ServiceTarget::Unknown`（仅详情 + 交由 AI 核查）。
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

        let config_paths: Vec<String> = input
            .config_paths
            .iter()
            .filter_map(|p| sanitize_candidate_config_path(p))
            .filter(|p| existing_paths.contains(p))
            .take(8)
            .collect();
        let ports = clean_short_list(&input.ports, 8, 48);
        let evidence = clean_short_list(&input.evidence, 6, 80);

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
            ServiceTarget::Docker {
                container_id,
                container_name,
                ..
            } => {
                let check_cmd = format!(
                    "docker inspect --format '{{{{.Id}}}}\t{{{{.Name}}}}\t{{{{.State.Status}}}}\t{{{{.Config.Image}}}}' {} 2>/dev/null",
                    shell_quote(&container_id)
                );
                let verified = mgr
                    .exec(session_id, &check_cmd, Duration::from_secs(5))
                    .await
                    .ok()
                    .filter(|r| r.exit_code == Some(0))
                    .and_then(|r| {
                        let line = r.stdout.lines().next()?.trim();
                        let parts: Vec<&str> = line.split('\t').collect();
                        let id = parts.first()?.trim();
                        if id.is_empty() {
                            return None;
                        }
                        let cname = parts
                            .get(1)
                            .map(|s| s.trim().trim_start_matches('/').to_string())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| container_name.clone());
                        let state = parts.get(2).copied().unwrap_or("").trim().to_string();
                        let img = parts
                            .get(3)
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty());
                        Some((id.to_string(), cname, state, img))
                    });
                if let Some((id, cname, state, image)) = verified {
                    status = map_docker_status(&state);
                    if !state.is_empty() {
                        status_text = state;
                    }
                    (
                        ServiceTarget::Docker {
                            container_id: id,
                            container_name: cname,
                            image,
                        },
                        Some("Docker".to_string()),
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
        assert_eq!(
            compose_config_path("./compose.yaml", Some("relative/base")),
            None
        );
        assert_eq!(
            compose_config_path("/opt/compose.yaml", None).as_deref(),
            Some("/opt/compose.yaml")
        );
    }

    fn sample_item(
        id: &str,
        workspace: &str,
        server: &str,
        target: ServiceTarget,
    ) -> ServiceListItem {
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
            config_paths: Vec::new(),
            ports: Vec::new(),
            evidence: Vec::new(),
            managed_label: None,
        }
    }

    #[test]
    fn capability_matrix_respects_resource_type_and_permission_mode() {
        let docker = ServiceTarget::Docker {
            container_id: "a1b2c3d4e5f6".to_string(),
            container_name: "api".to_string(),
            image: Some("app:latest".to_string()),
        };
        let docker_ask = compute_service_actions(
            &docker,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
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
        let k8s_dep_actions = compute_service_actions(
            &k8s_dep,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
        assert!(k8s_dep_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Restart));
        assert!(!k8s_dep_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Stop));
        assert!(build_adapter_action(&k8s_dep, ServiceActionKind::Stop, Lang::Zh).is_err());

        // K8s 裸 Pod 不提供 Restart 也不提供 Stop
        let k8s_pod = ServiceTarget::K8s {
            context: None,
            namespace: "default".to_string(),
            resource_kind: "Pod".to_string(),
            resource_name: "web-abc".to_string(),
        };
        let k8s_pod_actions = compute_service_actions(
            &k8s_pod,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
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
        assert!(site_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::ViewConfig));

        // 未知服务仅保留详情
        let unknown = ServiceTarget::Unknown {
            identifier: "custom-daemon".to_string(),
            detail: None,
        };
        let unknown_actions = compute_service_actions(
            &unknown,
            ServiceStatus::Running,
            PermissionMode::Full,
            true,
            true,
        );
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
        let sections =
            k8s_detail_sections_from_json(&raw, Some("prod-ctx"), "prod", "Deployment", "api");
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
        assert!(managed_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Reload));
        assert!(managed_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Restart));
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

        assert!(is_nginx_container(
            "docker.m.daocloud.io/library/nginx:1.27-alpine",
            "bls-nginx"
        ));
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
        let running_actions = compute_service_actions(
            &inst,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
        let running_kinds: Vec<_> = running_actions.iter().map(|a| a.action).collect();
        assert!(running_kinds.contains(&ServiceActionKind::TestConfig));
        assert!(running_kinds.contains(&ServiceActionKind::Reload));
        assert!(running_kinds.contains(&ServiceActionKind::Restart));
        assert!(running_kinds.contains(&ServiceActionKind::Stop));
        assert!(!running_kinds.contains(&ServiceActionKind::Start));

        // 停止的 Docker Nginx 实例：提供 Start，不提供 Reload/Stop
        let stopped_actions = compute_service_actions(
            &inst,
            ServiceStatus::Stopped,
            PermissionMode::Ask,
            true,
            true,
        );
        let stopped_kinds: Vec<_> = stopped_actions.iter().map(|a| a.action).collect();
        assert!(stopped_kinds.contains(&ServiceActionKind::Start));
        assert!(!stopped_kinds.contains(&ServiceActionKind::Reload));
        assert!(!stopped_kinds.contains(&ServiceActionKind::Stop));

        // Docker Nginx 的 TestConfig / Reload 必须在容器内执行，而不是宿主机 nginx -t
        let test_plan =
            build_adapter_action(&inst, ServiceActionKind::TestConfig, Lang::Zh).unwrap();
        assert!(test_plan.display_command.contains("docker exec"));
        assert!(test_plan.display_command.contains("nginx -t"));

        let reload_plan = build_adapter_action(&inst, ServiceActionKind::Reload, Lang::Zh).unwrap();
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
        let site_actions = compute_service_actions(
            &site,
            ServiceStatus::Enabled,
            PermissionMode::Ask,
            true,
            true,
        );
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
        let unit_actions = compute_service_actions(
            &unit,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
        assert!(unit_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::ViewConfig));
        assert!(unit_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Restart));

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
        assert!(compose_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::ViewConfig));
        assert!(compose_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Restart));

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
        let pm2_actions = compute_service_actions(
            &pm2,
            ServiceStatus::Running,
            PermissionMode::Ask,
            true,
            true,
        );
        assert!(pm2_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::ViewConfig));
        assert!(pm2_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Restart));
        assert!(pm2_actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Reload));
        let pm2_plan = build_adapter_action(&pm2, ServiceActionKind::Reload, Lang::Zh).unwrap();
        assert!(pm2_plan.display_command.contains("pm2 reload"));
    }

    #[test]
    fn extended_service_ecosystem_parsers_actions_and_k8s_details() {
        // 1. 常见服务类型别名归一
        assert_eq!(normalize_discover_kind(Some("statefulset")), "k8s");
        assert_eq!(normalize_discover_kind(Some("sts")), "k8s");
        assert_eq!(normalize_discover_kind(Some("daemonset")), "k8s");
        assert_eq!(normalize_discover_kind(Some("cronjob")), "k8s");
        assert_eq!(normalize_discover_kind(Some("ingress")), "k8s");
        assert_eq!(normalize_discover_kind(Some("helm")), "helm");
        assert_eq!(normalize_discover_kind(Some("podman")), "podman");
        assert_eq!(normalize_discover_kind(Some("swarm")), "swarm");
        assert_eq!(normalize_discover_kind(Some("openrc")), "openrc");
        assert_eq!(normalize_discover_kind(Some("timer")), "timer");
        assert_eq!(normalize_discover_kind(Some("crontab")), "cron");
        assert_eq!(normalize_discover_kind(Some("caddy")), "caddy");
        assert_eq!(normalize_discover_kind(Some("httpd")), "apache");
        assert_eq!(normalize_discover_kind(Some("haproxy")), "haproxy");
        assert_eq!(normalize_discover_kind(Some("traefik")), "traefik");

        // 2. OpenRC / Swarm / Cron 纯函数解析
        let rc = parse_openrc_status_lines(
            "Runlevel: default\n  nginx [ started ]\n  redis [ stopped ]\n",
        );
        assert_eq!(rc.len(), 2);
        assert_eq!(
            rc[0],
            (
                "nginx".to_string(),
                "started".to_string(),
                "default".to_string()
            )
        );
        assert_eq!(map_swarm_replicas("3/3"), ServiceStatus::Running);
        assert_eq!(map_swarm_replicas("1/3"), ServiceStatus::Degraded);
        assert_eq!(map_swarm_replicas("0/2"), ServiceStatus::Failed);

        let crons = parse_cron_entries(
            "# comment\nSHELL=/bin/sh\n0 3 * * * /usr/local/bin/backup.sh\n@daily /opt/clean.sh\n",
            false,
        );
        assert_eq!(crons.len(), 2);
        assert_eq!(crons[0].0, "0 3 * * *");
        assert_eq!(crons[1].0, "@daily");

        // 3. 受控命令编译与安全边界
        let podman = ServiceTarget::Podman {
            container_id: "c123456789ab".to_string(),
            container_name: "pg-local".to_string(),
            image: Some("postgres:16".to_string()),
        };
        let podman_plan =
            build_adapter_action(&podman, ServiceActionKind::Restart, Lang::Zh).unwrap();
        assert!(podman_plan.display_command.starts_with("podman restart "));

        let swarm = ServiceTarget::Swarm {
            service_id: "sw123".to_string(),
            service_name: "prod_api".to_string(),
            image: Some("api:v2".to_string()),
            mode: Some("replicated".to_string()),
        };
        let swarm_plan =
            build_adapter_action(&swarm, ServiceActionKind::Restart, Lang::Zh).unwrap();
        assert!(swarm_plan
            .display_command
            .contains("docker service update --force"));

        let caddy = ServiceTarget::Caddy {
            managed_by: "systemd".to_string(),
            unit: Some("caddy.service".to_string()),
            config_path: Some("/etc/caddy/Caddyfile".to_string()),
        };
        let caddy_test =
            build_adapter_action(&caddy, ServiceActionKind::TestConfig, Lang::Zh).unwrap();
        assert!(caddy_test
            .display_command
            .contains("caddy validate --config"));

        let haproxy = ServiceTarget::Haproxy {
            managed_by: "systemd".to_string(),
            unit: Some("haproxy.service".to_string()),
            config_path: Some("/etc/haproxy/haproxy.cfg".to_string()),
        };
        let haproxy_test =
            build_adapter_action(&haproxy, ServiceActionKind::TestConfig, Lang::Zh).unwrap();
        assert!(haproxy_test.display_command.contains("haproxy -c -f"));

        let helm = ServiceTarget::Helm {
            release: "redis-ha".to_string(),
            namespace: "cache".to_string(),
            chart: Some("redis-18.0.0".to_string()),
            app_version: Some("7.2.4".to_string()),
            revision: Some("4".to_string()),
        };
        // Helm 严禁写操作（只读详情）
        assert!(build_adapter_action(&helm, ServiceActionKind::Stop, Lang::Zh).is_err());

        // 4. K8s StatefulSet / CronJob / Service / Ingress 详情解析
        let sts_json = serde_json::json!({
            "kind": "StatefulSet",
            "spec": {
                "serviceName": "mysql-headless",
                "replicas": 3,
                "template": { "spec": { "containers": [{ "name": "mysql", "image": "mysql:8.0" }] } }
            },
            "status": { "readyReplicas": 3 }
        });
        let sts_sections =
            k8s_detail_sections_from_json(&sts_json, None, "db", "StatefulSet", "mysql");
        assert!(sts_sections[0]
            .fields
            .iter()
            .any(|f| f.label == "无头服务" && f.value == "mysql-headless"));

        let cj_json = serde_json::json!({
            "kind": "CronJob",
            "spec": { "schedule": "*/5 * * * *", "suspend": false },
            "status": { "lastScheduleTime": "2026-12-03T01:00:00Z" }
        });
        let cj_sections =
            k8s_detail_sections_from_json(&cj_json, None, "ops", "CronJob", "db-backup");
        assert!(cj_sections[1]
            .fields
            .iter()
            .any(|f| f.label == "调度周期" && f.value == "*/5 * * * *"));

        let ing_json = serde_json::json!({
            "kind": "Ingress",
            "spec": {
                "ingressClassName": "nginx",
                "rules": [{
                    "host": "api.example.com",
                    "http": { "paths": [{ "path": "/v1", "backend": { "service": { "name": "api-svc", "port": { "number": 8080 } } } }] }
                }]
            }
        });
        let ing_sections =
            k8s_detail_sections_from_json(&ing_json, None, "prod", "Ingress", "api-ingress");
        assert!(ing_sections[2]
            .fields
            .iter()
            .any(|f| f.label == "api.example.com/v1" && f.value == "api-svc:8080"));
    }

    #[test]
    fn k3s_kubectl_probe_and_resource_command_support_both_standard_and_k3s() {
        assert_eq!(
            parse_kube_probe("kubectl\tprod-cluster\n"),
            ("kubectl", Some("prod-cluster".to_string()))
        );
        assert_eq!(
            parse_kube_probe("k3s kubectl\tdefault\n"),
            ("k3s kubectl", Some("default".to_string()))
        );
        assert_eq!(
            parse_kube_probe("k3s kubectl\t__default__\n"),
            ("k3s kubectl", None)
        );
        let cmd = k8s_get_resource_command("", "deployment", "api", "prod");
        assert!(cmd.contains("kubectl get 'deployment'/'api' -n 'prod' -o json"));
        assert!(cmd.contains("k3s kubectl get 'deployment'/'api' -n 'prod' -o json"));
    }

    #[test]
    fn reported_services_support_unadapted_progressive_and_typed_targets_with_path_sanitization() {
        let registry = ServiceRegistry::default();
        let reported = vec![
            ReportedServiceInput {
                name: "minio".to_string(),
                kind: Some("process".to_string()),
                status: Some("running".to_string()),
                status_text: Some("检测到进程".to_string()),
                summary: Some("监听 9000、9001 端口".to_string()),
                target: Some(ReportedServiceTargetInput {
                    r#type: Some("process".to_string()),
                    ..Default::default()
                }),
                config_paths: vec![
                    "/etc/minio/config.env".to_string(),
                    "../etc/shadow".to_string(),
                    "/etc/$(id)/bad.conf".to_string(),
                    "/etc/minio/config.env".to_string(),
                ],
                ports: vec!["9000/tcp".to_string(), "9001/tcp".to_string()],
                evidence: vec!["ps aux".to_string(), "ss -tlnp".to_string()],
            },
            ReportedServiceInput {
                name: "caddy".to_string(),
                kind: Some("systemd".to_string()),
                status: Some("running".to_string()),
                status_text: Some("active (running)".to_string()),
                summary: Some("监听 80、443 端口".to_string()),
                target: Some(ReportedServiceTargetInput {
                    r#type: Some("systemd".to_string()),
                    unit: Some("caddy.service".to_string()),
                    ..Default::default()
                }),
                config_paths: vec!["/etc/caddy/Caddyfile".to_string()],
                ports: vec!["80/tcp".to_string(), "443/tcp".to_string()],
                evidence: vec!["systemctl show".to_string()],
            },
            ReportedServiceInput {
                name: "evil-unit".to_string(),
                kind: Some("systemd".to_string()),
                status: Some("running".to_string()),
                status_text: None,
                summary: None,
                target: Some(ReportedServiceTargetInput {
                    r#type: Some("systemd".to_string()),
                    unit: Some("caddy; rm -rf /".to_string()),
                    ..Default::default()
                }),
                config_paths: Vec::new(),
                ports: Vec::new(),
                evidence: Vec::new(),
            },
        ];

        let items = register_reported_services_offline(
            &registry,
            "task-1",
            Some("ws-1"),
            Some("srv-1"),
            "prod-a",
            "sess-1",
            PermissionMode::Ask,
            &reported,
        );
        assert_eq!(items.len(), 3);

        // 1) 未适配进程服务：保留渐进式标签、去重并过滤不安全路径、仅开放只读详情动作
        let minio = &items[0];
        assert_eq!(minio.name, "minio");
        assert_eq!(minio.kind, ServiceKind::Unknown);
        assert_eq!(minio.managed_label.as_deref(), Some("进程 · 待确认"));
        assert_eq!(minio.config_paths, vec!["/etc/minio/config.env"]);
        assert_eq!(minio.ports, vec!["9000/tcp", "9001/tcp"]);
        assert_eq!(minio.evidence, vec!["ps aux", "ss -tlnp"]);
        assert_eq!(minio.actions.len(), 1);
        assert_eq!(minio.actions[0].action, ServiceActionKind::Detail);

        // 2) AI 探索并确认 systemd 目标：自动升级为类型化目标并具备重启/停止/日志动作
        let caddy = &items[1];
        assert_eq!(caddy.kind, ServiceKind::Systemd);
        assert!(matches!(
            &caddy.target,
            ServiceTarget::Systemd { unit } if unit == "caddy.service"
        ));
        assert!(caddy
            .actions
            .iter()
            .any(|a| a.action == ServiceActionKind::Restart && a.enabled));

        // 3) 非法 unit 注入尝试：降级为 Unknown + 待确认，绝不拼装危险目标
        let evil = &items[2];
        assert_eq!(evil.kind, ServiceKind::Unknown);
        assert_eq!(evil.managed_label.as_deref(), Some("待确认"));
        assert!(matches!(&evil.target, ServiceTarget::Unknown { .. }));
    }
}
