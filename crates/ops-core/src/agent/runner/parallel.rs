//! 并行的只读调查子代理：解析子任务、校验服务器归属并调度执行。
use super::*;

pub(super) enum ParallelOutcome {
    NotApplicable,
    Handled,
    Stop(StopReason),
    Done(Result<String, StopReason>),
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_parallel_agents<'a>(
    raw: &PendingCall,
    args: &Value,
    index: u32,
    call_id: &str,
    plan_step_id: &Option<String>,
    handle: &'a AgentHandle,
    input: &'a AgentInput,
    io: &'a dyn AgentIo,
    lang: Lang,
    plan: &Option<AgentPlan>,
    next_index: &mut u32,
    delegated_children: &mut usize,
    stages: &mut stages::Stages,
    deferred: &mut investigation::PendingDispatch<'a>,
    tool_messages: &mut Vec<Value>,
    resolved_effort: Option<&'a str>,
) -> ParallelOutcome {
    if raw.name.trim() != "parallel_readonly_agents" {
        return ParallelOutcome::NotApplicable;
    }
    let retry = input.retry_child.as_ref();
    if input.child_run {
        let reason = "Child agents cannot create child agents.";
        bounce_step(io, handle, &input.task_id, index, reason);
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, reason));
        return ParallelOutcome::Handled;
    }
    let selected_child = match io.child_model(input) {
        Ok(model) => model,
        Err(reason) => {
            bounce_step(io, handle, &input.task_id, index, &reason);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return ParallelOutcome::Handled;
        }
    };
    let specs = match if retry.is_some() {
        parse_child_batch(args, true)
    } else {
        parse_child_specs(args)
    } {
        Ok(specs) => specs,
        Err(reason) => {
            bounce_step(io, handle, &input.task_id, index, reason);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, reason));
            return ParallelOutcome::Handled;
        }
    };
    /*
     * 先把每台目标服务器解析出来，再创建步骤 / 并发执行。
     * 只接受本轮授权清单里的 id 或唯一名称；未知 / 同名直接退回
     * 让模型改用 id 或先问用户，绝不按名字猜一台机器。
     */
    let mut resolved = Vec::with_capacity(specs.len());
    let mut resolve_error = None;
    for spec in specs {
        if retry.is_some()
            && !spec.server.as_deref().is_some_and(|id| {
                !id.is_empty()
                    && (Some(id) == input.server_id.as_deref()
                        || input.servers.iter().any(|server| server.server_id == id))
            })
        {
            return ParallelOutcome::Stop(StopReason::Failed(ui(
                lang,
                "原服务器未连接",
                "Original server is offline",
            )));
        }
        match resolve_child_server(
            spec.server.as_deref(),
            input.server_id.as_deref(),
            &input.server,
            &input.session_id,
            &input.servers,
        ) {
            Ok(server) => resolved.push((spec, server)),
            Err(reason) => {
                resolve_error = Some(reason);
                break;
            }
        }
    }
    if let Some(reason) = resolve_error {
        bounce_step(io, handle, &input.task_id, index, &reason);
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return ParallelOutcome::Handled;
    }
    if *delegated_children + resolved.len() > 6 {
        let reason = "The child-agent budget for this run is exhausted; continue with the available results.";
        bounce_step(io, handle, &input.task_id, index, reason);
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, reason));
        return ParallelOutcome::Handled;
    }
    *delegated_children += resolved.len();
    let dispatch_started = Instant::now();
    let group_id = format!("children-{index}");
    stages.boundary();
    handle.patch_step(index, |step| {
        step.summary = Some(ui(lang, "并行检查", "Parallel investigation"));
        step.group_id = Some(group_id.clone());
        step.plan_step_id = plan_step_id.clone();
        step.category = Some(StepCategory::Executed);
    });
    if let Some(step) = handle.step(index) {
        io.emit(AgentEvent::from_step(&input.task_id, "tool_started", &step));
    }
    let carried = carried_child_results(&input.carry_steps);
    let prerequisites: HashSet<String> = resolved
        .iter()
        .flat_map(|(spec, _)| spec.depends_on.iter().cloned())
        .collect();
    let child_model = selected_child
        .as_ref()
        .map(|m| m.name.clone())
        .unwrap_or_else(|| handle.snapshot().model);
    let mut remaining: Vec<(usize, ChildSpec, AgentServerRef, u32, String)> = Vec::new();
    let mut completed: HashMap<String, (bool, String)> = HashMap::new();
    for (n, (spec, server)) in resolved.into_iter().enumerate() {
        let child_index = *next_index;
        *next_index += 1;
        let child_call = format!("{}:child:{}", call_id, n);
        let child_cwd = if server.session_id == input.session_id {
            input.cwd.clone()
        } else {
            // 另一台机器上的路径与当前目录无关：从根目录重新确认。
            "/".to_string()
        };
        start_step(handle, child_index, &child_call, "child_agent");
        handle.patch_step(child_index, |step| {
            step.state = "pending".into();
            step.summary = Some(spec.title.clone());
            step.group_id = Some(group_id.clone());
            step.server = Some(server.server_name.clone());
            step.server_id = Some(server.server_id.clone()).filter(|id| !id.is_empty());
            step.session_id = Some(server.session_id.clone());
            step.child_id = Some(spec.id.clone());
            step.child_run = Some(super::super::child_activity::ChildRun::new(
                uuid::Uuid::new_v4().to_string(),
                child_model.clone(),
                &spec.goal,
                &spec.depends_on,
            ));
            step.child_goal = Some(spec.goal.clone());
            step.child_depends_on = spec.depends_on.clone();
        });
        if let Some(step) = handle.step(child_index) {
            io.emit(AgentEvent::from_step(&input.task_id, "tool_started", &step));
        }
        // 上次运行已经成功过、目标 / id / goal 都一致：不重复花模型与命令预算，
        // 但结果明确标成"需重新核实"，不能当成当前事实。
        // Cached evidence is historical. A task participating in the
        // current dependency graph must run against current evidence.
        if !spec.recheck && spec.depends_on.is_empty() && !prerequisites.contains(&spec.id) {
            let key = child_cache_key(&server.server_id, &spec.id, &spec.goal);
            if let Some(prior) = carried.get(&key) {
                let text = format!(
                    "{}: cached from the previous run; revalidate current server state before relying on it\n{}",
                    spec.title, prior
                );
                let (text, _) = sanitize(&text);
                handle.patch_step(child_index, |step| {
                    step.state = "success".into();
                    step.category = Some(StepCategory::Executed);
                    step.stale = true;
                    step.stdout = text.clone();
                });
                if let Some(step) = handle.step(child_index) {
                    io.emit(AgentEvent::from_step(
                        &input.task_id,
                        "tool_finished",
                        &step,
                    ));
                }
                completed.insert(spec.id.clone(), (true, text));
                continue;
            }
        }
        remaining.push((n, spec, server, child_index, child_cwd));
    }
    let job = investigation::Investigation {
        handle,
        input,
        io,
        resolved_effort,
        model: selected_child,
        child_model,
        index,
        group_id,
        plan_step_id: plan_step_id.clone(),
        dispatch_started,
        remaining,
        completed,
    }
    .run();
    if retry.is_none() && plan.is_none() && !input.plan_required {
        deferred.enqueue(tool_messages, job, raw);
        return ParallelOutcome::Handled;
    }
    let (all_ok, results) = job.await;
    if retry.is_some() {
        io.emit(AgentEvent::new(&input.task_id, "tool_batch_finished"));
        if handle.is_cancelled() {
            return ParallelOutcome::Stop(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
        }
        return ParallelOutcome::Done(if all_ok {
            Ok(ui(
                lang,
                "子任务复查完成，详见检查结果。",
                "Recheck completed. See the investigation results.",
            ))
        } else {
            Err(StopReason::Failed(ui(
                lang,
                "子任务复查未通过，请查看详情",
                "Recheck failed. See details.",
            )))
        });
    }
    tool_messages.push(if all_ok {
        tool_ok_message(&raw.id, raw.native, &raw.name, &results)
    } else {
        tool_error_message(&raw.id, raw.native, &raw.name, &results)
    });
    if handle.is_cancelled() {
        return ParallelOutcome::Stop(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
    }
    return ParallelOutcome::Handled;
}
