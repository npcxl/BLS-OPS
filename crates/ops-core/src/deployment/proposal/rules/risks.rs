use super::*;

// -- 风险 / 审批 / 回滚 -----------------------------------------------------

pub(super) fn risks(
    inputs: &RuleInputs<'_>,
    topology: &TopologyPlan,
    services: &[ProposedService],
    domains: &[ProposedDomain],
) -> Vec<ProposedRisk> {
    let mut out: Vec<ProposedRisk> = Vec::new();
    // 可用性目标由容量评估从问卷里读出来（这里只取事实，不再重复解析问卷）。
    let availability = inputs
        .capacity
        .recommendation
        .evidence
        .iter()
        .find(|evidence| {
            matches!(
                &evidence.source,
                EvidenceSource::UserInput { field } if field == "availability_target"
            )
        })
        .map(|evidence| evidence.detail.clone());

    // 单节点 + 高可用性目标 = 假承诺。
    let high_availability = availability
        .as_deref()
        .map(|value| value.contains("99.9") || value.contains("99.95") || value.contains("99.99"))
        .unwrap_or(false);
    if high_availability {
        out.push(ProposedRisk {
            id: "risk-single-node-ha".to_string(),
            title: "Single node cannot deliver the requested availability".to_string(),
            severity: RiskLevel::High,
            likelihood: 80,
            impact: "主机、网络或磁盘任一环节故障都会导致整站不可用，实际可用性达不到目标值。"
                .to_string(),
            mitigation: "把可用性目标调回单机可承诺的范围，或增加冗余（多机 + 负载均衡）。"
                .to_string(),
            blocks_approval: true,
            evidence: vec![
                Evidence::knowledge(
                    "kb-availability-single-node",
                    knowledge::KNOWLEDGE_VERSION,
                    "单节点无法承诺 99.9% 及以上可用性",
                ),
                Evidence::fact(
                    EvidenceSource::UserInput {
                        field: "availability_target".to_string(),
                    },
                    format!("用户目标可用性 {availability:?}"),
                ),
            ],
        });
    }

    // 生产 + 无 HTTPS。
    if inputs.production_like && inputs.policy.require_https {
        let insecure = domains
            .iter()
            .filter(|domain| domain.ssl_mode == SslMode::None)
            .count();
        if !domains.is_empty() && insecure > 0 {
            out.push(ProposedRisk {
                id: "risk-no-tls".to_string(),
                title: "Production domains without TLS".to_string(),
                severity: RiskLevel::High,
                likelihood: 90,
                impact: "明文流量会暴露会话与凭据，也会被浏览器标记为不安全。".to_string(),
                mitigation: "为每个生产域名启用证书（ACME 自动签发或手动上传）。".to_string(),
                blocks_approval: true,
                evidence: vec![Evidence {
                    class: EvidenceClass::Fact,
                    source: EvidenceSource::Platform {
                        policy: "require_https".to_string(),
                    },
                    detail: format!("安全策略要求 HTTPS，但 {insecure} 个域名是明文"),
                    reference: None,
                }],
            });
        }
        if domains.is_empty() {
            out.push(ProposedRisk {
                id: "risk-no-domain".to_string(),
                title: "No domain bound in production".to_string(),
                severity: RiskLevel::Medium,
                likelihood: 60,
                impact: "没有域名就只能靠 IP 访问，无法启用 HTTPS，也无法做平滑切换。".to_string(),
                mitigation: "先登记域名并绑定到对应服务，再生成方案。".to_string(),
                blocks_approval: false,
                evidence: vec![Evidence::fact(
                    EvidenceSource::UserInput {
                        field: "domain_bindings".to_string(),
                    },
                    "当前没有登记任何域名",
                )],
            });
        }
    }

    // 容量：装不下 / 余量不足。
    if let Some(reason) = &inputs.capacity.insufficient {
        out.push(ProposedRisk {
            id: "risk-capacity".to_string(),
            title: "The server does not have enough resources".to_string(),
            severity: RiskLevel::High,
            likelihood: 100,
            impact: format!("{reason}。部署后会出现 OOM / 磁盘写满 / 调度变慢。"),
            mitigation: "先扩配或清理磁盘，或把部分服务迁到别的机器。".to_string(),
            blocks_approval: true,
            evidence: vec![Evidence::derived("capacity.fits", reason.clone())],
        });
    }
    if inputs.capacity.recommendation.monthly_cost_hint.is_some()
        && inputs
            .capacity
            .recommendation
            .assumptions
            .iter()
            .any(|assumption| assumption.id == "as-fallback-peak")
    {
        out.push(ProposedRisk {
            id: "risk-capacity-guess".to_string(),
            title: "Capacity is estimated from a default, not from real traffic".to_string(),
            severity: RiskLevel::Medium,
            likelihood: 70,
            impact: "规格可能明显偏小或偏大；偏小会直接影响线上稳定性。".to_string(),
            mitigation: "上线前按真实流量复核规格，并设置 CPU / 内存告警。".to_string(),
            blocks_approval: false,
            evidence: vec![Evidence::derived(
                "capacity.fallback",
                "本次容量按默认档估算，缺少真实量级数据",
            )],
        });
    }

    // 缺健康检查。
    let deployable: Vec<&ProposedService> = services
        .iter()
        .filter(|service| service.service_kind != ServiceKind::ExternalManaged)
        .collect();
    let without_health = deployable
        .iter()
        .filter(|service| service.health_check.is_none())
        .count();
    if without_health > 0 {
        out.push(ProposedRisk {
            id: "risk-no-health".to_string(),
            title: "Some services have no health check".to_string(),
            severity: RiskLevel::Medium,
            likelihood: 50,
            impact: "部署动作完成后无法自动判定服务是否真的可用，失败会被当成成功。".to_string(),
            mitigation: "为这些服务补一个健康检查端点或端口探测。".to_string(),
            blocks_approval: inputs.policy.require_health_check,
            evidence: vec![Evidence::derived(
                "rules.health-coverage",
                format!("{without_health} 个服务缺少健康检查目标"),
            )],
        });
    }

    // 知识库冲突未裁定。
    let unresolved: Vec<&KnowledgeConflict> = inputs
        .conflicts
        .iter()
        .filter(|conflict| {
            conflict.resolution == super::super::model::ConflictResolution::Unresolved
        })
        .collect();
    if !unresolved.is_empty() {
        out.push(ProposedRisk {
            id: "risk-knowledge-conflict".to_string(),
            title: "Knowledge base conflict is unresolved".to_string(),
            severity: RiskLevel::High,
            likelihood: 100,
            impact: "两条知识给出相反结论，方案采用的是其中一条 —— 在用户裁定前不该上线。"
                .to_string(),
            mitigation: "在方案里选择一条结论，或补上能裁定的事实（例如探测服务器能力）。"
                .to_string(),
            blocks_approval: true,
            evidence: unresolved
                .iter()
                .map(|conflict| {
                    Evidence::derived(
                        "knowledge.conflict",
                        format!("{}：{}", conflict.topic, conflict.statements.join(" / ")),
                    )
                })
                .collect(),
        });
    }

    // 自建数据库的迁移不可逆。
    let self_hosted_db = inputs.services.iter().any(|service| {
        service.role == crate::deployment::model::ServiceRole::Database
            && service.service_kind != ServiceKind::ExternalManaged
    });
    if self_hosted_db {
        out.push(ProposedRisk {
            id: "risk-db-migration".to_string(),
            title: "Database migration is not automatically reversible".to_string(),
            severity: RiskLevel::High,
            likelihood: 60,
            impact: "迁移一旦执行，回滚服务版本也回不来数据；失败同时可能造成数据损坏。"
                .to_string(),
            mitigation: "迁移前做一次可验证的备份，并把迁移作为独立节点人工审批。".to_string(),
            blocks_approval: true,
            evidence: vec![Evidence::derived(
                "rules.self-hosted-db",
                "存在非外部托管的数据库服务",
            )],
        });
    }

    // 没有回滚计划。
    if !inputs.policy.require_rollback_plan {
        out.push(ProposedRisk {
            id: "risk-no-rollback".to_string(),
            title: "No rollback plan required by policy".to_string(),
            severity: RiskLevel::Medium,
            likelihood: 40,
            impact: "出问题时只能人工逆向操作，恢复时间不可预期。".to_string(),
            mitigation: "开启「要求回滚计划」，方案会自动带上版本回滚节点。".to_string(),
            blocks_approval: false,
            evidence: vec![Evidence {
                class: EvidenceClass::Fact,
                source: EvidenceSource::Platform {
                    policy: "require_rollback_plan".to_string(),
                },
                detail: "安全策略未要求回滚计划".to_string(),
                reference: None,
            }],
        });
    }

    // 拓扑本身不可行。
    if !topology.recommended.feasible {
        out.push(ProposedRisk {
            id: "risk-no-topology".to_string(),
            title: "No deployable topology on this server".to_string(),
            severity: RiskLevel::Critical,
            likelihood: 100,
            impact: "缺少必需组件（如 Docker / Nginx），方案无法落地。".to_string(),
            mitigation: "先在该服务器安装缺失组件，或改用其它部署形态。".to_string(),
            blocks_approval: true,
            evidence: topology
                .recommended
                .blockers
                .iter()
                .map(|blocker| Evidence::derived("rules.topology-blocker", blocker.clone()))
                .collect(),
        });
    }

    out.sort_by(|left, right| {
        right
            .severity
            .cmp(&left.severity)
            .then_with(|| left.id.cmp(&right.id))
    });
    out
}

