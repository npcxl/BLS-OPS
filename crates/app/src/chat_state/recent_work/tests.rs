use super::*;
use crate::test_model::model_turn;
use rust_ops_agent::{
    runner::run_work_agent, AgentObserver, PermissionMode, ToolExecutor, ToolInvocation,
    ToolOutcome,
};
use rust_ops_ai::{AiClientConfig, OpenAiClient};
use rust_ops_common::{
    events::{AgentToolStep, StepContext},
    ids::ToolCallId,
};
use rust_ops_storage::Store;
use serde_json::json;
use std::{future::Future, pin::Pin, sync::Mutex};

const QUESTION: &str = "拉取项目最新代码，然后更新服务";
const GIT: &str = "git -C /srv/finch rev-parse origin/main";

fn step(server: ServerId, summary: &str) -> AgentToolStep {
    AgentToolStep {
        context: Some(StepContext {
            server,
            batch: 1,
            phase: None,
            skill_id: None,
            deployment: None,
            read_only: None,
        }),
        content_offset: 0,
        elapsed_ms: None,
        step_id: ToolCallId::new(),
        tool: "run_command".into(),
        summary: summary.into(),
        status: AgentToolStatus::Succeeded,
        output: "exit_code: 0\ntruncated: false\n--- stdout ---\nprivate-output\n--- stderr ---\n"
            .into(),
    }
}

fn staged(server: ServerId) -> ChatState {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("chat.db"));
    store.init().unwrap();
    let workspace = store.default_workspace().unwrap().id;
    let mut chat = ChatState::load(&store, workspace);
    let session = chat
        .append_user_message(&store, QUESTION)
        .unwrap()
        .session_id;
    let content = format!(
        "{}上次保留了本地分支，已发布 1a2b3c4，域名未核实。",
        "过程记录。".repeat(1500)
    );
    let reply = store
        .append_message(session, "assistant", &content, "fixture")
        .unwrap();
    let mut steps: Vec<_> = (0..27).map(|_| step(server, GIT)).collect();
    steps.push(step(
        server,
        "docker run --rm -v /srv/build:/src -w /src node:22-alpine pnpm run build",
    ));
    store.save_message_steps(reply.id, session, &steps).unwrap();
    let mut chat = ChatState::load(&store, workspace);
    chat.stage_user_message(QUESTION).unwrap();
    chat.begin_assistant_message("fixture".into()).unwrap();
    chat
}

#[test]
fn only_the_retained_reply_on_the_same_target_can_supply_clues() {
    let server = ServerId::new();
    let mut chat = staged(server);
    let raw = chat.prompt_turns();
    assert_eq!(raw.len(), 4);
    assert!(!raw[2].content.contains("/srv/finch") && !raw[2].content.contains("node:22"));
    let mut single = vec![raw[0].clone(), raw[3].clone()];
    chat.add_recent_work(&mut single, server);
    assert_eq!(single, [raw[0].clone(), raw[3].clone()]);
    let mut turns = raw.clone();
    chat.add_recent_work(&mut turns, ServerId::new());
    assert_eq!(turns, raw);
    assert!(crate::conversation_actions::compact(&mut turns, 1));
    chat.add_recent_work(&mut turns, server);
    assert!(turns[1].content.ends_with("Docker 镜像 node:22-alpine"));
    assert_eq!(turns[2].content, QUESTION);
    assert_eq!(chat.prompt_turns(), raw);
    chat.messages[1].cancelled = true;
    let mut turns = raw.clone();
    chat.add_recent_work(&mut turns, server);
    assert_eq!(turns, raw);
    chat.messages[1].cancelled = false;
    chat.messages[1].steps.push(step(ServerId::new(), GIT));
    chat.add_recent_work(&mut turns, server);
    assert_eq!(turns, raw);
}

#[test]
fn ignores_unconfirmed_commands_and_arbitrary_arguments() {
    let server = ServerId::new();
    let mut chat = staged(server);
    let reply = &mut chat.messages[1];
    reply.steps.clear();
    for status in [
        AgentToolStatus::Running,
        AgentToolStatus::Failed,
        AgentToolStatus::Blocked,
        AgentToolStatus::Unapproved,
    ] {
        let mut s = step(server, GIT);
        s.status = status;
        reply.steps.push(s);
    }
    let mut incomplete = step(server, GIT);
    incomplete.output = "exit_code: 0\ntruncated: true\n".into();
    reply.steps.push(incomplete);
    let mut legacy = step(server, GIT);
    legacy.context = None;
    reply.steps.push(legacy);
    for cmd in [
        "echo git -C /srv/fake status",
        "git -C /home/.ssh status",
        "docker run --env token=private node:22",
        "docker run user:private@registry/image:22",
        "cd /srv/place && npm run build…",
    ] {
        reply.steps.push(step(server, cmd));
    }
    let sensitive = format!("git -C /srv/ghp_{} status", "x".repeat(24));
    reply.steps.push(step(server, &sensitive));
    let mut turns = chat.prompt_turns();
    chat.add_recent_work(&mut turns, server);
    assert_eq!(turns, chat.prompt_turns());
}

