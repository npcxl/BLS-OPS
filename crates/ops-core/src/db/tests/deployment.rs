use super::*;
// ---------------------------------------------------------------------------
// P5.0 部署中心（migration v9）
// ---------------------------------------------------------------------------

pub(super) fn deployment_application(id: &str) -> DeploymentApplication {
    DeploymentApplication {
        id: id.to_string(),
        server_id: "s1".to_string(),
        name: format!("应用 {id}"),
        description: String::new(),
        application_kind: ApplicationKind::Frontend,
        source_kind: SourceKind::ExistingRemoteDir,
        source_ref: "/opt/web".to_string(),
        default_branch: "main".to_string(),
        confirmed_project_path: None,
        status: "active".to_string(),
        created_at: 1,
        updated_at: 1,
    }
}

pub(super) fn deployment_environment(id: &str, application_id: &str) -> DeploymentEnvironment {
    DeploymentEnvironment {
        id: id.to_string(),
        application_id: application_id.to_string(),
        server_id: "s1".to_string(),
        name: format!("环境 {id}"),
        kind: EnvironmentKind::Production,
        deploy_root: "/opt/web".to_string(),
        capacity_profile_id: None,
        notes: String::new(),
        status: "active".to_string(),
        created_at: 1,
        updated_at: 1,
    }
}

pub(super) fn deployment_service(
    id: &str,
    application_id: &str,
    environment_id: &str,
) -> ServiceUnit {
    ServiceUnit {
        id: id.to_string(),
        application_id: application_id.to_string(),
        environment_id: environment_id.to_string(),
        name: format!("服务 {id}"),
        role: ServiceRole::Static,
        service_kind: ServiceKind::StaticNginx,
        runtime: ServiceRuntime::StaticNginx {
            site_name: format!("site-{id}"),
            root: "/opt/web/current".to_string(),
        },
        deploy_path: Some("/opt/web/current".to_string()),
        confirmed_project_id: None,
        confirmed_project_path: None,
        artifact_id: None,
        status: "configured".to_string(),
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    }
}

pub(super) fn deployment_plan(
    id: &str,
    application_id: &str,
    environment_id: &str,
) -> DeploymentPlan {
    DeploymentPlan {
        id: id.to_string(),
        application_id: application_id.to_string(),
        environment_id: environment_id.to_string(),
        name: format!("方案 {id}"),
        version: 1,
        status: PlanStatus::Draft,
        proposal_source: ProposalSource::Manual,
        risk_level: RiskLevel::Low,
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    }
}

pub(super) fn deployment_plan_node(
    plan_id: &str,
    id: &str,
    key: &str,
    action: PlanActionKind,
    position: i64,
) -> PlanNode {
    PlanNode {
        id: id.to_string(),
        plan_id: plan_id.to_string(),
        node_key: key.to_string(),
        title: key.to_string(),
        action,
        service_unit_id: None,
        risk_level: action.default_risk(),
        approval_required: action.requires_approval(),
        skippable: true,
        params_json: "{}".to_string(),
        position,
        created_at: 1,
        updated_at: 1,
    }
}

pub(super) fn release(id: &str, service_id: &str, active: bool) -> ReleaseRecord {
    ReleaseRecord {
        id: id.to_string(),
        application_id: "app-1".to_string(),
        environment_id: "env-1".to_string(),
        service_unit_id: Some(service_id.to_string()),
        run_id: None,
        version_label: format!("v-{id}"),
        artifact_id: None,
        is_active: active,
        activated_at: Some(1),
        replaced_release_id: None,
        nginx_backup_path: None,
        image_digest: None,
        config_snapshot_json: None,
        status: if active {
            ReleaseStatus::Active
        } else {
            ReleaseStatus::Superseded
        },
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    }
}

#[test]
pub(super) fn deployment_centre_tables_exist() {
    let conn = test_db();
    for table in DEPLOYMENT_TABLES {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table} 应该存在");
    }
}

// -- P5.1 制品导入任务 -------------------------------------------------------

