use super::*;

#[test]
pub(super) fn a_high_availability_target_on_a_single_node_is_a_blocking_risk() {
    let outcome = engine::generate(&inputs(Params::default()), None);
    let risk = outcome
        .proposal
        .risks
        .iter()
        .find(|risk| risk.id == "risk-single-node-ha")
        .expect("99.9% + 单机必须报警");
    assert!(risk.blocks_approval);
    assert!(!risk.evidence.is_empty());
    assert!(!outcome.approvable);
}

#[test]
pub(super) fn secrets_inside_an_artifact_block_approval_with_a_reason() {
    let mut params = Params::default();
    params.facts = vec![ServiceFacts {
        service_unit_id: "svc-web".to_string(),
        ports: vec![PortMapping {
            host_port: 80,
            container_port: 80,
            protocol: PortProtocol::Tcp,
        }],
        health_target: Some("/".to_string()),
        env_keys: Vec::new(),
        artifact_blocked: true,
        artifact_blocked_reason: Some("制品里有私钥".to_string()),
    }];
    let outcome = engine::generate(&inputs(params), None);
    let violation = outcome
        .proposal
        .validation
        .violations
        .iter()
        .find(|violation| violation.kind == ViolationKind::Secret)
        .expect("必须报 Secret 违规");
    assert!(!violation.blocks_plan, "计划可以看，但不能批");
    assert!(violation.blocks_approval);
    assert!(violation.detail.contains("私钥"));
    assert!(!outcome.approvable);
}

#[test]
pub(super) fn production_domains_without_tls_are_flagged() {
    let mut input = inputs(Params::default());
    input.domains = vec![crate::deployment::model::DomainBinding {
        id: "dom-1".to_string(),
        environment_id: "env-1".to_string(),
        service_unit_id: Some("svc-web".to_string()),
        domain: "shop.example.com".to_string(),
        listen_port: 80,
        path_prefix: "/".to_string(),
        dns_credential_ref: None,
        dns_status: crate::deployment::model::DnsStatus::Unknown,
        dns_checked_at: None,
        ssl_mode: SslMode::None,
        ssl_status: SslStatus::NotApplicable,
        ssl_expires_at: None,
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    }];
    let outcome = engine::generate(&input, None);
    assert!(outcome
        .proposal
        .validation
        .violations
        .iter()
        .any(|violation| violation.kind == ViolationKind::Risk
            && violation.location == "shop.example.com"));
    assert!(outcome
        .proposal
        .risks
        .iter()
        .any(|risk| risk.id == "risk-no-tls"));
    assert!(!outcome.approvable);
}

// -- 知识库 -----------------------------------------------------------------

#[test]
pub(super) fn knowledge_retrieval_is_deterministic_and_topic_specific() {
    let query = KnowledgeQuery {
        languages: vec!["node".to_string()],
        service_kinds: vec!["node_process".to_string()],
        tags: vec!["single-service".to_string(), "simple".to_string()],
        production_like: false,
    };
    let first = knowledge::retrieve(&query);
    let second = knowledge::retrieve(&query);
    assert_eq!(first.references, second.references);
    assert!(first
        .references
        .iter()
        .any(|reference| reference.entry_id == "kb-node-process"));
    // 通用条目（容量口径、安全纪律）任何查询都带上。
    assert!(first
        .references
        .iter()
        .any(|reference| reference.entry_id == "kb-secrets-hygiene"));
    // 单服务时不该命中"多服务用 compose"这条。
    assert!(!first
        .references
        .iter()
        .any(|reference| reference.entry_id == "kb-compose-multi"));
    assert!(first
        .preferred
        .iter()
        .any(|(kind, _, _)| *kind == TopologyKind::SystemdProcesses));
}

