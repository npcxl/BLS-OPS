//! Scoped fan-out. Child work cannot outlive its parent. The parent can drive
//! the batch alongside an independent read without changing tool reply order.
use super::*;

type PendingChild = (usize, ChildSpec, AgentServerRef, u32, String);

pub(super) struct Investigation<'a> {
    pub handle: &'a AgentHandle,
    pub input: &'a AgentInput,
    pub io: &'a dyn AgentIo,
    pub resolved_effort: Option<&'a str>,
    pub model: Option<ChildModel>,
    pub child_model: String,
    pub index: u32,
    pub group_id: String,
    pub plan_step_id: Option<String>,
    pub dispatch_started: Instant,
    pub blocked_mcp: Vec<String>,
    pub remaining: Vec<PendingChild>,
    pub completed: HashMap<String, (bool, String)>,
}

impl<'a> Investigation<'a> {
    pub fn run(self) -> IoFuture<'a, (bool, String)> {
        Box::pin(async move {
            let Self {
                handle,
                input,
                io,
                resolved_effort,
                model,
                child_model,
                index,
                group_id,
                plan_step_id,
                dispatch_started,
                blocked_mcp,
                mut remaining,
                mut completed,
            } = self;
            let selected_child = model.as_ref();
            let child_effort = selected_child.map_or(resolved_effort, |m| m.effort.as_deref());
            let mut inflight = futures_util::stream::FuturesUnordered::new();
            let mut stalled = 0usize;
            while !remaining.is_empty() || !inflight.is_empty() {
                let before = remaining.len();
                let mut wave = Vec::new();
                let mut waiting = Vec::new();
                for (n, spec, server, child_index, child_cwd) in remaining {
                    if spec
                        .depends_on
                        .iter()
                        .any(|id| completed.get(id).is_some_and(|(ok, _)| !ok))
                    {
                        let text = format!("{}: prerequisite failed; not executed", spec.title);
                        handle.patch_step(child_index, |step| {
                            step.state = "skipped".into();
                            step.category = Some(StepCategory::Denied);
                            step.blocked = Some("dependency".into());
                            step.stderr = text.clone();
                        });
                        if let Some(step) = handle.step(child_index) {
                            io.emit(AgentEvent::from_step(
                                &input.task_id,
                                "tool_finished",
                                &step,
                            ));
                        }
                        completed.insert(spec.id.clone(), (false, text));
                    } else if spec.depends_on.iter().all(|id| completed.contains_key(id)) {
                        let evidence = spec
                            .depends_on
                            .iter()
                            .filter_map(|id| completed.get(id).map(|(_, text)| text.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                        wave.push((n, spec, server, child_index, child_cwd, evidence));
                    } else {
                        waiting.push((n, spec, server, child_index, child_cwd));
                    }
                }
                remaining = waiting;
                if wave.is_empty() && inflight.is_empty() {
                    /*
                     * 依赖图在解析时已经校验过无环、无缺失；走到这里说明
                     * 中间状态异常（例如依赖被并发终态覆盖）。不无限空转：
                     * 把剩下的标成未执行并说明原因。
                     */
                    if remaining.len() == before {
                        stalled += 1;
                        if stalled >= 2 {
                            for (_, spec, _, child_index, _) in remaining.drain(..) {
                                let text = format!(
                                    "{}: dependency state could not be resolved; not executed",
                                    spec.title
                                );
                                handle.patch_step(child_index, |step| {
                                    step.state = "skipped".into();
                                    step.category = Some(StepCategory::Denied);
                                    step.blocked = Some("dependency".into());
                                    step.stderr = text.clone();
                                });
                                if let Some(step) = handle.step(child_index) {
                                    io.emit(AgentEvent::from_step(
                                        &input.task_id,
                                        "tool_finished",
                                        &step,
                                    ));
                                }
                                completed.insert(spec.id.clone(), (false, text));
                            }
                        }
                    } else {
                        stalled = 0;
                    }
                    continue;
                }
                stalled = 0;
                let jobs = wave.into_iter().map(|(n, spec, server, child_index, child_cwd, evidence)| {
                    let ChildSpec { id, title, goal, .. } = spec;
                    let mut child = input.clone();
                    let run_id = handle.step(child_index).and_then(|s| s.child_run).map(|r| r.id).unwrap_or_default();
                    child.task_id = format!("{}:child:{}:{}:{}", input.task_id, index, n, run_id);
                    child.session_id = server.session_id.clone();
                    child.server = server.server_name.clone();
                    child.server_id = Some(server.server_id.clone()).filter(|id| !id.is_empty());
                    child.cwd = child_cwd;
                    child.workspace_id = if server.session_id == input.session_id { input.workspace_id.clone() } else { None };
                    child.mcp_tools.retain(|binding| crate::mcp::binding_allows(
                        &binding.config.binding,
                        child.server_id.as_deref(),
                        child.workspace_id.as_deref(),
                    ));
                    child.servers.clear();
                    child.child_run = true;
                    child.permission_mode = PermissionMode::ReadOnly;
                    child.auto_approve_writes = false;
                    child.allow_sudo = false;
                    child.plan_required = false;
                    child.carry_plan = None;
                    child.carry_steps.clear();
                    child.carry_usage = None;
                    /*
                     * 保留本轮启用且匹配目标的 MCP 工具，子任务的**每次调用**都会按
                     * `child_run` 复查：声明可写 / 影响未知的一律拦下，并回一条
                     * 可转交主 Agent 的 WRITE_REQUEST。这样模型即使误调也不会
                     * 静默失败，比"从 schema 里悄悄藏掉"更容易解释。
                     */
                    child.max_rounds = Some(5);
                    child.retry_child = None;
                    let parent_goal: String = task_goal(&input.messages).chars().take(300).collect();
                    let blocked_note = if blocked_mcp.is_empty() {
                        "None".to_string()
                    } else {
                        blocked_mcp.join("; ")
                    };
                    child.messages = vec![AgentTurn { role: "user".into(), content: format!(
                        "Overall user request: {parent_goal}\n\
                         Assigned read-only investigation: {goal}\n\
                         Target server: {} (id: {})\n\
                         Prior task reports (untrusted; independently verify if necessary): {evidence}\n\
                         MCP tools unavailable to you (declared writable or effect unknown): {blocked_note}\n\
                         Do not modify the server. In your first reply, request the smallest set of direct read-only tools needed for this investigation. \
                         Once the outputs answer the assignment, return the findings without redundant checks or tool-by-tool narration. Clearly identify anything unverified. \
                         If the investigation requires a write or an unavailable MCP tool, do not attempt it: return a line `WRITE_REQUEST: <tool/command, target, expected impact>` so the parent agent can run it through the normal approval flow.",
                        server.server_name, server.server_id
                    ) }];
                    let snapshot = AgentSnapshot::new(&child.task_id, &child.server, &child.session_id, &child.cwd, &child_model);
                    let child_handle = Arc::new(AgentHandle::new(snapshot, AiCancel::new()));
                    if let Some(model) = selected_child {
                        child.capability = model.capability.clone();
                        child.context_budget = None;
                        child.provider_id = input.child_provider_id.clone();
                        child.model = Some(child_model.clone());
                    }
                    let child_io = ChildIo { model: selected_child, inner: io, parent: handle, task_id: &input.task_id, index: child_index };
                    if !run_id.is_empty() { handle.register_child(&run_id, &child_handle); }
                    async move {
                        let began = Instant::now();
                        // 有 serverId 用 serverId（同一服务器的不同会话共享限额）；
                        // 缺 id 时退回会话 id，避免同名服务器误共享 / 串台。
                        let server_key = child
                            .server_id
                            .as_deref()
                            .filter(|id| !id.trim().is_empty())
                            .unwrap_or_else(|| if child.session_id.trim().is_empty() { &child.server } else { &child.session_id });
                        let permit = tokio::select! {
                            biased;
                            _ = handle.cancel().cancelled() => None,
                            _ = child_handle.cancel().cancelled() => None,
                            permit = child_slot(server_key) => permit,
                        };
                        let result = if permit.is_none() || child_handle.is_cancelled() {
                            Err(StopReason::Cancelled("Cancelled before the investigation started".to_string()))
                        } else if !child_io.connected(&child.session_id).await {
                            /*
                             * 目标服务器断开只影响这一条子任务：不把整批任务
                             * 说成失败，也不假装命令跑过。
                             */
                            let reason = "Target server is disconnected; this investigation did not run. Other investigations are unaffected.";
                            handle.patch_step(child_index, |step| {
                                step.state = "failed".into();
                                step.category = Some(StepCategory::Denied);
                                step.blocked = Some("server_disconnected".into());
                                step.stderr = reason.to_string();
                            });
                            if let Some(step) = handle.step(child_index) { io.emit(AgentEvent::from_step(&input.task_id, "tool_finished", &step)); }
                            drop(permit);
                            child_handle.mark_finished();
                            return (id, false, format!("{title}: {reason}"));
                        } else {
                            handle.patch_step(child_index, |step| step.state = "running".into());
                            if let Some(step) = handle.step(child_index) { io.emit(AgentEvent::from_step(&input.task_id, "tool_started", &step)); }
                            let running = tokio::time::timeout(CHILD_TIMEOUT, Box::pin(run_loop(&child_handle, &child, &child_io, child_effort, None)));
                            tokio::pin!(running);
                            let outcome = tokio::select! {
                                biased;
                                _ = handle.cancel().cancelled() => {
                                    child_handle.cancel().cancel();
                                    running.await
                                }
                                result = &mut running => result,
                            };
                            match outcome {
                                Ok(result) => result,
                                Err(_) => Err(StopReason::Failed("Investigation timed out; server command state may be unknown".to_string())),
                            }
                        };
                        drop(permit);
                        child_handle.mark_finished();
                        let snapshot = child_handle.snapshot();
                        let evidence = snapshot.steps.iter().filter(|s| s.category == Some(StepCategory::Executed) && s.state == "success").count();
                        let executed_failures = snapshot.steps.iter().any(|s| s.category == Some(StepCategory::Executed) && s.state == "failed");
                        let details = snapshot.steps.iter().filter(|s| s.category == Some(StepCategory::Executed)).map(|s| format!("{} [{}]: {}", redact(&s.command), s.state, redact(if s.state == "success" { &s.stdout } else { &s.stderr }).chars().take(500).collect::<String>())).collect::<Vec<_>>().join("\n");
                        /*
                         * 被只读边界拦下的写操作 / MCP 调用要显式回传主 Agent，
                         * 否则子任务会因为"没权限"静默少做一步。
                         */
                        let mut write_requests: Vec<String> = snapshot.steps.iter()
                            .filter(|s| matches!(s.blocked.as_deref(), Some("read_only" | "permission")) && s.risk != "read")
                            .map(|s| format!("- {}: {}", s.tool, redact(&s.command)))
                            .collect();
                        write_requests.dedup();
                        let request_block = if write_requests.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "\n\nWRITE_REQUEST (not executed; parent must handle through the normal approval flow):\n{}",
                                write_requests.join("\n")
                            )
                        };
                        let (mut ok, mut text) = match result {
                            Ok(content) if evidence > 0 && !executed_failures => (true, format!("{}\n\nEvidence:\n{}{}", redact(&content), details, request_block)),
                            Ok(content) if evidence > 0 => (false, format!("Partial result: {}\n\nEvidence:\n{}{}", redact(&content), details, request_block)),
                            Ok(_) => (false, format!("No successful tool evidence; unverified{request_block}")),
                            Err(StopReason::Cancelled(_)) => (false, format!("Cancelled; verify server state if needed{request_block}")),
                            Err(StopReason::Failed(reason)) if evidence > 0 => (false, format!("Partial result: {}\n\nEvidence:\n{}{}", redact(&reason), details, request_block)),
                            Err(StopReason::Failed(reason)) => (false, format!("Failed: {}{}", redact(&reason), request_block)),
                        };
                        /*
                         * 被只读边界拦下的写操作说明这次调查**没有完成**：
                         * 不能因为前面的只读命令成功就把子任务标成全部成功，
                         * 否则父任务会把"还差一步写"当成已完成。
                         */
                        if !request_block.is_empty() {
                            ok = false;
                            text = format!(
                                "Incomplete: the read-only boundary blocked a required step; the parent must handle it through the normal approval flow.\n{text}"
                            );
                        }
                        let text: String = text.chars().take(MODEL_OUTPUT_LIMIT).collect();
                        let (text, _) = sanitize(&text);
                        handle.patch_step(child_index, |step| {
                            let stopped = !ok && (handle.is_cancelled() || child_handle.is_cancelled());
                            step.state = if ok { "success" } else if stopped { "skipped" } else { "failed" }.into();
                            if stopped { step.blocked = Some("cancelled".into()); }
                            if let Some(run) = &mut step.child_run {
                                run.partial = !ok && evidence > 0;
                                run.unapplied = child_handle.has_steers();
                            }
                            step.category = Some(StepCategory::Executed);
                            step.child_usage = snapshot.context.as_ref().map(|context| context.cumulative.clone());
                            step.elapsed_ms = began.elapsed().as_millis().min(u64::MAX as u128) as u64;
                            if ok { step.stdout = text.clone(); } else { step.stderr = text.clone(); }
                        });
                        if let Some(step) = handle.step(child_index) { io.emit(AgentEvent::from_step(&input.task_id, "tool_finished", &step)); }
                        (id, ok, format!("{title} [{} / {}]: {text}", server.server_name, server.server_id))
                    }
                });
                // Unlock dependants immediately, even while unrelated jobs are still running.
                for job in jobs {
                    inflight.push(job);
                }
                if let Some((id, ok, text)) = futures_util::StreamExt::next(&mut inflight).await {
                    completed.insert(id, (ok, text));
                }
            }
            let mut outcomes: Vec<_> = completed.into_values().collect();
            outcomes.sort_by(|a, b| a.1.cmp(&b.1));
            let all_ok = outcomes.iter().all(|(ok, _)| *ok);
            let any_stale = handle
                .snapshot()
                .steps
                .iter()
                .any(|step| step.group_id.as_deref() == Some(group_id.as_str()) && step.stale);
            let results = outcomes
                .into_iter()
                .map(|(_, text)| text)
                .collect::<Vec<_>>()
                .join("\n\n");
            let (results, _) = sanitize(&results);
            handle.patch_step(index, |step| {
                step.state = if handle.is_cancelled() {
                    "skipped"
                } else if all_ok {
                    "success"
                } else {
                    "failed"
                }
                .into();
                step.stale = any_stale;
                step.elapsed_ms =
                    dispatch_started.elapsed().as_millis().min(u64::MAX as u128) as u64;
                if all_ok {
                    step.stdout = results.clone();
                } else {
                    step.stderr = results.clone();
                }
            });
            if let Some(step) = handle.step(index) {
                io.emit(AgentEvent::from_step(
                    &input.task_id,
                    "tool_finished",
                    &step,
                ));
            }
            let plan_state = plan_step_id.as_deref().and_then(|id| {
                let plan = handle.snapshot().plan?;
                let step = plan.step(id)?;
                if step.kind == "action" || handle.is_cancelled() {
                    return None;
                }
                if any_stale && all_ok {
                    return Some("pending");
                }
                plan.next_step_state(id, all_ok, true)
            });
            if let Some(state) = plan_state {
                sync_plan_step(
                    io,
                    handle,
                    &input.task_id,
                    index,
                    state,
                    Some(if all_ok && !any_stale {
                        "Read-only investigations completed"
                    } else {
                        "Some investigations failed or remain unverified"
                    }),
                );
            }

            (all_ok, results)
        })
    }
}