pub(super) fn import_task(id: &str) -> ArtifactImportTask {
    ArtifactImportTask {
        id: id.to_string(),
        application_id: Some("app-1".to_string()),
        service_unit_id: None,
        source: ImportSource::LocalFolder {
            path: "/tmp/web".to_string(),
        },
        display_name: "web".to_string(),
        stage: ImportStage::AwaitingConfirmation,
        status: ImportStatus::Succeeded,
        progress: ImportProgress {
            processed_bytes: 10,
            total_bytes: 10,
            processed_entries: 2,
            total_entries: 2,
            percent: 100,
            ..ImportProgress::queued()
        },
        fingerprint: Some(crate::deployment::artifact::fingerprint::fingerprint_for(
            FingerprintBasis::DirectoryManifest,
            "a".repeat(64),
            10,
            2,
            Some(1_700_000_000_000),
            1_700_000_000_000,
        )),
        security: Some(SecurityScanReport::empty()),
        inspection: Some(ArtifactInspection {
            artifact_kind: ArtifactKind::Folder,
            source_kind: ArtifactSourceKind::LocalPath,
            stack: StackProfile {
                language: Language::Unknown,
                package_manager: None,
                framework: None,
                markers: Vec::new(),
            },
            build: vec![BuildStep::None],
            start: Vec::new(),
            ports: Vec::new(),
            health: Vec::new(),
            env_keys: Vec::new(),
            dependencies: Vec::new(),
            services: Vec::new(),
            checks: Vec::new(),
            open_questions: Vec::new(),
            files_seen: 2,
            truncated: false,
            inspected_at: 1_700_000_000_000,
        }),
        error: None,
        can_cancel: false,
        attempt: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        finished_at: Some(1_700_000_000_000),
        artifact_id: None,
    }
}

#[test]
pub(super) fn artifact_import_task_round_trips_through_json_columns() {
    let conn = test_db();
    let task = import_task("task-1");
    upsert_import_task(&conn, &task).expect("save");

    let loaded = get_import_task(&conn, "task-1")
        .expect("load")
        .expect("found");
    assert_eq!(loaded.display_name, "web");
    assert_eq!(loaded.stage, ImportStage::AwaitingConfirmation);
    assert_eq!(loaded.status, ImportStatus::Succeeded);
    assert_eq!(loaded.progress.percent, 100);
    let fingerprint = loaded.fingerprint.expect("fingerprint");
    assert_eq!(fingerprint.sha256.len(), 64);
    assert_eq!(fingerprint.basis, FingerprintBasis::DirectoryManifest);
    assert!(loaded.security.is_some());
    let inspection = loaded.inspection.expect("inspection");
    assert_eq!(inspection.files_seen, 2);
    assert_eq!(inspection.build.len(), 1);
    assert!(loaded.artifact_id.is_none());

    // 覆盖写：确认导入后带上制品 id 与 Done 阶段。
    mark_import_task_confirmed(&conn, "task-1", "artifact-1", 2_000).expect("mark");
    let confirmed = get_import_task(&conn, "task-1")
        .expect("load")
        .expect("found");
    assert_eq!(confirmed.artifact_id.as_deref(), Some("artifact-1"));
    assert_eq!(confirmed.stage, ImportStage::Done);

    assert_eq!(
        list_import_tasks(&conn, Some("app-1"), 10)
            .expect("list")
            .len(),
        1
    );
    assert_eq!(
        list_import_tasks(&conn, Some("other"), 10)
            .expect("list")
            .len(),
        0
    );

    delete_import_task(&conn, "task-1").expect("delete");
    assert!(get_import_task(&conn, "task-1").expect("load").is_none());
}

// -- P5.2 部署方案与安全策略 -------------------------------------------------

/// 用规则引擎现做一份方案（比手搓 20 个字段更不容易写错）。
pub(crate) fn proposal_fixture(id: &str) -> crate::deployment::proposal::model::DeploymentProposal {
    use crate::deployment::proposal::{engine, ProposalInputs, SecurityPolicy};
    let inputs = ProposalInputs {
        application: deployment_application("app-1"),
        environment: None,
        server_id: "srv-1".to_string(),
        services: Vec::new(),
        relations: Vec::new(),
        artifacts: Vec::new(),
        domains: Vec::new(),
        facts: Vec::new(),
        capability: None,
        capacity: None,
        policy: SecurityPolicy::default(),
        observed: None,
        now: 1_700_000_000_000,
    };
    let mut outcome = engine::generate(&inputs, None);
    outcome.proposal.id = id.to_string();
    outcome.proposal
}

