//! Background streaming AI chat task.
//!
//! Runs a single OpenAI-compatible completion on the Tokio runtime, publishes
//! `ChatDelta` events, persists the final assistant message, and always ends
//! with exactly one `ChatCompleted` event before returning to the scheduler.

use rust_ops_agent::{runner::run_work_agent, AgentError, AgentObserver, PermissionMode};
use rust_ops_ai::{AiClientConfig, AiError, ChatTurn, OpenAiClient};
use rust_ops_common::events::{AgentToolStep, AppEvent, ChatOutcome, NoticeLevel};
use rust_ops_common::ids::{MessageId, ServerId, SessionId, TaskId};
#[cfg(test)]
use rust_ops_common::secrets;
use rust_ops_storage::Store;

use crate::scheduler::{ScheduleError, TaskContext, TaskScheduler};
use crate::server_service::{ServerService, ServerToolExecutor};

/// Title shown in the task list while a reply is streaming.
pub const CHAT_TASK_TITLE: &str = "AI 对话";

/// Server binding for one chat request. Tools executed for this request are
/// permanently bound to this stable server id.
#[derive(Clone)]
pub struct ServerBinding {
    pub(crate) cluster: bool,
    pub(crate) inspectors: crate::server_service::Inspectors,
    pub(crate) planning: bool,
    pub(crate) verify_first: bool,
    pub(crate) rules: rust_ops_agent::rules::Policy,
    pub(crate) recovery_enabled: bool,
    pub(crate) mailbox: crate::gpui_chat::steering::Mailbox,
    pub access: PermissionMode,
    pub gate: crate::approval::Gate,
    /// Shared server backend.
    pub service: ServerService,
    /// Bound server identifier.
    pub server_id: ServerId,
}

impl std::fmt::Debug for ServerBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerBinding")
            .field("server_id", &self.server_id)
            .finish()
    }
}

/// Inputs for one assistant reply.
#[derive(Debug, Clone)]
pub struct ChatRequest {
    /// Snapshot captured when the user submitted the message. No key material.
    pub provider: Option<rust_ops_storage::AiProviderRecord>,
    /// Session receiving the reply.
    pub session_id: SessionId,
    /// Identifier assigned to the assistant message.
    pub assistant_message_id: MessageId,
    /// Conversation turns including the system prompt and latest user message.
    pub turns: Vec<ChatTurn>,
    /// Bound server for tool execution; `None` runs a plain model reply.
    pub server: Option<ServerBinding>,
}

/// Spawns the reply generation on the scheduler.
pub fn spawn_chat(
    scheduler: &TaskScheduler,
    store: Store,
    request: ChatRequest,
) -> Result<TaskId, ScheduleError> {
    scheduler.spawn(CHAT_TASK_TITLE, move |ctx| async move {
        run_chat(ctx, store, request, false, None).await
    })
}

/// Do not start a potentially mutating run before its originating request
/// is durably recorded. Completion callbacks on the UI thread are not needed.
pub(crate) fn spawn_saved_chat(
    scheduler: &TaskScheduler,
    store: Store,
    request: ChatRequest,
    database: Option<crate::data_tools::db_chat::Access>,
    recall: bool,
    options: rust_ops_ai::run_options::Options,
    ready: tokio::sync::oneshot::Receiver<bool>,
) -> Result<TaskId, ScheduleError> {
    scheduler.spawn(CHAT_TASK_TITLE, move |ctx| async move {
        if !matches!(ready.await, Ok(true)) {
            return Err(fail_reply(
                &ctx,
                request.session_id,
                request.assistant_message_id,
                "消息未能保存，本次没有发送请求。".into(),
            ));
        }
        if ctx.is_cancelled() {
            crate::checkpoint::save(
                &store,
                request.session_id,
                request.assistant_message_id,
                request.provider.as_ref().map_or("", |p| p.model.as_str()),
                &[],
                None,
            );
            ctx.publish(AppEvent::ChatCompleted {
                session_id: request.session_id,
                message_id: request.assistant_message_id,
                outcome: ChatOutcome::Cancelled {
                    partial: String::new(),
                },
            });
            return Ok(());
        }
        let mut request = request;
        if recall && database.is_none() {
            let server = request
                .server
                .as_ref()
                .filter(|b| !b.cluster)
                .map(|b| b.server_id.to_string());
            let local = store.clone();
            if let Ok(Ok(notes)) =
                tokio::task::spawn_blocking(move || local.chat_notes(server.as_deref())).await
            {
                crate::chat_notes::add_context(&mut request.turns, notes);
            }
        }
        rust_ops_ai::run_options::CURRENT
            .scope(options, run_chat(ctx, store, request, true, database))
            .await
    })
}
fn fail_reply(
    ctx: &TaskContext,
    session_id: SessionId,
    message_id: MessageId,
    message: String,
) -> anyhow::Error {
    ctx.publish(AppEvent::ChatCompleted {
        session_id,
        message_id,
        outcome: ChatOutcome::Failed {
            message: message.clone(),
        },
    });
    anyhow::anyhow!(message)
}

