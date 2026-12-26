//! Service recognition catalogue + host-path classification.
//!
//! # Why this exists
//!
//! "发现服务器项目" 最大的误报来源有两个：
//!
//! 1. **操作系统自带的目录被当成项目**。`find /home /srv /opt /var/www /data`
//!    会命中 `/usr/local/lib/python3/.../site-packages/foo/package.json` 这类
//!    属于系统的东西 —— 它们不是用户的项目，列出来只会淹没真正的业务代码。
//! 2. **基础设施被当成业务项目**。一台机器上跑的 MySQL、Redis、RabbitMQ、
//!    Nginx 是**依赖**，不是"项目"。它们通常没有源码、没有构建清单、配置在
//!    镜像里或 `/etc` 下，混在候选里会让人以为"MySQL 也是我的一个项目"。
//!
//! 这个模块只做**纯判定**（零 I/O、零网络）：给出一个镜像名 / 单元名 / 端口 /
//! 路径，回答"这是什么服务、属于哪一类、这条路径归谁"。收集器与评分器共用同一
//! 张表，避免两处各写一套规则而对不上。
//!
//! 铁律：**识别不出来就说识别不出来**（返回 `None`），绝不猜测成某个具体服务。
//!
//! # 匹配策略（2026-09 修订）
//!
//! 旧实现用宽泛子串匹配（`haystack.contains(keyword)`），会把
//! `redis-proxy-api`、`mysql-backup-worker` 这类**业务服务**误判成基础设施。
//! 现在的规则：
//!
//! 1. 镜像先归一化 basename，再与别名**精确匹配**（`redis` ✓，`redis-proxy-api` ✗）；
//! 2. 支持"命名空间/名字"整体匹配（`bitnami/redis` 这类明确别名）；
//! 3. systemd 用规范化 unit basename（去 `.service`、截 `@` 模板段）；
//! 4. 可执行文件用 basename（`/usr/bin/redis-server` → `redis-server`）；
//! 5. 配置路径与端口只是**辅助证据**，永远不能单独决定业务角色。

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 分类模型（工作负载角色 / 基础设施类别 / 组件角色 / 技术）
// ---------------------------------------------------------------------------

/// 一个实例的**业务角色**。
///
/// 这是顶层互斥分类的唯一依据：应用服务 / 基础设施 / 系统组件 / 待归类。
/// 旧的 `ServiceGroup` 同时承担技术类型、业务角色与 UI 配色多个职责，
/// 已不再用于分类判断（仅保留给 UI 徽标配色）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadRole {
    /// 用户业务代码产生的运行实例（API、Worker、SSR 前端…）。
    Application,
    /// 数据库、缓存、存储、消息、网关等支撑组件。
    Infrastructure,
    /// 操作系统或容器平台自身组件（sshd、cron、containerd、pause…）。
    System,
    /// 证据不足，暂时无法判断。**绝不**默认归基础设施。
    #[default]
    Unknown,
}

impl WorkloadRole {
    pub fn label(self) -> &'static str {
        match self {
            WorkloadRole::Application => "应用服务",
            WorkloadRole::Infrastructure => "基础设施",
            WorkloadRole::System => "系统组件",
            WorkloadRole::Unknown => "待归类",
        }
    }
}

/// 基础设施的**稳定类别**。只枚举类别，不枚举具体产品；
/// 具体产品（`mysql` / `minio` / …）用 [`DetectedTechnology`] 字符串表达。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InfrastructureCategory {
    Database,
    Cache,
    ObjectStorage,
    Messaging,
    Search,
    Gateway,
    Coordination,
    Observability,
    Devops,
    ContainerPlatform,
    Security,
    AiRuntime,
    Unknown,
}

impl InfrastructureCategory {
    /// 前端分组顺序（保持展示稳定）。
    pub const ORDERED: [InfrastructureCategory; 12] = [
        InfrastructureCategory::Database,
        InfrastructureCategory::Cache,
        InfrastructureCategory::ObjectStorage,
        InfrastructureCategory::Messaging,
        InfrastructureCategory::Search,
        InfrastructureCategory::Gateway,
        InfrastructureCategory::Coordination,
        InfrastructureCategory::Observability,
        InfrastructureCategory::Devops,
        InfrastructureCategory::ContainerPlatform,
        InfrastructureCategory::Security,
        InfrastructureCategory::AiRuntime,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InfrastructureCategory::Database => "数据库",
            InfrastructureCategory::Cache => "缓存",
            InfrastructureCategory::ObjectStorage => "对象存储",
            InfrastructureCategory::Messaging => "消息与流处理",
            InfrastructureCategory::Search => "搜索与索引",
            InfrastructureCategory::Gateway => "网关与代理",
            InfrastructureCategory::Coordination => "配置与协调",
            InfrastructureCategory::Observability => "可观测性",
            InfrastructureCategory::Devops => "研发运维",
            InfrastructureCategory::ContainerPlatform => "容器平台",
            InfrastructureCategory::Security => "安全与身份",
            InfrastructureCategory::AiRuntime => "AI 推理",
            InfrastructureCategory::Unknown => "其他",
        }
    }
}

