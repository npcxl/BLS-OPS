//! Multi-round autonomous tool execution loop.

use std::future::Future;
use std::pin::Pin;

use rust_ops_ai::{AiError, ChatTurn, OpenAiClient};
use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
use rust_ops_common::ids::ToolCallId;
use tokio_util::sync::CancellationToken;

use crate::permission::{evaluate_invocation, Decision, PermissionMode};
use crate::tools::{parse_tool_call, tool_schemas, ToolInvocation};

use crate::context::{compact, Progress};

/// Result returned by a tool executor to the model and the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    /// Whether the tool actually succeeded.
    pub success: bool,
    /// Evidence text fed back to the model.
    pub content: String,
}

impl ToolOutcome {
    /// Creates a successful outcome.
    pub fn success(content: impl Into<String>) -> Self {
        Self {
            success: true,
            content: content.into(),
        }
    }

    /// Creates a failed outcome with a real/reported reason.
    pub fn failure(content: impl Into<String>) -> Self {
        Self {
            success: false,
            content: content.into(),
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
         5. 当前权限模式：{}。\n\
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
    executor.extend_schema(&mut schema);
    let mut accumulated = String::new();
    let mut tool_count = 0usize;

    let mut round = 0;
    let mut progress = Progress::default();
    loop {
        round += 1;
        compact(&mut messages);
        if cancel.is_cancelled() {
            return Err(AgentError::Ai(AiError::Cancelled));
        }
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
        let start = messages.len();
        messages.push(ChatTurn::assistant_tool_calls(
            reply.content.clone(),
            reply.tool_calls.clone(),
        ));
        for call in reply.tool_calls {
            if cancel.is_cancelled() {
                return Err(AgentError::Ai(AiError::Cancelled));
            }
            tool_count += 1;
            let step_id = ToolCallId::new();
            let invocation = match parse_tool_call(&call) {
                Ok(invocation) => invocation,
                Err(reason) => {
                    let step = AgentToolStep {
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
            let summary = invocation.summary();
            observer.on_step(&AgentToolStep {
                step_id,
                tool: invocation.tool_name().to_owned(),
                summary: summary.clone(),
                status: AgentToolStatus::Running,
                output: String::new(),
            });
            let outcome = match evaluate_invocation(permission, &invocation) {
                Decision::Allow => executor.execute(invocation).await,
                Decision::Deny(reason) => {
                    ToolOutcome::failure(format!("操作被权限策略拒绝：{reason}"))
                }
                Decision::Confirm(reason) => {
                    let approved = tokio::select! {
                        _=cancel.cancelled()=>return Err(AgentError::Ai(AiError::Cancelled)),
                        result=executor.confirm(&invocation,reason)=>result
                    };
                    if cancel.is_cancelled() {
                        return Err(AgentError::Ai(AiError::Cancelled));
                    }
                    if approved {
                        executor.execute(invocation).await
                    } else {
                        ToolOutcome::failure("本次操作未获批准，已跳过，请勿重复请求同一操作")
                    }
                }
            };
            observer.on_step(&AgentToolStep {
                step_id,
                tool: call.name.clone(),
                summary,
                status: if outcome.success {
                    AgentToolStatus::Succeeded
                } else {
                    AgentToolStatus::Failed
                },
                output: tail_truncate(&outcome.content, 2000),
            });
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
        deltas: String,
        steps: Vec<AgentToolStep>,
    }

    impl AgentObserver for RecordingObserver {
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
        assert_eq!(observer.steps[0].status, AgentToolStatus::Failed);
        assert!(observer.steps[0].output.contains("只读模式"));
        let captured = requests.lock().expect("requests");
        assert!(captured[1].contains("操作被权限策略拒绝"));
    }
}
