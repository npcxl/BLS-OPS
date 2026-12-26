//! Multi-round autonomous tool execution loop.

use std::future::Future;
use std::pin::Pin;

use rust_ops_ai::{AiError, ChatTurn, OpenAiClient};
use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
use rust_ops_common::ids::ToolCallId;
use tokio_util::sync::CancellationToken;

use crate::permission::{evaluate_invocation, Decision, PermissionMode};
use crate::tools::{parse_tool_call, tool_schemas, ToolInvocation};

use crate::context::{prepare_input, Progress};
mod team;

/// Result returned by a tool executor to the model and the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    /// Whether the tool actually succeeded.
    pub success: bool,
    /// Evidence text fed back to the model.
    pub content: String,
    /// A verified, display-only service list. Never copied into the model history.
    pub service_card: Option<String>,
}

impl ToolOutcome {
    /// Creates a successful outcome.
    pub fn success(content: impl Into<String>) -> Self {
        Self {
            success: true,
            content: content.into(),
            service_card: None,
        }
    }

    /// Creates a failed outcome with a real/reported reason.
    pub fn failure(content: impl Into<String>) -> Self {
        Self {
            success: false,
            content: content.into(),
            service_card: None,
        }
    }
}

/// Executes validated tool invocations against the bound environment.
///
/// Implementations must not invent results: every field comes from the real
/// SSH/SFTP operation or is reported as an error.
pub trait ToolExecutor: Send + Sync {
    /// Real environment context injected into the system prompt (bound server
    /// identity and current connection state).
    fn environment_summary(&self) -> String;

    /// No implicit approval for executors without a UI (including scheduled checks).
    fn confirm<'a>(
        &'a self,
        _: ToolCallId,
        _: &'a ToolInvocation,
        _: String,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async { false })
    }
    /// Extra capabilities are advertised only when explicitly configured.
    fn extend_schema(&self, _: &mut serde_json::Value) {}
    /// Executes one invocation.
    fn execute<'a>(
        &'a self,
        invocation: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>>;
}

/// Callbacks for streamed text and visible tool steps.
pub trait AgentObserver: Send {
    /// Explicit, user-authored additions for this run. Never interrupt a tool batch.
    fn take_supplements(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// Current request after packing the input.
    fn on_context(&mut self, _tokens: usize, _compacted: bool) {}
    /// New assistant text chunk.
    fn on_delta(&mut self, delta: &str);
    /// Step started or reached a terminal state.
    fn on_step(&mut self, step: &AgentToolStep);
}

/// Successful completion of one agent run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentReply {
    /// Full assistant text accumulated during the run.
    pub content: String,
    /// Model that produced the reply.
    pub model: String,
    /// Number of model rounds used.
    pub rounds: usize,
    /// Number of tool calls executed.
    pub tool_calls: usize,
}

/// Errors that terminate the agent run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    /// Model transport/protocol failure.
    #[error("{0}")]
    Ai(#[from] AiError),
    /// Repeated calls returned the same evidence without making progress.
    #[error("相同的操作和结果已连续重复，任务已暂停。请调整目标或提供新线索。")]
    Stalled,
}

const TOOL_OUTPUT_LIMIT: usize = 12_000;

fn tail_truncate(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let skip = count - max_chars;
    let tail: String = text.chars().skip(skip).collect();
    format!("…（前 {skip} 字符已省略，保留尾部）\n{tail}")
}

fn system_prompt(mode: PermissionMode, executor_context: &str) -> String {
    format!(
        "你是 BLS-OPS 的自主运维 Agent。请根据真实环境证据调查并回答用户目标。\n\
         规则：\n\
         1. 先确认当前绑定的服务器与连接状态（必要时调用 server_info），再根据实际输出选择下一步工具。\n\
         2. 只能通过提供的工具获取服务器事实；禁止编造命令输出、退出码、服务状态或文件内容。\n\
         3. 明确区分：已验证事实（附命令/文件证据）、合理推断、未知信息。\n\
         4. 信息不足时继续调用只读工具调查；遇到被拒绝的命令或工具失败，遵守决定，禁止通过换写法绕过审批。修改前核对目标并备份，完成后单独验证。\n\
         5. 本轮服务器执行权限：{}。只以本轮权限为准，不能沿用旧回复的权限判断。只读检查不等于只读权限。提问只问缺少的目标或选择，不要推测权限。\n\
         6. 最终回答使用简洁中文，列出关键证据（实际命令/结果）和仍需关注的问题。\n\
         环境说明：{}",
        mode.label(),
        executor_context
    )
}