#[test]
pub(super) fn proposal_round_trips_with_its_fingerprint() {
    let conn = test_db();
    let proposal = proposal_fixture("proposal-1");
    upsert_proposal(&conn, &proposal).expect("save");

    let loaded = get_proposal(&conn, "proposal-1")
        .expect("load")
        .expect("found");
    assert_eq!(loaded.id, "proposal-1");
    assert_eq!(
        loaded.fingerprint.input_hash,
        proposal.fingerprint.input_hash
    );
    assert_eq!(
        loaded.fingerprint.output_hash,
        proposal.fingerprint.output_hash
    );
    assert_eq!(
        loaded.fingerprint.engine_version,
        proposal.fingerprint.engine_version
    );
    assert_eq!(
        loaded.fingerprint.knowledge_version,
        proposal.fingerprint.knowledge_version
    );
    assert!(!loaded.summary.headline.is_empty());
    // 整份 JSON 往返后仍然相等（结构没有被序列化破坏）。
    assert_eq!(loaded, proposal);

    // 按输入哈希可以找回（"同样输入可复现"的检索入口）。
    let found = find_proposal_by_input_hash(&conn, "app-1", &proposal.fingerprint.input_hash)
        .expect("find")
        .expect("found");
    assert_eq!(found.id, "proposal-1");

    assert_eq!(
        list_proposals(&conn, Some("app-1"), 10)
            .expect("list")
            .len(),
        1
    );
    assert_eq!(
        list_proposals(&conn, Some("other"), 10)
            .expect("list")
            .len(),
        0
    );

    mark_proposal_confirmed(&conn, "proposal-1", "plan-1", 2_000).expect("confirm");
    let confirmed = get_proposal(&conn, "proposal-1")
        .expect("load")
        .expect("found");
    assert_eq!(
        confirmed.status,
        crate::deployment::proposal::ProposalStatus::Confirmed
    );

    delete_proposal(&conn, "proposal-1").expect("delete");
    assert!(get_proposal(&conn, "proposal-1").expect("load").is_none());
}

#[test]
pub(super) fn security_policy_defaults_are_conservative_and_round_trip() {
    let conn = test_db();
    let default = get_security_policy(&conn, "app-1").expect("default");
    assert!(default.production_requires_approval, "默认必须要求人工审批");
    assert!(default.forbid_secrets_in_artifact);
    assert!(default.require_health_check);
    assert!(default.require_https);
    assert!(default.min_headroom_percent >= 10);

    // 存进去再读出来：被改松的字段会被钉回去，读到的是钉回去的版本。
    let loosened = crate::deployment::proposal::SecurityPolicy {
        production_requires_approval: false,
        min_headroom_percent: 0,
        ..Default::default()
    };
    let (hardened, restored) = loosened.clone().hardened();
    assert_eq!(restored.len(), 2);
    upsert_security_policy(&conn, "app-1", &hardened, 1).expect("save");
    let loaded = get_security_policy(&conn, "app-1").expect("load");
    assert!(loaded.production_requires_approval);
    assert_eq!(loaded.min_headroom_percent, 10);
}

#[test]
pub(super) fn migration_upgrades_a_v10_database_in_place() {
    let conn = Connection::open_in_memory().unwrap();
    // 模拟停留在 v10 的老库：P5.0 / P5.1 的表都在，还没有方案表。
    conn.execute_batch(super::super::DEPLOYMENT_CENTER_SCHEMA_SQL)
        .unwrap();
    conn.execute_batch(super::super::DEPLOYMENT_IMPORT_SCHEMA_SQL)
        .unwrap();
    conn.pragma_update(None, "user_version", 10u32).unwrap();

    migrate(&conn).expect("v10 → v11 升级");

    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    assert!(column_exists(&conn, "deployment_proposals", "output_hash").unwrap());
    assert!(column_exists(&conn, "deployment_security_policies", "policy_json").unwrap());
    // 升级完能直接写。
    upsert_proposal(&conn, &proposal_fixture("proposal-upgraded")).expect("write after upgrade");
}