/// 实例在业务架构里承担的**组件角色**（应用内部的 frontend/backend 等）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentRole {
    Frontend,
    Backend,
    Worker,
    ScheduledJob,
    Database,
    Cache,
    ObjectStorage,
    MessageQueue,
    Search,
    Gateway,
    Observability,
    AiInference,
    #[default]
    Unknown,
}

impl ComponentRole {
    pub fn label(self) -> &'static str {
        match self {
            ComponentRole::Frontend => "前端",
            ComponentRole::Backend => "后端",
            ComponentRole::Worker => "后台任务",
            ComponentRole::ScheduledJob => "定时任务",
            ComponentRole::Database => "数据库",
            ComponentRole::Cache => "缓存",
            ComponentRole::ObjectStorage => "对象存储",
            ComponentRole::MessageQueue => "消息队列",
            ComponentRole::Search => "搜索引擎",
            ComponentRole::Gateway => "网关",
            ComponentRole::Observability => "可观测性",
            ComponentRole::AiInference => "AI 推理",
            ComponentRole::Unknown => "角色未知",
        }
    }
}

/// 识别出的**具体技术产品**（字符串 ID，新增产品无需改核心枚举）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedTechnology {
    /// 稳定 ID：`mysql` / `redis` / `minio` / `nginx` / `node` / `ollama` …
    pub id: String,
    /// 人读名称：`MySQL` / `Redis` / `Node.js` …
    pub label: String,
}

/// 实例归属：共享基础设施 / 项目专属 / 未知。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceOwnership {
    /// 多个项目共用的基础设施（共享 MySQL、共享 Nginx）。
    Shared,
    /// 只服务某一个项目（项目专属前端容器、项目自带 Redis）。
    ProjectScoped,
    #[default]
    Unknown,
}

impl InstanceOwnership {
    pub fn label(self) -> &'static str {
        match self {
            InstanceOwnership::Shared => "共享",
            InstanceOwnership::ProjectScoped => "项目专属",
            InstanceOwnership::Unknown => "归属未知",
        }
    }
}

/// 分类所依据的**一条证据**。禁止猜测，每条分类都要能说出理由。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassificationEvidence {
    /// 证据来源：`image` / `unit` / `executable` / `config` / `port` /
    /// `system` / `runtime` / `project_marker` / `nginx_root` / `unknown`。
    pub source: String,
    /// 人读描述：`镜像 mysql:8.0 精确匹配 MySQL`。
    pub detail: String,
}

impl ClassificationEvidence {
    pub fn new(source: &str, detail: impl Into<String>) -> Self {
        Self {
            source: source.to_string(),
            detail: detail.into(),
        }
    }
}

/// 分类的**置信度**。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationConfidence {
    High,
    Medium,
    #[default]
    Low,
}

impl ClassificationConfidence {
    pub fn label(self) -> &'static str {
        match self {
            ClassificationConfidence::High => "高",
            ClassificationConfidence::Medium => "中",
            ClassificationConfidence::Low => "低",
        }
    }
}

// ---------------------------------------------------------------------------
// 服务身份（保留：UI 徽标仍用 group 配色）
// ---------------------------------------------------------------------------

/// 一个被识别出来的服务（MySQL / Redis / Nginx / …）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceIdentity {
    /// 稳定标识：`mysql` / `redis` / `nginx` / `postgres` …
    pub id: &'static str,
    /// 人读名称：`MySQL` / `Redis` / `Nginx` …
    pub label: &'static str,
    /// 归属大类：决定它算不算"业务项目"。
    pub group: ServiceGroup,
}

/// 可序列化的服务身份（[`ServiceIdentity`] 的持有版）。
///
/// `ServiceIdentity` 里全是 `&'static str`，能 Serialize 但不能 Deserialize；
/// 而 `DeploymentInstance` / `ProjectCandidate` 需要同时具备两者（要进 JSON
/// 往返与测试），所以对外一律用这个结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedService {
    /// 稳定标识：`mysql` / `redis` / `nginx` …
    pub id: String,
    /// 人读名称：`MySQL` / `Redis` / `Nginx` …
    pub label: String,
    /// 归属大类。
    pub group: ServiceGroup,
}

