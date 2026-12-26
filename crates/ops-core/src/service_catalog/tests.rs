use super::*;

#[test]
fn image_names_are_normalised_before_matching() {
    assert_eq!(image_name("nginx:1.24"), "nginx");
    assert_eq!(image_name("docker.io/library/nginx:1.24"), "nginx");
    assert_eq!(image_name("bitnami/mysql:8.0"), "mysql");
    assert_eq!(image_name("registry.k8s.io/pause:3.9"), "pause");
    // 带端口的 registry 不能被 tag 剥离逻辑误伤。
    assert_eq!(image_name("registry.local:5000/team/app:v2"), "app");
    // digest 形式。
    assert_eq!(image_name("nginx@sha256:abcdef"), "nginx");
}

/// 数据库与缓存必须被认成基础设施，绝不能混进"业务项目"。
#[test]
fn databases_and_caches_are_infrastructure() {
    for image in [
        "mysql:8.0",
        "mariadb:10.11",
        "postgres:16",
        "redis:7",
        "bitnami/redis:7.2",
        "mongo:7",
    ] {
        let service = identify_image(image).unwrap_or_else(|| panic!("{image} 必须被识别"));
        assert!(
            matches!(service.group, ServiceGroup::Database | ServiceGroup::Cache),
            "{image} → {:?}",
            service.group
        );
        assert!(service.group.is_infrastructure());
    }
}

#[test]
fn nginx_is_a_gateway_whether_on_the_host_or_in_a_container() {
    let service = identify_image("nginx:1.24").expect("nginx 镜像");
    assert_eq!(service.group, ServiceGroup::Gateway);
    assert_eq!(service.label, "Nginx");
    // 宿主机上的 nginx 单元同样识别为网关。
    let unit = identify_unit("nginx.service").expect("nginx 单元");
    assert_eq!(unit.id, "nginx");
    assert_eq!(unit.group, ServiceGroup::Gateway);
}

#[test]
fn an_unknown_image_is_never_guessed() {
    assert!(identify_image("my-registry/order-service:1.2.3").is_none());
    assert!(identify_image("scratch").is_none());
    assert!(identify_unit("my-app.service").is_none());
}

/// 宽泛子串误判必须被堵死：包含基础设施关键词的业务命名不能命中。
#[test]
fn business_names_containing_infra_keywords_are_not_guessed() {
    assert!(identify_image("company/redis-proxy-api:1.0").is_none());
    assert!(identify_image("redis-proxy-api").is_none());
    assert!(identify_image("mysql-backup-worker:2").is_none());
    assert!(identify_image("minio-upload-api").is_none());
    assert!(identify_unit("mysql-backup-worker.service").is_none());
    assert!(identify_unit("nginx-config-service.service").is_none());
    assert!(identify_executable("/opt/app/my-mysql-backup-worker").is_none());
    assert!(find_by_image("company/redis-proxy-api:1.0").is_none());
}

/// 精确匹配的正面用例：官方镜像与明确别名必须仍然命中。
#[test]
fn precise_aliases_still_match() {
    assert_eq!(identify_image("redis:7").unwrap().id, "redis");
    assert_eq!(identify_image("bitnami/redis:7").unwrap().id, "redis");
    assert_eq!(identify_image("percona-server:8").unwrap().id, "percona");
    assert_eq!(
        identify_image("mongo-express:1").unwrap().id,
        "mongo-express"
    );
    assert_eq!(identify_image("eclipse-temurin:17").is_none(), true);
    assert_eq!(identify_unit("redis-server.service").unwrap().id, "redis");
    assert_eq!(identify_unit("mongod.service").unwrap().id, "mongodb");
    assert_eq!(
        identify_executable("/usr/bin/redis-server").unwrap().id,
        "redis"
    );
    assert_eq!(identify_executable("/usr/sbin/nginx").unwrap().id, "nginx");
    assert_eq!(identify_executable("/usr/bin/mysqld").unwrap().id, "mysql");
}

