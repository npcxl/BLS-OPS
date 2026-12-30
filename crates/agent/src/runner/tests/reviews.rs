use super::*;
mod discovery;

struct ReviewExecutor {
    approved: bool,
    calls: Mutex<Vec<ToolInvocation>>,
    reviews: Mutex<usize>,
}
impl ToolExecutor for ReviewExecutor {
    fn environment_summary(&self) -> String {
        "mock".into()
    }
    fn requires_plan(&self) -> bool {
        true
    }
    fn review_plan<'a>(
        &'a self,
        _id: ToolCallId,
        plan: crate::plan::Plan,
    ) -> Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>> {
        Box::pin(async move {
            assert_eq!(plan.phases[0].title, "验证");
            assert_eq!(
                self.calls.lock().unwrap().as_slice(),
                &[ToolInvocation::ServerInfo]
            );
            *self.reviews.lock().unwrap() += 1;
            self.approved
                .then(|| r#"{"comment":"review-first-then-verify"}"#.to_owned())
        })
    }
    fn execute<'a>(
        &'a self,
        invocation: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(invocation);
            ToolOutcome::success("verified")
        })
    }
}

fn tool(name: &str, args: &str) -> String {
    let json = serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"id","function":{"name":name,"arguments":args}}]}}]});
    sse_response(&[
        &json.to_string(),
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
    ])
}