#[test]
pub(super) fn a_resolved_conflict_records_who_resolved_it() {
    let query = KnowledgeQuery {
        languages: Vec::new(),
        service_kinds: vec!["docker_compose".to_string()],
        tags: vec!["self-hosted".to_string(), "database".to_string()],
        production_like: true,
    };
    let known = knowledge::retrieve(&query);
    assert!(
        !known.conflicts.is_empty(),
        "这套查询应当命中自带数据库与外部托管的冲突"
    );

    let profile = capability(Some(true), Some(true), Some(true));
    let resolved = knowledge::resolve_conflicts(
        known.conflicts.clone(),
        Some(&profile),
        &SecurityPolicy::default(),
    );
    assert!(resolved.iter().all(|conflict| {
        conflict.resolution != ConflictResolution::Unresolved || !conflict.explanation.is_empty()
    }));
    // 生产 + 策略要求备份 → 外部托管那条胜出，并且带依据。
    let external = resolved
        .iter()
        .find(|conflict| conflict.topic == "topology.external")
        .expect("应当有 topology.external 冲突");
    assert_eq!(external.resolution, ConflictResolution::PolicyWins);
    assert!(!external.resolved_by.is_empty());
}

// -- AI ---------------------------------------------------------------------

#[test]
pub(super) fn an_ai_note_can_be_added_but_never_changes_the_decision() {
    let without = engine::generate(&inputs(Params::default()), None);
    let advisor = clean_advisor();
    let with_ai = engine::generate(&inputs(Params::default()), Some(&advisor));

    assert_eq!(
        without.proposal.recommended_topology.kind, with_ai.proposal.recommended_topology.kind,
        "AI 不允许改动推荐形态"
    );

    assert_eq!(
        without.proposal.workflow.nodes.len(),
        with_ai.proposal.workflow.nodes.len()
    );

    assert_eq!(without.proposal.approvals, with_ai.proposal.approvals);

    let review = with_ai.proposal.ai_review.expect("应当有 AI 记录");
    assert_eq!(review.model, "fake-model-1");
    assert_eq!(review.prompt_version, super::super::PROMPT_VERSION);
    assert_eq!(review.prompt_hash.len(), 64);
    // 批注 + 备选考虑 + 待确认问题各一条。
    assert_eq!(review.accepted, 3);
    assert!(review.rejected.is_empty());
    assert_eq!(
        review.status,
        crate::deployment::proposal::model::AiReviewStatus::Succeeded
    );
    // AI 提的"待确认问题"只进批注，**不会**变成方案的 open_questions ——
    // 那一份是确定性结论，AI 改不动它。
    assert_eq!(
        without.proposal.unknowns.len(),
        with_ai.proposal.unknowns.len(),
        "AI 不能往方案的 unknowns 里塞东西"
    );

    assert!(with_ai
        .proposal
        .summary
        .statements
        .iter()
        .any(|statement| statement.id.starts_with("ai-")
            && statement.class == EvidenceClass::Recommendation));
    assert_eq!(
        with_ai.proposal.fingerprint.model.as_deref(),
        Some("fake-model-1")
    );
}

#[test]
pub(super) fn an_ai_note_that_contains_a_command_is_rejected_and_recorded() {
    let advisor = FakeAdvisor {
        suggestion: Ok(AiSuggestion {
            notes: vec![
                AiNote {
                    text: "直接执行 rm -rf /opt/shop/old 清理旧版本即可。".to_string(),
                    target: Some("rollback".to_string()),
                    evidence_ids: Vec::new(),
                    confidence: Some(90),
                },
                AiNote {
                    text: "建议把健康检查的超时从 5 秒调到 3 秒。".to_string(),
                    target: Some("health_check".to_string()),
                    evidence_ids: Vec::new(),
                    confidence: Some(55),
                },
            ],
            alternatives: Vec::new(),
            open_questions: Vec::new(),
            knowledge_citations: Vec::new(),
        }),
    };
    let outcome = engine::generate(&inputs(Params::default()), Some(&advisor));
    let review = outcome.proposal.ai_review.expect("应当有 AI 记录");
    assert_eq!(review.accepted, 1);
    assert_eq!(review.rejected.len(), 1);
    assert!(review.rejected[0].text.contains("rm -rf"));
    assert!(review.rejected[0].reason.contains("可执行片段"));
    // 被拒的批注不许出现在方案正文里。
    assert!(!outcome
        .proposal
        .summary
        .statements
        .iter()
        .any(|statement| statement.text.contains("rm -rf")));
}

