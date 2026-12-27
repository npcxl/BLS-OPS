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

async fn spawn_model_server(responses: Vec<String>, requests: Arc<Mutex<Vec<String>>>) -> String {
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
                    if let Some(pos) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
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
    check_inventory("查看服务", ToolInvocation::ServiceSnapshot).await;
}

#[tokio::test]
async fn legacy_list_call_respects_docker_only_request() {
    check_inventory("查看所有docker服务", ToolInvocation::DockerSnapshot).await;
}

async fn check_inventory(prompt: &str, expected: ToolInvocation) {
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
        vec![ChatTurn::new("user", prompt)],
        &CancellationToken::new(),
        &mut observer,
    )
    .await
    .unwrap();
    assert_eq!(observer.steps.len(), 1);
    assert_eq!(*executor.calls.lock().unwrap(), [expected]);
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