#[test]
pub(super) fn migration_upgrades_a_v9_database_in_place() {
    let conn = Connection::open_in_memory().unwrap();
    // 模拟停留在 v9 的老库：P5.0 的表都在，但还没有导入任务表。
    conn.execute_batch(super::super::DEPLOYMENT_CENTER_SCHEMA_SQL)
        .unwrap();
    conn.pragma_update(None, "user_version", 9u32).unwrap();

    migrate(&conn).expect("v9 → v10 升级");

    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    assert!(column_exists(&conn, "artifact_import_tasks", "inspection_json").unwrap());
    // 升级完能直接写。
    upsert_import_task(&conn, &import_task("task-upgraded")).expect("write after upgrade");
}

#[test]
pub(super) fn migration_upgrades_a_v8_database_in_place() {
    let conn = Connection::open_in_memory().unwrap();
    // 模拟一台停留在 v8 的老库：只有最早的基础表，user_version 已经是 8。
    conn.execute_batch(
        r#"
        CREATE TABLE servers (
            id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, host TEXT NOT NULL,
            port INTEGER NOT NULL, username TEXT NOT NULL, credential_id TEXT,
            group_id TEXT, tags TEXT NOT NULL DEFAULT '[]', proxy_jump_id TEXT,
            favorite INTEGER NOT NULL DEFAULT 0, last_connected_at INTEGER,
            status TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
        );
        CREATE TABLE credentials (
            id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, type TEXT NOT NULL,
            username TEXT NOT NULL, secret_ref TEXT, passphrase_ref TEXT,
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
        );
        "#,
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 8u32).unwrap();

    migrate(&conn).expect("v8 → v9 升级");

    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    for table in DEPLOYMENT_TABLES {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table} 升级后应该存在");
    }
    // 老表没被动过。
    assert!(column_exists(&conn, "servers", "favorite").unwrap());
}

#[test]
pub(super) fn deployment_entities_round_trip() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();

    let mut service = deployment_service("svc-1", "app-1", "env-1");
    service.runtime = ServiceRuntime::DockerImage {
        image: "registry.example.com/acme/web".to_string(),
        tag: "v1.2.3".to_string(),
        container_name: "web-prod".to_string(),
        ports: vec![PortMapping {
            host_port: 8080,
            container_port: 80,
            protocol: PortProtocol::Tcp,
        }],
    };
    service.artifact_id = None;
    upsert_service_unit(&conn, &service).unwrap();

    let loaded = get_service_unit(&conn, "svc-1").unwrap().unwrap();
    assert_eq!(loaded, service, "服务（含运行方式 JSON）必须原样往返");
    match &loaded.runtime {
        ServiceRuntime::DockerImage { ports, tag, .. } => {
            assert_eq!(tag, "v1.2.3");
            assert_eq!(ports[0].host_port, 8080);
        }
        other => panic!("运行方式反序列化错误：{other:?}"),
    }
    assert_eq!(list_applications(&conn, Some("s1")).unwrap().len(), 1);
    assert_eq!(list_environments(&conn, Some("app-1")).unwrap().len(), 1);
    assert_eq!(
        list_service_units(&conn, Some("app-1"), Some("env-1"))
            .unwrap()
            .len(),
        1
    );

    // 同一环境里服务名唯一。
    let mut duplicate = deployment_service("svc-2", "app-1", "env-1");
    duplicate.name = service.name.clone();
    assert!(upsert_service_unit(&conn, &duplicate).is_err());
}

