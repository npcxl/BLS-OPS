//! Drive the actual Work loop, with a local model stub and a recording executor.
use super::*;
use rust_ops_common::ids::ServerId;

struct Server {
    id: ServerId,
    commands: Mutex<Vec<String>>,
    prompts: Mutex<Vec<String>>,
}
impl ToolExecutor for Server {
    fn environment_summary(&self) -> String {
        "fixture".into()
    }
    fn inspection_id(&self) -> Option<ServerId> {
        Some(self.id)
    }
    fn inspect_executable<'a>(&self, command: &'a str) -> Option<&'a str> {
        command.starts_with("vendorctl ").then_some("vendorctl")
    }
    fn execute<'a>(
        &'a self,
        call: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        Box::pin(async move {
            let ToolInvocation::RunCommand { command, .. } = call else {
                panic!("unexpected invocation")
            };
            let probe = command == "command -v vendorctl";
            self.commands.lock().unwrap().push(command);
            ToolOutcome::success(if probe { "/usr/bin/vendorctl" } else { "ok" })
        })
    }
    fn confirm<'a>(
        &'a self,
        _: ToolCallId,
        call: &'a ToolInvocation,
        _: String,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let ToolInvocation::RunCommand { command, .. } = call else {
                panic!("unexpected approval")
            };
            self.prompts.lock().unwrap().push(command.clone());
            false
        })
    }
}

#[tokio::test]
async fn work_inspects_an_unknown_tool_without_executing_it_or_downgrading_full_access() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut replies: Vec<_> = [
        "vendorctl status web",
        "vendorctl status web",
        "git -C /srv/web check-attr --all -- public/downloads",
        "git -C /srv/web fetch origin main",
        "systemctl stop web",
    ]
    .iter()
    .map(|command| {
        tool(
            "run_command",
            &serde_json::json!({"command":command}).to_string(),
        )
    })
    .collect();
    replies.push(sse_response(&[
        r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#,
    ]));
    let client = OpenAiClient::new(AiClientConfig {
        base_url: spawn_model_server(replies, requests.clone()).await,
        model: "stub".into(),
        api_key: "test-key".into(),
        allow_insecure_http: true,
        timeout_seconds: 5,
    })
    .unwrap();
    let server = Server {
        id: ServerId::new(),
        commands: Mutex::new(Vec::new()),
        prompts: Mutex::new(Vec::new()),
    };
    let mut sink = RecordingObserver {
        supplemental: Vec::new(),
        deltas: String::new(),
        steps: Vec::new(),
    };
    run_work_agent(
        &client,
        &server,
        PermissionMode::Full,
        vec![ChatTurn::new("user", "核对服务与部署仓库")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(
        *server.commands.lock().unwrap(),
        [
            "command -v vendorctl",
            "git -C /srv/web check-attr --all -- public/downloads",
            "git -C /srv/web fetch origin main"
        ]
    );
    assert_eq!(
        *server.prompts.lock().unwrap(),
        ["vendorctl status web", "systemctl stop web"]
    );
    assert!(requests.lock().unwrap()[1].contains("/usr/bin/vendorctl"));
    assert_eq!(
        sink.steps
            .iter()
            .filter(|step| step.status == AgentToolStatus::Succeeded)
            .count(),
        3
    );
}