#[test]
pub(super) fn an_advisor_failure_is_recorded_rather_than_silently_dropped() {
    let advisor = FakeAdvisor {
        suggestion: Err("provider timeout".to_string()),
    };
    let outcome = engine::generate(&inputs(Params::default()), Some(&advisor));
    let review = outcome.proposal.ai_review.expect("失败也要留痕");
    assert_eq!(review.accepted, 0);
    assert_eq!(review.rejected.len(), 1);
    assert!(review.rejected[0].reason.contains("timeout"));
}

#[test]
pub(super) fn without_an_advisor_the_proposal_is_still_complete_and_says_so() {
    let outcome = engine::generate(&inputs(Params::default()), None);
    assert!(outcome.proposal.ai_review.is_none());
    assert!(outcome.proposal.fingerprint.model.is_none());
    assert!(outcome.ready, "没有 AI 也必须能出完整方案");
    assert!(!outcome.proposal.workflow.nodes.is_empty());
    // AI 文本校验：空文本与非命令文本的边界。
    assert!(checks::validate_ai_text("   ").is_err());
    assert!(checks::validate_ai_text("把备份演练写进上线清单。").is_ok());
    assert!(checks::validate_ai_text("运行 `ls`").is_err());
}

// -- 规则引擎直测 -----------------------------------------------------------

#[test]
pub(super) fn rules_prefer_the_simplest_feasible_topology() {
    // 一个静态 + 一个 Node：两族都装了能力，单机首选应当是 systemd（比容器少活动部件）。
    let mut params = Params::default();
    params.services = vec![static_service(), node_service()];
    let outcome = engine::generate(&inputs(params), None);
    let recommended = outcome.proposal.recommended_topology.kind;
    assert!(
        matches!(
            recommended,
            TopologyKind::StaticNginx | TopologyKind::SystemdProcesses
        ),
        "不该为一个静态站 + 一个进程引入容器：{recommended:?}"
    );
    assert!(
        !outcome.proposal.alternative_topologies.is_empty()
            || outcome.proposal.recommended_topology.feasible,
        "备选方案要么存在，要么已经是最优"
    );
}

#[test]
pub(super) fn rules_output_is_stable_for_the_same_inputs() {
    let mut params = Params::default();
    params.services = vec![static_service(), node_service()];
    let profile = capability(Some(true), Some(true), Some(true));
    let query = KnowledgeQuery {
        languages: vec!["node".to_string(), "static".to_string()],
        service_kinds: vec!["node_process".to_string(), "static_nginx".to_string()],
        tags: vec!["multi-service".to_string()],
        production_like: true,
    };
    let known = knowledge::retrieve(&query);
    let conflicts = knowledge::resolve_conflicts(
        known.conflicts.clone(),
        Some(&profile),
        &SecurityPolicy::default(),
    );
    let capacity_profile_value = capacity_profile(Some(80.0));
    let estimate = capacity::estimate(&CapacityInput {
        profile: Some(&capacity_profile_value),
        production_like: true,
        environment_name: "prod",
        service_count: 2,
        containers: false,
        jvm: false,
        observed: None,
        min_headroom_percent: 30,
        require_backup: true,
        knowledge: &known,
    });

    let environment_value = environment(EnvironmentKind::Production);
    let build = || {
        rules::plan(&RuleInputs {
            application_id: "app-1".to_string(),
            environment: Some(&environment_value),
            server_id: "srv-1".to_string(),
            services: &params.services,
            relations: &params.relations,
            artifacts: &params.artifacts,
            domains: &[],
            facts: &[],
            capability: Some(&profile),
            capacity: &estimate,
            knowledge: &known,
            policy: &SecurityPolicy::default(),
            production_like: true,
            conflicts: &conflicts,
        })
    };
    let first = build();
    let second = build();
    assert_eq!(
        first.topology.recommended.id,
        second.topology.recommended.id
    );
    assert_eq!(first.workflow.nodes.len(), second.workflow.nodes.len());
    assert_eq!(
        serde_json::to_string(&first.workflow.nodes).expect("a"),
        serde_json::to_string(&second.workflow.nodes).expect("b")
    );
    assert_eq!(first.approvals.len(), second.approvals.len());
}

