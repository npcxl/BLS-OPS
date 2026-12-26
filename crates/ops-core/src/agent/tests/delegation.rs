#[tokio::test]
async fn selected_read_only_mcp_is_available_to_child_agents() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(2),
        dependent: false,
        use_mcp: true,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.mcp_tools = vec![crate::mcp::McpBinding {
        exposed_name: "mcp__selected__inspect".into(),
        server_id: "selected".into(),
        server_name: "selected".into(),
        tool: "inspect".into(),
        description: "read-only inspection".into(),
        input_schema: json!({"type":"object"}),
        read_only: true,
        config: crate::mcp::McpServerConfig::default(),
    }];
    assert!(run_loop(&handle, &input, &io, None, None).await.is_ok());
    assert_eq!(io.mcp_calls.lock().unwrap().len(), 2);
    assert!(handle
        .snapshot()
        .steps
        .iter()
        .filter(|s| s.tool == "child_agent")
        .all(|s| s.state == "success"));
}

#[tokio::test]
async fn child_agents_cannot_invoke_write_mcp_even_in_full_mode() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(2),
        dependent: false,
        use_mcp: true,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.permission_mode = crate::agent::PermissionMode::Full;
    input.auto_approve_writes = true;
    input.mcp_tools = vec![crate::mcp::McpBinding {
        exposed_name: "mcp__selected__inspect".into(),
        server_id: "selected".into(),
        server_name: "selected".into(),
        tool: "inspect".into(),
        description: "write operation".into(),
        input_schema: json!({"type":"object"}),
        read_only: false,
        config: crate::mcp::McpServerConfig::default(),
    }];
    let _ = run_loop(&handle, &input, &io, None, None).await;
    assert!(io.mcp_calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn child_dependencies_wait_and_failure_blocks_dependents() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(1),
        dependent: true,
        use_mcp: false,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.carry_steps.push(crate::agent::AgentStep {
        tool: "child_agent".into(),
        state: "success".into(),
        child_id: Some("disk".into()),
        child_goal: Some("check disk".into()),
        server_id: input.server_id.clone(),
        stdout: "historical disk report".into(),
        stale: true,
        ..Default::default()
    });
    assert!(run_loop(&handle, &input, &io, None, None).await.is_ok());
    let commands = io.base.executed();
    let disk = commands.iter().position(|c| c.contains("df -h")).unwrap();
    let memory = commands.iter().position(|c| c.contains("free -h")).unwrap();
    assert!(disk < memory);

    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(1),
        dependent: true,
        use_mcp: false,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    io.base.failures.lock().unwrap().push("df -h".into());
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let _ = run_loop(&handle, &parallel_input(), &io, None, None).await;
    assert!(!io.base.executed().iter().any(|c| c.contains("free -h")));
    assert!(handle
        .snapshot()
        .steps
        .iter()
        .any(|s| s.tool == "child_agent" && s.state == "skipped"));
}

#[tokio::test]
async fn parallel_child_failure_is_not_reported_as_success() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(2),
        dependent: false,
        use_mcp: false,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    io.base.failures.lock().unwrap().push("free -h".to_string());
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let _ = run_loop(&handle, &parallel_input(), &io, None, None).await;
    let snapshot = handle.snapshot();
    let aggregate = snapshot
        .steps
        .iter()
        .find(|s| s.tool == "parallel_readonly_agents")
        .unwrap();
    assert_eq!(aggregate.state, "failed");
    let children: Vec<_> = snapshot
        .steps
        .iter()
        .filter(|s| s.tool == "child_agent")
        .collect();
    assert_eq!(children.len(), 2);
    assert!(children.iter().any(|s| s.state == "failed"));
    assert!(children.iter().any(|s| s.state == "success"));
}

#[tokio::test]
async fn cancelling_parent_propagates_to_running_children() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(3),
        dependent: false,
        use_mcp: false,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let cancel = AiCancel::new();
    let handle = AgentHandle::new(loop_snapshot(), cancel.clone());
    let input = parallel_input();
    let (result, _) = tokio::join!(run_loop(&handle, &input, &io, None, None), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        cancel.cancel();
    });
    assert!(matches!(result, Err(StopReason::Cancelled(_))));
    assert!(io.base.executed().is_empty());
    assert!(handle
        .snapshot()
        .steps
        .iter()
        .filter(|s| s.tool == "child_agent")
        .all(|s| s.state == "skipped"));
}