#[test]
pub(super) fn linking_a_confirmed_project_to_a_service_unit() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-1", "app-1", "env-1")).unwrap();

    link_service_confirmed_project(&conn, "svc-1", Some("proj-9"), "/opt/web").unwrap();
    let linked = get_service_unit(&conn, "svc-1").unwrap().unwrap();
    assert_eq!(linked.confirmed_project_id.as_deref(), Some("proj-9"));
    assert_eq!(linked.confirmed_project_path.as_deref(), Some("/opt/web"));
    assert_eq!(
        service_units_for_confirmed_project(&conn, "proj-9").unwrap(),
        vec!["svc-1".to_string()],
        "反查必须能找到引用该项目的服务"
    );

    unlink_service_confirmed_project(&conn, "svc-1").unwrap();
    let unlinked = get_service_unit(&conn, "svc-1").unwrap().unwrap();
    assert!(unlinked.confirmed_project_id.is_none());
    assert!(unlinked.confirmed_project_path.is_none());
    assert!(service_units_for_confirmed_project(&conn, "proj-9")
        .unwrap()
        .is_empty());

    // 只记路径、不挂 id 也允许（老项目没有 id 的情况）。
    link_service_confirmed_project(&conn, "svc-1", None, "/opt/legacy").unwrap();
    let path_only = get_service_unit(&conn, "svc-1").unwrap().unwrap();
    assert!(path_only.confirmed_project_id.is_none());
    assert_eq!(
        path_only.confirmed_project_path.as_deref(),
        Some("/opt/legacy")
    );
}

#[test]
pub(super) fn plan_graph_is_replaced_wholesale() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();

    let plan = deployment_plan("plan-1", "app-1", "env-1");
    let graph = DeploymentPlanGraph {
        plan: plan.clone(),
        nodes: vec![
            deployment_plan_node(
                "plan-1",
                "n1",
                "fetch_source",
                PlanActionKind::FetchSource,
                0,
            ),
            deployment_plan_node(
                "plan-1",
                "n2",
                "build_artifact",
                PlanActionKind::BuildArtifact,
                1,
            ),
        ],
        edges: vec![PlanEdge {
            id: "e1".to_string(),
            plan_id: "plan-1".to_string(),
            from_node_id: "n1".to_string(),
            to_node_id: "n2".to_string(),
            condition: EdgeCondition::OnSuccess,
            created_at: 1,
        }],
    };
    upsert_plan_graph(&conn, &graph).unwrap();
    let loaded = get_plan_graph(&conn, "plan-1").unwrap().unwrap();
    assert_eq!(loaded.nodes.len(), 2);
    assert_eq!(loaded.edges.len(), 1);
    assert_eq!(loaded.plan, plan);

    // 整体替换：节点与边都按新内容重建，旧的不会残留。
    let smaller = DeploymentPlanGraph {
        plan: DeploymentPlan {
            version: 2,
            ..plan.clone()
        },
        nodes: vec![deployment_plan_node(
            "plan-1",
            "n3",
            "http_health",
            PlanActionKind::HttpHealthCheck,
            0,
        )],
        edges: vec![],
    };
    upsert_plan_graph(&conn, &smaller).unwrap();
    let loaded = get_plan_graph(&conn, "plan-1").unwrap().unwrap();
    assert_eq!(loaded.plan.version, 2);
    assert_eq!(loaded.nodes.len(), 1);
    assert_eq!(loaded.nodes[0].node_key, "http_health");
    assert!(loaded.edges.is_empty(), "旧边必须随替换一起消失");
    assert_eq!(list_plans(&conn, None, Some("env-1")).unwrap().len(), 1);

    // 删方案也会把节点与边一起带走。
    delete_plan_cascade(&conn, "plan-1").unwrap();
    assert!(get_plan_graph(&conn, "plan-1").unwrap().is_none());
    assert!(list_plan_nodes(&conn, "plan-1").unwrap().is_empty());
    assert!(list_plan_edges(&conn, "plan-1").unwrap().is_empty());
}