async fn check_review(approved: bool, mode: PermissionMode) {
    let requests = Arc::new(Mutex::new(vec![]));
    let plan = r#"{"phases":[{"title":"验证","status":"pending"}]}"#;
    let mut replies = vec![
        tool("run_command", r#"{"command":"touch /tmp/before"}"#),
        tool("update_plan", plan),
        tool("server_info", "{}"),
        tool("update_plan", plan),
    ];
    if approved {
        replies.push(tool("run_command", r#"{"command":"touch /tmp/after"}"#));
        replies.push(sse_response(&[
            r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#,
        ]));
    }
    let base_url = spawn_model_server(replies, requests.clone()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub".into(),
        api_key: "test-key".into(),
        allow_insecure_http: true,
        timeout_seconds: 4,
    })
    .unwrap();
    let executor = ReviewExecutor {
        approved,
        calls: Mutex::new(vec![]),
        reviews: Mutex::new(0),
    };
    let mut sink = RecordingObserver {
        supplemental: vec![],
        deltas: String::new(),
        steps: vec![],
    };
    let result = run_work_agent(
        &client,
        &executor,
        mode,
        vec![ChatTurn::new("user", "验证")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(*executor.reviews.lock().unwrap(), 1);
    assert!(sink
        .steps
        .iter()
        .any(|s| s.status == AgentToolStatus::Blocked));
    let calls = executor.calls.lock().unwrap();
    assert_eq!(
        calls.len(),
        if approved && mode == PermissionMode::Full {
            2
        } else {
            1
        }
    );
    if approved {
        let sent = requests.lock().unwrap();
        assert!(sent[0].contains("当前为规划模式"));
        assert!(sent[0].contains("update_plan"));
        assert!(!sent[0].contains("submit_plan"));
        assert!(!sent[4].contains("当前为规划模式"));
        assert!(sent[4].contains(&format!("规划阶段结束。本轮执行权限仍为{}", mode.label())));
        assert!(sent[4].contains("review-first-then-verify"));
        assert_eq!(result.content, "done");
    } else {
        assert!(result.content.contains("未通过"));
        assert!(sink
            .steps
            .iter()
            .any(|s| s.status == AgentToolStatus::Unapproved));
    }
}

#[tokio::test]
async fn plan_review_blocks_early_writes_and_delivers_feedback() {
    check_review(true, PermissionMode::Full).await;
}
#[tokio::test]
async fn declining_plan_ends_the_run_without_writing() {
    check_review(false, PermissionMode::Full).await;
}
#[tokio::test]
async fn approval_cannot_override_read_only() {
    check_review(true, PermissionMode::ReadOnly).await;
}

#[tokio::test]
async fn direct_run_ignores_old_plan_and_does_not_offer_review_tool() {
    let requests = Arc::new(Mutex::new(vec![]));
    let replies = vec![
        tool("run_command", r#"{"command":"touch /tmp/direct"}"#),
        sse_response(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]),
    ];
    let client = OpenAiClient::new(AiClientConfig {
        base_url: spawn_model_server(replies, requests.clone()).await,
        model: "stub".into(),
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
        vec![
            ChatTurn::new("user", "先规划再部署"),
            ChatTurn::new("assistant", "已提交计划。"),
            ChatTurn::new("user", "现在写入测试文件"),
        ],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    assert_eq!(executor.calls.lock().unwrap().len(), 1);
    for request in requests.lock().unwrap().iter() {
        assert!(!request.contains("当前为规划模式"));
        assert!(!request.contains("update_plan"));
        assert!(!request.contains("parallel_inspections"));
    }
}

/// Simulated SFTP only. No file, credential or SSH connection is used here.
#[derive(Default)]
struct Edits(Mutex<Vec<(ToolCallId, Vec<ToolCallId>)>>);
impl ToolExecutor for Edits {
    fn environment_summary(&self) -> String {
        "mock".into()
    }
    fn supports_files(&self) -> bool {
        true
    }
    fn execute<'a>(
        &'a self,
        _op: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        panic!("file edits must never be executed as shell commands")
    }
    fn edit<'a>(
        &'a self,
        id: ToolCallId,
        _op: ToolInvocation,
        reason: Option<String>,
        remaining: Vec<(ToolCallId, ToolInvocation)>,
        _cancel: &'a CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Option<ToolOutcome>> + Send + 'a>> {
        assert!(reason.is_some());
        self.0
            .lock()
            .unwrap()
            .push((id, remaining.into_iter().map(|(id, _)| id).collect()));
        Box::pin(async { None })
    }
}
#[tokio::test]
async fn file_review_groups_exact_sibling_ids_but_isolates_sensitive_paths() {
    use serde_json::json;
    let calls:Vec<_>=["/tmp/a","/tmp/b","/etc/fstab","/tmp/c"].into_iter().enumerate().map(|(index,path)|json!({
        "index":index,"id":format!("edit{index}"),"function":{"name":"write_file","arguments":json!({"path":path,"content":"mock"}).to_string()}
    })).collect();
    let chunk = json!({"choices":[{"delta":{"tool_calls":calls}}]}).to_string();
    let replies = vec![
        sse_response(&[
            &chunk,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]),
        sse_response(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]),
    ];
    let base_url = spawn_model_server(replies, Arc::default()).await;
    let client = OpenAiClient::new(AiClientConfig {
        base_url,
        model: "stub".into(),
        api_key: "test-key".into(),
        allow_insecure_http: true,
        timeout_seconds: 4,
    })
    .unwrap();
    let mut sink = RecordingObserver {
        supplemental: vec![],
        deltas: String::new(),
        steps: vec![],
    };
    let executor = Edits::default();
    run_work_agent(
        &client,
        &executor,
        PermissionMode::Ask,
        vec![ChatTurn::new("user", "审核文件")],
        &CancellationToken::new(),
        &mut sink,
    )
    .await
    .unwrap();
    let calls = executor.0.lock().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0].1, vec![calls[1].0]);
    assert!(calls.iter().skip(1).all(|(_, group)| group.is_empty()));
}

#[derive(Default)]
struct ResumeObserver;
impl AgentObserver for ResumeObserver {
    fn needs_resume_check(&self) -> bool {
        true
    }
    fn on_step(&mut self, _: &AgentToolStep) {}
    fn on_delta(&mut self, _: &str) {}
}
#[tokio::test]
async fn resume_verifies_before_writing_and_keeps_current_access() {
    for mode in [PermissionMode::Full, PermissionMode::ReadOnly] {
        let replies = vec![
            tool("run_command", r#"{"command":"touch /tmp/early"}"#),
            tool("run_command", r#"{"command":"ls /opt/broken"}"#),
            tool("run_command", r#"{"command":"touch /tmp/still-early"}"#),
            tool(
                "run_command",
                r#"{"command":"git -C /opt/app check-attr --all -- public/downloads"}"#,
            ),
            tool("run_command", r#"{"command":"touch /tmp/after"}"#),
            sse_response(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]),
        ];
        let requests = Arc::new(Mutex::new(vec![]));
        let client = OpenAiClient::new(AiClientConfig {
            base_url: spawn_model_server(replies, requests.clone()).await,
            model: "stub".into(),
            api_key: "test-key".into(),
            allow_insecure_http: true,
            timeout_seconds: 4,
        })
        .unwrap();
        let executor = MockExecutor {
            calls: Mutex::new(vec![]),
            replies: Mutex::new(vec![ToolOutcome::failure("missing")]),
        };
        run_work_agent(
            &client,
            &executor,
            mode,
            vec![ChatTurn::new("user", "继续上次任务")],
            &CancellationToken::new(),
            &mut ResumeObserver,
        )
        .await
        .unwrap();
        let calls = executor.calls.lock().unwrap();
        assert_eq!(
            calls.len(),
            if mode == PermissionMode::Full { 3 } else { 2 }
        );
        assert!(
            matches!(&calls[0], ToolInvocation::RunCommand{command,..} if command=="ls /opt/broken")
        );
        assert!(
            matches!(&calls[1], ToolInvocation::RunCommand{command,..} if command.contains("check-attr"))
        );
        if mode == PermissionMode::Full {
            assert!(
                matches!(&calls[2],ToolInvocation::RunCommand{command,..} if command=="touch /tmp/after")
            );
        }
    }
}

#[derive(Default)]
struct SteerOnResponse {
    seen: bool,
    delivered: bool,
    updates: Vec<String>,
    visible: String,
    before_first_step: Option<String>,
}
impl AgentObserver for SteerOnResponse {
    fn on_delta(&mut self, delta: &str) {
        self.visible.push_str(delta);
    }
    fn on_step(&mut self, _: &AgentToolStep) {
        if self.before_first_step.is_none() {
            self.before_first_step = Some(self.visible.clone());
        }
    }
    fn on_context(&mut self, _: usize, _: bool) {
        self.seen = true;
    }
    fn has_supplements(&self) -> bool {
        self.seen && !self.delivered
    }
    fn take_supplements(&mut self) -> Vec<String> {
        if self.delivered {
            return vec![];
        }
        self.delivered = true;
        std::mem::take(&mut self.updates)
    }
}

#[tokio::test]
async fn steering_during_model_response_retires_unstarted_calls_and_updates_once() {
    for first in [
        tool("run_command", r#"{"command":"touch /tmp/obsolete"}"#),
        sse_response(&[r#"{"choices":[{"delta":{"content":"old"},"finish_reason":"stop"}]}"#]),
    ] {
        let requests = Arc::new(Mutex::new(vec![]));
        let replies = vec![
            first,
            tool("run_command", r#"{"command":"git status"}"#),
            sse_response(&[r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#]),
        ];
        let client = OpenAiClient::new(AiClientConfig {
            base_url: spawn_model_server(replies, requests.clone()).await,
            model: "stub".into(),
            api_key: "test-key".into(),
            allow_insecure_http: true,
            timeout_seconds: 4,
        })
        .unwrap();
        let executor = MockExecutor {
            calls: Mutex::new(vec![]),
            replies: Mutex::new(vec![]),
        };
        let mut observer = SteerOnResponse {
            updates: vec!["只检查仓库状态".into()],
            ..Default::default()
        };
        run_work_agent(
            &client,
            &executor,
            PermissionMode::Full,
            vec![ChatTurn::new("user", "更新站点")],
            &CancellationToken::new(),
            &mut observer,
        )
        .await
        .unwrap();
        assert!(observer.delivered);
        assert!(
            matches!(executor.calls.lock().unwrap().as_slice(),[ToolInvocation::RunCommand{command,..}] if command == "git status")
        );
        let msgs = requests.lock().unwrap();
        assert_eq!(msgs.len(), 3);
        assert!(msgs[0].matches("只检查仓库状态").count() == 0);
        // Check UTF-8 user content is present exactly once, even after tools.
        for message in &msgs[1..] {
            assert_eq!(message.matches("只检查仓库状态").count(), 1);
            // Tool calls alone don't count as a visible answer.
            assert!(message.contains("若是纠正或替换"));
        }
    }
}

#[tokio::test]
async fn steering_explains_the_next_step_once_before_tools_without_replaying_the_update() {
    for (updates, explanation) in [
        (vec!["之后也检查磁盘"], "我会先核对仓库状态，接着检查磁盘。"),
        (
            vec!["之后也检查磁盘", "改成只查仓库状态"],
            "我会跳过磁盘检查，只核对仓库状态。",
        ),
    ] {
        let requests = Arc::new(Mutex::new(vec![]));
        let text = serde_json::json!({"choices":[{"delta":{"content":explanation}}]});
        let replies = vec![
            tool("run_command", r#"{"command":"git log"}"#),
            sse_response(&[
                &text.to_string(),
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fresh","function":{"name":"run_command","arguments":"{\"command\":\"git status\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            ]),
            sse_response(&[
                r#"{"choices":[{"delta":{"content":"检查完成"},"finish_reason":"stop"}]}"#,
            ]),
        ];
        let client = OpenAiClient::new(AiClientConfig {
            base_url: spawn_model_server(replies, requests.clone()).await,
            model: "stub".into(),
            api_key: "test-key".into(),
            allow_insecure_http: true,
            timeout_seconds: 4,
        })
        .unwrap();
        let executor = MockExecutor {
            calls: Mutex::new(vec![]),
            replies: Mutex::new(vec![]),
        };
        let mut observer = SteerOnResponse {
            updates: updates.iter().map(|u| (*u).to_owned()).collect(),
            ..Default::default()
        };
        let reply = run_work_agent(
            &client,
            &executor,
            PermissionMode::Full,
            vec![ChatTurn::new("user", "核对仓库状态")],
            &CancellationToken::new(),
            &mut observer,
        )
        .await
        .unwrap();
        assert_eq!(observer.before_first_step.unwrap().trim(), explanation);
        assert_eq!(reply.content.matches(explanation).count(), 1);
        assert!(matches!(executor.calls.lock().unwrap().as_slice(),
            [ToolInvocation::RunCommand{command,..}] if command == "git status"));
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(!sent[0].contains("若是新增事项"));
        assert!(sent[1].contains("若是新增事项"));
        assert!(!sent[2].contains("若是新增事项"));
        let request: serde_json::Value =
            serde_json::from_str(sent[1].split_once("\r\n\r\n").unwrap().1).unwrap();
        let users = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "user")
            .map(|m| m["content"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(users[0], "核对仓库状态");
        assert_eq!(&users[1..], updates.as_slice());
    }
}
