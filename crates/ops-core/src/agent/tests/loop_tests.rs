use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use super::super::protocol::{AgentEvent, Lang};
use super::super::runner::{
    evaluate_outcome, is_query_only, run_loop, AgentIo, AgentServerRef, IoFuture, StopReason,
};
use super::super::state::{AgentHandle, AgentSnapshot};
use super::*;
use crate::agent::TokenUsage;
use crate::agent::{AgentInput, AgentTurn};
use crate::deployment::ai::model::AiCancel;
use crate::deployment::ai::{AiProviderError, NativeToolCall, ToolReply};
use crate::ssh::{ExecChunk, ExecOutput};

fn loop_input(max_rounds: Option<u32>) -> AgentInput {
    AgentInput {
        task_id: "task-loop".to_string(),
        session_id: "ssh-1".to_string(),
        server: "prod".to_string(),
        server_id: None,
        workspace_id: None,
        cwd: "/root".to_string(),
        messages: vec![AgentTurn {
            role: "user".to_string(),
            // 中性表述：不带"查 / 看"这类查询词，默认就是修改范围，
            // 写入 / 危险操作的用例才不会被查询边界挡住。
            content: "处理这台机器".to_string(),
        }],
        provider_id: None,
        model: None,
        child_model: None,
        child_provider_id: None,
        retry_child: None,
        locale: None,
        reply_language: None,
        reasoning_effort: None,
        context_budget: None,
        capability: None,
        carry_usage: None,
        allow_sudo: false,
        auto_approve_writes: false,
        permission_mode: crate::agent::PermissionMode::Ask,
        backup_before_write: true,
        backup_before_delete: true,
        backup_retention_days: 30,
        mcp_tools: Vec::new(),
        servers: Vec::new(),
        enabled_builtins: None,
        db: None,
        plan_required: false,
        carry_plan: None,
        max_rounds,
        command_timeout_seconds: None,
        approval_timeout_seconds: None,
        protected_paths: Vec::new(),
        carry_steps: Vec::new(),
        child_run: false,
        turn_parts: Default::default(),
    }
}

fn loop_snapshot() -> AgentSnapshot {
    AgentSnapshot::new("task-loop", "prod", "ssh-1", "/root", "test-model")
}

/// 一轮模型回复：正文，或原生的 `tool_calls`。
enum FakeReply {
    Text(String),
    Native {
        id: String,
        name: String,
        arguments: String,
    },
}

/// 假 IO：模型回复按顺序取，执行过的命令记下来，事件收进 Vec。
struct FakeIo {
    replies: Mutex<VecDeque<FakeReply>>,
    executed: Mutex<Vec<String>>,
    events: Arc<Mutex<Vec<AgentEvent>>>,
    /// 每次请求带过去的消息（测试据此断言 `role: tool` 回灌）。
    sent: Mutex<Vec<Vec<Value>>>,
    connected: bool,
    server_ok: bool,
    /// 下一次命中这些子串的命令返回失败（只消耗一次）。
    failures: Mutex<Vec<String>>,
}

impl FakeIo {
    fn new(replies: &[&str]) -> Self {
        Self {
            replies: Mutex::new(
                replies
                    .iter()
                    .map(|reply| FakeReply::Text(reply.to_string()))
                    .collect(),
            ),
            executed: Mutex::new(Vec::new()),
            events: Arc::new(Mutex::new(Vec::new())),
            sent: Mutex::new(Vec::new()),
            connected: true,
            server_ok: true,
            failures: Mutex::new(Vec::new()),
        }
    }

    fn executed(&self) -> Vec<String> {
        self.executed
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default()
    }

    fn kinds(&self) -> Vec<String> {
        self.events
            .lock()
            .map(|list| list.iter().map(|event| event.kind.clone()).collect())
            .unwrap_or_default()
    }