#[test]
pub(super) fn deleting_an_application_cascades_and_reports_counts() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-1", "app-1", "env-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-2", "app-1", "env-1")).unwrap();
    upsert_service_relation(
        &conn,
        &ServiceRelation {
            id: "rel-1".to_string(),
            application_id: "app-1".to_string(),
            from_service_id: "svc-2".to_string(),
            to_service_id: "svc-1".to_string(),
            relation_kind: ServiceRelationKind::DependsOn,
            required: true,
            failure_policy: FailurePolicy::Block,
            notes: String::new(),
            created_at: 1,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_plan_graph(
        &conn,
        &DeploymentPlanGraph {
            plan: deployment_plan("plan-1", "app-1", "env-1"),
            nodes: vec![deployment_plan_node(
                "plan-1",
                "n1",
                "fetch_source",
                PlanActionKind::FetchSource,
                0,
            )],
            edges: vec![],
        },
    )
    .unwrap();
    upsert_domain_binding(
        &conn,
        &DomainBinding {
            id: "dom-1".to_string(),
            environment_id: "env-1".to_string(),
            service_unit_id: Some("svc-1".to_string()),
            domain: "app.example.com".to_string(),
            listen_port: 443,
            path_prefix: "/".to_string(),
            dns_credential_ref: None,
            dns_status: DnsStatus::Unchecked,
            dns_checked_at: None,
            ssl_mode: SslMode::Manual,
            ssl_status: SslStatus::Issued,
            ssl_expires_at: None,
            notes: String::new(),
            created_at: 1,
            updated_at: 1,
        },
    )
    .unwrap();
    upsert_release(&conn, &release("rel-1", "svc-1", true)).unwrap();

    let removed = delete_application_cascade(&conn, "app-1").unwrap();
    assert_eq!(removed.environments, 1);
    assert_eq!(removed.services, 2);
    assert_eq!(removed.relations, 1);
    assert_eq!(removed.plans, 1);
    assert_eq!(removed.domains, 1);
    assert_eq!(removed.releases, 1);

    assert!(list_applications(&conn, None).unwrap().is_empty());
    assert!(list_environments(&conn, None).unwrap().is_empty());
    assert!(list_service_units(&conn, None, None).unwrap().is_empty());
    assert!(list_service_relations(&conn, None).unwrap().is_empty());
    assert!(list_plans(&conn, None, None).unwrap().is_empty());
    assert!(list_domain_bindings(&conn, None).unwrap().is_empty());
    assert!(list_releases(&conn, None, None).unwrap().is_empty());
}

#[test]
pub(super) fn only_one_active_release_per_service() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-1", "app-1", "env-1")).unwrap();

    upsert_release(&conn, &release("rel-1", "svc-1", true)).unwrap();
    assert_eq!(active_release(&conn, "svc-1").unwrap().unwrap().id, "rel-1");

    // 发布新版本：旧版本自动让位（部分唯一索引在库层兜底）。
    upsert_release(&conn, &release("rel-2", "svc-1", true)).unwrap();
    let active = active_release(&conn, "svc-1").unwrap().unwrap();
    assert_eq!(active.id, "rel-2");
    let all = list_releases(&conn, Some("env-1"), Some("svc-1")).unwrap();
    assert_eq!(all.iter().filter(|record| record.is_active).count(), 1);
    assert!(all
        .iter()
        .any(|record| record.id == "rel-1" && record.status == ReleaseStatus::Superseded));
}

#[test]
pub(super) fn capacity_profile_round_trips_with_assumptions() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();

    let profile = CapacityProfile {
        id: "cap-1".to_string(),
        environment_id: "env-1".to_string(),
        expected_dau: Some(10_000),
        concurrent_users: Some(500),
        peak_qps: Some(120.5),
        avg_qps: None,
        websocket_connections: Some(200),
        response_target_ms: Some(300),
        monthly_bandwidth_gb: Some(800.0),
        monthly_upload_gb: None,
        monthly_data_growth_gb: Some(5.5),
        availability_target: Some("99.9".to_string()),
        rpo_minutes: Some(60),
        rto_minutes: None,
        monthly_budget: Some(2000.0),
        budget_currency: Some("CNY".to_string()),
        estimation_basis: EstimationBasis::Estimated,
        assumptions: vec![
            "按 3 倍峰值系数由 DAU 推算 QPS".to_string(),
            "带宽按平均页面 2.5 MB 估算".to_string(),
        ],
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    };
    upsert_capacity_profile(&conn, &profile).unwrap();
    let loaded = get_capacity_profile(&conn, "env-1").unwrap().unwrap();
    assert_eq!(loaded, profile);
    assert_eq!(loaded.assumptions.len(), 2, "假设必须原样保留");

    // 一个环境只留一份问卷。
    let mut second = profile.clone();
    second.id = "cap-2".to_string();
    assert!(upsert_capacity_profile(&conn, &second).is_err());
}