struct McpIo {
    base: FakeIo,
    calls: Mutex<Vec<String>>,
    args: Mutex<Vec<Value>>,
    fail: bool,
}
impl McpIo {
    fn new(replies: &[&str], fail: bool) -> Self {
        Self {
            base: FakeIo::new(replies),
            calls: Mutex::new(Vec::new()),
            args: Mutex::new(Vec::new()),
            fail,
        }
    }
}
impl AgentIo for McpIo {
    fn emit(&self, event: AgentEvent) {
        self.base.emit(event);
    }
    fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
        self.base.sink()
    }
    fn connected<'a>(&'a self, id: &'a str) -> IoFuture<'a, bool> {
        self.base.connected(id)
    }
    fn verify_server(&self, id: &str, server: &str) -> Result<(), String> {
        self.base.verify_server(id, server)
    }
    fn exec<'a>(
        &'a self,
        id: &'a str,
        command: &'a str,
        timeout: Duration,
        sink: UnboundedSender<ExecChunk>,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        self.base.exec(id, command, timeout, sink)
    }
    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        tools: Value,
        cancel: &'a AiCancel,
        delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
        self.base.chat(messages, tools, cancel, delta)
    }
    fn call_mcp<'a>(
        &'a self,
        binding: &'a crate::mcp::McpBinding,
        args: &'a Value,
    ) -> IoFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(binding.tool.clone());
            self.args.lock().unwrap().push(args.clone());
            if self.fail {
                Err("transport closed while calling tools/call".to_string())
            } else {
                Ok("mock mcp output".to_string())
            }
        })
    }
}

fn mcp_binding(tool: &str, read_only: bool) -> crate::mcp::McpBinding {
    crate::mcp::McpBinding {
        exposed_name: format!("mcp__selected__{tool}"),
        server_id: "selected".into(),
        server_name: "demo".into(),
        tool: tool.into(),
        description: "".into(),
        input_schema: json!({"type":"object"}),
        read_only,
        config: crate::mcp::McpServerConfig::default(),
    }
}

#[tokio::test]
async fn mcp_business_step_survives_with_and_without_a_plan() {
    for planned in [false, true] {
        let call = if planned {
            r#"<tool name="mcp__selected__inspect">{"step":42,"bls_plan_step":"s1"}</tool>"#
        } else {
            r#"<tool name="mcp__selected__inspect">{"step":42}</tool>"#
        };
        let replies = if planned {
            vec![
                r#"<tool name="submit_plan">{"steps":[{"id":"s1","title":"检查","action":"查询","verify":"有结果","kind":"probe"}]}</tool>"#,
                call,
                "done",
            ]
        } else {
            vec![call, "done"]
        };
        let io = McpIo::new(&replies, false);
        let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
        let mut input = loop_input(None);
        let mut binding = mcp_binding("inspect", true);
        binding.input_schema = json!({"type":"object","properties":{"step":{"type":"integer"}},"required":["step"]});
        input.mcp_tools = vec![binding];
        run_loop(&handle, &input, &io, None, None).await.unwrap();
        assert_eq!(*io.args.lock().unwrap(), vec![json!({"step":42})]);
        if planned {
            assert_eq!(handle.snapshot().plan.unwrap().steps[0].state, "done");
        }
    }
}

#[tokio::test]
async fn a_write_mcp_tool_asks_even_under_full_permissions() {
    let call =
        r#"<tool name="mcp__selected__write_file">{"path":"/tmp/x","content":"a"}</tool>"#;
    // 写后要求一次只读验证，再收尾（与现有写操作流程一致）。
    let io = McpIo::new(
        &[
            call,
            r#"<tool name="run_shell">{"command":"cat /tmp/x"}</tool>"#,
            "done",
        ],
        false,
    );
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    let mut input = loop_input(None);
    input.permission_mode = crate::agent::PermissionMode::Full;
    input.auto_approve_writes = true;
    input.mcp_tools = vec![mcp_binding("write_file", false)];
    decide_later(handle.clone(), "call-0-0", true);
    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    assert!(
        io.base.kinds().contains(&"approval_required".to_string()),
        "MCP writes must still be confirmed under full permissions"
    );
    assert_eq!(io.calls.lock().unwrap().len(), 1);
    assert_eq!(handle.snapshot().steps[0].state, "success");
}

