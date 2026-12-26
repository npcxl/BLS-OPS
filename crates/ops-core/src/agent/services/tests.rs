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
    let test_plan = build_adapter_action(&inst, ServiceActionKind::TestConfig, Lang::Zh).unwrap();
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
    let rc =
        parse_openrc_status_lines("Runlevel: default\n  nginx [ started ]\n  redis [ stopped ]\n");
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
    let podman_plan = build_adapter_action(&podman, ServiceActionKind::Restart, Lang::Zh).unwrap();
    assert!(podman_plan.display_command.starts_with("podman restart "));

    let swarm = ServiceTarget::Swarm {
        service_id: "sw123".to_string(),
        service_name: "prod_api".to_string(),
        image: Some("api:v2".to_string()),
        mode: Some("replicated".to_string()),
    };
    let swarm_plan = build_adapter_action(&swarm, ServiceActionKind::Restart, Lang::Zh).unwrap();
    assert!(swarm_plan
        .display_command
        .contains("docker service update --force"));

    let caddy = ServiceTarget::Caddy {
        managed_by: "systemd".to_string(),
        unit: Some("caddy.service".to_string()),
        config_path: Some("/etc/caddy/Caddyfile".to_string()),
    };
    let caddy_test = build_adapter_action(&caddy, ServiceActionKind::TestConfig, Lang::Zh).unwrap();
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
    let sts_sections = k8s_detail_sections_from_json(&sts_json, None, "db", "StatefulSet", "mysql");
    assert!(sts_sections[0]
        .fields
        .iter()
        .any(|f| f.label == "无头服务" && f.value == "mysql-headless"));

    let cj_json = serde_json::json!({
        "kind": "CronJob",
        "spec": { "schedule": "*/5 * * * *", "suspend": false },
        "status": { "lastScheduleTime": "2026-12-03T01:00:00Z" }
    });
    let cj_sections = k8s_detail_sections_from_json(&cj_json, None, "ops", "CronJob", "db-backup");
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