async fn run_chat(
    ctx: TaskContext,
    store: Store,
    request: ChatRequest,
    saved_request: bool,
    database: Option<crate::data_tools::db_chat::Access>,
) -> anyhow::Result<()> {
    let session_id = request.session_id;
    let message_id = request.assistant_message_id;

    let reject = |message: String| {
        if saved_request {
            crate::checkpoint::save(
                &store,
                session_id,
                message_id,
                request.provider.as_ref().map_or("", |p| p.model.as_str()),
                &[],
                Some(&message),
            );
        }
        fail_reply(&ctx, session_id, message_id, message)
    };
    let Some(provider) = request.provider.clone() else {
        return Err(reject("还没有配置 AI 模型，请先在设置中添加模型。".into()));
    };
    match store.get_provider(provider.id) {
        Ok(Some(current))
            if current.enabled
                && current.base_url == provider.base_url
                && current.api_key_ref == provider.api_key_ref
                && current.allow_insecure_http == provider.allow_insecure_http => {}
        Ok(Some(_)) => return Err(reject("模型连接配置已变化，请重新选择模型。".into())),
        Ok(None) => {
            return Err(reject(
                "还没有配置 AI 模型，请在「模型与供应商」中添加。".to_owned(),
            ));
        }
        Err(error) => {
            return Err(reject(format!("读取模型配置失败：{error}")));
        }
    };

    if provider.api_key_ref.is_none() {
        return Err(reject(
            "该模型提供商还没有保存 API Key，请在设置中重新填写".to_owned(),
        ));
    };
    let key_source = provider.clone();
    let api_key =
        match tokio::task::spawn_blocking(move || crate::legacy::provider_key(&key_source)).await {
            Ok(Ok(key)) => key,
            Ok(Err(error)) => {
                return Err(reject(format!("读取 API Key 失败：{error}")));
            }
            Err(error) => {
                return Err(reject(format!("读取 API Key 的后台任务失败：{error}")));
            }
        };

    let client = match OpenAiClient::new(AiClientConfig {
        base_url: provider.base_url.clone(),
        model: provider.model.clone(),
        api_key,
        allow_insecure_http: provider.allow_insecure_http,
        timeout_seconds: 180,
    }) {
        Ok(client) => client,
        Err(error) => {
            return Err(reject(error.user_message()));
        }
    };

    let events = ctx.clone();
    let client = client.with_reconnect(move |attempt, limit| {
        events.publish(AppEvent::ChatReconnecting {
            session_id,
            message_id,
            attempt,
            limit,
        });
    });
    let cancel = ctx.cancellation_token();
    if let Some(mut binding) = request.server.clone() {
        if !binding.cluster && !binding.service.pin_for_turn(binding.server_id).await {
            return Err(reject(
                "SSH 会话不可用或服务器身份已变化。请核实连接后重新发送。".into(),
            ));
        }
        return run_agent_reply(ctx, store, request, client, binding, cancel).await;
    }
    let mut accumulated = String::new();
    let mut steps = Vec::new();
    let result = {
        let ctx_ref = &ctx;
        let sink = |delta: &str| {
            accumulated.push_str(delta);
            ctx_ref.publish(AppEvent::ChatDelta {
                session_id,
                message_id,
                delta: delta.to_owned(),
            });
        };
        if let Some(access) = database {
            let mut report = crate::data_tools::db_chat::Trace {
                ctx: &ctx,
                session_id,
                message_id,
                steps: &mut steps,
            };
            access
                .reply(&client, request.turns, &mut report, sink)
                .await
        } else {
            let mut turns = request.turns;
            let (tokens, compacted) = rust_ops_agent::prepare_input(&mut turns, None);
            ctx.publish(AppEvent::ChatContext {
                measured: false,
                cached: None,
                session_id,
                message_id,
                tokens,
                compacted,
            });
            client.chat_stream(turns, &cancel, sink).await
        }
    };

    match result {
        Ok(reply) => {
            if let Some(usage) = &reply.usage {
                publish_usage(&ctx, session_id, message_id, usage)
            }
            finish_success(
                &ctx,
                &store,
                session_id,
                message_id,
                &reply.content,
                &reply.model,
                &steps,
            );
            Ok(())
        }
        Err(AiError::Cancelled) => {
            crate::checkpoint::save(
                &store,
                session_id,
                message_id,
                &provider.model,
                &steps,
                None,
            );
            ctx.publish(AppEvent::ChatCompleted {
                session_id,
                message_id,
                outcome: ChatOutcome::Cancelled {
                    partial: accumulated,
                },
            });
            Ok(())
        }
        Err(error) => {
            let message = error.user_message();
            crate::checkpoint::save(
                &store,
                session_id,
                message_id,
                &provider.model,
                &steps,
                Some(&message),
            );
            ctx.publish(AppEvent::ChatCompleted {
                session_id,
                message_id,
                outcome: ChatOutcome::Failed {
                    message: message.clone(),
                },
            });
            anyhow::bail!(message)
        }
    }
}