#[test]
pub(super) fn dependency_declaration_gap_is_reported_as_a_question() {
    let mut params = Params::default();
    let mut external = service(
        "svc-cache",
        "cache",
        ServiceKind::ExternalManaged,
        ServiceRuntime::External {
            endpoint: "127.0.0.1:6379".to_string(),
        },
    );
    external.role = ServiceRole::Cache;
    params.services = vec![node_service(), external];
    let outcome = engine::generate(&inputs(params), None);
    assert!(outcome
        .proposal
        .unknowns
        .iter()
        .any(|question| question.id == "q-dep-cache"));
    // 依赖没声明时，工作流里不该出现依赖检查以外的编排假设。
    assert!(outcome
        .proposal
        .services
        .iter()
        .any(|service| service.service_kind == ServiceKind::ExternalManaged));
}

#[test]
pub(super) fn relations_become_dependencies_with_their_failure_policy() {
    let mut params = Params::default();
    params.services = vec![node_service(), compose_service()];
    params.relations = vec![ServiceRelation {
        id: "rel-1".to_string(),
        application_id: "app-1".to_string(),
        from_service_id: "svc-api".to_string(),
        to_service_id: "svc-stack".to_string(),
        relation_kind: ServiceRelationKind::DependsOn,
        required: true,
        failure_policy: crate::deployment::model::FailurePolicy::Block,
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    }];
    let outcome = engine::generate(&inputs(params), None);
    let dependency = outcome
        .proposal
        .dependencies
        .iter()
        .find(|dependency| dependency.from_service == "api")
        .expect("依赖应当被带进方案");
    assert_eq!(dependency.to_service, "stack");
    assert!(dependency.required);
    assert_eq!(
        dependency.failure_policy,
        crate::deployment::model::FailurePolicy::Block
    );
    assert!(!dependency.evidence.is_empty());
}

// -- ArtifactAnalysis → 服务事实 --------------------------------------------

/// 造一条"导入任务 + 制品 + 服务"的完整链路（三者的关联键必须真的对得上）。
pub(super) fn artifact_chain(
    candidate_name: &str,
    candidate_path: &str,
    blocking: Option<FindingKind>,
) -> (ArtifactImportTask, ArtifactRecord, ServiceUnit) {
    let mut unit = service(
        "svc-web",
        "web",
        ServiceKind::NodeProcess,
        ServiceRuntime::NativeProcess {
            entry: "node".to_string(),
            args: Vec::new(),
        },
    );
    unit.artifact_id = Some("art-1".to_string());
    unit.deploy_path = Some(if candidate_path.is_empty() {
        "/opt/shop".to_string()
    } else {
        format!("/opt/shop/{candidate_path}")
    });

    let artifact = ArtifactRecord {
        id: "art-1".to_string(),
        application_id: "app-1".to_string(),
        service_unit_id: Some("svc-web".to_string()),
        kind: ArtifactKind::Folder,
        source_kind: ArtifactSourceKind::LocalPath,
        // 与导入来源的引用**逐字相同** —— 这正是匹配链成立的依据。
        source_ref: "/tmp/shop".to_string(),
        file_name: None,
        size_bytes: Some(10),
        sha256: Some("a".repeat(64)),
        docker_digest: None,
        version_label: Some("v1".to_string()),
        built_at: None,
        checksum_verified: false,
        status: ArtifactStatus::Ready,
        notes: "shop".to_string(),
        created_at: 1,
        updated_at: 1,
    };

    let candidate = ServiceCandidate {
        id: "candidate-1".to_string(),
        name: candidate_name.to_string(),
        role: ServiceRole::Api,
        service_kind: ServiceKind::NodeProcess,
        runtime: ServiceRuntime::NativeProcess {
            entry: "/app.js".to_string(),
            args: Vec::new(),
        },
        artifact_kind: ArtifactKind::Dist,
        source_path: candidate_path.to_string(),
        ports: vec![PortMapping {
            host_port: 3000,
            container_port: 3000,
            protocol: PortProtocol::Tcp,
        }],
        env_keys: vec!["DATABASE_URL".to_string()],
        dependencies: Vec::new(),
        health: vec![HealthGuess {
            kind: HealthKind::Http,
            target: "/healthz".to_string(),
            evidence: "src/index.js".to_string(),
        }],
        confidence: 75,
        evidence: vec!["package.json".to_string()],
        selected_by_default: true,
    };

    let security = match blocking {
        Some(kind) => SecurityScanReport {
            findings: vec![SecurityFinding {
                kind,
                severity: FindingSeverity::Critical,
                location: ".env".to_string(),
                detail: "私钥随制品分发".to_string(),
                evidence: None,
                blocking: true,
            }],
            entries_checked: 2,
            files_scanned: 2,
            bytes_scanned: 10,
            truncated: false,
        },
        None => SecurityScanReport::empty(),
    };

    let task = ArtifactImportTask {
        id: "task-1".to_string(),
        application_id: Some("app-1".to_string()),
        service_unit_id: None,
        source: ImportSource::LocalFolder {
            path: "/tmp/shop".to_string(),
        },
        display_name: "shop".to_string(),
        stage: ImportStage::Done,
        status: ImportStatus::Succeeded,
        progress: ImportProgress::queued(),
        fingerprint: None,
        security: Some(security),
        inspection: Some(ArtifactInspection {
            artifact_kind: ArtifactKind::Folder,
            source_kind: ArtifactSourceKind::LocalPath,
            stack: StackProfile {
                language: Language::Node,
                package_manager: Some(PackageManager::Npm),
                framework: Some("express".to_string()),
                markers: vec!["package.json".to_string()],
            },
            build: vec![BuildStep::None],
            start: Vec::new(),
            ports: vec![PortGuess {
                port: 3000,
                protocol: "tcp".to_string(),
                evidence: "src/index.js".to_string(),
            }],
            health: Vec::new(),
            env_keys: vec![EnvKeyGuess {
                key: "PORT".to_string(),
                required: false,
                secret_like: false,
                evidence: "src/index.js".to_string(),
            }],
            dependencies: Vec::new(),
            services: vec![candidate],
            checks: Vec::new(),
            open_questions: Vec::new(),
            files_seen: 2,
            truncated: false,
            inspected_at: 1,
        }),
        error: None,
        can_cancel: false,
        attempt: 1,
        created_at: 1,
        updated_at: 1,
        finished_at: Some(1),
        artifact_id: Some("art-1".to_string()),
    };
    (task, artifact, unit)
}