/// 用户列出的第一版产品覆盖要求。
#[test]
fn first_batch_products_are_covered() {
    for (image, id) in [
        ("mysql:8", "mysql"),
        ("mariadb:10", "mariadb"),
        ("postgres:16", "postgres"),
        ("mongo:7", "mongodb"),
        ("clickhouse/clickhouse-server:24", "clickhouse"),
        ("tidb:8", "tidb"),
        ("redis:7", "redis"),
        ("valkey/valkey:8", "valkey"),
        ("memcached:1", "memcached"),
        ("minio/minio:latest", "minio"),
        ("rabbitmq:3", "rabbitmq"),
        ("bitnami/kafka:3", "kafka"),
        ("apache/rocketmq:5", "rocketmq"),
        ("elasticsearch:8", "elasticsearch"),
        ("opensearchproject/opensearch:2", "opensearch"),
        ("nginx:1.24", "nginx"),
        ("openresty/openresty:1", "openresty"),
        ("traefik:v3", "traefik"),
        ("caddy:2", "caddy"),
        ("nacos/nacos-server:v2", "nacos"),
        ("hashicorp/consul:1", "consul"),
        ("bitnami/etcd:3", "etcd"),
        ("zookeeper:3", "zookeeper"),
        ("prom/prometheus:v2", "prometheus"),
        ("grafana/grafana:10", "grafana"),
        ("grafana/loki:3", "loki"),
        ("jaegertracing/all-in-one:1", "jaeger"),
        ("jenkins/jenkins:lts", "jenkins"),
        ("goharbor/harbor-core:v2", "harbor"),
        ("hashicorp/vault:1", "vault"),
        ("ollama/ollama:latest", "ollama"),
        ("vllm/vllm-openai:latest", "vllm"),
        ("nvcr.io/nvidia/tritonserver:24", "triton"),
    ] {
        assert_eq!(
            identify_image(image).map(|s| s.id),
            Some(id),
            "{image} 必须识别为 {id}"
        );
    }
}

/// 语言运行时技术识别（Node 是运行时，不是基础设施类别）。
#[test]
fn runtime_techs_are_recognised_but_not_infrastructure() {
    assert_eq!(identify_runtime_tech("node:20-alpine").unwrap().id, "node");
    assert_eq!(
        identify_runtime_tech("eclipse-temurin:17").unwrap().id,
        "java"
    );
    assert_eq!(
        identify_runtime_tech("pm2-root.service").unwrap().id,
        "node"
    );
    assert_eq!(identify_runtime_tech("/usr/bin/pm2").unwrap().id, "node");
    assert!(
        identify_runtime_tech("node-exporter").is_none(),
        "node_exporter 是目录条目，不是运行时"
    );
    assert!(
        identify_runtime_tech("my-node-app").is_none(),
        "精确匹配不猜前缀"
    );
}

/// 操作系统自带的服务必须被认出来，否则"Linux 自己跑的东西"会混进项目列表。
#[test]
fn operating_system_units_are_recognised() {
    for unit in [
        "sshd.service",
        "cron.service",
        "systemd-journald.service",
        "systemd-logind.service",
        "dbus.service",
        "getty@tty1.service",
        "user@1000.service",
        "containerd.service",
        "docker.service",
        "kubelet.service",
        "nfs-server.service",
    ] {
        assert!(is_os_unit(unit), "{unit} 必须是系统自带服务");
    }
    assert!(!is_os_unit("my-app.service"));
    assert!(!is_os_unit("nginx.service"));
    assert!(!is_os_unit("mysql-backup-worker.service"));
}

/// 一个 k8s 集群里的容器，名字会暴露它的归属 —— 这是在同一次 `docker ps`
/// 里区分"普通容器"与"k8s Pod 容器"的唯一依据。
#[test]
fn kubernetes_container_names_reveal_their_pod() {
    let parsed = parse_k8s_container_name("k8s_nginx_nginx-deploy-7d4b9_default_abc123_0")
        .expect("k8s 容器名必须可解析");
    assert_eq!(parsed.container, "nginx");
    assert_eq!(parsed.pod, "nginx-deploy-7d4b9");
    assert_eq!(parsed.namespace, "default");
    assert!(!parsed.is_sandbox);
    assert_eq!(parsed.qualified_name(), "default/nginx-deploy-7d4b9/nginx");

    // POD 沙箱容器不代表任何服务。
    let sandbox =
        parse_k8s_container_name("k8s_POD_nginx-deploy-7d4b9_default_abc123_0").expect("沙箱");
    assert!(sandbox.is_sandbox);
    assert_eq!(sandbox.qualified_name(), "default/nginx-deploy-7d4b9");

    // 普通容器不是 k8s 的。
    assert!(parse_k8s_container_name("my-nginx").is_none());
    assert!(parse_k8s_container_name("docker_nginx").is_none());
}