impl DetectedService {
    /// 业务应用（不是数据库 / 缓存 / 网关这类基础设施）。
    pub fn is_application(&self) -> bool {
        matches!(self.group, ServiceGroup::Application)
    }
}

impl ServiceIdentity {
    /// 转成可序列化的持有版。
    pub fn detected(&self) -> DetectedService {
        DetectedService {
            id: self.id.to_string(),
            label: self.label.to_string(),
            group: self.group,
        }
    }
}

/// 服务归属大类（**仅用于 UI 徽标配色**；分类判断一律用 [`WorkloadRole`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceGroup {
    /// 业务应用（我们自己写的代码）。
    Application,
    /// 数据库。
    Database,
    /// 缓存。
    Cache,
    /// 消息队列 / 流处理。
    Messaging,
    /// 搜索引擎。
    Search,
    /// 网关 / Web 服务器。
    Gateway,
    /// 对象存储。
    Storage,
    /// 配置中心 / 注册中心 / 协调服务。
    Coordination,
    /// 可观测性（监控、日志、链路）。
    Observability,
    /// 研发运维平台（CI、镜像仓库、面板）。
    Devops,
    /// 容器 / 编排基础设施（docker、containerd、kubelet、pause 容器）。
    Infrastructure,
    /// 安全与身份（Vault、Keycloak…）。
    Security,
    /// AI 推理运行时（Ollama、vLLM…）。
    AiRuntime,
}

impl ServiceGroup {
    /// 是否属于"基础设施"——即不是用户要部署的业务项目。
    pub fn is_infrastructure(self) -> bool {
        !matches!(self, ServiceGroup::Application)
    }

    /// 中文标签。
    pub fn label(self) -> &'static str {
        match self {
            ServiceGroup::Application => "业务应用",
            ServiceGroup::Database => "数据库",
            ServiceGroup::Cache => "缓存",
            ServiceGroup::Messaging => "消息队列",
            ServiceGroup::Search => "搜索引擎",
            ServiceGroup::Gateway => "网关",
            ServiceGroup::Storage => "对象存储",
            ServiceGroup::Coordination => "配置与协调",
            ServiceGroup::Observability => "可观测性",
            ServiceGroup::Devops => "研发运维平台",
            ServiceGroup::Infrastructure => "容器基础设施",
            ServiceGroup::Security => "安全与身份",
            ServiceGroup::AiRuntime => "AI 推理",
        }
    }
}

// ---------------------------------------------------------------------------
// 识别目录：基础设施产品表（精确 basename 匹配）
// ---------------------------------------------------------------------------

/// 识别目录的一个条目：一个具体的基础设施产品。
///
/// 匹配永远基于**归一化后的精确 basename**，绝不做宽泛子串。
#[derive(Debug, Clone, Copy)]
pub struct ServiceCatalogEntry {
    /// 稳定 ID：`mysql` / `redis` / `minio` …
    pub id: &'static str,
    /// 人读名称：`MySQL` / `Redis` / `MinIO` …
    pub label: &'static str,
    /// UI 徽标配色沿用的大类。
    pub group: ServiceGroup,
    /// 基础设施类别。
    pub infrastructure_category: InfrastructureCategory,
    /// 组件角色。
    pub component_role: ComponentRole,
    /// 镜像 basename 别名（`mysql`、`percona-server`…，精确匹配）。
    pub image_aliases: &'static [&'static str],
    /// systemd unit basename 别名（精确匹配）。
    pub unit_aliases: &'static [&'static str],
    /// 可执行文件 basename 别名（精确匹配）。
    pub executable_aliases: &'static [&'static str],
    /// 配置路径片段（辅助证据）。
    pub config_patterns: &'static [&'static str],
    /// 默认端口（辅助证据）。
    pub default_ports: &'static [u16],
}

const fn cat(
    id: &'static str,
    label: &'static str,
    group: ServiceGroup,
    category: InfrastructureCategory,
    component: ComponentRole,
    images: &'static [&'static str],
    units: &'static [&'static str],
    execs: &'static [&'static str],
    configs: &'static [&'static str],
    ports: &'static [u16],
) -> ServiceCatalogEntry {
    ServiceCatalogEntry {
        id,
        label,
        group,
        infrastructure_category: category,
        component_role: component,
        image_aliases: images,
        unit_aliases: units,
        executable_aliases: execs,
        config_patterns: configs,
        default_ports: ports,
    }
}