fn finish_success(
    ctx: &TaskContext,
    store: &Store,
    session_id: SessionId,
    message_id: MessageId,
    content: &str,
    model: &str,
    steps: &[AgentToolStep],
) {
    let saved = store
        .append_message_with_id(message_id, session_id, "assistant", content, model)
        .and_then(|_| {
            if steps.is_empty() {
                Ok(())
            } else {
                store.save_message_steps(message_id, session_id, steps)
            }
        });
    if let Err(error) = &saved {
        log::error!("保存助手回复失败: {error}");
        ctx.notice(
            NoticeLevel::Warning,
            "本轮记录未完整保存，请在关闭应用前核对。".to_owned(),
        );
    } else {
        log::info!("AI 回复已保存: session={session_id} message={message_id} model={model}");
    }
    ctx.publish(AppEvent::ChatCompleted {
        session_id,
        message_id,
        outcome: ChatOutcome::Completed {
            persisted: saved.is_ok(),
            content: content.to_owned(),
            model: model.to_owned(),
        },
    });
}

struct ChatAgentObserver<'a> {
    verify_first: bool,
    phase: rust_ops_common::events::StepContext,
    mailbox: crate::gpui_chat::steering::Mailbox,
    ctx: &'a TaskContext,
    session_id: SessionId,
    message_id: MessageId,
    accumulated: String,
    started: std::collections::HashMap<rust_ops_common::ids::ToolCallId, std::time::Instant>,
    steps: Vec<AgentToolStep>,
}