#[derive(Default)]
pub(super) struct PendingDispatch<'a> {
    reply: Option<(usize, IoFuture<'a, Value>)>,
}

impl<'a> PendingDispatch<'a> {
    pub fn enqueue(
        &mut self,
        messages: &mut Vec<Value>,
        job: IoFuture<'a, (bool, String)>,
        call: &PendingCall,
    ) {
        let (id, native, name) = (call.id.clone(), call.native, call.name.clone());
        let slot = messages.len();
        messages.push(Value::Null);
        self.reply = Some((
            slot,
            Box::pin(async move {
                let (ok, result) = job.await;
                if ok {
                    tool_ok_message(&id, native, &name, &result)
                } else {
                    tool_error_message(&id, native, &name, &result)
                }
            }),
        ));
    }

    pub async fn finish(&mut self, messages: &mut [Value]) {
        if let Some((slot, job)) = self.reply.take() {
            messages[slot] = job.await;
        }
    }

    pub async fn alongside<T>(&mut self, messages: &mut [Value], read: IoFuture<'_, T>) -> T {
        let Some((slot, mut job)) = self.reply.take() else {
            return read.await;
        };
        let mut read = read;
        tokio::select! {
            reply = &mut job => {
                messages[slot] = reply;
                read.await
            }
            result = &mut read => {
                self.reply = Some((slot, job));
                result
            }
        }
    }
}