use ComponentRole as CR;
use InfrastructureCategory as IC;
use ServiceGroup as SG;

mod entries;
pub use entries::*;

/// 按 ID 查目录条目（分类器从 `DetectedService.id` 反查类别时用）。
pub fn find_catalog_entry(id: &str) -> Option<&'static ServiceCatalogEntry> {
    CATALOG.iter().find(|entry| entry.id == id)
}

/// 按**镜像名**查目录（精确 basename / 命名空间别名）。
pub fn find_by_image(image: &str) -> Option<&'static ServiceCatalogEntry> {
    let name = image_name(image);
    if name.is_empty() {
        return None;
    }
    let basename = name.to_ascii_lowercase();
    // 完整 repo 路径（`bitnami/redis`）支持命名空间别名。
    let full = image
        .trim()
        .split('@')
        .next()
        .unwrap_or("")
        .rsplit_once(':')
        .filter(|(_, tail)| !tail.contains('/'))
        .map_or_else(|| image.trim().to_string(), |(head, _)| head.to_string())
        .to_ascii_lowercase();
    CATALOG.iter().find(|entry| {
        entry
            .image_aliases
            .iter()
            .any(|alias| alias.eq_ignore_ascii_case(&basename) || alias.eq_ignore_ascii_case(&full))
    })
}

/// 按**systemd 单元名**查目录（unit basename 精确匹配）。
pub fn find_by_unit(unit: &str) -> Option<&'static ServiceCatalogEntry> {
    let base = unit_basename(unit);
    if base.is_empty() {
        return None;
    }
    CATALOG.iter().find(|entry| {
        entry
            .unit_aliases
            .iter()
            .any(|a| a.eq_ignore_ascii_case(&base))
    })
}

/// 按**可执行文件路径**查目录（basename 精确匹配）。
pub fn find_by_executable(exec_path: &str) -> Option<&'static ServiceCatalogEntry> {
    let base = exec_path
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    CATALOG.iter().find(|entry| {
        entry
            .executable_aliases
            .iter()
            .any(|a| a.eq_ignore_ascii_case(&base))
    })
}

// ---------------------------------------------------------------------------
// 操作系统自带单元表（精确 basename + 有限的明确前缀）
// ---------------------------------------------------------------------------

/// 操作系统自带单元条目。
#[derive(Debug, Clone, Copy)]
pub struct SystemUnit {
    pub id: &'static str,
    pub label: &'static str,
    pub group: ServiceGroup,
    /// 精确 basename 别名。
    pub aliases: &'static [&'static str],
    /// 明确命名空间前缀（仅 `systemd-` 这类发行版命名空间）。
    pub prefixes: &'static [&'static str],
}

const fn su(
    id: &'static str,
    label: &'static str,
    group: ServiceGroup,
    aliases: &'static [&'static str],
    prefixes: &'static [&'static str],
) -> SystemUnit {
    SystemUnit {
        id,
        label,
        group,
        aliases,
        prefixes,
    }
}