pub(super) fn approvals(
    inputs: &RuleInputs<'_>,
    workflow: &ProposedWorkflow,
) -> Vec<ProposedApproval> {
    let mut out: Vec<ProposedApproval> = Vec::new();
    for (node_key, risk) in workflow::approval_nodes(&workflow.nodes) {
        out.push(ProposedApproval {
            id: format!("approval-{}", slug(&node_key)),
            node_key: Some(node_key.clone()),
            reason: format!("节点「{node_key}」的风险级别是 {risk:?}，必须人工确认"),
            required_role: "operator".to_string(),
            // 恒为 true：审批不能被"关掉"，只能被人满足。
            required: true,
            evidence: vec![Evidence::derived(
                "rules.approval-by-action",
                "P5.0 规定数据库迁移 / 镜像推送 / 回滚必须审批",
            )],
        });
    }
    if inputs.production_like && inputs.policy.production_requires_approval {
        out.push(ProposedApproval {
            id: "approval-production-deploy".to_string(),
            node_key: None,
            reason: "这是生产类环境的部署，必须有人确认后才能执行。".to_string(),
            required_role: "owner".to_string(),
            required: true,
            evidence: vec![Evidence {
                class: EvidenceClass::Fact,
                source: EvidenceSource::Platform {
                    policy: "production_requires_approval".to_string(),
                },
                detail: "安全策略：生产部署一律人工审批（不可关闭）".to_string(),
                reference: None,
            }],
        });
    }
    out.sort_by(|left, right| left.id.cmp(&right.id));
    out
}