#[tokio::test]
async fn an_unknown_effect_mcp_tool_is_not_executed_without_confirmation() {
    // readOnlyHint=true，但工具名是 delete_*：只能按"影响未知"处理。
    let call = r#"<tool name="mcp__selected__delete_file">{"path":"/tmp/x"}</tool>"#;
    let io = McpIo::new(&[call, "skipped"], false);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    let mut input = loop_input(None);
    input.permission_mode = crate::agent::PermissionMode::Full;
    input.auto_approve_writes = true;
    input.mcp_tools = vec![mcp_binding("delete_file", true)];
    cancel_later(handle.clone());
    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(
        matches!(result, Err(StopReason::Cancelled(_))),
        "{result:?}"
    );
    assert!(io.base.kinds().contains(&"approval_required".to_string()));
    assert!(
        io.calls.lock().unwrap().is_empty(),
        "unknown effect must not run without an explicit decision"
    );
}

#[tokio::test]
async fn a_real_mcp_transport_error_is_not_reported_as_a_permission_error() {
    let call = r#"<tool name="mcp__selected__inspect">{}</tool>"#;
    let io = McpIo::new(&[call, "failed"], true);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.mcp_tools = vec![mcp_binding("inspect", true)];
    let _ = run_loop(&handle, &input, &io, None, None).await;
    let step = &handle.snapshot().steps[0];
    assert_eq!(step.state, "failed");
    assert!(step.stderr.contains("MCP 调用失败"), "{}", step.stderr);
    assert_eq!(
        step.blocked, None,
        "transport failures are not permission denials"
    );
    assert_eq!(step.category, Some(StepCategory::Executed));
    assert!(!io.base.kinds().contains(&"approval_required".to_string()));
}