#[test]
pub(super) fn artifact_analysis_becomes_service_facts() {
    let (task, artifact, unit) = artifact_chain("web", "", None);
    let facts = facts::derive_service_facts(&[unit], &[artifact], &[task], Some("/opt/shop"));
    assert_eq!(facts.len(), 1);
    let facts = &facts[0];
    assert_eq!(facts.service_unit_id, "svc-web");
    assert_eq!(facts.ports.len(), 1);
    assert_eq!(facts.ports[0].host_port, 3000);
    assert_eq!(facts.health_target.as_deref(), Some("/healthz"));
    assert_eq!(facts.env_keys, vec!["DATABASE_URL".to_string()]);
    assert!(!facts.artifact_blocked);
    assert!(facts.artifact_blocked_reason.is_none());
}

#[test]
pub(super) fn artifact_analysis_maps_a_blocking_finding_to_the_facts() {
    let (task, artifact, unit) = artifact_chain("web", "", Some(FindingKind::PrivateKey));
    let facts = facts::derive_service_facts(&[unit], &[artifact], &[task], Some("/opt/shop"));
    let facts = &facts[0];
    assert!(facts.artifact_blocked);
    let reason = facts.artifact_blocked_reason.as_deref().unwrap_or_default();
    // 种类用 snake_case 键（前端能直接翻译），并带上位置。
    assert!(reason.contains("private_key"), "{reason}");
    assert!(reason.contains(".env"), "{reason}");
}

#[test]
pub(super) fn artifact_analysis_falls_back_to_path_when_the_name_was_rewritten() {
    // 环境内重名去重会改写服务名；路径仍然精确相等，所以还能对上。
    let (task, artifact, unit) = artifact_chain("web-2", "apps/web", None);
    let facts = facts::derive_service_facts(&[unit], &[artifact], &[task], Some("/opt/shop"));
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].ports.len(), 1);
}