#[test]
pub(super) fn domain_bindings_are_unique_per_target() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();

    let binding = |id: &str, domain: &str, port: u16, prefix: &str| DomainBinding {
        id: id.to_string(),
        environment_id: "env-1".to_string(),
        service_unit_id: None,
        domain: domain.to_string(),
        listen_port: port,
        path_prefix: prefix.to_string(),
        dns_credential_ref: None,
        dns_status: DnsStatus::Unknown,
        dns_checked_at: None,
        ssl_mode: SslMode::None,
        ssl_status: SslStatus::NotApplicable,
        ssl_expires_at: None,
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    };

    upsert_domain_binding(&conn, &binding("dom-1", "app.example.com", 443, "/")).unwrap();
    // 同一个环境里，域名 + 端口 + 前缀不能重复。
    assert!(upsert_domain_binding(&conn, &binding("dom-2", "app.example.com", 443, "/")).is_err());
    // 换个前缀可以。
    upsert_domain_binding(&conn, &binding("dom-3", "app.example.com", 443, "/api")).unwrap();
    // 换个域名可以。
    upsert_domain_binding(&conn, &binding("dom-4", "admin.example.com", 443, "/")).unwrap();
    assert_eq!(list_domain_bindings(&conn, Some("env-1")).unwrap().len(), 3);
}

#[test]
pub(super) fn secret_refs_have_no_plaintext_column() {
    let conn = test_db();
    let mut statement = conn.prepare("PRAGMA table_info(secret_refs)").unwrap();
    let columns: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    for banned in ["value", "secret", "password", "token", "private_key"] {
        assert!(
            !columns.iter().any(|column| column == banned),
            "secret_refs 不该有 {banned} 列（结构性保证：只存引用）"
        );
    }
    assert!(columns.iter().any(|column| column == "keyring_account"));
    assert!(columns.iter().any(|column| column == "runtime_path"));

    let reference = SecretRef {
        id: "sec-1".to_string(),
        application_id: Some("app-1".to_string()),
        name: "数据库口令".to_string(),
        store_kind: SecretStoreKind::Keyring,
        keyring_service: Some("ops-workbench".to_string()),
        keyring_account: Some("db-prod-password".to_string()),
        runtime_path: None,
        description: String::new(),
        last_used_at: None,
        created_at: 1,
        updated_at: 1,
    };
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_secret_ref(&conn, &reference).unwrap();
    let loaded = get_secret_ref(&conn, "sec-1").unwrap().unwrap();
    assert_eq!(loaded, reference);
    assert!(list_secret_refs(&conn, Some("app-1")).unwrap().len() == 1);
}

#[test]
pub(super) fn config_keys_are_unique_per_application_and_service() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-1", "app-1", "env-1")).unwrap();

    let config = |id: &str, service: Option<&str>| ConfigDefinition {
        id: id.to_string(),
        application_id: "app-1".to_string(),
        service_unit_id: service.map(str::to_string),
        key: "API_BASE_URL".to_string(),
        data_type: ConfigDataType::Url,
        required: true,
        secret: false,
        scope: ConfigScope::BuildTime,
        source_kind: ConfigSourceKind::Literal,
        source_ref: None,
        default_value: Some("https://api.example.com".to_string()),
        description: String::new(),
        created_at: 1,
        updated_at: 1,
    };

    upsert_config_definition(&conn, &config("cfg-1", None)).unwrap();
    // 应用级同一 key 不能重复（NULL 也要参与唯一性 —— 靠 COALESCE 表达式索引）。
    assert!(upsert_config_definition(&conn, &config("cfg-2", None)).is_err());
    // 绑到具体服务后可以再有一条同名 key。
    upsert_config_definition(&conn, &config("cfg-3", Some("svc-1"))).unwrap();
    assert_eq!(
        list_config_definitions(&conn, Some("app-1")).unwrap().len(),
        2
    );
}