/// Runs the autonomous loop until the model produces a final answer.
pub async fn run_agent(
    client: &OpenAiClient,
    executor: &dyn ToolExecutor,
    permission: PermissionMode,
    turns: Vec<ChatTurn>,
    cancel: &CancellationToken,
    observer: &mut dyn AgentObserver,
) -> Result<AgentReply, AgentError> {
    run_loop(
        client,
        executor,
        permission,
        turns,
        cancel,
        observer,
        Scope::Single,
    )
    .await
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Single,
    Work,
    Inspector,
}

/// Interactive Work can delegate independent investigations to read-only agents.
/// Each worker receives only its assignment and the existing server binding.
pub async fn run_work_agent(
    client: &OpenAiClient,
    executor: &dyn ToolExecutor,
    permission: PermissionMode,
    turns: Vec<ChatTurn>,
    cancel: &CancellationToken,
    observer: &mut dyn AgentObserver,
) -> Result<AgentReply, AgentError> {
    run_loop(
        client,
        executor,
        permission,
        turns,
        cancel,
        observer,
        Scope::Work,
    )
    .await
}
async fn run_loop(
    client: &OpenAiClient,
    executor: &dyn ToolExecutor,
    permission: PermissionMode,
    turns: Vec<ChatTurn>,
    cancel: &CancellationToken,
    observer: &mut dyn AgentObserver,
    scope: Scope,
) -> Result<AgentReply, AgentError> {
    let mut messages: Vec<ChatTurn> = Vec::new();
    let mut saw_system = false;
    let context = executor.environment_summary();
    for turn in turns {
        if turn.role == "system" {
            if !saw_system {
                messages.push(ChatTurn::new("system", system_prompt(permission, &context)));
                saw_system = true;
            }
        } else {
            messages.push(ChatTurn::new(turn.role, turn.content));
        }
    }
    if !saw_system {
        messages.insert(
            0,
            ChatTurn::new("system", system_prompt(permission, &context)),
        );
    }
    let mut schema = tool_schemas();
    if scope != Scope::Inspector {
        executor.extend_schema(&mut schema);
    }
    if scope == Scope::Work {
        team::extend(&mut schema);
        crate::plan::extend(&mut schema);
        crate::question::extend(&mut schema);
    }
    let mut accumulated = String::new();
    let mut tool_count = 0usize;

    let plan_key = ToolCallId::new();
    let mut round = 0;
    let mut progress = Progress::default();
    loop {
        round += 1;
        if round > 1 && !cancel.is_cancelled() {
            for text in observer.take_supplements() {
                messages.push(ChatTurn::new("user", text));
            }
        }
        let (tokens, compacted) = prepare_input(&mut messages, Some(&schema));
        observer.on_context(tokens, compacted);
        if cancel.is_cancelled() {
            return Err(AgentError::Ai(AiError::Cancelled));
        }
        let round_start = accumulated.len();
        let reply = client
            .chat_stream_with_tools(messages.clone(), Some(schema.clone()), cancel, |delta| {
                accumulated.push_str(delta);
                observer.on_delta(delta);
            })
            .await?;
        if reply.tool_calls.is_empty() {
            let content = if accumulated.trim().is_empty() {
                reply.content.trim().to_owned()
            } else {
                accumulated.trim().to_owned()
            };
            return Ok(AgentReply {
                content,
                model: reply.model,
                rounds: round,
                tool_calls: tool_count,
            });
        }
        if accumulated.len() > round_start && !accumulated.ends_with('\n') {
            accumulated.push_str("\n\n");
            observer.on_delta("\n\n");
        }
        let start = messages.len();
        messages.push(reply.assistant_turn());
        // Clarification takes precedence over every operation in a mixed response.
        // Even a malformed question must not let a sibling write slip through.
        let asking = scope == Scope::Work
            && reply
                .tool_calls
                .iter()
                .any(|c| c.name == crate::question::NAME);
        for call in reply.tool_calls {
            if cancel.is_cancelled() {
                return Err(AgentError::Ai(AiError::Cancelled));
            }
            if asking {
                if call.name == crate::question::NAME {
                    if let Some(question) = crate::question::Question::parse(&call.arguments) {
                        observer.on_step(&question.step());
                        accumulated.push_str(&question.transcript());
                        return Ok(AgentReply {
                            content: accumulated.trim().to_owned(),
                            model: reply.model,
                            rounds: round,
                            tool_calls: tool_count,
                        });
                    }
                }
                messages.push(ChatTurn::tool_result(
                    call.id,
                    "尚未执行。请单独提出一个简短问题，可附最多五个不同的选项。",
                ));
                continue;
            }
            if scope == Scope::Work && call.name == crate::plan::NAME {
                let result = crate::plan::update(plan_key, &call.arguments, observer);
                messages.push(ChatTurn::tool_result(call.id, result));
                continue;
            }
            tool_count += 1;
            if scope == Scope::Work && call.name == team::NAME {
                let content =
                    team::inspect(client, executor, &call.arguments, cancel, observer).await?;
                messages.push(ChatTurn::tool_result(call.id, content));
                continue;
            }
            let step_id = ToolCallId::new();
            let invocation = match parse_tool_call(&call) {
                Ok(invocation) => invocation,
                Err(reason) => {
                    let step = AgentToolStep {
                        context: None,
                        content_offset: 0,
                        elapsed_ms: None,
                        step_id,
                        tool: call.name.clone(),
                        summary: "参数解析失败".to_owned(),
                        status: AgentToolStatus::Failed,
                        output: reason.clone(),
                    };
                    observer.on_step(&step);
                    messages.push(ChatTurn::tool_result(call.id, reason));
                    continue;
                }
            };
            if scope == Scope::Inspector
                && matches!(
                    invocation,
                    ToolInvocation::SearchTools { .. } | ToolInvocation::UseTool { .. }
                )
            {
                messages.push(ChatTurn::tool_result(
                    call.id,
                    "子代理仅允许使用当前服务器上的只读工具",
                ));
                continue;
            }
            let summary = invocation.summary();
            let label = invocation.tool_name();
            observer.on_step(&AgentToolStep {
                context: None,
                content_offset: 0,
                elapsed_ms: None,
                step_id,
                tool: invocation.tool_name().to_owned(),
                summary: summary.clone(),
                status: AgentToolStatus::Running,
                output: String::new(),
            });
            let mut failure = AgentToolStatus::Failed;
            let outcome = match evaluate_invocation(permission, &invocation) {
                Decision::Allow => executor.execute(invocation).await,
                Decision::Deny(reason) => {
                    failure = AgentToolStatus::Blocked;
                    ToolOutcome::failure(format!("操作被权限策略拒绝：{reason}"))
                }
                Decision::Confirm(reason) => {
                    let approved = tokio::select! {
                        _=cancel.cancelled()=>false,
                        result=executor.confirm(step_id,&invocation,reason)=>result
                    };
                    if approved && !cancel.is_cancelled() {
                        executor.execute(invocation).await
                    } else {
                        failure = AgentToolStatus::Unapproved;
                        ToolOutcome::failure("本次操作未获批准，已跳过，请勿重复请求同一操作")
                    }
                }
            };
            observer.on_step(&AgentToolStep {
                context: None,
                content_offset: 0,
                elapsed_ms: None,
                step_id,
                tool: label.to_owned(),
                summary,
                status: if outcome.success {
                    AgentToolStatus::Succeeded
                } else {
                    failure
                },
                output: if outcome.success && label == "service_snapshot" {
                    outcome
                        .service_card
                        .unwrap_or_else(|| outcome.content.clone())
                } else {
                    tail_truncate(&outcome.content, 2000)
                },
            });
            if cancel.is_cancelled() {
                return Err(AgentError::Ai(AiError::Cancelled));
            }
            let content = if outcome.success {
                outcome.content
            } else {
                format!("ERROR: {}", outcome.content)
            };
            messages.push(ChatTurn::tool_result(
                call.id,
                tail_truncate(&content, TOOL_OUTPUT_LIMIT),
            ));
        }
        if progress.stalled(&messages[start..]) {
            return Err(AgentError::Stalled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_ai::{AiClientConfig, OpenAiClient};
    use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct RecordingObserver {
        supplemental: Vec<String>,
        deltas: String,
        steps: Vec<AgentToolStep>,
    }

    impl AgentObserver for RecordingObserver {
        fn take_supplements(&mut self) -> Vec<String> {
            std::mem::take(&mut self.supplemental)
        }
        fn on_delta(&mut self, delta: &str) {
            self.deltas.push_str(delta);
        }

        fn on_step(&mut self, step: &AgentToolStep) {
            if let Some(existing) = self
                .steps
                .iter_mut()
                .find(|item| item.step_id == step.step_id)
            {
                *existing = step.clone();
            } else {
                self.steps.push(step.clone());
            }
        }
    }

    struct MockExecutor {
        calls: Mutex<Vec<ToolInvocation>>,
        replies: Mutex<Vec<ToolOutcome>>,
    }

    impl ToolExecutor for MockExecutor {
        fn environment_summary(&self) -> String {
            "绑定服务器 ID=test name=web host=10.0.0.1".to_owned()
        }

        fn execute<'a>(
            &'a self,
            invocation: ToolInvocation,
        ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
            Box::pin(async move {
                self.calls.lock().expect("lock").push(invocation);
                let mut replies = self.replies.lock().expect("lock");
                if replies.is_empty() {
                    ToolOutcome::success("default-output")
                } else {
                    replies.remove(0)
                }
            })
        }
    }

    async fn spawn_model_server(
        responses: Vec<String>,
        requests: Arc<Mutex<Vec<String>>>,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            for response in responses {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut header_end = None;
                let mut content_length = 0usize;
                loop {
                    let read = match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => read,
                    };
                    buffer.extend_from_slice(&chunk[..read]);
                    if header_end.is_none() {
                        if let Some(pos) =
                            buffer.windows(4).position(|window| window == b"\r\n\r\n")
                        {
                            header_end = Some(pos + 4);
                            let headers = String::from_utf8_lossy(&buffer[..pos]);
                            for line in headers.lines() {
                                if let Some((name, value)) = line.split_once(':') {
                                    if name.eq_ignore_ascii_case("content-length") {
                                        content_length = value.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buffer.len() >= end + content_length {
                            break;
                        }
                    }
                }
                requests
                    .lock()
                    .expect("lock")
                    .push(String::from_utf8_lossy(&buffer).into_owned());
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{addr}/v1")
    }

    fn sse_response(events: &[&str]) -> String {
        let body = events
            .iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect::<String>();
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}data: [DONE]\n\n"
        )
    }

    #[tokio::test]
    async fn clarification_preempts_other_actions_even_in_full_access() {
        let json = serde_json::json!({"choices":[{"delta":{"tool_calls":[
            {"index":0,"id":"one","function":{"name":"run_command","arguments":r#"{"command":"touch /tmp/example"}"#}},
            {"index":1,"id":"two","function":{"name":"ask_user","arguments":r#"{"question":"选择哪个站点？","options":["测试站","正式站"]}"#}}
        ]}}]});
        let requests = Arc::new(Mutex::new(Vec::new()));
        let base_url = spawn_model_server(
            vec![sse_response(&[
                &json.to_string(),
                r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            ])],
            requests,
        )
        .await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".into(),
            api_key: "test-key".into(),
            allow_insecure_http: true,
            timeout_seconds: 4,
        })
        .unwrap();
        let executor = MockExecutor {
            calls: Mutex::new(vec![]),
            replies: Mutex::new(vec![]),
        };
        let mut sink = RecordingObserver {
            supplemental: vec![],
            deltas: String::new(),
            steps: vec![],
        };
        let answer = run_work_agent(
            &client,
            &executor,
            PermissionMode::Full,
            vec![ChatTurn::new("user", "更新站点")],
            &CancellationToken::new(),
            &mut sink,
        )
        .await
        .unwrap();
        assert_eq!(executor.calls.lock().unwrap().len(), 0);
        assert_eq!(
            answer.content,
            crate::question::Question::from_steps(&sink.steps)
                .unwrap()
                .transcript()
        );
    }
    #[tokio::test]
    async fn delegated_checks_cannot_inherit_full_writes_or_recurse() {
        let call = |name: &str, args: serde_json::Value| {
            let json = serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"one","function":{"name":name,"arguments":args.to_string()}}]}}]});
            sse_response(&[
                &json.to_string(),
                r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            ])
        };
        let finish = sse_response(&[
            r#"{"choices":[{"delta":{"content":"结果"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let responses = vec![
            call(
                "parallel_inspections",
                serde_json::json!({"tasks":["磁盘","进程"]}),
            ),
            call("run_command", serde_json::json!({"command":"df -h"})),
            call(
                "run_command",
                serde_json::json!({"command":"touch /tmp/test"}),
            ),
            finish.clone(),
            finish.clone(),
            finish,
        ];
        let requests = Arc::new(Mutex::new(Vec::new()));
        let base_url = spawn_model_server(responses, requests.clone()).await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".into(),
            api_key: "test-key".into(),
            allow_insecure_http: true,
            timeout_seconds: 4,
        })
        .unwrap();
        let executor = MockExecutor {
            calls: Mutex::new(vec![]),
            replies: Mutex::new(vec![]),
        };
        let mut sink = RecordingObserver {
            supplemental: vec![],
            deltas: String::new(),
            steps: vec![],
        };
        run_work_agent(
            &client,
            &executor,
            PermissionMode::Full,
            vec![ChatTurn::new("user", "主任务历史")],
            &CancellationToken::new(),
            &mut sink,
        )
        .await
        .unwrap();
        assert_eq!(sink.steps.len(), 2);
        assert_eq!(
            sink.steps
                .iter()
                .filter(|step| step.status == AgentToolStatus::Succeeded)
                .count(),
            1
        );
        assert_eq!(executor.calls.lock().unwrap().len(), 1);
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 6);
        for worker in &sent[1..5] {
            assert!(!worker.contains("parallel_inspections") && !worker.contains("主任务历史"));
        }
        assert!(sent[5].contains("default-output"));
    }

    #[tokio::test]
    async fn service_inventory_is_local_and_only_its_summary_reaches_the_model() {
        let first = sse_response(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"server_info","arguments":"{\"view\":\"services\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        let second = sse_response(&[
            r#"{"choices":[{"delta":{"content":"检查完成"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let base_url = spawn_model_server(vec![first, second], requests.clone()).await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".into(),
            api_key: "test-key".into(),
            allow_insecure_http: true,
            timeout_seconds: 10,
        })
        .unwrap();
        let json = serde_json::json!({"items":["private-fixture-detail".repeat(1400)]}).to_string();
        let mut outcome = ToolOutcome::success("limited_summary");
        outcome.service_card = Some(json.clone());
        let executor = MockExecutor {
            calls: Mutex::new(vec![]),
            replies: Mutex::new(vec![outcome]),
        };
        let mut observer = RecordingObserver {
            supplemental: vec![],
            deltas: String::new(),
            steps: vec![],
        };
        run_agent(
            &client,
            &executor,
            PermissionMode::ReadOnly,
            vec![ChatTurn::new("user", "查看服务")],
            &CancellationToken::new(),
            &mut observer,
        )
        .await
        .unwrap();
        assert_eq!(observer.steps.len(), 1);
        assert_eq!(observer.steps[0].tool, "service_snapshot");
        assert_eq!(observer.steps[0].output, json);
        let sent = requests.lock().unwrap();
        assert!(sent[1].contains("limited_summary"));
        assert!(!sent[1].contains("private-fixture-detail"));
    }

    #[tokio::test]
    async fn agent_runs_tool_round_trip_and_feeds_real_result_back() {
        let first = sse_response(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"run_command","arguments":"{\"command\":\"ps aux\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        let second = sse_response(&[
            r#"{"choices":[{"delta":{"content":"已核实 nginx 正在运行"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let base_url = spawn_model_server(vec![first, second], requests.clone()).await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".to_owned(),
            api_key: "test-key".to_owned(),
            allow_insecure_http: true,
            timeout_seconds: 10,
        })
        .expect("client");
        let executor = MockExecutor {
            calls: Mutex::new(Vec::new()),
            replies: Mutex::new(vec![ToolOutcome::success(
                "exit_code: 0\n--- stdout ---\nnginx 1234 root",
            )]),
        };
        let mut observer = RecordingObserver {
            supplemental: vec!["report only the active services".into()],
            deltas: String::new(),
            steps: Vec::new(),
        };
        let reply = run_agent(
            &client,
            &executor,
            PermissionMode::ReadOnly,
            vec![
                ChatTurn::new("system", "old system"),
                ChatTurn::new("user", "检查运行的服务"),
            ],
            &CancellationToken::new(),
            &mut observer,
        )
        .await
        .expect("agent reply");
        assert_eq!(reply.rounds, 2);
        assert_eq!(reply.tool_calls, 1);
        assert_eq!(reply.content, "已核实 nginx 正在运行");
        assert!(observer.deltas.contains("已核实"));
        assert_eq!(observer.steps.len(), 1);
        assert_eq!(observer.steps[0].tool, "run_command");
        assert_eq!(observer.steps[0].status, AgentToolStatus::Succeeded);
        assert!(observer.steps[0].output.contains("nginx 1234"));
        let calls = executor.calls.lock().expect("calls");
        assert_eq!(
            calls.as_slice(),
            &[ToolInvocation::RunCommand {
                command: "ps aux".to_owned(),
                timeout_seconds: 30,
            }]
        );
        let captured = requests.lock().expect("requests");
        assert_eq!(captured.len(), 2);
        assert!(captured[0].contains("tools"));
        assert!(!captured[0].contains("report only the active services"));
        assert_eq!(
            captured[1]
                .matches("report only the active services")
                .count(),
            1
        );
        assert!(observer.supplemental.is_empty());
        assert!(captured[1].contains("tool_call_id"));
        assert!(captured[1].contains("nginx 1234 root"));
        assert!(captured[1].contains("已核实") || captured[1].contains("tool_calls"));
    }

    #[tokio::test]
    async fn read_only_mode_rejects_mutating_command_and_executor_is_not_called() {
        let first = sse_response(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"run_command","arguments":"{\"command\":\"systemctl restart nginx\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        let second = sse_response(&[
            r#"{"choices":[{"delta":{"content":"该操作在只读模式下被拒绝"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let base_url = spawn_model_server(vec![first, second], requests.clone()).await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".to_owned(),
            api_key: "test-key".to_owned(),
            allow_insecure_http: true,
            timeout_seconds: 10,
        })
        .expect("client");
        let executor = MockExecutor {
            calls: Mutex::new(Vec::new()),
            replies: Mutex::new(Vec::new()),
        };
        let mut observer = RecordingObserver {
            supplemental: vec![],
            deltas: String::new(),
            steps: Vec::new(),
        };
        let reply = run_agent(
            &client,
            &executor,
            PermissionMode::ReadOnly,
            vec![ChatTurn::new("user", "重启 nginx")],
            &CancellationToken::new(),
            &mut observer,
        )
        .await
        .expect("agent reply");
        assert_eq!(reply.content, "该操作在只读模式下被拒绝");
        assert!(executor.calls.lock().expect("calls").is_empty());
        assert_eq!(observer.steps[0].status, AgentToolStatus::Blocked);
        assert!(observer.steps[0].output.contains("只读模式"));
        let captured = requests.lock().expect("requests");
        assert!(captured[1].contains("操作被权限策略拒绝"));
    }
}
