use super::*;
use crate::resources::Observed;
use rust_ops_common::{events::StepContext, ids::ServerId};

fn step(server: ServerId, cmd: &str, stdout: &str) -> AgentToolStep {
    AgentToolStep {
        context: Some(StepContext {
            server,
            batch: 1,
            phase: None,
            read_only: Some(true),
            skill_id: Some("cluster".into()),
            deployment: None,
        }),
        content_offset: 0,
        elapsed_ms: None,
        step_id: ToolCallId::new(),
        tool: "run_command".into(),
        summary: cmd.into(),
        status: AgentToolStatus::Succeeded,
        output: format!(
            "exit_code: 0\ntruncated: false\n--- stdout ---\n{stdout}\n--- stderr ---\n"
        ),
    }
}

const SERVICES: &str = "NAMESPACE NAME TYPE CLUSTER-IP EXTERNAL-IP PORT(S) AGE SELECTOR
default bls-server NodePort 10.0.0.1 <none> 7001:30701/TCP 2d app=bls
dns service/dns ClusterIP 10.0.0.3 <none> 53/UDP,53/TCP 2d app=dns

NAMESPACE NAME READY STATUS RESTARTS AGE
dns pod/dns 1/1 Running 0 2d";

#[test]
fn reads_service_rows_only_with_no_health_inference() {
    let (rows, partial) = table(SERVICES);
    assert!(!partial);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "default/bls-server");
    assert_eq!(rows[0].ports, "7001:30701/TCP");
    assert_eq!(rows[1].name, "dns/dns");
    let (rows,partial)=table("NAME TYPE CLUSTER-IP EXTERNAL-IP PORT(S) AGE\nsvc/api LoadBalancer 10.0.0.1 <pending> 443/TCP 1d\npartial line");
    assert!(partial);
    assert_eq!(rows[0].name, "api");
    assert_eq!(rows[0].address, "10.0.0.1 · <pending>");
}

#[test]
fn inventory_requires_the_right_request_and_a_bound_completed_command() {
    assert!(requested("查看我的k8s服务"));
    for query in [
        "部署 k8s 服务",
        "不用查看k8s服务",
        "查看K8s服务，只要文字",
        "查看nginx服务",
    ] {
        assert!(!requested(query), "{query}");
    }
    let mut s = step(
        ServerId::new(),
        "kubectl get services -A",
        "No resources found",
    );
    assert!(Inventory::from_steps(&[s.clone()]).unwrap().empty);
    s.output = s.output.replace("truncated: false", "truncated: true");
    let observed = Inventory::from_steps(&[s.clone()]).unwrap();
    assert!(observed.partial && !observed.empty);
    s.output = s.output.replace("exit_code: 0", "exit_code: 1");
    assert!(Inventory::from_steps(&[s.clone()]).is_none());
    s = step(ServerId::new(), "kubectl get svc", SERVICES);
    s.status = AgentToolStatus::Failed;
    assert!(Inventory::from_steps(&[s.clone()]).is_none());
    s.status = AgentToolStatus::Succeeded;
    s.context = None;
    assert!(Inventory::from_steps(&[s]).is_none());
}

fn snapshot(server: ServerId, docker_only: bool) -> AgentToolStep {
    let names: &[&str] = if docker_only {
        &["bls-nginx", "neventec-nginx", "api"]
    } else {
        &["ssh.service"]
    };
    let data = Snapshot {
        server,
        docker_only,
        label: "jd-001".into(),
        partial: false,
        count: names.len(),
        items: names
            .iter()
            .enumerate()
            .map(|(i, name)| Observed {
                name: name.to_string(),
                kind: if docker_only { "Docker" } else { "systemd" }.into(),
                state: "running".into(),
                identity: format!("{:064x}", i + 1),
                ..Default::default()
            })
            .collect(),
    };
    AgentToolStep {
        tool: "service_snapshot".into(),
        output: serde_json::to_string(&data).unwrap(),
        ..step(server, "", "")
    }
}

#[test]
fn accepted_follow_up_keeps_k8s_and_nginx_results_in_order_even_on_replay() {
    let server = ServerId::new();
    let k = step(
        server,
        "command -v kubectl && kubectl get svc -A -o wide",
        SERVICES,
    );
    let follow = AgentToolStep {
        tool: steering::RECEIPT.into(),
        output: "查看nginx服务".into(),
        ..step(server, "追加消息", "")
    };
    let next = "K8s 查询已完成，接下来查看 Nginx。";
    let mut msg = ChatMessageView {
        id: MessageId::new(),
        role: "assistant".into(),
        content: next.into(),
        model: String::new(),
        created_at: 0,
        streaming: true,
        cancelled: false,
        error: None,
        sent_access: None,
        steps: vec![
            k.clone(),
            follow,
            snapshot(server, false),
            snapshot(server, true),
        ],
        previews: Default::default(),
        history_layout: Default::default(),
    };
    for item in &mut msg.steps[2..] {
        item.content_offset = next.len();
    }
    let query = "查看我的k8s服务";
    let mut live = build_render_message_with_request(&msg, query);
    msg.content.push_str("\n\n| 容器 | 已运行 | 宿主机端口 → 容器端口 |\n|---|---|---|\n| bls-nginx | 约 4 周 | 80 → 80 |\n| neventec-nginx | 约 3 周 | 8088 → 80 |");
    assert!(live.append_delta(&msg));
    msg.streaming = false;
    msg.steps = serde_json::from_str(&serde_json::to_string(&msg.steps).unwrap()).unwrap();
    let replay = build_render_message_with_request(&msg, query);
    assert_eq!(live.presentation, replay.presentation);
    assert_eq!(live.parts, replay.parts);
    assert!(matches!(&replay.parts[1],timeline::Part::Supplement(t) if t=="查看nginx服务"));
    let first = replay.presentation.at(0);
    let cluster = first.kubernetes.as_ref().unwrap();
    assert_eq!(cluster.step, k.step_id);
    assert_eq!(cluster.rows.len(), 2);
    assert!(first.service.is_none());
    let end = replay.parts.len() - 1;
    let second = replay.presentation.at(end);
    assert!(second.kubernetes.is_none());
    assert_eq!(second.service, Some(msg.steps[3].step_id.to_string()));
    let list = second.instances.as_ref().unwrap();
    let (data, history) = replay.presentation.instances_for(&list.key).unwrap();
    assert!(!history);
    assert_eq!(data.server, server);
    assert_eq!(
        data.items
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>(),
        ["bls-nginx", "neventec-nginx"]
    );
    let timeline::Part::Text(blocks) = &replay.parts[end] else {
        panic!("missing answer")
    };
    assert!(report::repeated_table(&blocks[0], &replay, end));
    assert!(!report::repeated_table(&blocks[0], &replay, 0));
    msg.steps.truncate(2);
    msg.steps[0] = snapshot(server, true);
    let no_new_result = build_render_message_with_request(&msg, "查看nginx服务");
    assert!(no_new_result.presentation.at(0).instances.is_some());
    assert!(no_new_result
        .presentation
        .at(no_new_result.parts.len() - 1)
        .instances
        .is_none());
}
