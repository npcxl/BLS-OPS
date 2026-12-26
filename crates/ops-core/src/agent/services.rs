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

mod containers;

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

impl ServiceTarget {
    /// A stop is disruptive for audit purposes, but only a loss of host access
    /// needs a second click in Full mode. Use the verified unit, never its label.
    pub(crate) fn threatens_access(&self, action: ServiceActionKind) -> bool {
        if !action.is_mutating() {
            return false;
        }
        match self {
            Self::Systemd { unit } => super::tools::access_service(unit),
            Self::Openrc { service, .. } => super::tools::access_service(service),
            _ => false,
        }
    }
}

fn action_risk(target: &ServiceTarget, action: ServiceActionKind) -> ToolRisk {
    if !action.is_mutating() {
        ToolRisk::Read
    } else if matches!(action, ServiceActionKind::Stop) || target.threatens_access(action) {
        ToolRisk::Danger
    } else {
        ToolRisk::Write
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

mod actions;
pub use actions::*;

mod adapter;
pub use adapter::*;

include!("services/registry.rs");

mod kubernetes;
mod runtimes;
mod schedules;

include!("services/discovery.rs");

mod verification;
pub use verification::*;

mod detail_containers;
mod detail_nginx;
mod detail_other;
mod detail_processes;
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
    match &item.target {
        ServiceTarget::Docker { .. }
        | ServiceTarget::Compose { .. }
        | ServiceTarget::Systemd { .. } => {
            detail_containers::containers_detail(mgr, item, session_id, now).await
        }
        ServiceTarget::NginxSite { .. } | ServiceTarget::NginxInstance { .. } => {
            detail_nginx::nginx_detail(mgr, item, session_id, now).await
        }
        ServiceTarget::K8s { .. }
        | ServiceTarget::Supervisor { .. }
        | ServiceTarget::Pm2 { .. }
        | ServiceTarget::Podman { .. }
        | ServiceTarget::Swarm { .. } => {
            detail_processes::processes_detail(mgr, item, session_id, now).await
        }
        ServiceTarget::Helm { .. }
        | ServiceTarget::Openrc { .. }
        | ServiceTarget::SystemdTimer { .. }
        | ServiceTarget::Cron { .. }
        | ServiceTarget::Caddy { .. }
        | ServiceTarget::Apache { .. }
        | ServiceTarget::Haproxy { .. }
        | ServiceTarget::Traefik { .. }
        | ServiceTarget::Unknown { .. } => {
            detail_other::other_detail(mgr, item, session_id, now).await
        }
    }
}
fn finish_detail(
    item: &ServiceListItem,
    session_id: &str,
    now: i64,
    status: ServiceStatus,
    status_text: String,
    sections: Vec<ServiceDetailSection>,
) -> Result<ServiceDetailPayload, String> {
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

mod reported;
pub use reported::*;

#[cfg(test)]
mod tests;
