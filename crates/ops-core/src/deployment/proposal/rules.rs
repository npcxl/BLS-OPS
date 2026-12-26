//! 确定性规则引擎：**拓扑选择 → 服务/依赖/域名 → 工作流 → 风险 → 审批 → 回滚**。
//!
//! # 为什么 AI 不在这一层
//!
//! 这一层不调用任何模型。方案是"算"出来的：同样输入必然同样输出，
//! 每条结论都能追到知识条目、服务器事实或用户输入。AI（[`super::ai`]）只在
//! 这之后做**可选增强**，且它的输出要过同一套校验。
//!
//! # 服务器事实优先于知识库
//!
//! 知识库说"多服务用 compose"，但服务器没装 Docker —— 那就不能推荐 compose。
//! 这不是"冲突"，而是**事实覆盖偏好**，会被记成一条带证据的说明
//! （[`Statement`]），用户在"为什么不是 compose"里能看到原因。

use std::collections::BTreeSet;

use super::capacity::CapacityEstimate;
use super::knowledge::{self, KnowledgeResult};
use super::model::{
    Evidence, EvidenceClass, EvidenceSource, HealthCheckPlan, KnowledgeConflict, ProposalViolation,
    ProposedApproval, ProposedDependency, ProposedDomain, ProposedRisk, ProposedService,
    ProposedWorkflow, ResourceEstimate, RollbackStrategy, SecurityPolicy, Statement,
    StatementImpact, TopologyKind, TopologyOption, TopologyPlan, Unknown, ViolationKind,
};
use super::workflow::{self, WorkflowInputs, WorkflowService};
use crate::capability_probe::ServerCapabilityProfile;
use crate::deployment::model::{
    ArtifactKind, ArtifactRecord, ArtifactSourceKind, DeploymentEnvironment, DomainBinding,
    PortMapping, PortProtocol, RiskLevel, ServiceKind, ServiceRelation, ServiceRuntime,
    ServiceUnit, SslMode, SslStatus,
};
use crate::project_readiness::CheckState;

/// 制品怎么进服务器。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactDisposition {
    /// 没有制品（或者不需要）。
    None,
    /// 上传单个文件（JAR / 二进制 / Dockerfile 之外的产物）。
    Upload,
    /// 上传压缩包并解压。
    Extract,
    /// 从镜像仓库拉取。
    Pull,
    /// 现场构建镜像（有 Dockerfile）。
    BuildImage,
    /// 服务器上本来就有，不用搬。
    AlreadyOnServer,
}

/// 命令层从 P5.1 识别结果里抽出来的"服务事实"。
///
/// 引擎不直接依赖 `ArtifactInspection`：那样会把"识别"与"规划"耦合起来，
/// 也让单测必须造一份完整的识别结果。这里只要几个数。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ServiceFacts {
    pub service_unit_id: String,
    /// 识别出来的端口（宿主机 ↔ 容器）。
    pub ports: Vec<PortMapping>,
    /// 健康检查目标（`/healthz` 或 `127.0.0.1:3000`）。
    pub health_target: Option<String>,
    /// 环境变量名。
    pub env_keys: Vec<String>,
    /// 制品里是否有阻断项（密钥 / 逃逸路径等）。
    pub artifact_blocked: bool,
    /// 阻断原因（给人看）。
    pub artifact_blocked_reason: Option<String>,
}

/// 规则引擎输入。
pub struct RuleInputs<'a> {
    pub application_id: String,
    pub environment: Option<&'a DeploymentEnvironment>,
    pub server_id: String,
    pub services: &'a [ServiceUnit],
    pub relations: &'a [ServiceRelation],
    pub artifacts: &'a [ArtifactRecord],
    pub domains: &'a [DomainBinding],
    pub facts: &'a [ServiceFacts],
    pub capability: Option<&'a ServerCapabilityProfile>,
    pub capacity: &'a CapacityEstimate,
    pub knowledge: &'a KnowledgeResult,
    pub policy: &'a SecurityPolicy,
    pub production_like: bool,
    /// 知识库冲突（已尽量用事实/策略裁定）。
    pub conflicts: &'a [KnowledgeConflict],
}

