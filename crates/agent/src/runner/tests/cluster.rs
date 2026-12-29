use super::*;
use rust_ops_common::ids::ServerId;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Node {
    id: ServerId,
    approvals: AtomicUsize,
    allow: bool,
    calls: AtomicUsize,
}
impl ToolExecutor for Node {
    fn inspection_id(&self) -> Option<ServerId> {
        Some(self.id)
    }
    fn environment_summary(&self) -> String {
        "mock".into()
    }
    fn confirm_group<'a>(
        &'a self,
        _: ToolCallId,
        _: &'a ToolInvocation,
        _: String,
        remaining: Vec<(ToolCallId, ToolInvocation)>,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        assert!(remaining.is_empty(), "consent cannot cross nodes");
        self.approvals.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { self.allow })
    }
    fn execute<'a>(
        &'a self,
        _: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { ToolOutcome::success("mock") })
    }
}
struct Fleet([Node; 2]);
impl ToolExecutor for Fleet {
    fn cluster_mode(&self) -> bool {
        true
    }
    fn inspection_names(&self) -> Vec<&str> {
        vec!["s1", "s2"]
    }
    fn inspection_target(&self, name: &str) -> Option<&dyn ToolExecutor> {
        match name {
            "s1" => Some(&self.0[0]),
            "s2" => Some(&self.0[1]),
            _ => None,
        }
    }
    fn environment_summary(&self) -> String {
        "mock fleet".into()
    }
    fn execute<'a>(
        &'a self,
        _: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        panic!("implicit host")
    }
}
async fn simulate(mode: PermissionMode, args: &[&str]) -> (Fleet, Vec<AgentToolStep>) {
    let calls:Vec<_>=args.iter().enumerate().map(|(i,arg)| json!({"index":i,"id":format!("call_{i}"),"function":{"name":"run_command","arguments":arg}})).collect();
    let event = json!({"choices":[{"delta":{"tool_calls":calls}}]}).to_string();
    let first = sse_response(&[
        &event,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
    ]);
    run(mode, vec![first, finish()]).await
}
fn finish() -> String {
    sse_response(&[
        r#"{"choices":[{"delta":{"content":"done"}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
    ])
}
async fn run(mode: PermissionMode, responses: Vec<String>) -> (Fleet, Vec<AgentToolStep>) {
    let fleet = Fleet([
        Node {
            allow: true,
            ..Default::default()
        },
        Node::default(),
    ]);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let base_url = spawn_model_server(responses, requests.clone()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub".into(),
        api_key: "fake".into(),
        allow_insecure_http: true,
        timeout_seconds: 10,
    })
    .unwrap();
    let mut observer = RecordingObserver {
        steps: vec![],
        supplemental: vec![],
        deltas: String::new(),
    };
    run_work_agent(
        &client,
        &fleet,
        mode,
        vec![ChatTurn::new("user", "对两台机器执行指定操作")],
        &CancellationToken::new(),
        &mut observer,
    )
    .await
    .unwrap();
    let req = requests.lock().unwrap();
    assert!(req[0].contains("\"node\"") && req[0].contains("\"s2\""));
    (fleet, observer.steps)
}

#[tokio::test]
async fn single_turn_dispatches_only_to_explicit_members() {
    let (fleet, steps) = simulate(
        PermissionMode::ReadOnly,
        &[
            r#"{"node":"s2","command":"uptime"}"#,
            r#"{"node":"s1","command":"uptime"}"#,
            r#"{"command":"uptime"}"#,
            r#"{"node":"s3","command":"uptime"}"#,
            r#"{"node":"s1","node":"s2","command":"uptime"}"#,
            r#"{"node":"current","command":"uptime"}"#,
        ],
    )
    .await;
    for node in &fleet.0 {
        assert_eq!(node.calls.load(Ordering::SeqCst), 1);
    }
    let ids: Vec<_> = steps
        .iter()
        .filter_map(|s| s.context.as_ref().map(|c| c.server))
        .collect();
    assert_eq!(ids, vec![fleet.0[1].id, fleet.0[0].id]);
}

#[tokio::test]
async fn one_chat_permission_applies_to_both_nodes_without_sharing_consent() {
    let args = [
        r#"{"node":"s1","command":"systemctl restart nginx"}"#,
        r#"{"node":"s2","command":"systemctl restart nginx"}"#,
    ];
    let (fleet, _) = simulate(PermissionMode::ReadOnly, &args).await;
    for node in &fleet.0 {
        assert_eq!(node.calls.load(Ordering::SeqCst), 0);
        assert_eq!(node.approvals.load(Ordering::SeqCst), 0);
    }
    let (fleet, _) = simulate(PermissionMode::Ask, &args).await;
    for node in &fleet.0 {
        assert_eq!(node.approvals.load(Ordering::SeqCst), 1);
    }
    assert_eq!(fleet.0[0].calls.load(Ordering::SeqCst), 1);
    assert_eq!(fleet.0[1].calls.load(Ordering::SeqCst), 0);
    let (fleet, _) = simulate(
        PermissionMode::Full,
        &[
            r#"{"node":"s1","command":"touch /tmp/mark"}"#,
            r#"{"node":"s2","command":"touch /tmp/mark"}"#,
        ],
    )
    .await;
    for node in &fleet.0 {
        assert_eq!(node.calls.load(Ordering::SeqCst), 1);
        assert_eq!(node.approvals.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn parallel_checks_require_explicit_targets_and_keep_individual_receipts() {
    let tool = |name: &str, args: serde_json::Value| {
        let event=json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"one","function":{"name":name,"arguments":args.to_string()}}]}}]}).to_string();
        sse_response(&[
            &event,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ])
    };
    let (fleet, steps) = run(
        PermissionMode::Full,
        vec![
            tool(
                "parallel_inspections",
                json!({"tasks":[{"task":"disk","server":"s1"},{"task":"cpu"}]}),
            ),
            tool(
                "parallel_inspections",
                json!({"tasks":[{"task":"disk","server":"s1"},{"task":"disk","server":"s2"}]}),
            ),
            tool("run_command", json!({"command":"df -h"})),
            tool("run_command", json!({"command":"df -h"})),
            finish(),
            finish(),
            finish(),
        ],
    )
    .await;
    assert_eq!(steps.len(), 2);
    for node in &fleet.0 {
        assert_eq!(node.calls.load(Ordering::SeqCst), 1);
        assert!(steps.iter().any(|s| s.tool == "parallel_inspections"
            && s.status == AgentToolStatus::Succeeded
            && s.context.as_ref().is_some_and(|c| c.server == node.id)));
    }
}