#[test]
pub(super) fn service_relations_are_unique_per_triple() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-1", "app-1", "env-1")).unwrap();
    upsert_service_unit(&conn, &deployment_service("svc-2", "app-1", "env-1")).unwrap();

    let relation = |id: &str, kind: ServiceRelationKind| ServiceRelation {
        id: id.to_string(),
        application_id: "app-1".to_string(),
        from_service_id: "svc-2".to_string(),
        to_service_id: "svc-1".to_string(),
        relation_kind: kind,
        required: true,
        failure_policy: FailurePolicy::Block,
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    };

    upsert_service_relation(&conn, &relation("rel-1", ServiceRelationKind::DependsOn)).unwrap();
    assert!(
        upsert_service_relation(&conn, &relation("rel-2", ServiceRelationKind::DependsOn)).is_err()
    );
    upsert_service_relation(
        &conn,
        &relation("rel-3", ServiceRelationKind::SharesNetwork),
    )
    .unwrap();

    // 删服务时关系必须一起清掉，不留悬空引用。
    let removed = delete_service_unit_cascade(&conn, "svc-1").unwrap();
    assert_eq!(removed, 2);
    assert!(list_service_relations(&conn, Some("app-1"))
        .unwrap()
        .is_empty());
}

#[test]
pub(super) fn artifacts_and_runs_round_trip() {
    let conn = test_db();
    upsert_application(&conn, &deployment_application("app-1")).unwrap();

    let artifact = ArtifactRecord {
        id: "art-1".to_string(),
        application_id: "app-1".to_string(),
        service_unit_id: None,
        kind: ArtifactKind::Dist,
        source_kind: ArtifactSourceKind::LocalPath,
        source_ref: "/home/dev/web/dist".to_string(),
        file_name: None,
        size_bytes: Some(2048),
        sha256: Some("c".repeat(64)),
        docker_digest: None,
        version_label: Some("v1.0.0".to_string()),
        built_at: Some(1),
        checksum_verified: false,
        status: ArtifactStatus::Ready,
        notes: String::new(),
        created_at: 1,
        updated_at: 1,
    };
    upsert_artifact(&conn, &artifact).unwrap();
    assert_eq!(get_artifact(&conn, "art-1").unwrap().unwrap(), artifact);
    assert_eq!(list_artifacts(&conn, Some("app-1"), None).unwrap().len(), 1);

    // 运行记录：P5.0 只落库不执行（引擎在后续阶段写）。
    upsert_environment(&conn, &deployment_environment("env-1", "app-1")).unwrap();
    upsert_plan_graph(
        &conn,
        &DeploymentPlanGraph {
            plan: deployment_plan("plan-1", "app-1", "env-1"),
            nodes: vec![],
            edges: vec![],
        },
    )
    .unwrap();
    let run = crate::deployment::model::DeploymentRun {
        id: "run-1".to_string(),
        plan_id: "plan-1".to_string(),
        application_id: "app-1".to_string(),
        environment_id: "env-1".to_string(),
        server_id: "s1".to_string(),
        server_name: "生产机".to_string(),
        status: crate::deployment::model::RunStatus::Succeeded,
        trigger_source: crate::deployment::model::RunTrigger::Manual,
        plan_version: 1,
        started_at: Some(1),
        finished_at: Some(2),
        duration_ms: Some(1),
        log: "ok".to_string(),
        error_message: None,
        snapshot_json: None,
        release_id: None,
        created_at: 1,
    };
    upsert_run(&conn, &run).unwrap();
    assert_eq!(get_run(&conn, "run-1").unwrap().unwrap(), run);

    let node = crate::deployment::model::RunNode {
        id: "runnode-1".to_string(),
        run_id: "run-1".to_string(),
        node_id: None,
        node_key: "fetch_source".to_string(),
        title: "拉取源码".to_string(),
        action: "upload_artifact".to_string(),
        risk_level: crate::deployment::model::RiskLevel::Medium,
        status: crate::deployment::model::RunNodeStatus::Succeeded,
        attempt: 1,
        started_at: Some(1),
        finished_at: Some(2),
        duration_ms: Some(1),
        exit_code: Some(0),
        output: String::new(),
        error_message: None,
        created_at: 1,
    };
    upsert_run_node(&conn, &node).unwrap();
    assert_eq!(list_run_nodes(&conn, "run-1").unwrap(), vec![node]);
    assert_eq!(list_runs(&conn, Some("app-1"), None, 10).unwrap().len(), 1);

    // 删方案时它的运行记录与节点一并清掉。
    delete_plan_cascade(&conn, "plan-1").unwrap();
    assert!(get_run(&conn, "run-1").unwrap().is_none());
    assert!(list_run_nodes(&conn, "run-1").unwrap().is_empty());
}