/// 规则引擎输出。
pub struct RuleOutcome {
    pub topology: TopologyPlan,
    pub services: Vec<ProposedService>,
    pub dependencies: Vec<ProposedDependency>,
    pub domains: Vec<ProposedDomain>,
    pub workflow: ProposedWorkflow,
    pub risks: Vec<ProposedRisk>,
    pub approvals: Vec<ProposedApproval>,
    pub rollback: RollbackStrategy,
    pub statements: Vec<Statement>,
    pub unknowns: Vec<Unknown>,
    pub violations: Vec<ProposalViolation>,
}

// -- 能力事实 ---------------------------------------------------------------

/// 读一个能力字段。`None` = **未探测**（既不是"有"也不是"没有"）。
fn capability(profile: Option<&ServerCapabilityProfile>, field: &str) -> Option<bool> {
    knowledge::capability_value(profile?, field)
}

fn capability_evidence(profile: Option<&ServerCapabilityProfile>, field: &str) -> Evidence {
    let value = capability(profile, field);
    let (class, detail) = match value {
        Some(true) => (EvidenceClass::Fact, format!("{field} 已安装")),
        Some(false) => (EvidenceClass::Fact, format!("{field} 未安装")),
        None => (
            EvidenceClass::Unknown,
            format!("{field} 未探测（既没确认有，也没确认没有）"),
        ),
    };
    Evidence {
        class,
        source: EvidenceSource::ServerFact {
            field: field.to_string(),
        },
        detail,
        reference: Some(field.to_string()),
    }
}

// -- 拓扑 -------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Family {
    static_files: usize,
    process: usize,
    container: usize,
    external: usize,
}

impl Family {
    fn deployable(self) -> usize {
        self.static_files + self.process + self.container
    }
}

fn family_of(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::StaticNginx => "static",
        ServiceKind::SystemdUnit
        | ServiceKind::JavaJar
        | ServiceKind::NodeProcess
        | ServiceKind::PythonVenv
        | ServiceKind::NativeBinary => "process",
        ServiceKind::DockerImage | ServiceKind::DockerCompose => "container",
        ServiceKind::ExternalManaged => "external",
    }
}

fn family_stats(services: &[ServiceUnit]) -> Family {
    let mut family = Family::default();
    for service in services {
        match family_of(service.service_kind) {
            "static" => family.static_files += 1,
            "process" => family.process += 1,
            "container" => family.container += 1,
            _ => family.external += 1,
        }
    }
    family
}

struct Draft {
    kind: TopologyKind,
    service_names: Vec<String>,
    covers_all: bool,
    blockers: Vec<String>,
    pros: Vec<String>,
    cons: Vec<String>,
    evidence: Vec<Evidence>,
    unverified: usize,
}

fn draft_for(
    kind: TopologyKind,
    names: Vec<String>,
    family: Family,
    capability_profile: Option<&ServerCapabilityProfile>,
    _knowledge: &KnowledgeResult,
) -> Draft {
    let mut draft = Draft {
        kind,
        service_names: names,
        covers_all: false,
        blockers: Vec::new(),
        pros: Vec::new(),
        cons: Vec::new(),
        evidence: Vec::new(),
        unverified: 0,
    };

    // 需要哪些能力：`Some(false)` 一票否决；`None` 只记账（未探测）。
    let mut required: Vec<&str> = Vec::new();
    match kind {
        TopologyKind::StaticNginx => required.push("deployment.nginx"),
        TopologyKind::SystemdProcesses => required.push("deployment.systemd"),
        TopologyKind::DockerCompose => {
            required.push("deployment.docker");
            required.push("deployment.docker_compose");
        }
        TopologyKind::DockerImages => required.push("deployment.docker"),
        TopologyKind::HybridGateway => {
            required.push("deployment.nginx");
            if family.container > 0 {
                required.push("deployment.docker");
            }
            if family.process > 0 {
                required.push("deployment.systemd");
            }
        }
    }
    for field in required {
        let evidence = capability_evidence(capability_profile, field);
        match capability(capability_profile, field) {
            Some(false) => draft
                .blockers
                .push(format!("服务器上没有 {field}（实时事实）")),
            None => {
                draft.unverified += 1;
                draft.cons.push(format!("{field} 未探测：部署前必须确认"));
            }
            Some(true) => draft.pros.push(format!("{field} 已安装")),
        }
        draft.evidence.push(evidence);
    }

    draft.covers_all = draft.service_names.len() == family.deployable() && family.deployable() > 0;
    draft
}