/// 操作系统 / 容器平台自带的服务单元。这些单元即使 WorkingDirectory
/// 落在业务根下，也不是用户部署的项目。
static SYSTEM_UNITS: &[SystemUnit] = &[
    // 容器 / 编排运行时。
    su(
        "docker",
        "Docker 引擎",
        SG::Infrastructure,
        &["docker"],
        &[],
    ),
    su(
        "containerd",
        "containerd",
        SG::Infrastructure,
        &["containerd", "containerd.io"],
        &[],
    ),
    su(
        "kubelet",
        "Kubelet",
        SG::Infrastructure,
        &["kubelet", "kubelet.service"],
        &[],
    ),
    su(
        "kube-proxy",
        "Kube Proxy",
        SG::Infrastructure,
        &["kube-proxy"],
        &[],
    ),
    su("podman", "Podman", SG::Infrastructure, &["podman"], &[]),
    su(
        "cri-dockerd",
        "cri-dockerd",
        SG::Infrastructure,
        &["cri-docker", "cri-dockerd"],
        &[],
    ),
    su(
        "container-runtime",
        "容器运行时套件",
        SG::Infrastructure,
        &["buildkit", "buildkitd", "fuse-overlayfs"],
        &[],
    ),
    // 发行版自带服务。
    su(
        "sshd",
        "SSH 服务",
        SG::Infrastructure,
        &["sshd", "ssh", "ssh.socket", "sshd.socket"],
        &[],
    ),
    su(
        "cron",
        "计划任务",
        SG::Infrastructure,
        &["cron", "crond", "atd", "anacron"],
        &[],
    ),
    su(
        "dbus",
        "DBus",
        SG::Infrastructure,
        &["dbus", "dbus-broker"],
        &[],
    ),
    su(
        "systemd",
        "systemd 内部单元",
        SG::Infrastructure,
        &[],
        &["systemd-"],
    ),
    su(
        "rsyslog",
        "系统日志",
        SG::Infrastructure,
        &["rsyslog", "rsyslogd", "syslog-ng", "syslog"],
        &[],
    ),
    su(
        "firewall",
        "防火墙",
        SG::Infrastructure,
        &["ufw", "firewalld", "iptables", "nftables", "firewall"],
        &[],
    ),
    su(
        "network",
        "网络管理",
        SG::Infrastructure,
        &[
            "networkmanager",
            "network-manager",
            "dhcpcd",
            "wicd",
            "modemmanager",
        ],
        &["networkmanager-dispatcher"],
    ),
    su(
        "snapd",
        "Snap 守护进程",
        SG::Infrastructure,
        &["snapd"],
        &["snap-"],
    ),
    su(
        "polkit",
        "权限管理",
        SG::Infrastructure,
        &["polkit", "polkitd", "policykit"],
        &[],
    ),
    su(
        "getty",
        "终端",
        SG::Infrastructure,
        &["getty", "serial-getty", "mingetty"],
        &[],
    ),
    su(
        "user-session",
        "用户会话",
        SG::Infrastructure,
        &["user", "user-runtime-dir", "session"],
        &["user@", "session-"],
    ),
    su("tuned", "性能调优", SG::Infrastructure, &["tuned"], &[]),
    su(
        "chronyd",
        "时间同步",
        SG::Infrastructure,
        &["chronyd", "chrony", "chrony-wait", "ntpd", "ntp", "ntpsec"],
        &[],
    ),
    su("auditd", "审计", SG::Infrastructure, &["auditd"], &[]),
    su(
        "irqbalance",
        "中断均衡",
        SG::Infrastructure,
        &["irqbalance"],
        &[],
    ),
    su(
        "multipathd",
        "多路径",
        SG::Infrastructure,
        &["multipathd", "multipath-tools"],
        &[],
    ),
    su(
        "lvm",
        "逻辑卷管理",
        SG::Infrastructure,
        &[
            "lvm2",
            "lvm2-lvmetad",
            "lvm2-monitor",
            "lvm2-lvmpolld",
            "dm-event",
            "dm-event.service",
        ],
        &["lvm2-"],
    ),
    su(
        "kmod",
        "内核模块",
        SG::Infrastructure,
        &["kmod", "kmod-static-nodes"],
        &[],
    ),
    su(
        "iscsi",
        "iSCSI",
        SG::Infrastructure,
        &["iscsid", "open-iscsi", "iscsiuio", "iscsi"],
        &[],
    ),
    su(
        "nfs",
        "NFS",
        SG::Infrastructure,
        &[
            "nfs-server",
            "nfs-kernel-server",
            "nfs-common",
            "nfs-idmapd",
            "nfs-utils",
            "nfsdcld",
            "rpcbind",
            "rpcbind.socket",
            "rpc-statd",
        ],
        &["nfs-"],
    ),
    su(
        "acpid",
        "电源管理",
        SG::Infrastructure,
        &["acpid", "acpi-support"],
        &[],
    ),
    su(
        "qemu-agent",
        "虚拟机代理",
        SG::Infrastructure,
        &["qemu-guest-agent", "spice-vdagentd"],
        &[],
    ),
    su(
        "cloud-init",
        "云初始化",
        SG::Infrastructure,
        &[
            "cloud-init",
            "cloud-config",
            "cloud-final",
            "cloud-init-local",
        ],
        &[],
    ),
    su(
        "vm-agent",
        "云运维代理",
        SG::Infrastructure,
        &[
            "amazon-ssm-agent",
            "aliyun-service",
            "aliyun",
            "assist_daemon",
            "sgagent",
            "barad_agent",
        ],
        &[],
    ),
    // 监控 agent：包管理器常把它装成系统服务（保留旧行为，视为系统自带）。
    su(
        "node-exporter",
        "Node Exporter",
        SG::Observability,
        &["node_exporter", "node-exporter", "prometheus-node-exporter"],
        &[],
    ),
];

include!("service_catalog/identity.rs");

#[cfg(test)]
mod tests;