pub(crate) fn publish_usage(
    ctx: &TaskContext,
    session_id: SessionId,
    message_id: MessageId,
    usage: &rust_ops_ai::TokenUsage,
) {
    if usage.prompt_tokens > 0 {
        ctx.publish(AppEvent::ChatContext {
            session_id,
            message_id,
            tokens: usage.prompt_tokens as usize,
            compacted: false,
            measured: true,
            cached: usage.cached_tokens,
        });
    }
}
impl AgentObserver for ChatAgentObserver<'_> {
    fn needs_resume_check(&self) -> bool {
        self.verify_first
    }
    fn on_usage(&mut self, usage: &rust_ops_ai::TokenUsage) {
        publish_usage(self.ctx, self.session_id, self.message_id, usage);
    }
    fn has_supplements(&self) -> bool {
        self.mailbox.ready()
    }
    fn take_supplements(&mut self) -> Vec<String> {
        let texts = self.mailbox.receive();
        // Capture the same byte offset and sequence as the live tool receipts. It
        // survives a reload and is independent of when the UI polls the queue.
        for text in &texts {
            self.on_step(&AgentToolStep {
                step_id: rust_ops_common::ids::ToolCallId::new(),
                tool: crate::gpui_chat::steering::RECEIPT.into(),
                summary: "追加消息".into(),
                output: text.clone(),
                status: rust_ops_common::events::AgentToolStatus::Succeeded,
                elapsed_ms: None,
                content_offset: 0,
                context: None,
            });
        }
        texts
    }
    fn on_context(&mut self, tokens: usize, compacted: bool) {
        self.phase.batch += 1;
        self.ctx.publish(AppEvent::ChatContext {
            measured: false,
            cached: None,
            session_id: self.session_id,
            message_id: self.message_id,
            tokens,
            compacted,
        });
    }
    fn on_delta(&mut self, delta: &str) {
        self.accumulated.push_str(delta);
        self.ctx.publish(AppEvent::ChatDelta {
            session_id: self.session_id,
            message_id: self.message_id,
            delta: delta.to_owned(),
        });
    }

    fn on_operation(
        &mut self,
        step: &AgentToolStep,
        read_only: bool,
        objective: Option<(usize, &str)>,
        skill: Option<&str>,
        stage: Option<rust_ops_common::events::DeploymentStage>,
    ) {
        // Direct-run objectives label only this operation. Only update_plan
        // can record an accepted review or change the persistent active phase.
        let previous = self.phase.phase.clone();
        if let Some((i, title)) = objective {
            self.phase.phase = Some((i, title.to_owned()));
        }
        self.phase.read_only = Some(read_only);
        self.phase.deployment = stage;
        self.phase.skill_id = skill.map(str::to_owned);
        self.on_step(step);
        self.phase.phase = previous;
        self.phase.read_only = None;
        self.phase.deployment = None;
        self.phase.skill_id = None;
    }
    fn on_step(&mut self, step: &AgentToolStep) {
        let mut step = step.clone();
        step.content_offset = self.accumulated.trim_start().len();
        step.summary = rust_ops_common::redact::redact_str(&step.summary);
        step.output = rust_ops_common::redact::redact_str(&step.output);
        if step.tool == rust_ops_agent::plan::NAME
            && step.status == rust_ops_common::events::AgentToolStatus::Succeeded
        {
            self.phase.phase = rust_ops_agent::plan::Plan::parse(&step.output).and_then(|plan| {
                let mut active = plan
                    .phases
                    .into_iter()
                    .enumerate()
                    .filter(|(_, p)| p.status == rust_ops_agent::plan::Status::InProgress);
                let (i, p) = active.next()?;
                active.next().is_none().then_some((i, p.title))
            });
        }
        let mut context = self.phase.clone();
        if step.tool == "parallel_inspections" || step.context.is_some() {
            if let Some(target) = step.context.as_ref() {
                context.server = target.server;
            }
        }
        step.context = Some(context);
        if step.status == rust_ops_common::events::AgentToolStatus::Running {
            self.started
                .entry(step.step_id)
                .or_insert_with(std::time::Instant::now);
        } else if let Some(start) = self.started.remove(&step.step_id) {
            step.elapsed_ms = Some(start.elapsed().as_millis() as u64);
        }
        if let Some(existing) = self
            .steps
            .iter_mut()
            .find(|item| item.step_id == step.step_id)
        {
            step.content_offset = existing.content_offset;
            if step.tool != rust_ops_agent::plan::NAME {
                step.context = existing.context.clone();
            }
            *existing = step.clone();
        } else {
            self.steps.push(step.clone());
        }
        self.ctx.publish(AppEvent::AgentStep {
            session_id: self.session_id,
            message_id: self.message_id,
            step: step.clone(),
        });
    }
}