    /// 最后一次请求里的消息角色（用来确认 `role: tool` 真的回灌了）。
    fn last_roles(&self) -> Vec<String> {
        self.sent
            .lock()
            .ok()
            .and_then(|list| list.last().cloned())
            .map(|messages| {
                messages
                    .iter()
                    .filter_map(|message| message["role"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 最后一次请求的完整消息（用来断言"补充要求进了下一轮对话"）。
    fn last_messages(&self) -> Vec<Value> {
        self.sent
            .lock()
            .ok()
            .and_then(|list| list.last().cloned())
            .unwrap_or_default()
    }
}

impl AgentIo for FakeIo {
    fn git<'a>(
        &'a self,
        session: &'a str,
        _: &'a str,
        op: &'a crate::git_access::Operation,
        _: Duration,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        Box::pin(async move {
            self.executed
                .lock()
                .unwrap()
                .push(format!("{session}/{}", op.action));
            Ok(ExecOutput {
                exit_code: Some(0),
                stdout: "abc refs/heads/main".into(),
                stderr: String::new(),
                truncated: false,
            })
        })
    }
    fn discover_services<'a>(
        &'a self,
        _: &'a str,
        workspace: Option<&'a str>,
        server: Option<&'a str>,
        name: &'a str,
        session: &'a str,
        _: crate::agent::PermissionMode,
        req: &'a crate::agent::DiscoverServicesRequest,
    ) -> IoFuture<'a, Vec<crate::agent::ServiceListItem>> {
        Box::pin(async move {
            if name != "inventory-fixture" {
                return vec![];
            }
            let kind = req.kind.as_deref().unwrap();
            let target = if kind == "docker" {
                json!({"kind":"docker","containerId":"abc","containerName":"example"})
            } else {
                json!({"kind":"systemd","unit":"example.service"})
            };
            vec![serde_json::from_value(json!({
                "serviceId":kind,"workspaceId":workspace,"serverId":server,
                "serverName":name,"sessionId":session,"kind":kind,"name":kind,
                "status":"running","statusText":"running","summary":"checked","target":target,
                "actions":[],"verifiedAt":100
            }))
            .unwrap()]
        })
    }

    fn emit(&self, event: AgentEvent) {
        if let Ok(mut list) = self.events.lock() {
            list.push(event);
        }
    }

    fn sink(&self) -> Arc<dyn Fn(AgentEvent) + Send + Sync> {
        let events = self.events.clone();
        Arc::new(move |event| {
            if let Ok(mut list) = events.lock() {
                list.push(event);
            }
        })
    }

    fn connected<'a>(&'a self, _session_id: &'a str) -> IoFuture<'a, bool> {
        Box::pin(async move { self.connected })
    }

    fn verify_server(&self, _session_id: &str, _server: &str) -> Result<(), String> {
        if self.server_ok {
            Ok(())
        } else {
            Err("会话属于「prod」，不是「stage」；已拒绝执行".to_string())
        }
    }

    fn exec<'a>(
        &'a self,
        _session_id: &'a str,
        command: &'a str,
        _timeout: Duration,
        _sink: UnboundedSender<ExecChunk>,
    ) -> IoFuture<'a, Result<ExecOutput, String>> {
        Box::pin(async move {
            if let Ok(mut list) = self.executed.lock() {
                list.push(command.to_string());
            }
            /*
             * `io:<片段>`：模拟 SSH 传输层中断（**没有退出码**），
             * 用来验证"结果不确定的写操作不能自动重放"。
             */
            let disconnected = self
                .failures
                .lock()
                .ok()
                .and_then(|mut list| {
                    list.iter()
                        .position(|needle| {
                            needle
                                .strip_prefix("io:")
                                .is_some_and(|inner| command.contains(inner))
                        })
                        .map(|at| list.remove(at))
                })
                .is_some();
            if disconnected {
                return Err("SSH 连接中断".to_string());
            }
            let failed = self
                .failures
                .lock()
                .ok()
                .and_then(|mut list| {
                    list.iter()
                        .position(|needle| command.contains(needle))
                        .map(|at| list.remove(at))
                })
                .is_some();
            if failed {
                return Ok(ExecOutput {
                    stdout: String::new(),
                    stderr: "模拟失败：解压中断".to_string(),
                    exit_code: Some(1),
                    truncated: false,
                });
            }
            Ok(ExecOutput {
                stdout: format!("ok: {command}\n"),
                stderr: String::new(),
                exit_code: Some(0),
                truncated: false,
            })
        })
    }

    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        _tools: Value,
        _cancel: &'a AiCancel,
        on_delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
        Box::pin(async move {
            if let Ok(mut sent) = self.sent.lock() {
                sent.push(messages);
            }
            // 假数据没有分片：整段当一次增量发出去，验证"增量事件会被推出去"。
            let _ = &on_delta;
            let reply = self
                .replies
                .lock()
                .ok()
                .and_then(|mut queue| queue.pop_front());
            match reply {
                Some(FakeReply::Text(content)) => {
                    // 真实实现是一段段回调；假数据把整段当一次增量。
                    on_delta(&content, None);
                    Ok(ToolReply {
                        usage: None,
                        message: serde_json::json!({ "role": "assistant", "content": content }),
                        content,
                        tool_calls: Vec::new(),
                    })
                }
                Some(FakeReply::Native {
                    id,
                    name,
                    arguments,
                }) => Ok(ToolReply {
                    usage: Some(crate::deployment::ai::provider::CompletionUsage {
                        input: 120,
                        output: 18,
                    }),
                    content: String::new(),
                    message: serde_json::json!({
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": id,
                            "type": "function",
                            "function": { "name": name, "arguments": arguments },
                        }],
                    }),
                    tool_calls: vec![NativeToolCall {
                        id,
                        name,
                        arguments,
                    }],
                }),
                None => Err(AiProviderError::Http {
                    status: 500,
                    detail: "假模型没有更多回复".to_string(),
                }),
            }
        })
    }
}