#[test]
fn keeps_only_literal_working_directories_and_tool_names() {
    assert_eq!(
        route("cd '/srv/finch' && git status --short").as_deref(),
        Some("Git 工作目录 /srv/finch")
    );
    assert_eq!(
        route("cd /srv/finch && cargo build --release").as_deref(),
        Some("Cargo 工作目录 /srv/finch")
    );
    assert!(route("git -C /srv/../etc status").is_none());
}

#[derive(Default)]
struct MockHost(Mutex<Vec<String>>);
impl ToolExecutor for MockHost {
    fn environment_summary(&self) -> String {
        "fixture".into()
    }
    fn execute<'a>(
        &'a self,
        invocation: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        Box::pin(async move {
            self.0.lock().unwrap().push(invocation.summary());
            ToolOutcome::success(format!("{}new-tip-5d6e7f8", " ".repeat(6500)))
        })
    }
}
#[derive(Default)]
struct Trace(usize);
impl AgentObserver for Trace {
    fn on_delta(&mut self, _: &str) {}
    fn on_step(&mut self, _: &AgentToolStep) {}
    fn on_context(&mut self, _: usize, compacted: bool) {
        self.0 += usize::from(compacted);
    }
}

#[tokio::test]
async fn repeated_request_after_reload_keeps_method_and_fresh_evidence_on_the_wire() {
    repeat_with_history(false).await;
}

#[tokio::test]
async fn responses_keeps_the_same_history_without_replaying_tools() {
    repeat_with_history(true).await;
}

async fn repeat_with_history(responses: bool) {
    let server = ServerId::new();
    let chat = staged(server);
    let mut turns = chat.prompt_turns();
    chat.add_recent_work(&mut turns, server);
    let model = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = OpenAiClient::new(AiClientConfig {
        base_url: format!(
            "http://{}/v1{}",
            model.local_addr().unwrap(),
            if responses { "/responses" } else { "" }
        ),
        model: "fixture".into(),
        api_key: "fixture".into(),
        allow_insecure_http: true,
        timeout_seconds: 5,
    })
    .unwrap();
    let requests = tokio::spawn(async move {
        let args = json!({"command":GIT}).to_string();
        let (call, reply) = if responses {
            let event = |item: serde_json::Value| json!({"type":"response.completed","response":{"status":"completed","output":[item]}});
            (
                event(
                    json!({"type":"function_call","call_id":"check","name":"run_command","arguments":args}),
                ),
                event(
                    json!({"type":"message","content":[{"type":"output_text","text":"上游提交有变化。"}]}),
                ),
            )
        } else {
            (
                json!({"tool_calls":[{"id":"check","index":0,"type":"function","function":{"name":"run_command","arguments":args}}]}),
                json!({"content":"上游提交有变化。"}),
            )
        };
        [
            model_turn(&model, call).await,
            model_turn(&model, reply).await,
        ]
    });
    let host = MockHost::default();
    let mut trace = Trace::default();
    let options = rust_ops_ai::run_options::Options {
        history_bytes: 8192,
        ..Default::default()
    };
    let result = rust_ops_ai::run_options::CURRENT
        .scope(
            options,
            run_work_agent(
                &client,
                &host,
                PermissionMode::Full,
                turns,
                &tokio_util::sync::CancellationToken::new(),
                &mut trace,
            ),
        )
        .await
        .unwrap();
    assert_eq!(result.tool_calls, 1);
    assert_eq!(*host.0.lock().unwrap(), [GIT]);
    assert!(trace.0 >= 1);
    for (round, req) in requests.await.unwrap().iter().enumerate() {
        let wire = req[if responses { "input" } else { "messages" }]
            .as_array()
            .unwrap();
        let system = wire[0]["content"].as_str().unwrap();
        assert!(system.contains("实际运行版本"));
        assert!(!system.contains("/srv/finch"));
        let current = wire.iter().rposition(|m| m["role"] == "user").unwrap();
        assert_eq!(wire[current]["content"], QUESTION);
        let previous = &wire[current - 1];
        assert_eq!(previous["role"], "assistant");
        let text = previous["content"].as_str().unwrap();
        for clue in [
            "1a2b3c4",
            "保留了本地分支",
            "域名未核实",
            "/srv/finch",
            "node:22-alpine",
        ] {
            assert_eq!(
                text.matches(clue).count(),
                1,
                "missing or repeated {clue} in round {round}"
            );
        }
        let body = req.to_string();
        assert!(
            !body.contains("private-output")
                && !body.contains("/srv/build")
                && !body.contains("pnpm run build")
        );
        assert_eq!(body.contains("new-tip-5d6e7f8"), round == 1);
    }
}