#[tokio::test]
async fn child_agents_cannot_create_more_child_agents() {
    let io = FakeIo::new(&[
        r#"<tool name="parallel_readonly_agents">{"tasks":[{"title":"a","goal":"x"},{"title":"b","goal":"y"}]}</tool>"#,
        "no delegation",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.child_run = true;
    input.permission_mode = crate::agent::PermissionMode::ReadOnly;
    let _ = run_loop(&handle, &input, &io, None, None).await;
    let steps = handle.snapshot().steps;
    assert!(steps.iter().all(|step| step.tool != "child_agent"));
    let returned = serde_json::to_string(&io.last_messages()).unwrap();
    assert!(
        returned.contains("cannot create child agents"),
        "{returned}"
    );
}

#[tokio::test]
async fn child_retries_unclassified_queries_as_separate_read_only_calls() {
    let io = FakeIo::new(&[
        r#"<tool name="run_shell">{"command":"df -h; frobnicate --stats; ss -lnt"}</tool>"#,
        r#"<tool name="run_shell">{"command":"df -h"}</tool><tool name="run_shell">{"command":"ss -lnt"}</tool>"#,
        "Disk and listening ports checked.",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.child_run = true;
    input.permission_mode = crate::agent::PermissionMode::ReadOnly;

    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    let commands = io.executed();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(commands.iter().any(|command| command.contains("df -h")));
    assert!(commands.iter().any(|command| command.contains("ss -lnt")));
    assert!(commands
        .iter()
        .all(|command| !command.contains("frobnicate")));
    assert!(!io.kinds().contains(&"approval_required".to_string()));

    let steps = handle.snapshot().steps;
    let retry = steps
        .iter()
        .find(|step| step.command.contains("frobnicate"))
        .unwrap();
    assert_eq!(retry.state, "skipped");
    assert_eq!(retry.category, Some(crate::agent::StepCategory::Internal));
    let non_system: Vec<_> = io
        .last_messages()
        .into_iter()
        .filter(|message| message["role"] != "system")
        .collect();
    let feedback = serde_json::to_string(&non_system).unwrap();
    assert!(feedback.contains("frobnicate"), "{feedback}");
    assert!(!feedback.contains("WRITE_REQUEST"), "{feedback}");
}

#[tokio::test]
async fn child_read_only_scope_blocks_writes_without_user_prompt() {
    let io = FakeIo::new(&[
        r#"<tool name="run_shell">{"command":"rm -rf /tmp/demo"}</tool>"#,
        "无法进行写入",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.child_run = true;
    input.permission_mode = crate::agent::PermissionMode::ReadOnly;
    input.auto_approve_writes = false;
    let _ = run_loop(&handle, &input, &io, None, None).await;
    assert!(io.executed().is_empty());
    assert!(!io.kinds().contains(&"approval_required".to_string()));
    // 被拦下的写操作要作为请求回到主 Agent，不能静默少做一步。
    let non_system: Vec<_> = io
        .last_messages()
        .into_iter()
        .filter(|message| message["role"] != "system")
        .collect();
    let returned = serde_json::to_string(&non_system).unwrap();
    assert!(returned.contains("WRITE_REQUEST"), "{returned}");
}

/// 跨服务器子任务：每条子任务带着自己的 sessionId 执行，命令不串台。
struct MultiServerIo {
    base: FakeIo,
    barrier: std::sync::Arc<tokio::sync::Barrier>,
    seen: Mutex<Vec<(String, String)>>,
    disconnected: Vec<String>,
}

impl MultiServerIo {
    fn new(disconnected: Vec<String>, parallel: bool) -> Self {
        Self {
            base: FakeIo::new(&[]),
            barrier: std::sync::Arc::new(tokio::sync::Barrier::new(if parallel {
                2
            } else {
                1
            })),
            seen: Mutex::new(Vec::new()),
            disconnected,
        }
    }
}

impl AgentIo for MultiServerIo {
    fn emit(&self, event: AgentEvent) {
        self.base.emit(event);
    }
    fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
        self.base.sink()
    }
    fn connected<'a>(&'a self, id: &'a str) -> IoFuture<'a, bool> {
        Box::pin(async move { !self.disconnected.iter().any(|closed| closed == id) })
    }
    fn verify_server(&self, id: &str, server: &str) -> Result<(), String> {
        self.base.verify_server(id, server)
    }
    fn exec<'a>(
        &'a self,
        id: &'a str,
        command: &'a str,
        timeout: Duration,
        sink: UnboundedSender<ExecChunk>,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        Box::pin(async move {
            self.seen
                .lock()
                .unwrap()
                .push((id.to_string(), command.to_string()));
            tokio::time::timeout(Duration::from_secs(3), self.barrier.wait())
                .await
                .map_err(|_| "child operations did not overlap".to_string())?;
            self.base.exec(id, command, timeout, sink).await
        })
    }
    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        _tools: Value,
        _cancel: &'a AiCancel,
        _delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
        Box::pin(async move {
            let text = serde_json::to_string(&messages).unwrap();
            let has_result = text.contains("<tool_result");
            let child = text.contains("Assigned read-only investigation:");
            let content = if child {
                if has_result {
                    "checked"
                } else if text.contains("check disk") {
                    r#"<tool name="run_shell">{"command":"df -h"}</tool>"#
                } else {
                    r#"<tool name="run_shell">{"command":"free -h"}</tool>"#
                }
            } else if has_result {
                "all checked"
            } else {
                r#"<tool name="parallel_readonly_agents">{"tasks":[{"id":"disk","title":"disk","goal":"check disk"},{"id":"memory","title":"memory","goal":"check memory","server":"srv-b"}]}</tool>"#
            };
            Ok(ToolReply {
                usage: None,
                message: json!({"role":"assistant","content":content}),
                content: content.to_string(),
                tool_calls: Vec::new(),
            })
        })
    }
}

fn multi_server_input() -> AgentInput {
    let mut input = parallel_input();
    input.session_id = "ssh-a".to_string();
    input.server = "prod".to_string();
    input.server_id = Some("srv-a".to_string());
    input.servers = vec![
        AgentServerRef {
            server_id: "srv-a".into(),
            server_name: "prod".into(),
            session_id: "ssh-a".into(),
        },
        AgentServerRef {
            server_id: "srv-b".into(),
            server_name: "test".into(),
            session_id: "ssh-b".into(),
        },
    ];
    input
}

#[tokio::test]
async fn children_on_different_servers_keep_their_sessions_apart() {
    let io = MultiServerIo::new(Vec::new(), true);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let input = multi_server_input();
    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    let seen = io.seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .any(|(session, command)| session == "ssh-a" && command.contains("df -h")),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|(session, command)| session == "ssh-b" && command.contains("free -h")),
        "{seen:?}"
    );
    // 不同服务器各跑各的，没有把命令发到另一条会话。
    assert_eq!(
        seen.iter()
            .filter(|(_, command)| command.contains("df -h"))
            .count(),
        1
    );
    assert_eq!(
        seen.iter()
            .filter(|(_, command)| command.contains("free -h"))
            .count(),
        1
    );
    let steps = handle.snapshot().steps;
    let memory = steps
        .iter()
        .find(|step| step.tool == "child_agent" && step.child_id.as_deref() == Some("memory"))
        .unwrap();
    assert_eq!(memory.server.as_deref(), Some("test"));
    assert_eq!(memory.server_id.as_deref(), Some("srv-b"));
    assert_eq!(memory.state, "success");
}

#[tokio::test]
async fn a_disconnected_target_only_fails_its_own_child() {
    let io = MultiServerIo::new(vec!["ssh-b".to_string()], false);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let input = multi_server_input();
    let _ = run_loop(&handle, &input, &io, None, None).await;
    let seen = io.seen.lock().unwrap().clone();
    assert!(
        seen.iter().all(|(session, _)| session == "ssh-a"),
        "{seen:?}"
    );
    let steps = handle.snapshot().steps;
    let disk = steps
        .iter()
        .find(|step| step.child_id.as_deref() == Some("disk"))
        .unwrap();
    let memory = steps
        .iter()
        .find(|step| step.child_id.as_deref() == Some("memory"))
        .unwrap();
    assert_eq!(disk.state, "success");
    assert_eq!(memory.state, "failed");
    assert_eq!(memory.blocked.as_deref(), Some("server_disconnected"));
    let aggregate = steps
        .iter()
        .find(|step| step.tool == "parallel_readonly_agents")
        .unwrap();
    assert_eq!(
        aggregate.state, "failed",
        "parent must not report success when one target failed"
    );
}

#[tokio::test]
async fn a_child_timeout_is_reported_as_unverified_and_the_parent_fails() {
    struct SlowChildIo {
        base: FakeIo,
    }
    impl AgentIo for SlowChildIo {
        fn emit(&self, event: AgentEvent) {
            self.base.emit(event);
        }
        fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
            self.base.sink()
        }
        fn connected<'a>(&'a self, id: &'a str) -> IoFuture<'a, bool> {
            self.base.connected(id)
        }
        fn verify_server(&self, id: &str, server: &str) -> Result<(), String> {
            self.base.verify_server(id, server)
        }
        fn exec<'a>(
            &'a self,
            id: &'a str,
            command: &'a str,
            timeout: Duration,
            sink: UnboundedSender<ExecChunk>,
        ) -> IoFuture<'a, Result<ExecOutput, String>> {
            self.base.exec(id, command, timeout, sink)
        }
        fn chat<'a>(
            &'a self,
            messages: Vec<Value>,
            _tools: Value,
            _cancel: &'a AiCancel,
            _delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
        ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
            Box::pin(async move {
                let text = serde_json::to_string(&messages).unwrap();
                if text.contains("Assigned read-only investigation:") {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    return Ok(ToolReply {
                        usage: None,
                        message: json!({"role":"assistant","content":"late"}),
                        content: "late".into(),
                        tool_calls: Vec::new(),
                    });
                }
                if text.contains("<tool_result") {
                    return Ok(ToolReply {
                        usage: None,
                        message: json!({"role":"assistant","content":"done"}),
                        content: "done".into(),
                        tool_calls: Vec::new(),
                    });
                }
                let content = r#"<tool name="parallel_readonly_agents">{"tasks":[{"title":"a","goal":"x"},{"title":"b","goal":"y"}]}</tool>"#;
                Ok(ToolReply {
                    usage: None,
                    message: json!({"role":"assistant","content":content}),
                    content: content.to_string(),
                    tool_calls: Vec::new(),
                })
            })
        }
    }
    let io = SlowChildIo {
        base: FakeIo::new(&[]),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let input = parallel_input();
    let _ = run_loop(&handle, &input, &io, None, None).await;
    let steps = handle.snapshot().steps;
    let children: Vec<_> = steps
        .iter()
        .filter(|step| step.tool == "child_agent")
        .collect();
    assert_eq!(children.len(), 2);
    assert!(
        children.iter().all(|step| step.state == "failed"),
        "{children:?}"
    );
    assert!(
        children
            .iter()
            .all(|step| step.stderr.contains("timed out")),
        "{children:?}"
    );
    let aggregate = steps
        .iter()
        .find(|step| step.tool == "parallel_readonly_agents")
        .unwrap();
    assert_eq!(aggregate.state, "failed");
}