/// 选出推荐拓扑与备选拓扑。
fn plan_topologies(inputs: &RuleInputs<'_>) -> TopologyPlan {
    let family = family_stats(inputs.services);
    let mut drafts: Vec<Draft> = Vec::new();

    let names_of = |filter: fn(&ServiceUnit) -> bool| -> Vec<String> {
        let mut names: Vec<String> = inputs
            .services
            .iter()
            .filter(|service| filter(service))
            .map(|service| service.name.clone())
            .collect();
        names.sort();
        names
    };

    let static_names = names_of(|service| family_of(service.service_kind) == "static");
    let process_names = names_of(|service| family_of(service.service_kind) == "process");
    let container_names = names_of(|service| family_of(service.service_kind) == "container");
    let all_names = names_of(|service| family_of(service.service_kind) != "external");

    if !static_names.is_empty() {
        drafts.push(draft_for(
            TopologyKind::StaticNginx,
            static_names,
            family,
            inputs.capability,
            inputs.knowledge,
        ));
    }
    if !process_names.is_empty() {
        drafts.push(draft_for(
            TopologyKind::SystemdProcesses,
            process_names,
            family,
            inputs.capability,
            inputs.knowledge,
        ));
    }
    if !container_names.is_empty() {
        drafts.push(draft_for(
            TopologyKind::DockerCompose,
            container_names.clone(),
            family,
            inputs.capability,
            inputs.knowledge,
        ));
        // 单容器形态与服务逐个领容器两种都给出，让用户看到取舍。
        if container_names.len() == 1 {
            drafts.push(draft_for(
                TopologyKind::DockerImages,
                container_names.clone(),
                family,
                inputs.capability,
                inputs.knowledge,
            ));
        }
    }
    if family.deployable() > 1
        && (family.static_files > 0 || family.process > 0)
        && family.container > 0
    {
        drafts.push(draft_for(
            TopologyKind::HybridGateway,
            all_names.clone(),
            family,
            inputs.capability,
            inputs.knowledge,
        ));
    }
    if drafts.is_empty() {
        // 没有任何可部署服务（全外部托管）：给一个"网关优先"的空壳，
        // 让用户至少能看到"这件事本工具不做"。
        drafts.push(draft_for(
            TopologyKind::StaticNginx,
            Vec::new(),
            family,
            inputs.capability,
            inputs.knowledge,
        ));
    }

    let score = |draft: &Draft| -> i32 {
        let kb_weight = inputs
            .knowledge
            .preferred
            .iter()
            .filter(|(kind, _, _)| *kind == draft.kind)
            .map(|(_, weight, _)| i32::from(*weight))
            .max()
            .unwrap_or(0);
        let avoided = inputs
            .knowledge
            .avoided
            .iter()
            .any(|(kind, _)| *kind == draft.kind);
        let mut score = kb_weight * 2;
        if draft.covers_all {
            score += 40;
        }
        score += (6 - i32::from(draft.kind.complexity())) * 4;
        if avoided {
            score -= 60;
        }
        score -= (draft.unverified as i32) * 5;
        if !draft.blockers.is_empty() {
            score -= 1000;
        }
        score
    };

    drafts.sort_by(|left, right| {
        let left_ok = left.blockers.is_empty();
        let right_ok = right.blockers.is_empty();
        right_ok
            .cmp(&left_ok)
            .then_with(|| score(right).cmp(&score(left)))
            .then_with(|| left.kind.cmp(&right.kind))
    });

    let mut options: Vec<TopologyOption> = drafts
        .into_iter()
        .map(|draft| {
            let mut cons = draft.cons.clone();
            for (kind, reason) in &inputs.knowledge.avoided {
                if *kind == draft.kind {
                    cons.push(format!("知识库不推荐该形态：{reason}"));
                }
            }
            if !draft.covers_all && !draft.service_names.is_empty() {
                cons.push("只能覆盖一部分服务，其余服务需要另一种形态".to_string());
            }
            TopologyOption {
                id: format!("topology-{}", slug(draft.kind.label())),
                kind: draft.kind,
                name: draft.kind.label().to_string(),
                description: describe(draft.kind),
                pros: dedup_sorted(draft.pros),
                cons: dedup_sorted(cons),
                complexity: draft.kind.complexity(),
                monthly_cost_hint: inputs.capacity.recommendation.monthly_cost_hint,
                feasible: draft.blockers.is_empty(),
                blockers: dedup_sorted(draft.blockers),
                service_names: draft.service_names,
                evidence: draft.evidence,
            }
        })
        .collect();
    if options.is_empty() {
        // 理论上到不了这里（上面兜过底），但绝不给一个空结构。
        options.push(TopologyOption {
            id: "topology-static".to_string(),
            kind: TopologyKind::StaticNginx,
            name: TopologyKind::StaticNginx.label().to_string(),
            description: describe(TopologyKind::StaticNginx),
            pros: Vec::new(),
            cons: vec!["没有识别到可部署服务".to_string()],
            complexity: 1,
            monthly_cost_hint: None,
            feasible: false,
            blockers: vec!["没有可部署的服务".to_string()],
            service_names: Vec::new(),
            evidence: Vec::new(),
        });
    }

    let recommended = options.remove(0);
    let mut rationale: Vec<Statement> = Vec::new();
    let mut evidence = vec![Evidence::derived(
        "rules.topology-score",
        format!(
            "在 {} 种形态里按知识库权重、覆盖度与复杂度打分，{} 得分最高",
            options.len() + 1,
            recommended.kind.label()
        ),
    )];
    evidence.extend(recommended.evidence.clone());
    rationale.push(Statement::inference(
        "topo-recommended",
        format!("推荐 {}：{}", recommended.name, recommended.description),
        evidence,
    ));

    // 知识库偏好与事实冲突时，必须说清为什么没听知识库的。
    let preferred_not_chosen: Vec<&(TopologyKind, u8, &'static str)> = inputs
        .knowledge
        .preferred
        .iter()
        .filter(|(kind, _, _)| *kind != recommended.kind)
        .collect();
    for (kind, weight, reason) in preferred_not_chosen {
        let blocked: Vec<String> = options
            .iter()
            .find(|option| option.kind == *kind)
            .map(|option| option.blockers.clone())
            .unwrap_or_default();
        if !blocked.is_empty() {
            rationale.push(Statement::inference(
                "topo-fact-overrides-knowledge",
                format!(
                    "知识库倾向「{}」（权重 {weight}），但服务器实时事实不允许，因此未采用。",
                    kind.label()
                ),
                vec![
                    Evidence::knowledge(
                        "kb-topology",
                        knowledge::KNOWLEDGE_VERSION,
                        format!("知识库理由：{reason}"),
                    ),
                    Evidence::derived("rules.fact-wins", blocked.join("；")),
                ],
            ));
        }
    }
    if !recommended.feasible {
        rationale.push(
            Statement::inference(
                "topo-no-feasible",
                "没有任何形态能在当前服务器上落地：先补上缺失的能力（或换一台机器）。",
                recommended.evidence.clone(),
            )
            .with_impact(StatementImpact::Blocking),
        );
    }

    TopologyPlan {
        recommended,
        alternatives: options,
        rationale,
    }
}

fn describe(kind: TopologyKind) -> String {
    match kind {
        TopologyKind::StaticNginx => "静态产物直接由 Nginx 托管，没有常驻应用进程".to_string(),
        TopologyKind::SystemdProcesses => {
            "每个服务一个 systemd 单元；重启、开机自启与日志交给 init 系统".to_string()
        }
        TopologyKind::DockerCompose => {
            "整组服务交给一个 compose 项目，网络与启动顺序由 compose 表达".to_string()
        }
        TopologyKind::DockerImages => "每个服务一个独立容器，逐个管理".to_string(),
        TopologyKind::HybridGateway => {
            "静态走 Nginx、进程走 systemd、容器走 Docker，网关统一在前".to_string()
        }
    }
}

fn dedup_sorted(values: Vec<String>) -> Vec<String> {
    let set: BTreeSet<String> = values.into_iter().collect();
    set.into_iter().collect()
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

// -- 服务 / 依赖 / 域名 -----------------------------------------------------

fn disposition_of(unit: &ServiceUnit, artifact: Option<&ArtifactRecord>) -> ArtifactDisposition {
    if unit.service_kind == ServiceKind::ExternalManaged {
        return ArtifactDisposition::None;
    }
    let Some(artifact) = artifact else {
        // 没有制品但运行方式用的是服务器上已有的东西（systemd 单元、已有目录）。
        return match unit.runtime {
            ServiceRuntime::SystemdUnit { .. } | ServiceRuntime::External { .. } => {
                ArtifactDisposition::None
            }
            _ => ArtifactDisposition::None,
        };
    };
    match artifact.source_kind {
        ArtifactSourceKind::ServerExistingDir => ArtifactDisposition::AlreadyOnServer,
        ArtifactSourceKind::DockerRegistry => ArtifactDisposition::Pull,
        ArtifactSourceKind::GitRef => ArtifactDisposition::BuildImage,
        ArtifactSourceKind::LocalPath => match artifact.kind {
            ArtifactKind::Zip | ArtifactKind::Tar | ArtifactKind::TarGz => {
                ArtifactDisposition::Extract
            }
            ArtifactKind::Dockerfile | ArtifactKind::ComposeFile => ArtifactDisposition::BuildImage,
            _ => ArtifactDisposition::Upload,
        },
    }
}

fn health_plan(target: &str, evidence: Vec<Evidence>, policy: &SecurityPolicy) -> HealthCheckPlan {
    HealthCheckPlan {
        kind: if target.starts_with('/') {
            "http".to_string()
        } else if target.is_empty() {
            "none".to_string()
        } else {
            "tcp".to_string()
        },
        target: target.to_string(),
        interval_seconds: 30,
        timeout_seconds: 5,
        failure_threshold: 3,
        evidence: {
            let mut evidence = evidence;
            if policy.require_health_check {
                evidence.push(Evidence {
                    class: EvidenceClass::Fact,
                    source: EvidenceSource::Platform {
                        policy: "require_health_check".to_string(),
                    },
                    detail: "安全策略：所有服务必须有健康检查".to_string(),
                    reference: None,
                });
            }
            evidence
        },
    }
}

fn default_health_target(
    unit: &ServiceUnit,
    facts: Option<&ServiceFacts>,
    knowledge: &KnowledgeResult,
) -> Option<(String, Vec<Evidence>)> {
    if let Some(target) = facts.and_then(|facts| facts.health_target.clone()) {
        if !target.trim().is_empty() {
            return Some((
                target,
                vec![Evidence::fact(
                    EvidenceSource::ArtifactFact {
                        path: "inspection.health".to_string(),
                    },
                    "来自制品识别结果",
                )],
            ));
        }
    }
    // 静态站点与 Nginx 托管：首页就是健康检查。
    if unit.service_kind == ServiceKind::StaticNginx {
        return Some((
            "/".to_string(),
            vec![Evidence::knowledge(
                "kb-static-frontend",
                knowledge::KNOWLEDGE_VERSION,
                "静态站点的健康检查就是首页可取",
            )],
        ));
    }
    // 知识库按服务类型给的默认路径。
    let key = match unit.service_kind {
        ServiceKind::JavaJar => "health.api",
        ServiceKind::NodeProcess | ServiceKind::PythonVenv => "health.api",
        _ => return None,
    };
    knowledge
        .health_paths
        .iter()
        .find(|(topic, _)| *topic == key)
        .map(|(_, path)| {
            (
                (*path).to_string(),
                vec![Evidence::knowledge(
                    "kb-health-default",
                    knowledge::KNOWLEDGE_VERSION,
                    format!("知识库按服务类型给出默认健康检查路径 {path}"),
                )],
            )
        })
}

/// 服务端口：优先用识别结果，其次用运行方式里声明的端口。
fn ports_of(unit: &ServiceUnit, facts: Option<&ServiceFacts>) -> (Vec<PortMapping>, Vec<Evidence>) {
    if let Some(facts) = facts {
        if !facts.ports.is_empty() {
            return (
                facts.ports.clone(),
                vec![Evidence::fact(
                    EvidenceSource::ArtifactFact {
                        path: "inspection.ports".to_string(),
                    },
                    "端口来自制品识别结果",
                )],
            );
        }
    }
    match &unit.runtime {
        ServiceRuntime::DockerImage { ports, .. } if !ports.is_empty() => (
            ports.clone(),
            vec![Evidence::fact(
                EvidenceSource::ServerFact {
                    field: "service_units.runtime.ports".to_string(),
                },
                "端口在服务定义里显式声明",
            )],
        ),
        ServiceRuntime::StaticNginx { .. } => (
            vec![PortMapping {
                host_port: 80,
                container_port: 80,
                protocol: PortProtocol::Tcp,
            }],
            vec![Evidence::knowledge(
                "kb-static-frontend",
                knowledge::KNOWLEDGE_VERSION,
                "静态站点对外是 80/443，由 Nginx 统一监听",
            )],
        ),
        _ => (Vec::new(), Vec::new()),
    }
}

fn proposed_services(inputs: &RuleInputs<'_>) -> (Vec<ProposedService>, Vec<Unknown>) {
    let mut unknowns: Vec<Unknown> = Vec::new();
    let count = inputs.services.len().max(1) as f64;
    let total = &inputs.capacity.recommendation;
    let mut out: Vec<ProposedService> = Vec::new();

    for unit in inputs.services {
        let artifact = unit
            .artifact_id
            .as_deref()
            .and_then(|id| inputs.artifacts.iter().find(|artifact| artifact.id == id));
        let facts = inputs
            .facts
            .iter()
            .find(|facts| facts.service_unit_id == unit.id);
        let (ports, mut evidence) = ports_of(unit, facts);
        evidence.extend(
            artifact
                .map(|artifact| {
                    vec![Evidence::fact(
                        EvidenceSource::ArtifactFact {
                            path: artifact.source_ref.clone(),
                        },
                        format!("制品 {:?}（{:?}）", artifact.kind, artifact.source_kind),
                    )]
                })
                .unwrap_or_default(),
        );

        let external = unit.service_kind == ServiceKind::ExternalManaged;
        let estimate = if external {
            ResourceEstimate {
                cpu_cores: 0.0,
                memory_mb: 0,
                disk_mb: 0,
                basis: EvidenceClass::Fact,
                evidence: vec![Evidence::fact(
                    EvidenceSource::Platform {
                        policy: "external_managed".to_string(),
                    },
                    "外部托管组件不由本工具部署，不占本机资源",
                )],
            }
        } else {
            ResourceEstimate {
                // 总量按服务数均分：这是**推荐值**，不是事实。
                cpu_cores: (total.vcpu / count * 2.0).round() / 2.0,
                memory_mb: (total.memory_mb as f64 / count).round() as i64,
                disk_mb: (total.disk_gb * 1024.0 / count).round() as i64,
                basis: EvidenceClass::Inference,
                evidence: vec![Evidence::derived(
                    "rules.resource-split",
                    "按服务数均分整机容量建议（总量见容量评估）",
                )],
            }
        };

        let health_check = if external {
            // 外部组件的健康检查是"连得上"，但目标端口未知时不臆造。
            None
        } else {
            default_health_target(unit, facts, inputs.knowledge).map(|(target, target_evidence)| {
                health_plan(&target, target_evidence, inputs.policy)
            })
        };
        if !external && health_check.is_none() && inputs.policy.require_health_check {
            unknowns.push(
                Unknown::approval(
                    &format!("q-health-{}", slug(&unit.name)),
                    format!("服务「{}」的健康检查目标是什么？", unit.name),
                    "安全策略要求所有服务可被健康检查；没有它，部署成功与否只能靠人工看。",
                )
                .suggest("如果是 HTTP 服务，建议暴露 /healthz"),
            );
        }
        if !external && ports.is_empty() {
            unknowns.push(Unknown::info(
                &format!("q-port-{}", slug(&unit.name)),
                format!("服务「{}」监听哪个端口？", unit.name),
                "端口没定就无法生成网关与健康检查配置。",
            ));
        }

        let env_keys = facts
            .map(|facts| facts.env_keys.clone())
            .unwrap_or_default();

        out.push(ProposedService {
            service_unit_id: unit.id.clone(),
            name: unit.name.clone(),
            role: unit.role,
            service_kind: unit.service_kind,
            runtime: unit.runtime.clone(),
            artifact_id: unit.artifact_id.clone(),
            artifact_kind: artifact.map(|artifact| artifact.kind),
            deploy_path: unit.deploy_path.clone(),
            ports,
            health_check,
            env_keys,
            resource_estimate: estimate,
            evidence,
        });
    }
    out.sort_by(|left, right| left.name.cmp(&right.name));
    unknowns.sort_by(|left, right| left.id.cmp(&right.id));
    (out, unknowns)
}

fn proposed_dependencies(
    inputs: &RuleInputs<'_>,
    services: &[ProposedService],
) -> (Vec<ProposedDependency>, Vec<Unknown>) {
    let mut out: Vec<ProposedDependency> = Vec::new();
    let name_of = |id: &str| -> Option<String> {
        inputs
            .services
            .iter()
            .find(|service| service.id == id)
            .map(|service| service.name.clone())
    };
    for relation in inputs.relations {
        let (Some(from), Some(to)) = (
            name_of(&relation.from_service_id),
            name_of(&relation.to_service_id),
        ) else {
            continue;
        };
        out.push(ProposedDependency {
            id: format!("dep-{}-{}", slug(&from), slug(&to)),
            from_service: from,
            to_service: to,
            relation_kind: relation.relation_kind,
            required: relation.required,
            failure_policy: relation.failure_policy,
            evidence: vec![Evidence::fact(
                EvidenceSource::UserInput {
                    field: "service_relations".to_string(),
                },
                "依赖关系由用户在服务定义里声明",
            )],
        });
    }
    out.sort_by(|left, right| left.id.cmp(&right.id));

    let mut unknowns: Vec<Unknown> = Vec::new();
    let external: Vec<&ProposedService> = services
        .iter()
        .filter(|service| service.service_kind == ServiceKind::ExternalManaged)
        .collect();
    for service in external {
        let declared = out
            .iter()
            .any(|dependency| dependency.to_service == service.name);
        if !declared {
            unknowns.push(Unknown::info(
                &format!("q-dep-{}", slug(&service.name)),
                format!("外部组件「{}」没有被任何服务声明为依赖。", service.name),
                "不声明依赖，部署顺序与故障策略就只能靠猜；声明后才能在依赖不可用时按策略处理。",
            ));
        }
    }
    (out, unknowns)
}

fn proposed_domains(inputs: &RuleInputs<'_>) -> Vec<ProposedDomain> {
    let mut out: Vec<ProposedDomain> = Vec::new();
    for binding in inputs.domains {
        let service_name = binding.service_unit_id.as_deref().and_then(|id| {
            inputs
                .services
                .iter()
                .find(|service| service.id == id)
                .map(|service| service.name.clone())
        });
        out.push(ProposedDomain {
            domain: binding.domain.clone(),
            service_name,
            listen_port: binding.listen_port,
            path_prefix: binding.path_prefix.clone(),
            ssl_mode: binding.ssl_mode,
            certificate_required: binding.ssl_mode == SslMode::Acme
                && binding.ssl_status != SslStatus::Issued,
            evidence: vec![Evidence::fact(
                EvidenceSource::UserInput {
                    field: "domain_bindings".to_string(),
                },
                format!("域名绑定：{}:{}", binding.domain, binding.listen_port),
            )],
        });
    }
    out.sort_by(|left, right| left.domain.cmp(&right.domain));
    out
}

mod risks;
pub use risks::*;