#[test]
fn operating_system_directories_are_not_projects() {
    for path in [
        "/usr/lib/python3/dist-packages/requests",
        "/usr/local/lib/node_modules/npm",
        "/usr/share/nginx/html",
        "/var/lib/docker/overlay2/abc",
        "/etc/nginx",
        "/snap/core20/current",
    ] {
        assert!(is_system_path(path), "{path} 必须是系统目录");
        assert!(
            is_plausible_project_root(path).is_err(),
            "{path} 不该成为项目候选"
        );
    }
    // 这些是合法的项目根，不能被误伤。
    for path in [
        "/home/deploy/api",
        "/srv/order-service",
        "/opt/apps/gateway",
        "/var/www/html",
        "/data/projects/web",
        "/usr/local/myapp",
    ] {
        assert!(!is_system_path(path), "{path} 不是系统目录");
        assert!(
            is_plausible_project_root(path).is_ok(),
            "{path} 必须是合法项目根：{:?}",
            is_plausible_project_root(path)
        );
    }
}

#[test]
fn dependency_directories_are_rejected_at_any_depth() {
    for path in [
        "/srv/app/node_modules/left-pad",
        "/srv/app/.venv/lib/python3.11/site-packages/django",
        "/root/.nvm/versions/node/v20/bin",
        "/home/u/.cache/yarn/v6/npm-lodash",
    ] {
        assert!(is_runtime_dependency_path(path), "{path} 必须是依赖目录");
        assert!(is_plausible_project_root(path).is_err());
    }
}

#[test]
fn well_known_ports_name_their_service() {
    assert_eq!(port_hint(3306), Some("MySQL"));
    assert_eq!(port_hint(6379), Some("Redis"));
    assert_eq!(port_hint(5432), Some("PostgreSQL"));
    assert_eq!(port_hint(27017), Some("MongoDB"));
    // 端口可以随人改，不认识的端口绝不硬猜。
    assert_eq!(port_hint(8080), None);
    assert_eq!(port_hint(3000), None);
}

/// 配置路径只能做辅助识别，覆盖原有 6 组即可。
#[test]
fn config_paths_map_to_services() {
    assert_eq!(
        identify_config_path("/etc/mysql/my.cnf").unwrap().id,
        "mysql"
    );
    assert_eq!(
        identify_config_path("/etc/postgresql/16/main").unwrap().id,
        "postgres"
    );
    assert_eq!(
        identify_config_path("/etc/redis/redis.conf").unwrap().id,
        "redis"
    );
    assert_eq!(
        identify_config_path("/etc/nginx/nginx.conf").unwrap().id,
        "nginx"
    );
    assert_eq!(
        identify_config_path("/etc/mongod.conf").unwrap().id,
        "mongodb"
    );
    assert_eq!(
        identify_config_path("/etc/rabbitmq/rabbitmq.conf")
            .unwrap()
            .id,
        "rabbitmq"
    );
    assert!(identify_config_path("/srv/app/config.json").is_none());
}

/// 每条目录条目都要有完整的人类可读信息（新增条目忘了填 label 会挂）。
#[test]
fn catalog_entries_are_well_formed() {
    for entry in CATALOG {
        assert!(!entry.id.is_empty());
        assert!(!entry.label.is_empty());
        assert!(
            !entry.image_aliases.is_empty()
                || !entry.unit_aliases.is_empty()
                || !entry.executable_aliases.is_empty()
                || !entry.config_patterns.is_empty(),
            "{} 必须至少提供一种识别证据",
            entry.id
        );
        assert!(
            matches!(entry.group, SG::Application) == false,
            "目录里不能有业务应用条目"
        );
    }
    // ID 必须唯一。
    let mut ids: Vec<&str> = CATALOG.iter().map(|e| e.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), CATALOG.len(), "目录 ID 必须唯一");
}
