use super::*;

// -- 校验 -------------------------------------------------------------------

/// 校验发现的类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViolationKind {
    /// 结构不符合 JSON Schema。
    Schema,
    /// 服务器能力不支持（如没装 Docker 却要 compose up）。
    Capability,
    /// 路径越界 / 非法。
    Path,
    /// 密钥泄漏风险。
    Secret,
    /// 权限不足（需要 root 但策略不允许等）。
    Permission,
    /// 风险过高 / 策略要求未满足。
    Risk,
    /// 出现了可执行 shell 片段（**最严重**）。
    Shell,
}

impl ViolationKind {
    /// 不满足时是否连"生成计划"都不该做。
    pub fn blocks_plan(self) -> bool {
        matches!(self, ViolationKind::Shell | ViolationKind::Schema)
    }

    /// 不满足时是否至少不允许批准。
    pub fn blocks_approval(self) -> bool {
        true
    }

    pub fn label(self) -> &'static str {
        match self {
            ViolationKind::Schema => "Schema",
            ViolationKind::Capability => "Capability",
            ViolationKind::Path => "Path",
            ViolationKind::Secret => "Secret",
            ViolationKind::Permission => "Permission",
            ViolationKind::Risk => "Risk",
            ViolationKind::Shell => "Shell",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProposalViolation {
    pub id: String,
    pub kind: ViolationKind,
    pub severity: RiskLevel,
    /// 谁报的（`schema` / `capability` / `path` / `secret` / `permission` / `risk` / `ai`）。
    pub source: String,
    pub location: String,
    pub detail: String,
    pub blocks_plan: bool,
    pub blocks_approval: bool,
}

/// 一项校验结论（三态，与项目识别同一套词汇）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProposalCheck {
    pub id: String,
    pub label: String,
    pub state: CheckState,
    pub detail: String,
}

/// 校验汇总。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProposalValidation {
    pub checks: Vec<ProposalCheck>,
    pub violations: Vec<ProposalViolation>,
}

impl ProposalValidation {
    pub fn empty() -> Self {
        Self {
            checks: Vec::new(),
            violations: Vec::new(),
        }
    }

    pub fn blocks_plan(&self) -> bool {
        self.violations
            .iter()
            .any(|violation| violation.blocks_plan)
    }

    pub fn blocks_approval(&self) -> bool {
        self.violations
            .iter()
            .any(|violation| violation.blocks_approval)
    }

    /// 合并另一份校验结论（去重按 id）。
    pub fn merge(&mut self, other: ProposalValidation) {
        self.checks.extend(other.checks);
        for violation in other.violations {
            if !self
                .violations
                .iter()
                .any(|existing| existing.id == violation.id)
            {
                self.violations.push(violation);
            }
        }
    }
}

// -- 可复现与审计 -----------------------------------------------------------

/// 方案指纹 —— 审计的全部依据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProposalFingerprint {
    pub engine_version: String,
    pub schema_version: String,
    /// AI 模型名；未启用时为空。
    pub model: Option<String>,
    pub prompt_version: String,
    /// 本次 AI 复核的提示词哈希（含知识条目 id/版本/片段哈希与输出 Schema 版本）。
    /// 没跑过复核就是 `None` —— 与 `model` 成对出现。
    #[serde(default)]
    pub ai_prompt_hash: Option<String>,
    pub knowledge_version: String,
    /// 输入快照的哈希（同样的输入一定得到同样的值）。
    pub input_hash: String,
    /// 输出哈希（**不含时间戳**，因此两次生成可以逐字节比对）。
    pub output_hash: String,
    pub generated_at: i64,
}

// -- 安全策略 ---------------------------------------------------------------

/// 安全策略。**默认值就是"最保守的那一档"**，用户只能收紧不能放松
/// （`production_requires_approval` / `forbid_secrets_in_artifact` 这类硬约束
/// 在 [`crate::deployment::proposal::checks`] 里不允许被关掉）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SecurityPolicy {
    pub require_health_check: bool,
    pub require_https: bool,
    pub require_backup_for_production: bool,
    /// 制品里出现密钥一律阻断（默认开，**不允许关**）。
    pub forbid_secrets_in_artifact: bool,
    pub allow_root_service: bool,
    /// 生产部署必须人工审批（默认开，**不允许关**）。
    pub production_requires_approval: bool,
    pub require_rollback_plan: bool,
    /// 容量至少留多少余量。
    pub min_headroom_percent: u8,
    /// 允许发布的端口（空 = 不限制）。
    pub allowed_ports: Vec<u16>,
    /// 允许容器以 privileged 运行（默认关）。
    pub allow_privileged_containers: bool,
    pub notes: String,
}