pub(super) fn rollback_strategy(
    inputs: &RuleInputs<'_>,
    workflow: &ProposedWorkflow,
    self_hosted_db: bool,
) -> RollbackStrategy {
    let automatic = workflow
        .nodes
        .iter()
        .any(|node| node.node_key == "restore_release");
    let mut steps: Vec<Statement> = Vec::new();
    let mut restores: Vec<String> = Vec::new();

    if automatic {
        steps.push(Statement::inference(
            "rb-auto",
            "变更类节点失败时自动回到上一个版本：上一版本仍在服务器上，回滚不改数据。",
            vec![Evidence::derived(
                "rules.rollback-node",
                "工作流里存在 restore_release 节点且只有失败边能到它",
            )],
        ));
        restores.push("previous release".to_string());
    } else {
        steps.push(Statement::recommendation(
            "rb-manual",
            "没有配置自动回滚：出问题需要人工重新部署上一个版本。",
            vec![],
        ));
    }

    let has_static = inputs
        .services
        .iter()
        .any(|service| service.service_kind == ServiceKind::StaticNginx);
    if has_static {
        steps.push(Statement::inference(
            "rb-nginx",
            "重新挂载上一个 Nginx 站点目录并回退配置；改动前先备份配置，reload 前先 nginx -t。",
            vec![Evidence::derived(
                "rules.rollback-nginx",
                "存在 Nginx 托管的静态站点",
            )],
        ));
        restores.push("previous nginx config and site root".to_string());
    }

    let has_image = inputs.services.iter().any(|service| {
        matches!(
            service.service_kind,
            ServiceKind::DockerImage | ServiceKind::DockerCompose
        )
    });
    if has_image {
        steps.push(Statement::inference(
            "rb-image",
            "把容器换回上一个镜像 digest 并重新 up；镜像按 digest 固定过才回得去。",
            vec![Evidence::knowledge(
                "kb-registry-image",
                knowledge::KNOWLEDGE_VERSION,
                "镜像按 digest 固定，回滚才有确定落点",
            )],
        ));
        restores.push("previous image digest".to_string());
    }

    let data_rollback = if self_hosted_db {
        Some(
            "数据不能自动回滚：迁移通常不可逆。只能从迁移前的备份恢复，且会丢失备份之后写入的数据。"
                .to_string(),
        )
    } else {
        Some("数据不在本机（外部托管），本方案的部署动作不涉及数据回滚。".to_string())
    };

    RollbackStrategy {
        automatic,
        steps,
        restores,
        data_rollback,
        trigger: if automatic {
            Some("任一变更类节点失败时触发".to_string())
        } else {
            None
        },
    }
}