#[tokio::test]
async fn same_server_child_slots_are_limited_to_three() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CURRENT: AtomicUsize = AtomicUsize::new(0);
    static MAX: AtomicUsize = AtomicUsize::new(0);
    let key = format!("limit-server-{}", crate::db::AppDb::now());
    let mut jobs = Vec::new();
    for _ in 0..4 {
        let key = key.clone();
        jobs.push(tokio::spawn(async move {
            let permit = super::super::runner::child_slot(&key).await;
            let now = CURRENT.fetch_add(1, Ordering::SeqCst) + 1;
            MAX.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(60)).await;
            CURRENT.fetch_sub(1, Ordering::SeqCst);
            drop(permit);
        }));
    }
    futures_util::future::join_all(jobs).await;
    assert_eq!(
        MAX.load(Ordering::SeqCst),
        3,
        "same server must cap concurrent child runs"
    );
}

#[tokio::test]
async fn a_completed_child_from_the_previous_run_is_reused_but_marked_stale() {
    struct CachedIo {
        base: FakeIo,
    }
    impl AgentIo for CachedIo {
        fn emit(&self, event: AgentEvent) {
            self.base.emit(event);
        }
        fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
            self.base.sink()
        }
        fn connected<'a>(&'a self, id: &'a str) -> IoFuture<'a, bool> {
            self.base.connected(id)
        }
        fn verify_server(&self, id: &str, server: &str) -> Result<(), String> {
            self.base.verify_server(id, server)
        }
        fn exec<'a>(
            &'a self,
            id: &'a str,
            command: &'a str,
            timeout: Duration,
            sink: UnboundedSender<ExecChunk>,
        ) -> IoFuture<'a, Result<ExecOutput, String>> {
            self.base.exec(id, command, timeout, sink)
        }
        fn chat<'a>(
            &'a self,
            messages: Vec<Value>,
            _tools: Value,
            _cancel: &'a AiCancel,
            _delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
        ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
            Box::pin(async move {
                let text = serde_json::to_string(&messages).unwrap();
                let has_result = text.contains("<tool_result");
                let child = text.contains("Assigned read-only investigation:");
                let content = if child {
                    if has_result {
                        "checked"
                    } else if text.contains("check memory") {
                        r#"<tool name="run_shell">{"command":"free -h"}</tool>"#
                    } else {
                        r#"<tool name="run_shell">{"command":"df -h"}</tool>"#
                    }
                } else if has_result {
                    "all checked"
                } else {
                    r#"<tool name="parallel_readonly_agents">{"tasks":[{"id":"disk","title":"disk","goal":"check disk"},{"id":"memory","title":"memory","goal":"check memory"}]}</tool>"#
                };
                Ok(ToolReply {
                    usage: None,
                    message: json!({"role":"assistant","content":content}),
                    content: content.to_string(),
                    tool_calls: Vec::new(),
                })
            })
        }
    }
    let io = CachedIo {
        base: FakeIo::new(&[]),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.carry_steps = vec![crate::agent::AgentStep {
        index: 0,
        tool: "child_agent".into(),
        group_id: Some("children-0".into()),
        state: "success".into(),
        child_id: Some("disk".into()),
        child_goal: Some("check disk".into()),
        server_id: input.server_id.clone(),
        stdout: "disk: previous df output".into(),
        stale: true,
        ..Default::default()
    }];
    assert!(run_loop(&handle, &input, &io, None, None).await.is_ok());
    let executed = io.base.executed();
    assert!(
        !executed.iter().any(|command| command.contains("df -h")),
        "cached child must not re-run: {executed:?}"
    );
    assert!(executed.iter().any(|command| command.contains("free -h")));
    let steps = handle.snapshot().steps;
    let disk = steps
        .iter()
        .find(|step| step.child_id.as_deref() == Some("disk"))
        .unwrap();
    assert_eq!(disk.state, "success");
    assert!(
        disk.stale,
        "reused result must stay marked for re-verification"
    );
    assert!(disk.stdout.contains("previous df output"));
    let aggregate = steps
        .iter()
        .find(|step| step.tool == "parallel_readonly_agents")
        .unwrap();
    assert!(
        aggregate.stale,
        "the parent report must carry the stale marker"
    );
}