impl Default for SecurityPolicy {
    fn default() -> Self {
        Self {
            require_health_check: true,
            require_https: true,
            require_backup_for_production: true,
            forbid_secrets_in_artifact: true,
            allow_root_service: false,
            production_requires_approval: true,
            require_rollback_plan: true,
            min_headroom_percent: 30,
            allowed_ports: Vec::new(),
            allow_privileged_containers: false,
            notes: String::new(),
        }
    }
}

impl SecurityPolicy {
    /// 把不可放松的硬约束钉回去，并报出被"改松"的字段。
    ///
    /// 这是"AI 不可自动批准生产部署"的第一道机械保障：前端把
    /// `production_requires_approval` 改成 false 也没用。
    pub fn hardened(mut self) -> (Self, Vec<String>) {
        let mut downgraded = Vec::new();
        if !self.production_requires_approval {
            self.production_requires_approval = true;
            downgraded.push("production_requires_approval".to_string());
        }
        if !self.forbid_secrets_in_artifact {
            self.forbid_secrets_in_artifact = true;
            downgraded.push("forbid_secrets_in_artifact".to_string());
        }
        if self.min_headroom_percent < 10 {
            self.min_headroom_percent = 10;
            downgraded.push("min_headroom_percent".to_string());
        }
        if self.allowed_ports.iter().any(|port| *port == 0) {
            self.allowed_ports.retain(|port| *port != 0);
            downgraded.push("allowed_ports".to_string());
        }
        (self, downgraded)
    }
}

// -- 方案本体 ---------------------------------------------------------------

/// 方案状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Draft,
    /// 用户已确认 → 落成 `DeploymentPlanGraph`（**仍未批准**）。
    Confirmed,
    Rejected,
    Superseded,
}

/// 方案摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProposalSummary {
    /// 一句话说清"打算怎么做"。
    pub headline: String,
    pub statements: Vec<Statement>,
}

/// 输入快照（**只存哈希与规模，不存密钥类内容**）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct InputSnapshot {
    pub application_id: String,
    pub application_kind: String,
    pub environment_id: Option<String>,
    pub environment_kind: Option<String>,
    pub server_id: String,
    pub service_count: i64,
    pub domain_count: i64,
    pub has_capability_profile: bool,
    pub has_capacity_profile: bool,
    /// 参考用的域名清单（用于回溯"当时规划了哪些域名"）。
    pub domains: Vec<DomainReference>,
    /// 已采集到的服务器资源（空 = 没采集）。
    pub observed_resources: Option<ServerResourceFacts>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ServerResourceFacts {
    pub cpu_cores: f64,
    pub memory_mb: i64,
    pub disk_free_gb: f64,
}