// -- 校验（规则侧）----------------------------------------------------------

pub(super) fn validate(
    inputs: &RuleInputs<'_>,
    services: &[ProposedService],
    domains: &[ProposedDomain],
    topology: &TopologyPlan,
) -> Vec<ProposalViolation> {
    let mut out: Vec<ProposalViolation> = Vec::new();

    macro_rules! violation {
        ($kind:expr, $severity:expr, $location:expr, $detail:expr) => {{
            let kind: ViolationKind = $kind;
            let location: String = $location;
            out.push(ProposalViolation {
                id: format!(
                    "v-{}-{}",
                    kind.label().to_ascii_lowercase(),
                    slug(&location)
                ),
                kind,
                severity: $severity,
                source: match kind {
                    ViolationKind::Capability => "capability",
                    ViolationKind::Path => "path",
                    ViolationKind::Secret => "secret",
                    ViolationKind::Permission => "permission",
                    ViolationKind::Risk => "risk",
                    ViolationKind::Schema => "schema",
                    ViolationKind::Shell => "shell",
                }
                .to_string(),
                location,
                detail: $detail,
                blocks_plan: kind.blocks_plan(),
                blocks_approval: kind.blocks_approval(),
            });
        }};
    }

    // 1) 拓扑必须能落地。
    if !topology.recommended.feasible {
        for blocker in &topology.recommended.blockers {
            violation!(
                ViolationKind::Capability,
                RiskLevel::Critical,
                topology.recommended.id.clone(),
                blocker.clone()
            );
        }
    }

    // 2) 资源够不够。
    if let Some(reason) = &inputs.capacity.insufficient {
        violation!(
            ViolationKind::Capability,
            RiskLevel::High,
            inputs.server_id.clone(),
            reason.clone()
        );
    }

    // 3) 制品里的阻断项（密钥 / 逃逸路径）。
    if inputs.policy.forbid_secrets_in_artifact {
        for facts in inputs.facts.iter().filter(|facts| facts.artifact_blocked) {
            let name = inputs
                .services
                .iter()
                .find(|service| service.id == facts.service_unit_id)
                .map(|service| service.name.clone())
                .unwrap_or_else(|| facts.service_unit_id.clone());
            violation!(
                ViolationKind::Secret,
                RiskLevel::Critical,
                name.clone(),
                facts
                    .artifact_blocked_reason
                    .clone()
                    .unwrap_or_else(|| "制品里存在阻断项".to_string())
            );
        }
    }

    // 4) 端口是否在策略允许范围内。
    if !inputs.policy.allowed_ports.is_empty() {
        for service in services {
            for port in &service.ports {
                if !inputs.policy.allowed_ports.contains(&port.host_port) {
                    violation!(
                        ViolationKind::Permission,
                        RiskLevel::High,
                        service.name.clone(),
                        format!(
                            "端口 {} 不在安全策略允许的范围内（{:?}）",
                            port.host_port, inputs.policy.allowed_ports
                        )
                    );
                }
            }
        }
    }

    // 5) 路径必须落在环境根目录内（P5.0 已有的围栏，这里再确认一遍）。
    if let Some(environment) = inputs.environment {
        for service in inputs.services {
            if let Some(path) = &service.deploy_path {
                if !path.starts_with(environment.deploy_root.trim_end_matches('/')) {
                    violation!(
                        ViolationKind::Path,
                        RiskLevel::High,
                        service.name.clone(),
                        format!(
                            "服务目录 {path} 不在环境根目录 {} 内",
                            environment.deploy_root
                        )
                    );
                }
            }
        }
    }

    // 6) 生产环境要求 HTTPS。
    if inputs.production_like && inputs.policy.require_https {
        for domain in domains {
            if domain.ssl_mode == SslMode::None {
                violation!(
                    ViolationKind::Risk,
                    RiskLevel::High,
                    domain.domain.clone(),
                    "安全策略要求 HTTPS，但该域名没有配置证书".to_string()
                );
            }
        }
    }

    // 7) 未裁定的知识库冲突：不许静默选一条。
    for conflict in inputs.conflicts.iter().filter(|conflict| {
        conflict.resolution == super::super::model::ConflictResolution::Unresolved
    }) {
        violation!(
            ViolationKind::Risk,
            RiskLevel::High,
            conflict.topic.clone(),
            format!(
                "知识库冲突未裁定（{}）：{}",
                conflict.entries.join(" vs "),
                conflict.statements.join(" / ")
            )
        );
    }

    out.sort_by(|left, right| left.id.cmp(&right.id));
    out
}

