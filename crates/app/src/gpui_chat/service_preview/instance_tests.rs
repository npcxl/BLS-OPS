use super::*;
use rust_ops_common::ids::ToolCallId;
use rust_ops_ui::markdown::MarkdownBlock;

fn container(n: u64, name: &str, image: &str, ports: &[&str]) -> Observed {
    let identity = format!("{n:064x}");
    Observed {
        kind: "Docker".into(),
        name: name.into(),
        state: "running".into(),
        evidence: format!("{identity}\t{name}\trunning\t{image}\tUp 4 days"),
        identity,
        ports: ports.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

fn inventory(server: ServerId, docker_only: bool, items: Vec<Observed>) -> AgentToolStep {
    let data = Snapshot {
        docker_only,
        server,
        label: "aliyun".into(),
        count: items.len(),
        partial: false,
        items,
    };
    AgentToolStep {
        step_id: ToolCallId::new(),
        context: None,
        tool: "service_snapshot".into(),
        status: AgentToolStatus::Succeeded,
        summary: String::new(),
        content_offset: 0,
        elapsed_ms: None,
        output: serde_json::to_string(&data).unwrap(),
    }
}

fn sample() -> ChatMessageView {
    let server = ServerId::new();
    let system = |name: &str| Observed {
        kind: "systemd".into(),
        name: name.into(),
        state: "running".into(),
        identity: name.into(),
        evidence: format!("{name} loaded active running A high performance web server"),
        ..Default::default()
    };
    let full = inventory(
        server,
        false,
        vec![
            system("redis.service"),
            system("nginx.service"),
            container(1, "replaced", "nginx:old", &[]),
        ],
    );
    let latest = inventory(
        server,
        true,
        vec![
            container(2, "metrics", "nginx/nginx-prometheus-exporter:1.0", &[]),
            container(
                3,
                "bls-edge-nginx",
                "nginx:alpine",
                &[
                    "0.0.0.0:80->80/tcp",
                    ":::80->80/tcp",
                    "0.0.0.0:443->443/tcp",
                ],
            ),
            container(
                4,
                "bls-test-web",
                "registry.example.org/library/nginx:alpine",
                &["172.18.0.1:8091->80/tcp"],
            ),
            container(5, "api", "custom:nginx", &[]),
        ],
    );
    ChatMessageView {
        id: MessageId::new(),
        role: "assistant".into(),
        content: "".into(),
        model: "".into(),
        created_at: 0,
        streaming: false,
        cancelled: false,
        error: None,
        sent_access: None,
        steps: vec![full, latest],
        previews: Default::default(),
        history_layout: Default::default(),
    }
}

fn services(source: &ChatMessageView, query: &str) -> Vec<String> {
    let rendered = build_render_message_with_request(source, query);
    if let Some(list) = &rendered.presentation.at(0).instances {
        let (snapshot, history) = lookup(&rendered, &list.key).unwrap();
        assert!(!history);
        return snapshot.items.iter().map(|i| i.name.clone()).collect();
    }
    vec![]
}

#[test]
fn mixed_inventory_keeps_only_current_instances_and_exact_targets() {
    let message = sample();
    for query in [
        "查看所有Nginx服务",
        "看看 nginx 服务状态",
        "查看 NGINX 实例及端口",
        "list nginx instances",
    ] {
        assert_eq!(
            services(&message, query),
            ["nginx.service", "bls-edge-nginx", "bls-test-web"],
            "{query}"
        );
    }
    assert_eq!(
        services(&message, "查看宿主机上的 nginx 服务"),
        ["nginx.service"]
    );
    assert_eq!(
        services(&message, "查看 Docker 里的 nginx 容器"),
        ["bls-edge-nginx", "bls-test-web"]
    );
    let rendered = build_render_message_with_request(&message, "查看 nginx 服务");
    let scope = rendered.presentation.at(0).instances.as_ref().unwrap();
    assert_eq!(
        rendered.presentation.at(0).service,
        Some(message.steps[1].step_id.to_string())
    );
    assert_eq!(scope.data.count, 3);
    let (snapshot, history) = lookup(&rendered, &scope.key).unwrap();
    assert!(!history);
    assert_eq!(snapshot.items[2].identity, format!("{:064x}", 4));
    assert_eq!(snapshot.items[2].ports, ["172.18.0.1:8091->80/tcp"]);
    assert_eq!(
        rendered.service_cards[&message.steps[1].step_id]
            .items
            .len(),
        4
    );
    let mut table = MarkdownBlock::Table {
        header: vec!["实例".into(), "状态".into(), "监听或映射端口".into()],
        rows: [
            "nginx.service（宿主机）",
            "bls-edge-nginx (Docker)",
            "bls-test-web（Docker）",
        ]
        .map(|s| vec![s.to_string(), "运行中".into(), "详情".into()])
        .into(),
    };
    assert!(report::repeated_table(&table, &rendered, 0));
    if let MarkdownBlock::Table { rows, .. } = &mut table {
        rows[0][0] = "redis.service".into();
    }
    assert!(!report::repeated_table(&table, &rendered, 0));
}

#[test]
fn a_background_probe_or_response_text_cannot_create_an_instance() {
    let mut message = sample();
    for query in [
        "更新并部署 nginx",
        "检查 nginx 日志",
        "查看 nginx 配置",
        "不用看 nginx 服务状态",
        "查看 nginx 服务，只要文字",
        "检查 nginx-exporter",
        "查看所有docker服务",
    ] {
        let rendered = build_render_message_with_request(&message, query);
        assert!(rendered.presentation.at(0).instances.is_none(), "{query}");
        if query != "查看所有docker服务" {
            assert!(rendered.presentation.at(0).service.is_none(), "{query}");
        }
    }
    message.content = "nginx.service running".into();
    message.steps[0].tool = "run_command".into();
    message.steps[1].status = AgentToolStatus::Failed;
    assert!(services(&message, "查看nginx服务").is_empty());
}

#[test]
fn separate_hosts_are_never_joined_and_new_docker_inventory_expires_old_rows() {
    let mut message = sample();
    let other = ServerId::new();
    message.steps.push(inventory(
        other,
        true,
        vec![container(20, "gateway", "openresty/openresty:alpine", &[])],
    ));
    assert_eq!(services(&message, "检查nginx服务状态"), ["gateway"]);
    let render = build_render_message_with_request(&message, "查看 nginx 服务");
    let data = &render.presentation.at(0).instances.as_ref().unwrap().data;
    assert!(data.partial);
    assert_eq!(data.server, other);
    message.steps.push(inventory(other, true, vec![]));
    assert!(services(&message, "查看 nginx 服务").is_empty());
}

fn folded_tables(msg: &ChatMessageView, query: &str) -> usize {
    use super::super::virtual_rows::{ChatRowIndex, ChatRowKind};
    let rendered = build_render_message_with_request(msg, query);
    let mut index = ChatRowIndex::default();
    index.rebuild(&[rendered], &|_| false);
    (0..index.len())
        .filter(|i| {
            matches!(
                index.get(*i).unwrap().kind,
                ChatRowKind::TextBlock {
                    service_totals_table: true,
                    ..
                }
            )
        })
        .count()
}

#[test]
fn docker_and_nginx_cards_fold_matching_markdown_only_in_their_own_scope() {
    let server = ServerId::new();
    let mut msg = sample();
    msg.steps = vec![inventory(
        server,
        true,
        vec![
            container(
                1,
                "neventec-nginx",
                "nginx:alpine",
                &["0.0.0.0:8088->80/tcp"],
            ),
            container(
                2,
                "bls-nginx",
                "mirror/library/nginx:1.27-alpine",
                &["80/tcp", "443/tcp"],
            ),
            container(3, "mysql8", "mysql:8", &["3306/tcp"]),
        ],
    )];
    let nginx = "| 容器 | 镜像 | 宿主机端口 → 容器端口 |\n|---|---|---|\n| `bls-nginx` | `mirror/library/nginx:1.27-alpine` | 80 → 80、443 → 443 |\n| `neventec-nginx` | `nginx:alpine` | 8088 → 80 |";
    let docker = "| 容器 | 镜像 | 已运行 |\n|---|---|---|\n| `mysql8` | `mysql:8` | 约 7 天 |\n| `neventec-nginx` | `nginx:alpine` | 约 4 周 |\n| `bls-nginx` | `mirror/library/nginx:1.27-alpine` | 约 3 周 |";
    msg.content = format!("已确认运行状态。\n\n{nginx}\n\n{docker}\n\n注意事项保留。");
    for query in [
        "查看我的docker服务",
        "查看 Docker 容器。",
        "查看docker",
        "list all Docker containers",
    ] {
        let rendered = build_render_message_with_request(&msg, query);
        assert_eq!(
            rendered.presentation.at(0).service,
            Some(msg.steps[0].step_id.to_string()),
            "{query}"
        );
        assert_eq!(folded_tables(&msg, query), 1, "{query}");
    }
    assert_eq!(folded_tables(&msg, "查看nginx服务"), 1);
    assert_eq!(folded_tables(&msg, "查看 Docker 容器，只要文字"), 0);
    assert_eq!(folded_tables(&msg, "更新并部署网站"), 0);
    msg.content = nginx.into();
    assert_eq!(folded_tables(&msg, "查看nginx服务"), 1);
    assert_eq!(folded_tables(&msg, "查看我的docker服务"), 0);
    msg.content = nginx.replace("8088 → 80", "9000 → 80");
    assert_eq!(folded_tables(&msg, "查看nginx服务"), 0);
    msg.content = docker.into();
    assert_eq!(folded_tables(&msg, "查看nginx服务"), 0);
    assert_eq!(folded_tables(&msg, "查看我的docker服务"), 1);
    for alternative in [
        docker.replace("约 7 天", "down").replace("已运行", "状态"),
        docker.replace("已运行", "风险和建议"),
        docker.replace("已运行", "端口风险"),
        docker.replace("已运行", "Report"),
        docker.replace("mysql:8", "mysql:9"),
        docker.replace("mysql8", "not-on-server"),
        docker.replace("mysql8", "bls-nginx"),
    ] {
        msg.content = alternative;
        assert_eq!(folded_tables(&msg, "查看我的docker服务"), 0);
    }
    msg.content = docker.lines().take(4).collect::<Vec<_>>().join("\n");
    msg.streaming = true;
    assert_eq!(folded_tables(&msg, "查看我的docker服务"), 1);
    msg.streaming = false;
    assert_eq!(folded_tables(&msg, "查看我的docker服务"), 0);
    msg.steps.clear();
    msg.content = docker.into();
    assert_eq!(folded_tables(&msg, "查看我的docker服务"), 0);
}