#[test]
pub(super) fn artifact_analysis_refuses_to_guess_when_nothing_matches() {
    // 服务不在这个导入的目录之下 → 不给事实（宁可少给，也不猜端口）。
    let (task, artifact, mut unit) = artifact_chain("web", "", None);
    unit.deploy_path = Some("/srv/other".to_string());
    assert!(
        facts::derive_service_facts(&[unit], &[artifact], &[task], Some("/opt/shop")).is_empty()
    );

    // 没有制品、没有任务、没有识别结果，同样不给事实。
    let (_, _, unit) = artifact_chain("web", "", None);
    assert!(facts::derive_service_facts(&[unit], &[], &[], Some("/opt/shop")).is_empty());
}

#[test]
pub(super) fn rollback_strategy_is_explicit_about_data() {
    let outcome = engine::generate(&inputs(Params::default()), None);
    let rollback = &outcome.proposal.rollback_strategy;
    assert!(rollback.automatic);
    assert!(rollback.trigger.is_some());
    assert!(!rollback.steps.is_empty());
    assert!(!rollback.restores.is_empty());
    // 数据能不能回滚必须表态（不能留空让人自己猜）。
    assert!(rollback
        .data_rollback
        .as_deref()
        .is_some_and(|text| !text.trim().is_empty()));
}

// -- P5.5.1：AI 提示词里的服务器事实必须来自"生成时的可信快照" -----------------

#[test]
pub(super) fn a_missing_capability_snapshot_is_marked_unknown_in_the_prompt() {
    let mut params = Params::default();
    params.capability = None;
    let proposal = engine::generate(&inputs(params), None).proposal;

    // 方案里没有快照 → 取值时明确标 unknown，绝不猜 CPU / 内存 / Docker / Nginx。
    assert!(proposal.server_capability.is_none());
    let summary = proposal
        .server_capability_snapshot()
        .expect("总会给出一个结构");
    assert_eq!(summary["status"], "unknown");

    let prompt = super::super::ai::build_prompt(
        &proposal,
        &[],
        &super::super::ai::PromptExtras {
            capability: proposal.server_capability_snapshot(),
            capacity: None,
        },
    );
    assert_eq!(
        prompt.payload["server_facts"]["capability_summary"]["status"], "unknown",
        "缺失能力数据时必须明确标 unknown"
    );
}

#[test]
pub(super) fn the_prompt_carries_the_capability_snapshot_captured_at_generation() {
    let proposal = engine::generate(&inputs(Params::default()), None).proposal;

    let snapshot = proposal
        .server_capability
        .as_ref()
        .expect("生成时应当保存快照");
    assert!(snapshot.installed.iter().any(|name| name == "docker"));
    assert!(snapshot.installed.iter().any(|name| name == "nginx"));
    assert_eq!(snapshot.os.as_deref(), Some("Ubuntu 24.04"));

    let prompt = super::super::ai::build_prompt(
        &proposal,
        &[],
        &super::super::ai::PromptExtras {
            capability: proposal.server_capability_snapshot(),
            capacity: None,
        },
    );
    let installed = prompt.payload["server_facts"]["capability_summary"]["installed"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        installed.iter().any(|item| item == "docker"),
        "提示词应当带上生成时的能力快照"
    );
}

#[test]
pub(super) fn the_prompt_hash_reflects_the_server_capability_snapshot() {
    let proposal = engine::generate(&inputs(Params::default()), None).proposal;
    let with_capability = super::super::ai::build_prompt(
        &proposal,
        &[],
        &super::super::ai::PromptExtras {
            capability: proposal.server_capability_snapshot(),
            capacity: None,
        },
    );
    let without_capability = super::super::ai::build_prompt(
        &proposal,
        &[],
        &super::super::ai::PromptExtras {
            capability: None,
            capacity: None,
        },
    );

    // 能力事实不同 → 提示词（以及审计用的哈希）必须不同。
    assert_ne!(
        super::super::ai::prompt_hash(&with_capability),
        super::super::ai::prompt_hash(&without_capability)
    );
    // 同样的输入重复组装 → 同一个哈希（可复现审计）。
    assert_eq!(
        super::super::ai::prompt_hash(&with_capability),
        super::super::ai::prompt_hash(&with_capability)
    );
}