// -- 入口 -------------------------------------------------------------------

/// 跑一遍规则引擎。
pub fn plan(inputs: &RuleInputs<'_>) -> RuleOutcome {
    let topology = plan_topologies(inputs);
    let (services, service_unknowns) = proposed_services(inputs);
    let (dependencies, dependency_unknowns) = proposed_dependencies(inputs, &services);
    let domains = proposed_domains(inputs);
    let self_hosted_db = inputs.services.iter().any(|service| {
        service.role == crate::deployment::model::ServiceRole::Database
            && service.service_kind != ServiceKind::ExternalManaged
    });

    let workflow_services: Vec<WorkflowService> = inputs
        .services
        .iter()
        .map(|unit| {
            let artifact = unit
                .artifact_id
                .as_deref()
                .and_then(|id| inputs.artifacts.iter().find(|artifact| artifact.id == id));
            let proposed = services
                .iter()
                .find(|service| service.service_unit_id == unit.id);
            WorkflowService {
                key: workflow::node_key_for(&unit.name),

                name: unit.name.clone(),
                role: format!("{:?}", unit.role).to_ascii_lowercase(),
                disposition: disposition_of(unit, artifact),
                env_keys: proposed
                    .map(|service| service.env_keys.clone())
                    .unwrap_or_default(),
                static_files: unit.service_kind == ServiceKind::StaticNginx,
                container: matches!(
                    unit.service_kind,
                    ServiceKind::DockerImage | ServiceKind::DockerCompose
                ),
                external: unit.service_kind == ServiceKind::ExternalManaged,
                health_target: proposed
                    .and_then(|service| service.health_check.clone())
                    .map(|plan| plan.target),
            }
        })
        .collect();

    let certificate_required = domains.iter().any(|domain| domain.certificate_required);
    let workflow = workflow::build(&WorkflowInputs {
        topology: topology.recommended.kind,
        services: &workflow_services,
        certificate_required,
        self_hosted_database: self_hosted_db,
        require_health_check: inputs.policy.require_health_check,
        require_rollback: inputs.policy.require_rollback_plan,
    });

    let risk_list = risks(inputs, &topology, &services, &domains);
    let approval_list = approvals(inputs, &workflow);
    let rollback = rollback_strategy(inputs, &workflow, self_hosted_db);
    let violations = validate(inputs, &services, &domains, &topology);

    let mut unknowns = service_unknowns;
    unknowns.extend(dependency_unknowns);
    unknowns.sort_by(|left, right| left.id.cmp(&right.id));

    let mut statements = topology.rationale.clone();
    statements.extend(inputs.capacity.statements.clone());
    statements.sort_by(|left, right| left.id.cmp(&right.id));

    RuleOutcome {
        topology,
        services,
        dependencies,
        domains,
        workflow,
        risks: risk_list,
        approvals: approval_list,
        rollback,
        statements,
        unknowns,
        violations,
    }
}

