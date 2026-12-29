use super::*;
mod cluster;
mod reviews;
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
    check_question("更新 Nginx 站点", false).await;
}
#[tokio::test]
async fn explicit_grill_only_offers_question_even_in_full_access() {
    check_question("/grill-me 更新 Nginx 站点", true).await;
}
async fn check_question(request: &str, grill: bool) {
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
        requests.clone(),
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
        vec![ChatTurn::new("user", request)],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(executor.calls.lock().unwrap().len(), 0);
    let sent = requests.lock().unwrap();
    assert_eq!(sent[0].contains("ask_user"), grill);
    if !grill {
        assert!(sent[0].contains("run_command"));
    }
    assert!(sent[0].contains("[nginx]"));
    assert!(!sent[0].contains("search_local_tools"));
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
        call(
            "parallel_inspections",
            serde_json::json!({"tasks":["磁盘","进程"]}),
        ),
        call(
            "run_command",
            serde_json::json!({"command":"touch /tmp/parent"}),
        ),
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
        vec![ChatTurn::new("user", "主任务历史：并行检查，随后写入")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(sink.steps.len(), 3);
    assert_eq!(
        sink.steps
            .iter()
            .filter(|step| step.tool == "parallel_inspections"
                && step.status == AgentToolStatus::Succeeded)
            .count(),
        1
    );
    let calls = executor.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(
        matches!(&calls[1], ToolInvocation::RunCommand { command, .. } if command == "touch /tmp/parent")
    );
    let sent = requests.lock().unwrap();
    assert_eq!(sent.len(), 8);
    for worker in &sent[1..5] {
        assert!(!worker.contains("parallel_inspections") && !worker.contains("主任务历史"));
    }
    assert!(sent[5].contains("default-output"));
    assert!(sent[5].contains("主任务权限仍为完全访问"));
    assert!(sent[6].contains("本轮请由主任务直接处理"));
    assert!(sent[7].contains("touch /tmp/parent"));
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
    tool_round_trip(false).await;
}

#[tokio::test]
async fn model_reconnect_reuses_tool_receipts_without_reexecuting() {
    tool_round_trip(true).await;
}

async fn tool_round_trip(disconnect: bool) {
    let first = sse_response(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"run_command","arguments":"{\"command\":\"ps aux\"}"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
    ]);
    let second = sse_response(&[
        r#"{"choices":[{"delta":{"content":"已核实 nginx 正在运行"}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
    ]);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let responses = if disconnect {
        vec![first, sse_response(&[]).replace("data: [DONE]", ""), second]
    } else {
        vec![first, second]
    };
    let base_url = spawn_model_server(responses, requests.clone()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub-model".to_owned(),
        api_key: "test-key".to_owned(),
        allow_insecure_http: true,
        timeout_seconds: 10,
    })
    .expect("client");
    let client = if disconnect {
        client.with_reconnect(|n, max| assert_eq!((n, max), (1, 5)))
    } else {
        client
    };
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
    let mut user = ChatTurn::new("user", "检查运行的服务");
    user.attach_files(vec![rust_ops_ai::ModelFile::image(b"abc", false)]);
    let reply = run_agent(
        &client,
        &executor,
        PermissionMode::ReadOnly,
        vec![ChatTurn::new("system", "old system"), user],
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
    assert_eq!(captured.len(), if disconnect { 3 } else { 2 });
    for request in captured.iter() {
        assert_eq!(request.matches("data:image/png;base64,YWJj").count(), 1);
    }
    if disconnect {
        assert_eq!(captured[1], captured[2]);
    }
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

#[tokio::test]
async fn work_discovers_scoped_mcp_then_uses_reviewed_tool_once() {
    #[derive(Default)]
    struct Catalog(Mutex<Vec<&'static str>>);
    impl ToolExecutor for Catalog {
        fn environment_summary(&self) -> String {
            "demo".into()
        }
        fn extend_schema(&self, s: &mut serde_json::Value) {
            for name in ["search_local_tools", "use_local_tool"] {
                s.as_array_mut().unwrap().push(serde_json::json!({"type":"function","function":{"name":name,"description":"inspect_metric","parameters":{"type":"object"}}}));
            }
        }
        fn review_mcp(
            &self,
            connection: &str,
            tool: &str,
            arguments: &serde_json::Value,
        ) -> Option<(u64, bool)> {
            assert_eq!((connection, tool), ("demo", "inspect_metric"));
            assert_eq!(arguments["metric"], "cpu");
            self.0.lock().unwrap().push("review");
            Some((1, true))
        }
        fn execute<'a>(
            &'a self,
            invocation: ToolInvocation,
        ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
            Box::pin(async move {
                match invocation {
                    ToolInvocation::SearchTools { query, offset } => {
                        assert_eq!(query, "inspect_metric");
                        assert_eq!(offset, 0);
                        self.0.lock().unwrap().push("discovery");
                        ToolOutcome::success(
                            r#"{"tools":[{"connection":"demo","tool":"inspect_metric","schema":{"type":"object"}}]}"#,
                        )
                    }
                    ToolInvocation::UseTool {
                        reviewed: Some((1, true)),
                        ..
                    } => {
                        self.0.lock().unwrap().push("invoke");
                        ToolOutcome::success("sample_fixture_42")
                    }
                    _ => panic!("unexpected execution"),
                }
            })
        }
    }
    let call = |name: &str, args: serde_json::Value| {
        let event = serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":name,"function":{"name":name,"arguments":args.to_string()}}]}}]});
        sse_response(&[
            &event.to_string(),
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ])
    };
    let requests = Arc::new(Mutex::new(Vec::new()));
    let base_url=spawn_model_server(vec![
        call("search_local_tools",serde_json::json!({"query":"inspect_metric"})),
        call("use_local_tool",serde_json::json!({"connection":"demo","tool":"inspect_metric","arguments":{"metric":"cpu"}})),
        sse_response(&[r#"{"choices":[{"delta":{"content":"Done"}}]}"#,r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#])
    ],requests.clone()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub-model".into(),
        api_key: "test-key".into(),
        allow_insecure_http: true,
        timeout_seconds: 4,
    })
    .unwrap();
    let executor = Catalog::default();
    let mut sink = RecordingObserver {
        supplemental: vec![],
        deltas: String::new(),
        steps: vec![],
    };
    run_work_agent(
        &client,
        &executor,
        PermissionMode::Full,
        vec![ChatTurn::new("user", "使用 MCP 查看 CPU")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    let sent = requests.lock().unwrap();
    assert_eq!(sent.len(), 3);
    assert!(
        sent[0].contains("inspect_metric")
            && sent[0].contains("[resources]")
            && !sent[0].contains("ask_user")
    );
    assert!(sent[1].contains("demo") && sent[2].contains("sample_fixture_42"));
    assert_eq!(
        *executor.0.lock().unwrap(),
        ["discovery", "review", "invoke"]
    );
}

#[tokio::test]
async fn work_offers_playbooks_and_routes_structured_calls_without_shell_fallback() {
    #[derive(Default)]
    struct Sink(Vec<String>);
    impl AgentObserver for Sink {
        fn on_delta(&mut self, _: &str) {}
        fn on_step(&mut self, _: &AgentToolStep) {}
        fn on_skill_step(&mut self, step: &AgentToolStep, id: &str) {
            assert_eq!(step.status, AgentToolStatus::Running);
            self.0.push(id.to_owned());
        }
    }
    let first = sse_response(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"list_services","arguments":"{}"}},{"index":1,"id":"b","function":{"name":"list_containers","arguments":"{}"}},{"index":2,"id":"c","function":{"name":"read_file","arguments":"{\"path\":\"/tmp/fixture\",\"skillId\":\"docker\"}"}},{"index":3,"id":"d","function":{"name":"run_command","arguments":"{\"command\":\"ps aux\",\"skillId\":\"apps\"}"}},{"index":4,"id":"e","function":{"name":"run_command","arguments":"{\"command\":\"pwd\",\"skillId\":\"not-real\"}"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
    ]);
    let second =
        sse_response(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let base_url = spawn_model_server(vec![first, second], requests.clone()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub".into(),
        api_key: "fixture".into(),
        allow_insecure_http: true,
        timeout_seconds: 10,
    })
    .unwrap();
    let executor = MockExecutor {
        calls: Mutex::new(vec![]),
        replies: Mutex::new(vec![]),
    };
    let mut observer = Sink::default();
    run_work_agent(
        &client,
        &executor,
        PermissionMode::ReadOnly,
        vec![ChatTurn::new("user", "查看服务和容器")],
        &CancellationToken::new(),
        &mut observer,
    )
    .await
    .unwrap();
    assert_eq!(observer.0, ["inspect", "docker", "files", "apps"]);
    let calls = executor.calls.lock().unwrap();
    assert!(matches!(
        calls.as_slice(),
        [
            ToolInvocation::ServiceSnapshot,
            ToolInvocation::DockerSnapshot,
            ToolInvocation::ReadFile { .. },
            ToolInvocation::RunCommand { .. },
            ToolInvocation::RunCommand { .. }
        ]
    ));
    let requests = requests.lock().unwrap();
    let payload: serde_json::Value =
        serde_json::from_str(requests[0].split_once("\r\n\r\n").unwrap().1).unwrap();
    let tools = payload["tools"].as_array().unwrap();
    for name in ["list_services", "list_containers"] {
        assert_eq!(
            tools
                .iter()
                .filter(|t| t["function"]["name"] == name)
                .count(),
            1
        );
    }
    let cmd = tools
        .iter()
        .find(|t| t["function"]["name"] == "run_command")
        .unwrap();
    assert_eq!(
        cmd["function"]["parameters"]["properties"]["skillId"]["enum"]
            .as_array()
            .unwrap()
            .len(),
        17
    );
    assert!(!requests[0].contains("[apps]"));
    assert!(requests[1].contains("[apps]"));
    assert_eq!(requests[1].matches("[docker]").count(), 1);
}

#[tokio::test]
async fn deployment_tags_never_change_permission_or_turn_an_inventory_into_a_publish() {
    use rust_ops_common::events::DeploymentStage;
    #[derive(Default)]
    struct Sink {
        stages: Vec<DeploymentStage>,
        end: Vec<AgentToolStatus>,
    }
    impl AgentObserver for Sink {
        fn on_delta(&mut self, _: &str) {}
        fn on_step(&mut self, step: &AgentToolStep) {
            if step.status != AgentToolStatus::Running {
                self.end.push(step.status);
            }
        }
        fn on_deployment_step(&mut self, _: &AgentToolStep, _: &str, stage: DeploymentStage) {
            self.stages.push(stage);
        }
    }
    let commands = sse_response(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"list_services","arguments":"{}"}},{"index":1,"id":"b","function":{"name":"run_command","arguments":"{\"command\":\"touch /tmp/fixture\",\"deploymentStage\":\"publish\"}"}},{"index":2,"id":"c","function":{"name":"run_command","arguments":"{\"command\":\"pwd\",\"deploymentStage\":\"verify\"}"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
    ]);
    let end =
        sse_response(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let base_url = spawn_model_server(vec![commands, end], requests.clone()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub".into(),
        api_key: "fixture".into(),
        allow_insecure_http: true,
        timeout_seconds: 10,
    })
    .unwrap();
    let executor = MockExecutor {
        calls: Mutex::new(vec![]),
        replies: Mutex::new(vec![]),
    };
    let mut sink = Sink::default();
    run_work_agent(
        &client,
        &executor,
        PermissionMode::ReadOnly,
        vec![ChatTurn::new("user", "更新代码，重新打包部署并验证")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert!(requests.lock().unwrap()[0].contains("deploymentStage"));
    assert_eq!(
        sink.stages,
        [DeploymentStage::Publish, DeploymentStage::Verify]
    );
    assert_eq!(
        sink.end,
        [
            AgentToolStatus::Succeeded,
            AgentToolStatus::Blocked,
            AgentToolStatus::Succeeded
        ]
    );
    assert_eq!(executor.calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn silent_work_gets_one_stage_review_without_an_extra_request_or_approval() {
    let calls = (0..6).map(|i| serde_json::json!({
        "index": i, "id": format!("check_{i}"),
        "function":{"name":"run_command","arguments":format!(r#"{{"command":"ls /tmp/fixture{i}"}}"#)}
    })).collect::<Vec<_>>();
    let batch = serde_json::json!({"choices":[{"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}]});
    let next = serde_json::json!({"choices":[{"delta":{"content":"目录已核对，接下来检查文件。","tool_calls":[
        {"index":0,"id":"verify","function":{"name":"read_file","arguments":r#"{"path":"/tmp/fixture"}"#}}
    ]},"finish_reason":"tool_calls"}]});
    let requests = Arc::new(Mutex::new(vec![]));
    let replies = vec![
        sse_response(&[&batch.to_string()]),
        sse_response(&[&next.to_string()]),
        sse_response(&[
            r#"{"choices":[{"delta":{"content":"核对完成。"},"finish_reason":"stop"}]}"#,
        ]),
    ];
    let client = OpenAiClient::new(AiClientConfig {
        base_url: spawn_model_server(replies, requests.clone()).await,
        model: "fixture".into(),
        api_key: "fixture".into(),
        allow_insecure_http: true,
        timeout_seconds: 5,
    })
    .unwrap();
    let exec = MockExecutor {
        calls: Mutex::new(vec![]),
        replies: Mutex::new(vec![]),
    };
    let mut sink = RecordingObserver {
        supplemental: vec![],
        deltas: String::new(),
        steps: vec![],
    };
    let result = run_work_agent(
        &client,
        &exec,
        PermissionMode::ReadOnly,
        vec![ChatTurn::new("user", "检查目录和文件")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(exec.calls.lock().unwrap().len(), 7);
    assert_eq!(result.rounds, 3);
    assert_eq!(result.content, "目录已核对，接下来检查文件。\n\n核对完成。");
    assert_eq!(sink.deltas, result.content);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].contains("按可验收的成果组织步骤"));
    assert_eq!(
        requests
            .iter()
            .map(|r| r.contains("阶段复核："))
            .collect::<Vec<_>>(),
        [false, true, false]
    );
    assert!(requests.iter().all(|r| !r.contains("update_plan")));
}

#[tokio::test]
async fn direct_outline_labels_only_linked_calls_without_changing_permissions() {
    #[derive(Default)]
    struct Sink {
        prose: String,
        labels: Vec<Option<String>>,
        outcomes: Vec<AgentToolStatus>,
    }
    impl AgentObserver for Sink {
        fn on_delta(&mut self, text: &str) {
            self.prose.push_str(text);
        }
        fn on_operation(
            &mut self,
            _: &AgentToolStep,
            _: bool,
            objective: Option<(usize, &str)>,
            _: Option<&str>,
            _: Option<rust_ops_common::events::DeploymentStage>,
        ) {
            self.labels.push(objective.map(|(_, s)| s.into()));
        }
        fn on_step(&mut self, step: &AgentToolStep) {
            assert_ne!(step.tool, crate::plan::NAME);
            self.outcomes.push(step.status);
        }
    }
    let calls = [
        (
            "submit_plan",
            serde_json::json!({"summary":"先核对目录，再检查服务。","steps":[{"id":"dir","title":"核对目录"},{"id":"svc","title":"检查服务"}]}),
        ),
        (
            "run_command",
            serde_json::json!({"command":"pwd","step":"dir"}),
        ),
        (
            "run_command",
            serde_json::json!({"command":"ls","step":"dir"}),
        ),
        (
            "run_command",
            serde_json::json!({"command":"touch /tmp/fixture","step":"svc"}),
        ),
        (
            "run_command",
            serde_json::json!({"command":"id","step":"unknown"}),
        ),
        ("list_dir", serde_json::json!({"path":"/tmp"})),
    ];
    let replies = calls.iter().enumerate().map(|(i,(name,args))| {
        let payload=serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":format!("id_{i}"),"function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
        sse_response(&[&payload.to_string()])
    }).chain(std::iter::once(sse_response(&[r#"{"choices":[{"delta":{"content":"检查结束。"},"finish_reason":"stop"}]}"#]))).collect();
    let requests = Arc::new(Mutex::new(vec![]));
    let client = OpenAiClient::new(AiClientConfig {
        base_url: spawn_model_server(replies, requests.clone()).await,
        model: "stub".into(),
        api_key: "fixture".into(),
        allow_insecure_http: true,
        timeout_seconds: 5,
    })
    .unwrap();
    let executor = MockExecutor {
        calls: Mutex::new(vec![]),
        replies: Mutex::new(vec![]),
    };
    let mut sink = Sink::default();
    let result = run_work_agent(
        &client,
        &executor,
        PermissionMode::ReadOnly,
        vec![ChatTurn::new("user", "核对目录并检查服务")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(result.content, "先核对目录，再检查服务。\n\n检查结束。");
    assert_eq!(sink.prose, result.content);
    assert_eq!(
        sink.labels.iter().map(|s| s.as_deref()).collect::<Vec<_>>(),
        [
            Some("核对目录"),
            Some("核对目录"),
            Some("检查服务"),
            None,
            None
        ]
    );
    assert_eq!(sink.outcomes.len(), 5);
    assert_eq!(sink.outcomes[2], AgentToolStatus::Blocked);
    assert_eq!(executor.calls.lock().unwrap().len(), 4);
    let sent = requests.lock().unwrap();
    assert!(sent[0].contains("submit_plan") && !sent[0].contains("update_plan"));
}

#[test]
fn rejected_outline_and_existing_prose_do_not_inject_another_opening() {
    let mut sink = RecordingObserver {
        supplemental: vec![],
        deltas: String::new(),
        steps: vec![],
    };
    let mut outline = outline::Outline::default();
    let mut prose = String::new();
    let valid = r#"{"summary":"先查目录，再核对服务。","steps":[{"id":"one","title":"核对目录"},{"id":"two","title":"检查服务"}]}"#;
    for invalid in [
        valid.replace("two", "one"),
        valid.replace("检查服务", "ls /etc"),
        valid.replace("核对目录", "核对\\n目录"),
    ] {
        outline.submit(&invalid, &mut prose, &mut sink);
        assert!(outline.phase("run_command", r#"{"step":"one"}"#).is_none());
        assert!(prose.is_empty());
    }
    prose.push_str("先检查运行状态。");
    outline.submit(valid, &mut prose, &mut sink);
    assert_eq!(prose, "先检查运行状态。");
    assert!(sink.deltas.is_empty());
    assert!(outline.phase("server_info", r#"{"step":"one"}"#).is_none());
    let reordered = r#"{"summary":"调整顺序。","steps":[{"id":"two","title":"检查服务"},{"id":"new","title":"核对目录"}]}"#;
    outline.submit(reordered, &mut prose, &mut sink);
    assert_eq!(outline.phase("run_command", r#"{"step":"one"}"#), None);
    assert_eq!(
        outline.phase("run_command", r#"{"step":"two"}"#),
        Some((1, "检查服务"))
    );
    assert_eq!(
        outline.phase("run_command", r#"{"step":"new"}"#),
        Some((2, "核对目录"))
    );
    assert_eq!(prose, "先检查运行状态。");
}