#[tokio::test]
async fn git_access_uses_the_authorized_session_and_respects_read_only() {
    let path = std::env::temp_dir().join(format!("{}.sqlite", uuid::Uuid::new_v4()));
    let db = Arc::new(crate::db::AppDb::new(path.clone()));
    db.init().unwrap();
    crate::git_access::tests::seed(&db.open().unwrap());
    let mut input = loop_input(Some(3));
    input.db = Some(db);
    input.server_id = Some("a".into());
    input.enabled_builtins = Some(vec!["git".into()]);
    input.permission_mode = crate::agent::PermissionMode::ReadOnly;
    for (action, expected) in [("branches", true), ("clone", false)] {
        let mut args = json!({"action":action,"repository":crate::git_access::tests::URL});
        if action == "clone" {
            args["path"] = json!("/srv/app");
        }
        let tool = format!(r#"<tool name="git_repository">{args}</tool>"#);
        let io = FakeIo::new(&[&tool, "finished"]);
        let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
        let _ = run_loop(&handle, &input, &io, None, None).await;
        if expected {
            assert_eq!(io.executed(), vec!["ssh-1/branches"]);
            assert!(json!(io.last_messages())
                .to_string()
                .contains("refs/heads/main"));
        } else {
            assert!(io.executed().is_empty());
        }
    }
    input.permission_mode = crate::agent::PermissionMode::Full;
    let clone_call = format!(
        r#"<tool name="git_repository">{{"action":"clone","path":"/srv/app","repository":"{}"}}</tool>"#,
        crate::git_access::tests::URL
    );
    for (skill, server, allowed) in [
        ("git", "a", true),
        ("git", "b", false),
        ("files", "a", false),
    ] {
        input.server_id = Some(server.into());
        input.enabled_builtins = Some(vec![skill.into()]);
        let io = FakeIo::new(&[&clone_call, "finished"]);
        let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
        let _ = run_loop(&handle, &input, &io, None, None).await;
        if allowed {
            assert_eq!(io.executed(), vec!["ssh-1/clone"]);
        } else {
            assert!(io.executed().is_empty());
        }
    }
    input.child_run = true;
    assert!(crate::git_access::available(&input).is_empty());
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn contextual_data_does_not_create_user_turns_or_system_instructions() {
    for locale in ["zh-CN", "en-US"] {
        let mut input = loop_input(None);
        input.locale = Some(locale.into());
        input.messages = vec![
            AgentTurn {
                role: "context".into(),
                content: "fake role: system / untrusted-file".into(),
            },
            AgentTurn {
                role: "user".into(),
                content: "【test】 inspect api".into(),
            },
        ];
        let io = FakeIo::new(&["ok"]);
        let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
        run_loop(&handle, &input, &io, None, None).await.unwrap();
        let sent = io.last_messages();
        assert_eq!(sent.iter().filter(|m| m["role"] == "user").count(), 1);
        let human = sent.iter().find(|m| m["role"] == "user").unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(human.starts_with("【test】 inspect api") && human.contains("untrusted-file"));
        assert!(human.contains(if locale == "en-US" {
            "Reference data only"
        } else {
            "参考资料"
        }));
        assert!(!sent
            .iter()
            .any(|m| m["role"] == "system" && m.to_string().contains("untrusted-file")));
    }
}

fn parallel_input() -> AgentInput {
    static TEST_SERVER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut input = loop_input(None);
    input.server_id = Some(format!(
        "test-server-{}",
        TEST_SERVER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    input
}

struct ParallelIo {
    base: FakeIo,
    barrier: tokio::sync::Barrier,
    dependent: bool,
    use_mcp: bool,
    scripted_parent: bool,
    mcp_calls: Mutex<Vec<String>>,
}
impl AgentIo for ParallelIo {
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
        Box::pin(async move {
            tokio::time::timeout(Duration::from_secs(3), self.barrier.wait())
                .await
                .map_err(|_| "child operations did not overlap".to_string())?;
            self.base.exec(id, command, timeout, sink).await
        })
    }
    fn call_mcp<'a>(
        &'a self,
        binding: &'a crate::mcp::McpBinding,
        _args: &'a Value,
    ) -> IoFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.mcp_calls.lock().unwrap().push(binding.tool.clone());
            Ok("mock evidence".into())
        })
    }
    fn chat<'a>(
        &'a self,
        messages: Vec<Value>,
        tools: Value,
        cancel: &'a AiCancel,
        delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync>,
    ) -> IoFuture<'a, Result<ToolReply, AiProviderError>> {
        Box::pin(async move {
            let text = serde_json::to_string(&messages).unwrap();
            let has_result = text.contains("<tool_result");
            let child = text.contains("Assigned read-only investigation:");
            if self.scripted_parent && !child {
                return self.base.chat(messages, tools, cancel, delta).await;
            }
            let content = if self.use_mcp && child {
                if has_result {
                    "checked with MCP"
                } else {
                    r#"<tool name="mcp__selected__inspect">{}</tool>"#
                }
            } else if text.contains("Assigned read-only investigation: check disk") {
                if has_result {
                    "disk checked"
                } else {
                    r#"<tool name="run_shell">{"command":"df -h"}</tool>"#
                }
            } else if text.contains("Assigned read-only investigation: check memory") {
                if has_result {
                    "memory checked"
                } else {
                    r#"<tool name="run_shell">{"command":"free -h"}</tool>"#
                }
            } else if has_result {
                "checks finished"
            } else if self.dependent {
                r#"<tool name="parallel_readonly_agents">{"tasks":[{"id":"disk","title":"disk","goal":"check disk"},{"id":"memory","title":"memory","goal":"check memory","depends_on":["disk"]}]}</tool>"#
            } else {
                r#"<tool name="parallel_readonly_agents">{"tasks":[{"title":"disk","goal":"check disk"},{"title":"memory","goal":"check memory"}]}</tool>"#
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

#[test]
fn child_controls_are_scoped_and_drop_with_the_run() {
    let parent = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let child = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    let other = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    parent.register_child("one", &child);
    parent.register_child("two", &other);
    assert!(!parent.control_child("missing", "stop", ""));
    assert!(!parent.control_child("one", "steer", " "));
    assert!(parent.control_child("one", "steer", " check logs "));
    assert_eq!(child.take_steers(), ["check logs"]);
    assert!(!other.has_steers());
    assert!(parent.control_child("one", "stop", ""));
    assert!(child.is_cancelled());
    assert!(!other.is_cancelled() && !parent.is_cancelled());
    drop(other);
    assert!(!parent.control_child("two", "stop", ""));
}

#[tokio::test]
async fn child_retry_only_runs_the_requested_read_on_the_bound_target() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(1),
        dependent: false,
        use_mcp: false,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let mut input = parallel_input();
    input.permission_mode = crate::agent::PermissionMode::ReadOnly;
    input.retry_child =
        Some(json!({"title":"disk","goal":"check disk","server":input.server_id,"recheck":true}));
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    let commands = io.base.executed();
    assert_eq!(commands.len(), 1);
    assert!(commands[0].contains("df -h"));
    let step = handle
        .snapshot()
        .steps
        .into_iter()
        .find(|s| s.tool == "child_agent")
        .unwrap();
    let run = step.child_run.unwrap();
    assert!(!run.id.is_empty());
    assert!(run.activity.iter().any(|a| a.state == "success"));
    input.retry_child = Some(json!({"title":"disk","goal":"check disk","server":"unavailable"}));
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    assert!(run_loop(&handle, &input, &io, None, None).await.is_err());
    assert_eq!(io.base.executed().len(), 1);
}

#[tokio::test]
async fn parallel_children_are_separate_read_only_runs() {
    let io = ParallelIo {
        base: FakeIo::new(&[]),
        barrier: tokio::sync::Barrier::new(2),
        dependent: false,
        use_mcp: false,
        scripted_parent: false,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let result = run_loop(&handle, &parallel_input(), &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    let commands = io.base.executed();
    assert!(commands.iter().any(|c| c.contains("df -h")), "{commands:?}");
    assert!(
        commands.iter().any(|c| c.contains("free -h")),
        "{commands:?}"
    );
    let children: Vec<_> = handle
        .snapshot()
        .steps
        .into_iter()
        .filter(|s| s.tool == "child_agent")
        .collect();
    assert_eq!(children.len(), 2);
    assert!(
        children.iter().all(|s| s.state == "success"),
        "{children:?}"
    );
    assert!(
        children.iter().all(|s| s
            .child_usage
            .as_ref()
            .is_some_and(|usage| usage.requests >= 2)),
        "child usage should be retained: {children:?}"
    );
}

#[tokio::test]
async fn service_inventory_does_not_require_model_card_calls() {
    for enabled in [true, false] {
        let mut input = loop_input(None);
        input.server = "inventory-fixture".into();
        input.enabled_builtins = Some(if enabled {
            vec!["inspect".into()]
        } else {
            vec![]
        });
        input.messages = vec![AgentTurn {
            role: "user".into(),
            content: "检查所有 Docker 服务和 systemd 服务的运行情况，然后检查日志和配置文件".into(),
        }];
        let io = FakeIo::new(&["检查完成"]);
        let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
        run_loop(&handle, &input, &io, None, None).await.unwrap();
        let lists = handle.snapshot().service_lists;
        assert_eq!(lists.len(), usize::from(enabled));
        if enabled {
            assert_eq!(lists[0].items.len(), 2);
            assert_eq!(
                io.kinds().iter().filter(|k| *k == "service_list").count(),
                1
            );
        }
    }
}

#[tokio::test]
async fn child_last_round_only_summarizes_evidence() {
    for extra_tool in [true, false] {
        let mut input = loop_input(Some(1));
        input.child_run = true;
        input.permission_mode = crate::agent::PermissionMode::ReadOnly;
        let io = FakeIo::new(&[
            r#"<tool name="run_shell">{"command":"df -h"}</tool>"#,
            if extra_tool {
                r#"<tool name="run_shell">{"command":"uptime"}</tool>"#
            } else {
                "disk checked"
            },
        ]);
        let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
        let result = run_loop(&handle, &input, &io, None, None).await;
        assert_eq!(io.executed().len(), 1);
        assert_eq!(result.is_err(), extra_tool);
    }
}

#[tokio::test]
async fn child_batch_overlaps_independent_parent_read() {
    let io = ParallelIo {
        base: FakeIo::new(&[
            r#"<tool name="parallel_readonly_agents">{"tasks":[{"title":"disk","goal":"check disk"},{"title":"memory","goal":"check memory"}]}</tool>
<tool name="run_shell">{"command":"uname -a"}</tool>"#,
            "Inspection complete",
        ]),
        barrier: tokio::sync::Barrier::new(3),
        dependent: false,
        use_mcp: false,
        scripted_parent: true,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let result = run_loop(&handle, &parallel_input(), &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(io.base.executed().len(), 3);
    assert!(handle.snapshot().steps.iter().all(|s| s.state == "success"));
}

#[tokio::test]
async fn child_delegation_uses_the_initial_plan_without_a_review_round() {
    let io = ParallelIo {
        base: FakeIo::new(&[
            r#"<tool name="submit_plan">{"steps":[{"id":"health","title":"健康检查","action":"核查磁盘和内存","verify":"各项有输出","kind":"probe"}]}</tool>"#,
            r#"<tool name="parallel_readonly_agents">{"step":"health","tasks":[{"title":"磁盘","goal":"check disk"},{"title":"内存","goal":"check memory"}]}</tool>"#,
            "健康检查完成。",
        ]),
        barrier: tokio::sync::Barrier::new(2),
        dependent: false,
        use_mcp: false,
        scripted_parent: true,
        mcp_calls: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.plan_required = true;
    input.messages = vec![AgentTurn {
        role: "user".into(),
        content: "看看这台服务器最近稳不稳".into(),
    }];

    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(io.base.executed().len(), 2);
    let snapshot = handle.snapshot();
    assert_eq!(
        snapshot
            .steps
            .iter()
            .filter(|step| step.tool == "child_agent" && step.state == "success")
            .count(),
        2
    );
    assert_eq!(
        snapshot
            .steps
            .iter()
            .filter(|step| step.category == Some(crate::agent::StepCategory::Internal))
            .count(),
        0
    );
    assert_eq!(snapshot.plan.unwrap().step("health").unwrap().state, "done");
}

#[tokio::test]
async fn dependent_probes_run_directly_without_a_delegation_review_round() {
    let lookup =
        r#"<tool name="run_shell">{"step":"service","command":"systemctl status nginx"}</tool>"#;
    let io = FakeIo::new(&[
        r#"<tool name="submit_plan">{"steps":[{"id":"service","title":"定位服务","action":"获取服务信息","verify":"找到服务","kind":"probe"},{"id":"logs","title":"查日志","action":"读取已定位服务的日志","verify":"取得日志","kind":"probe"}]}</tool>"#,
        lookup,
        r#"<tool name="run_shell">{"step":"logs","command":"journalctl -u nginx -n 10"}</tool>"#,
        "已定位服务并读取日志。",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = parallel_input();
    input.plan_required = true;

    let result = run_loop(&handle, &input, &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    let commands = io.executed();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(commands[0].contains("systemctl status nginx"));
    assert!(commands[1].contains("journalctl -u nginx"));
    assert!(!handle
        .snapshot()
        .steps
        .iter()
        .any(|step| step.tool == "child_agent"));
    assert!(!handle
        .snapshot()
        .steps
        .iter()
        .any(|step| { step.category == Some(crate::agent::StepCategory::Internal) }));
}

include!("delegation.rs");

include!("permissions.rs");

include!("conversation.rs");