/// 供引擎检查：策略里是否有"未探测但已用上"的能力。
pub fn unverified_capabilities(
    topology: &TopologyPlan,
    conflicts: &[KnowledgeConflict],
) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for evidence in &topology.recommended.evidence {
        if evidence.class == EvidenceClass::Unknown {
            out.insert(evidence.detail.clone());
        }
    }
    for conflict in conflicts {
        if conflict.resolution == super::super::model::ConflictResolution::Unresolved {
            if let Some(capability) = &conflict.capability {
                out.insert(format!("{capability} 未探测，冲突无法裁定"));
            }
        }
    }
    out.into_iter().collect()
}

/// 检查项（三态），与项目识别同一套词汇。
pub fn checks(outcome: &RuleOutcome) -> Vec<super::super::model::ProposalCheck> {
    let mut checks = Vec::new();
    checks.push(super::super::model::ProposalCheck {
        id: "topology".to_string(),
        label: "Deployment topology".to_string(),
        state: if !outcome.topology.recommended.feasible {
            CheckState::Blocked
        } else if outcome.topology.alternatives.is_empty() {
            CheckState::Unknown
        } else {
            CheckState::Ready
        },
        detail: format!(
            "推荐 {}，另有 {} 个备选",
            outcome.topology.recommended.name,
            outcome.topology.alternatives.len()
        ),
    });
    checks.push(super::super::model::ProposalCheck {
        id: "workflow".to_string(),
        label: "Workflow".to_string(),
        state: if outcome.workflow.nodes.is_empty() {
            CheckState::Blocked
        } else {
            CheckState::Ready
        },
        detail: format!(
            "{} 个节点 / {} 条连线",
            outcome.workflow.nodes.len(),
            outcome.workflow.edges.len()
        ),
    });
    checks.push(super::super::model::ProposalCheck {
        id: "health".to_string(),
        label: "Health checks".to_string(),
        state: {
            let deployable = outcome
                .services
                .iter()
                .filter(|service| service.service_kind != ServiceKind::ExternalManaged);
            let with_health = deployable
                .clone()
                .filter(|service| service.health_check.is_some())
                .count();
            let total = deployable.count();
            if total == 0 || with_health == total {
                CheckState::Ready
            } else if with_health == 0 {
                CheckState::Blocked
            } else {
                CheckState::Unknown
            }
        },
        detail: "健康检查覆盖率见风险列表".to_string(),
    });
    checks
}