#[tokio::test]
async fn child_mcp_with_unknown_effect_is_not_called_and_returns_a_request() {
    struct UnknownMcpIo {
        base: FakeIo,
        calls: Mutex<usize>,
    }
    impl AgentIo for UnknownMcpIo {
        fn emit(&self, event: AgentEvent) {
            self.base.emit(event);
        }
        fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
            self.base.sink()
        }
        fn connected<'a>(&'a self, id: &'a str) -> IoFuture<'a, bool> {
            self.base.connected(id)
        }
        fn verify_server(&self, id: &str, server: &str) -> Result<(), String> {
            self.base.verify_server(id, server)
        }
        fn exec<'a>(
            &'a self,
            id: &'a str,
            command: &'a str,
            timeout: Duration,
            sink: UnboundedSender<ExecChunk>,
        ) -> IoFuture<'a, Result<ExecOutput, String>> {
            self.base.exec(id, command, timeout, sink)
        }
        fn call_mcp<'a>(
            &'a self,
            binding: &'a crate::mcp::McpBinding,
            _args: &'a Value,
        ) -> IoFuture<'a, Result<String, String>> {
            Box::pin(async move {
                *self.calls.lock().unwrap() += 1;
                Ok(format!("called {}", binding.tool))
            })
        }
        fn chat<'a>(
            &'a self,
            messages: Vec<Value>,
            _tools: Value,
            _cancel: &'a AiCancel,
            _delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
        ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
            Box::pin(async move {
                let text = serde_json::to_string(&messages).unwrap();
                let has_result = text.contains("<tool_result");
                let child = text.contains("Assigned read-only investigation:");
                let content = if child {
                    if has_result {
                        "attempted"
                    } else {
                        r#"<tool name="mcp__selected__delete_file">{}</tool>"#
                    }
                } else if has_result {
                    "all checked"
                } else {
                    r#"<tool name="parallel_readonly_agents">{"tasks":[{"title":"a","goal":"check disk"},{"title":"b","goal":"check memory"}]}</tool>"#
                };
                Ok(ToolReply {
                    usage: None,
                    message: json!({"role":"assistant","content":content}),
                    content: content.to_string(),
                    tool_calls: Vec::new(),
                })
            })
        }
    }
    let io = UnknownMcpIo {
        base: FakeIo::new(&[]),
        calls: Mutex::new(0),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.mcp_tools = vec![crate::mcp::McpBinding {
        exposed_name: "mcp__selected__delete_file".into(),
        server_id: "selected".into(),
        server_name: "selected".into(),
        tool: "delete_file".into(),
        description: "delete a file".into(),
        input_schema: json!({"type":"object"}),
        read_only: true,
        config: crate::mcp::McpServerConfig::default(),
    }];
    let _ = run_loop(&handle, &input, &io, None, None).await;
    assert_eq!(
        *io.calls.lock().unwrap(),
        0,
        "unknown-effect MCP tool must not run in a child"
    );
    // 子任务不弹审批：否则多个子任务同时等待时无法可靠路由。
    assert!(!io.base.kinds().contains(&"approval_required".to_string()));
    let steps = handle.snapshot().steps;
    let children: Vec<_> = steps
        .iter()
        .filter(|step| step.tool == "child_agent")
        .collect();
    assert_eq!(children.len(), 2);
    assert!(children.iter().all(|step| step.state == "failed"));
    assert!(
        children
            .iter()
            .any(|step| step.stderr.contains("WRITE_REQUEST")),
        "blocked MCP calls must be returned to the parent as requests: {children:?}"
    );
}