/// **生成方案时**的服务器能力快照（只给 AI 复核用，不参与确定性决策）。
///
/// 为什么要有它：AI 复核可能在方案生成很久之后才跑。让复核依据"生成这份方案
/// 当时记录下来的事实"，而不是临时重新探测（更不许猜 CPU / 内存 / Docker / Nginx）。
///
/// 兼容性：旧数据库里的方案没有这个字段，`#[serde(default)]` 保证照样能反序列化
/// （此时为 `None`，AI 复核会明确标 `unknown`，见
/// [`DeploymentProposal::server_capability_snapshot`]）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ServerCapabilitySnapshot {
    /// 快照采集时间（= 生成方案的时间）。
    pub captured_at: i64,
    /// 操作系统发行版（如 `Rocky Linux 9.4`）；没探到就是 `None`。
    pub os: Option<String>,
    /// 架构（如 `x86_64`）。
    pub arch: Option<String>,
    /// init 系统（`systemd` / `openrc` / `windows-service` …）。
    pub init_system: Option<String>,
    /// **已确认安装**的部署能力（只列 `Some(true)` 的项，如 `docker` / `nginx`）。
    pub installed: Vec<String>,
    /// 实测资源（CPU / 内存 / 磁盘）；没采集就是 `None`。
    pub resources: Option<ServerResourceFacts>,
    /// 探测时无法判定的项（原样保留，供界面/AI 看到"哪些是未知的"）。
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// 一份完整的部署方案。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DeploymentProposal {
    pub id: String,
    pub schema_version: String,
    pub application_id: String,
    pub environment_id: Option<String>,
    pub server_id: String,
    pub status: ProposalStatus,

    pub summary: ProposalSummary,
    pub assumptions: Vec<Assumption>,
    pub unknowns: Vec<Unknown>,
    pub recommended_topology: TopologyOption,
    pub alternative_topologies: Vec<TopologyOption>,
    pub services: Vec<ProposedService>,
    pub dependencies: Vec<ProposedDependency>,
    pub capacity_recommendation: CapacityRecommendation,
    pub domains: Vec<ProposedDomain>,
    pub workflow: ProposedWorkflow,
    pub risks: Vec<ProposedRisk>,
    pub approvals: Vec<ProposedApproval>,
    pub rollback_strategy: RollbackStrategy,
    pub knowledge_references: Vec<KnowledgeReference>,
    pub knowledge_conflicts: Vec<KnowledgeConflict>,

    pub validation: ProposalValidation,
    pub ai_review: Option<AiReview>,
    pub inputs: InputSnapshot,
    pub fingerprint: ProposalFingerprint,
    pub created_at: i64,
    /// 生成这份方案时的服务器能力快照（**只用于 AI 复核**）。
    ///
    /// `None` = 当时没采集到能力图谱；AI 复核会标 `unknown` 而不是猜。
    /// 旧数据库缺这个键时照样能反序列化（`#[serde(default)]`）；
    /// `skip_serializing_if` 保证 `None` 时不写出该键，避免无谓地改变序列化结果。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_capability: Option<ServerCapabilitySnapshot>,
}

impl DeploymentProposal {
    /// 给 AI 复核用的服务器能力摘要。
    ///
    /// **只认生成方案时保存的快照**：没有就返回一个明确标 `unknown` 的结构，
    /// 绝不临时探测、绝不猜测 CPU / 内存 / Docker / Nginx 状态。
    pub fn server_capability_snapshot(&self) -> Option<serde_json::Value> {
        match &self.server_capability {
            Some(snapshot) => serde_json::to_value(snapshot).ok(),
            None => Some(serde_json::json!({
                "status": "unknown",
                "reason": "生成方案时没有采集到服务器能力快照；不猜测 CPU / 内存 / Docker / Nginx 状态",
            })),
        }
    }
}

impl DeploymentProposal {
    /// 方案是否可以往下走（生成可执行计划）。
    pub fn is_ready(&self) -> bool {
        !self.workflow.nodes.is_empty() && !self.validation.blocks_plan()
    }

    /// 是否可以批准。
    pub fn is_approvable(&self) -> bool {
        self.is_ready()
            && !self.validation.blocks_approval()
            && !self
                .unknowns
                .iter()
                .any(|unknown| unknown.severity != UnknownSeverity::Info)
            && !self.risks.iter().any(|risk| risk.blocks_approval)
    }

    /// 必须由人回答的问题（挡事的那种）。
    pub fn blocking_questions(&self) -> Vec<&Unknown> {
        self.unknowns
            .iter()
            .filter(|unknown| unknown.severity != UnknownSeverity::Info)
            .collect()
    }
}

/// 生成结果。`ready == false` 时 `proposal.workflow.nodes` 必然为空。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProposalOutcome {
    /// 能不能出可执行计划。
    pub ready: bool,
    /// 能不能批准（生产部署恒需人工审批）。
    pub approvable: bool,
    /// 必须问用户的问题。
    pub open_questions: Vec<Unknown>,
    /// 挡住计划的校验项。
    pub blockers: Vec<ProposalViolation>,
    /// 方案本身（永远是完整的，只是未就绪时没有工作流）。
    pub proposal: DeploymentProposal,
}