async fn run_agent_reply(
    ctx: TaskContext,
    store: Store,
    request: ChatRequest,
    client: OpenAiClient,
    binding: ServerBinding,
    cancel: tokio_util::sync::CancellationToken,
) -> anyhow::Result<()> {
    let session_id = request.session_id;
    let message_id = request.assistant_message_id;
    let hints = if binding.recovery_enabled {
        let latest = request
            .turns
            .iter()
            .rev()
            .find(|turn| turn.role == "user")
            .map(|turn| turn.content.as_str())
            .unwrap_or_default();
        crate::recovery::hints(&store, binding.server_id, latest).unwrap_or_default()
    } else {
        String::new()
    };
    let executor = ServerToolExecutor {
        cluster: binding.cluster,
        inspectors: binding.inspectors,
        planning: binding.planning,
        rules: binding.rules,
        reviewed_files: Default::default(),
        hints,
        gate: Some(binding.gate),
        service: binding.service,
        server_id: binding.server_id,
    };
    log::info!(
        "Agent 请求开始: session={session_id} server={}",
        binding.server_id
    );
    let mut observer = ChatAgentObserver {
        verify_first: binding.verify_first,
        phase: rust_ops_common::events::StepContext {
            read_only: None,
            deployment: None,
            skill_id: None,
            server: binding.server_id,
            batch: 0,
            phase: None,
        },
        mailbox: binding.mailbox,
        ctx: &ctx,
        session_id,
        message_id,
        accumulated: String::new(),
        started: Default::default(),
        steps: Vec::new(),
    };
    let result = crate::mcp::during_run(
        &executor.service.mcp_sessions,
        session_id,
        binding.server_id,
        binding.access,
        &cancel,
        run_work_agent(
            &client,
            &executor,
            binding.access,
            request.turns,
            &cancel,
            &mut observer,
        ),
    )
    .await;
    match result {
        Ok(reply) => {
            if binding.recovery_enabled && !cancel.is_cancelled() {
                match crate::recovery::learn(&store, binding.server_id, &observer.steps) {
                    Ok(n) if n > 0 => ctx.notice(
                        NoticeLevel::Info,
                        format!("已记住 {n} 条操作纠错方法，可在「已保存的记忆」查看"),
                    ),
                    Err(_) => ctx.notice(NoticeLevel::Warning, "未能保存本次操作纠错方法"),
                    _ => {}
                }
            }
            let content = if reply.content.trim().is_empty() {
                observer.accumulated.trim().to_owned()
            } else {
                reply.content
            };
            finish_success(
                &ctx,
                &store,
                session_id,
                message_id,
                &content,
                client.model(),
                &observer.steps,
            );
            log::info!(
                "Agent 请求完成: rounds={} tool_calls={}",
                reply.rounds,
                reply.tool_calls
            );
            Ok(())
        }
        Err(AgentError::Ai(AiError::Cancelled)) => {
            crate::checkpoint::save(
                &store,
                session_id,
                message_id,
                client.model(),
                &observer.steps,
                None,
            );
            ctx.publish(AppEvent::ChatCompleted {
                session_id,
                message_id,
                outcome: ChatOutcome::Cancelled {
                    partial: observer.accumulated,
                },
            });
            Ok(())
        }
        Err(error) => {
            let message = match &error {
                AgentError::Ai(ai) => ai.user_message(),
                other => other.to_string(),
            };
            crate::checkpoint::save(
                &store,
                session_id,
                message_id,
                client.model(),
                &observer.steps,
                Some(&message),
            );
            ctx.publish(AppEvent::ChatCompleted {
                session_id,
                message_id,
                outcome: ChatOutcome::Failed {
                    message: message.clone(),
                },
            });
            anyhow::bail!(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::AppRuntime;
    use rust_ops_common::events::{EventBus, TaskOutcome};
    use std::time::Duration;

    fn test_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::new(dir.path().join("rust-ops.db"));
        store.init().expect("init");
        (dir, store)
    }

    #[test]
    fn direct_objectives_survive_receipts_and_history_without_leaking_to_the_next_call() {
        use rust_ops_common::{
            events::{AgentToolStatus, StepContext},
            ids::ToolCallId,
        };

        let (_dir, store) = test_store();
        let workspace = store.default_workspace().unwrap();
        let session_id = store.create_session(workspace.id, None).unwrap().id;
        let message_id = MessageId::new();
        let server = ServerId::new();
        let events = EventBus::new();
        let mut rx = events.subscribe();
        let app = AppRuntime::new(events).unwrap();
        let writer = store.clone();
        app.scheduler()
            .spawn("fixture", move |ctx| async move {
                let mut observer = ChatAgentObserver {
                    ctx: &ctx,
                    session_id,
                    message_id,
                    verify_first: false,
                    phase: StepContext {
                        server,
                        phase: None,
                        batch: 0,
                        read_only: None,
                        skill_id: None,
                        deployment: None,
                    },
                    mailbox: Default::default(),
                    started: Default::default(),
                    steps: vec![],
                    accumulated: String::new(),
                };
                observer.on_delta("先核对目录。");
                for goal in [Some((0, "核对目录")), None] {
                    observer.on_context(20, false);
                    let mut s = AgentToolStep {
                        step_id: ToolCallId::new(),
                        tool: "run_command".into(),
                        summary: "pwd".into(),
                        output: String::new(),
                        status: AgentToolStatus::Running,
                        content_offset: 0,
                        context: None,
                        elapsed_ms: None,
                    };
                    observer.on_operation(&s, true, goal, None, None);
                    s.status = AgentToolStatus::Succeeded;
                    observer.on_step(&s);
                }
                finish_success(
                    &ctx,
                    &writer,
                    session_id,
                    message_id,
                    &observer.accumulated,
                    "fixture",
                    &observer.steps,
                );
                Ok(())
            })
            .unwrap();
        let live = app.handle().unwrap().block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let mut live = vec![];
                loop {
                    match rx.recv().await.unwrap().event {
                        AppEvent::AgentStep { step, .. } => live.push(step),
                        AppEvent::ChatCompleted { .. } => break live,
                        _ => {}
                    }
                }
            })
            .await
            .unwrap()
        });
        assert_eq!(live.len(), 4);
        let loaded = store.list_message_steps(session_id).unwrap();
        let rows = &loaded[&message_id];
        assert_eq!(rows.len(), 2);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.status, AgentToolStatus::Succeeded);
            assert_eq!(row.step_id, live[i * 2].step_id);
            assert_eq!(row.content_offset, "先核对目录。".len());
            let ctx = row.context.as_ref().unwrap();
            assert_eq!(ctx.phase, (i == 0).then(|| (0, "核对目录".to_string())));
            assert_eq!(ctx.read_only, Some(true));
            assert_eq!(ctx.server, server);
            for event in &live[i * 2..i * 2 + 2] {
                assert_eq!(event.context.as_ref().unwrap().phase, ctx.phase);
            }
        }
    }

    #[test]
    fn chat_without_provider_emits_failed_chat_event_and_task_failure() {
        let (_dir, store) = test_store();
        let workspace = store.default_workspace().expect("workspace");
        let session = store.create_session(workspace.id, None).expect("session");
        let message_id = MessageId::new();

        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let runtime = AppRuntime::new(events).expect("runtime");
        let handle = runtime.handle().expect("handle");
        spawn_chat(
            runtime.scheduler(),
            store.clone(),
            ChatRequest {
                provider: None,
                session_id: session.id,
                assistant_message_id: message_id,
                turns: vec![ChatTurn::new("user", "hello")],
                server: None,
            },
        )
        .expect("spawn");

        handle.block_on(async {
            let mut saw_chat_failed = false;
            let mut saw_task_failed = false;
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            while !(saw_chat_failed && saw_task_failed) {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let envelope = tokio::time::timeout(remaining, receiver.recv())
                    .await
                    .expect("timed out")
                    .expect("closed");
                match envelope.event {
                    AppEvent::ChatCompleted {
                        message_id: id,
                        outcome: ChatOutcome::Failed { message },
                        ..
                    } => {
                        assert_eq!(id, message_id);
                        assert!(message.contains("还没有配置 AI 模型"));
                        saw_chat_failed = true;
                    }
                    AppEvent::TaskFinished {
                        outcome: TaskOutcome::Failed { .. },
                        ..
                    } => saw_task_failed = true,
                    _ => {}
                }
            }
        });
        assert!(store
            .list_messages(session.id)
            .expect("messages")
            .is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn configured_provider_streams_chat_to_completion_and_persists() {
        use crate::chat_state::ChatState;
        use rust_ops_common::ids::ProviderId;
        use rust_ops_storage::AiProviderRecord;
        use std::io::{Read, Write};

        struct SecretGuard(String);
        impl Drop for SecretGuard {
            fn drop(&mut self) {
                let _ = secrets::delete_secret(&self.0);
            }
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stub");
        let addr = listener.local_addr().expect("stub addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            let mut header_end: Option<usize> = None;
            let mut content_length = 0usize;
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        request.extend_from_slice(&buffer[..read]);
                        if header_end.is_none() {
                            if let Some(pos) =
                                request.windows(4).position(|window| window == b"\r\n\r\n")
                            {
                                header_end = Some(pos + 4);
                                let headers = String::from_utf8_lossy(&request[..pos]);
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
                            if request.len() >= end + content_length {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                )
                .expect("write headers");
            for chunk in ["你好", "，我是", "本地模型"] {
                let payload = serde_json::json!({"choices": [{"delta": {"content": chunk}}]});
                let line = format!("data: {payload}\n\n");
                stream.write_all(line.as_bytes()).expect("write chunk");
                stream.flush().expect("flush chunk");
                std::thread::sleep(Duration::from_millis(15));
            }
            stream.write_all(b"data: [DONE]\n\n").expect("write done");
            stream.flush().expect("flush done");
        });

        let (_dir, store) = test_store();
        let workspace = store.default_workspace().expect("workspace");
        let mut chat = ChatState::load(&store, workspace.id);
        chat.workspace_name = workspace.name.clone();
        chat.append_user_message(&store, "你好").expect("user turn");

        let provider_id = ProviderId::new();
        let account = secrets::provider_account(&provider_id.to_string());
        let _guard = SecretGuard(account.clone());
        secrets::save_secret(&account, "sk-test-key").expect("save secret");
        assert_eq!(
            secrets::read_secret(&account).expect("read secret"),
            "sk-test-key"
        );
        let provider = store
            .save_provider(&AiProviderRecord {
                id: provider_id,
                name: "Local Stub".to_owned(),
                base_url: format!("http://{addr}/v1"),
                model: "stub-model".to_owned(),
                api_key_ref: Some(account.clone()),
                allow_insecure_http: true,
                enabled: true,
                is_default: true,
                created_at: 0,
                updated_at: 0,
            })
            .expect("save provider");
        assert_eq!(provider.id, provider_id);

        let (message_id, session_id) = chat
            .begin_assistant_message("stub-model".to_owned())
            .expect("placeholder");
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let runtime = AppRuntime::new(events).expect("runtime");
        let handle = runtime.handle().expect("handle");
        let task_id = spawn_chat(
            runtime.scheduler(),
            store.clone(),
            ChatRequest {
                provider: store.default_provider().unwrap(),
                session_id,
                assistant_message_id: message_id,
                turns: chat.prompt_turns(),
                server: None,
            },
        )
        .expect("spawn chat");
        chat.register_reply(task_id, session_id, message_id);

        let mut saw_streaming_partial = false;
        handle.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let envelope = tokio::time::timeout(remaining, receiver.recv())
                    .await
                    .expect("timed out waiting for chat events")
                    .expect("event bus closed");
                if matches!(
                    envelope.event,
                    AppEvent::ChatDelta { .. } | AppEvent::ChatCompleted { .. }
                ) {
                    chat.apply_event(&envelope, &store);
                }
                if let Some(message) = chat.messages.last() {
                    if message.streaming && !message.content.is_empty() {
                        saw_streaming_partial = true;
                    }
                }
                if let AppEvent::TaskFinished { outcome, .. } = &envelope.event {
                    assert_eq!(outcome, &TaskOutcome::Succeeded);
                    break;
                }
            }
        });
        server.join().expect("stub server");
        assert!(saw_streaming_partial, "expected visible streaming deltas");
        assert!(!chat.any_active());
        assert_eq!(chat.messages.len(), 2);
        assert_eq!(chat.messages[1].content, "你好，我是本地模型");
        assert_eq!(chat.messages[1].model, "stub-model");
        assert!(!chat.messages[1].streaming);

        let reloaded = ChatState::load(&store, workspace.id);
        assert_eq!(reloaded.messages.len(), 2);
        assert_eq!(reloaded.messages[1].role, "assistant");
        assert_eq!(reloaded.messages[1].content, "你好，我是本地模型");
        assert_eq!(reloaded.messages[1].model, "stub-model");
        assert_eq!(reloaded.sessions[0].title, "你好");
    }
}
