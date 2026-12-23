//! 多轮编排主循环：模型请求 → 工具调用分派 → 结果回灌 → 预算与终止判断。
use super::*;

fn reply_reports_blocker_or_question(content: &str) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() || trimmed.contains('？') || trimmed.contains('?') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    [
        "已停止",
        "无法",
        "不能",
        "需要你",
        "请提供",
        "请确认",
        "请告知",
        "被拦截",
        "权限不足",
        "未授权",
        "仍未完成",
        "缺少",
        "失败原因",
        "stopped",
        "cannot ",
        "unable to",
        "blocked",
        "permission",
        "please confirm",
        "please provide",
        "let me know",
        "completed",
        "已完成",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn looks_like_deferred_action(content: &str) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 800
        || reply_reports_blocker_or_question(trimmed)
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    [
        "我先",
        "让我先",
        "接下来",
        "下一步",
        "现在先",
        "下面我先",
        "首先我",
        "i'll ",
        "i will ",
        "let me ",
        "next, i",
        "first, i'll",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn report_usage(handle: &AgentHandle, input: &AgentInput, io: &dyn AgentIo, usage: &TokenUsage) {
    let mut receipt = AgentEvent::new(&input.task_id, "model_usage");
    handle.update(|snapshot| {
        if let Some(context) = snapshot.context.as_mut() {
            context.cumulative = usage.clone();
            receipt.context = Some(context.clone());
        }
    });
    io.emit(receipt);
}

pub(crate) async fn run_loop(
    handle: &AgentHandle,
    input: &AgentInput,
    io: &dyn AgentIo,
    resolved_effort: Option<&str>,
    db: Option<&crate::db::AppDb>,
) -> Result<String, StopReason> {
    let started = Instant::now();
    let rounds = input.max_rounds.unwrap_or(MAX_ROUNDS);
    // 备份策略默认取自权限页设置，并允许用户在当前对话里显式覆盖（如「删除不用备份」「跳过备份」）。
    let backup_policy = super::context::resolve_backup_policy(
        BackupPolicy {
            before_write: input.backup_before_write,
            before_delete: input.backup_before_delete,
            retention_days: input.backup_retention_days,
        },
        &input.messages,
    );
    // 范围在**这次运行开始时**定下来：同一次运行里不随模型换说法漂移。
    let query_only = is_query_only(&input.messages);
    let mut conversation = conversation(input, query_only);
    let mut catalog = mcp_catalog::Catalog::new(&input.mcp_tools, input.child_run);
    let git_grants = if builtin_tool_allowed("git_repository", input.enabled_builtins.as_deref()) {
        crate::git_access::available(input)
    } else {
        Vec::new()
    };
    // 已表态的操作：true = 允许过，false = 拒绝过；两种都不再第二次弹确认。
    let mut decided_ops: HashMap<String, bool> = HashMap::new();
    /// 已经因为"看不懂"被打回给模型的命令（同一条只打回一次，第二次交用户）。
    let mut asked_unknown: HashSet<String> = HashSet::new();
    /// 打回次数上限：模型每次都换个新写法时，不能无限打回（超出就直接问用户）。
    let mut unknown_bounces: usize = 0;
    /**
     * 结果**不确定**的写操作（签名 → 发生时的轮次）。
     *
     * SSH 中断 / 超时会让"命令到底执行了没有"没有答案。这种写操作不能直接
     * 自动重放：要求模型先做一次只读核对（`read_ok_round` 之后才允许重试），
     * 避免同一次部署做两遍。
     */
    let mut uncertain_ops: HashMap<String, u32> = HashMap::new();
    /// 最近一次**只读**操作成功的轮次：用于判断"不确定的写"之前是否已核对过。
    let mut read_ok_round: u32 = 0;
    // 用量归到**这个 taskId**：续跑时从上一段带过来，不重新从 0 开始。
    let goal = task_goal(&input.messages);
    let mut cumulative = input.carry_usage.clone().unwrap_or_default();
    let mut tool_calls: usize = 0;
    let lang = Lang::from_locale(input.locale.as_deref());
    // 计划跟着任务快照走：提交 / 恢复后马上用它校验工具归属。
    let mut plan = handle.snapshot().plan.clone();
    // Track service IDs discovered by each plan step in this run. A displayed
    // card only completes the step when its entries came from that step.
    let mut plan_service_ids: HashMap<(u32, String), HashSet<String>> = HashMap::new();
    let mut stages = stages::Stages::default();
    // 已经有过说明（模型自己写的或执行器补的）的操作组。
    let mut noted_groups: HashSet<String> = HashSet::new();
    /*
     * 本次运行里**已执行的操作**与结果。
     *
     * 同一操作（解压按归档 + 目标 + 覆盖策略识别，其他按精确命令）成功过，
     * 后续等价提交直接复用原结果，逼模型做只读验证而不是重复解压；
     * 失败最多重试一次，第二次失败就把真实退出码和错误摘要回给它。
     */
    let mut completed_ops: HashMap<String, (bool, String)> = HashMap::new();
    let mut op_attempts: HashMap<String, u32> = HashMap::new();
    /** 上一次归档操作：目标 / 覆盖策略变了要写在新的确认卡上。 */
    let mut last_archive: Option<ArchiveOperation> = None;
    // 续跑：新步骤从历史步骤之后编号，不能把旧步骤按 index 覆盖。
    let mut next_index: u32 = input
        .carry_steps
        .iter()
        .map(|step| step.index + 1)
        .max()
        .unwrap_or(0);
    let mut total_bytes: usize = 0;
    let mut delegated_children: usize = 0;
    /// 改写后已催过验证的最大写步骤下标与总次数：同一批不来回拉扯，后续新写入仍能再催一次。
    let mut verification_nudged_write: Option<u32> = None;
    let mut verification_nudges: u32 = 0;
    /// 输出被截断（OutputLimit）时同轮最多自动纠偏重试 2 次，避免长任务前功尽弃。
    let mut output_limit_retries: u32 = 0;
    /// 计划尚有待执行步骤或模型只预告"我先去查"却没发工具调用时，最多自动续推 2 次。
    let mut continuation_nudges: u32 = 0;
    let mut last_batch_had_stop_signal = false;
    /// 无轮数上限时防只读死循环：连续 3 轮请求与输出完全一致且无写入/新指令时停止。
    let mut last_readonly_batch: Option<(Vec<(String, String)>, Vec<String>)> = None;
    let mut identical_readonly_batches: u32 = 0;
    let mut inventory = inventory::Inventory::default();
    let mut latest_request = last_human_text(&input.messages).unwrap_or("").to_string();
    // 预算来自**这次启动的模型**：切模型只影响下一条消息。
    let request_model = handle.snapshot().model;
    let context_budget = crate::deployment::ai::context_budget_tokens_with(
        &request_model,
        input.capability.as_ref(),
        input.context_budget,
    );
    let mut compactor = compaction::Compactor::new(&conversation, context_budget, lang);

    // The final child turn may only report already collected evidence.
    // It cannot start another tool batch or extend the wall-clock deadline.
    for round in 0u32.. {
        let summary_only = input.child_run && rounds != 0 && round == rounds;
        if rounds != 0 && round >= rounds && !summary_only {
            break;
        }
        if handle.is_cancelled() {
            return Err(StopReason::Cancelled(
                "已停止（收到停止标记，当前命令已结束）".to_string(),
            ));
        }
        if started.elapsed() > Duration::from_secs(MAX_TOTAL_SECONDS) {
            return Err(StopReason::Failed(match lang {
                Lang::Zh => format!(
                    "总时长超过 {} 分钟，已停止{}",
                    MAX_TOTAL_SECONDS / 60,
                    last_step_hint(handle, lang)
                ),
                Lang::En => format!(
                    "Total time exceeded {} minutes; stopped{}",
                    MAX_TOTAL_SECONDS / 60,
                    last_step_hint(handle, lang)
                ),
            }));
        }

        /*
         * **运行中补的要求在这里生效**：下一步开始前追加成一条 user 消息。
         *
         * 不打断正在跑的命令（半截命令比多跑一条更危险），但这一轮之后的计划
         * 必须按新要求走。事件让其它窗口 / 重进后的界面也知道这条已生效。
         */
        for text in handle.take_steers() {
            stages.boundary();
            last_readonly_batch = None;
            identical_readonly_batches = 0;
            latest_request = text.clone();
            inventory = inventory::Inventory::default();
            /*
             * 「补充并发送」的落点：追加型的补充分给**子任务**做，主任务只同步结果。
             *
             * 约束型补充（"不要动这个目录"）必须由主任务自己按新要求重新评估 ——
             * 派子任务去查反而会让主任务继续原来的动作，所以两种意图分开说清楚。
             */
            conversation.push(json!({
                "role": "user",
                "content": format!(
                    "【任务更新】{text}\n\n\
                     处理方式：先判断这条补充的性质。只有它确实是**独立、值得并行**的额外调查\
                     （不改变当前执行方向）时，才可以考虑用 parallel_readonly_agents 派生只读子任务，\
                     拿到结果后同步回当前任务；其余情况直接由主任务处理。\
                     **约束、纠正或限制当前操作**时必须由主任务按新要求重新评估，\
                     不要执行被否定的动作，也不要为了省事把简单补充拆成子任务。"
                ),
            }));
            let mut event = AgentEvent::new(&input.task_id, "steer_applied");
            event.content = Some(text);
            io.emit(event);
        }

        if summary_only {
            conversation.push(json!({"role":"user", "content":ui(lang,
                "调查轮次已用完。只汇总已取得的证据和未核实项，不要调用工具。",
                "Investigation budget reached. Summarize existing evidence and gaps only. Do not call tools.")}));
        }
        /*
         * 正文**边生成边推**：同一条回复气泡逐段长出来，而不是等整段结束再
         * 一次性涌出。工具调用仍然在结束时汇总（流式协议里参数是分片的）。
         */
        let sink = io.sink();
        let delta_task = input.task_id.clone();
        let on_delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync> =
            Arc::new(move |delta: &str, phase: Option<&str>| {
                let mut event = AgentEvent::text_delta(&delta_task, delta);
                event.phase = phase.map(str::to_owned);
                sink(event);
            });
        let mut schemas = filter_tool_schemas(
            tool_schemas_lang(input.plan_required || !input.child_run, lang),
            input.enabled_builtins.as_deref(),
        );
        let plan_active = input.plan_required || plan.is_some();
        if let Some(items) = schemas.as_array_mut() {
            if !git_grants.is_empty() {
                items.push(crate::git_access::schema(&git_grants, plan_active));
            }
            if !plan_active && !input.child_run {
                for tool in items.iter_mut() {
                    let function = &mut tool["function"];
                    if function["name"].as_str() == Some("submit_plan") {
                        function["description"] = json!(ui(lang,
                            "复杂任务按需提交或更新执行计划；简单对话和单次查询无需计划。",
                            "Submit or update a plan when the task is complex; simple conversation and single checks need no plan."));
                        continue;
                    }
                    let params = &mut function["parameters"];
                    if let Some(properties) =
                        params.get_mut("properties").and_then(Value::as_object_mut)
                    {
                        properties.insert("step".into(), json!({"type":"string", "description":"Existing plan step ID, required only when a plan is active."}));
                    }
                    if let Some(required) = params.get_mut("required").and_then(Value::as_array_mut)
                    {
                        required.retain(|field| field.as_str() != Some("step"));
                    }
                }
            }
            if input.child_run {
                items.retain(|item| {
                    item.pointer("/function/name").and_then(Value::as_str) != Some("ask_user")
                });
            } else {
                let mut parameters = json!({"type":"object","properties":{"tasks":{"type":"array","minItems":2,"maxItems":6,"items":{"type":"object","properties":{"id":{"type":"string"},"title":{"type":"string"},"goal":{"type":"string"},"server":{"type":"string","description":"Exact authorized server id or unique name; omit for the current server. Never guess."},"depends_on":{"type":"array","items":{"type":"string"},"description":"IDs of prerequisite tasks; omit for independent investigations"},"recheck":{"type":"boolean","description":"Set true only when the user explicitly asks to check again instead of reusing a previous completed result."}},"required":["title","goal"]}}},"required":["tasks"]});
                if input.plan_required || !input.child_run {
                    parameters["properties"]["step"] =
                        json!({"type":"string","description":"Existing plan step ID"});
                    if plan_active {
                        parameters["required"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!("step"));
                    }
                }
                items.push(json!({"type":"function","function":{"name":"parallel_readonly_agents","description":"For complex requests only, run 2–6 read-only investigations. Independent tasks run in parallel; use depends_on with task IDs for dependencies. Use server only with an exact id/name from the authorized list; omit for the current server, and ask the user when targets are unclear or ambiguous. Each child returns evidence; writes and questions are unavailable. Do not use for simple queries.","parameters":parameters}}));
            }
        }
        // A user-requested retry is one explicit dispatch. Do not ask the parent
        // model to reconstruct a batch or repeat any of its other operations.
        if summary_only {
            schemas = json!([]);
        } else {
            schemas = catalog.attach(schemas, plan_active, lang);
            conversation::tool_hints(&mut schemas, input, lang);
        }
        let retry = input.retry_child.as_ref();
        if retry.is_some()
            && (round != 0 || !input.permission_mode.is_read_only() || input.child_run)
        {
            return Err(StopReason::Failed(ui(
                lang,
                "无法单独重试，请核对目标和权限",
                "Check the retry target and permissions",
            )));
        }
        let mut request_tokens = 0;
        let reply = if retry.is_some() {
            ToolReply {
                usage: None,
                content: String::new(),
                message: Value::Null,
                tool_calls: vec![],
            }
        } else {
            // 等整批工具回执和用户补充就绪后再压缩，包括 MCP 工具定义的输入成本。
            let review = (!input.child_run && stages.take_review()).then(|| stages::review(lang));
            let current_plan = handle.current_plan();
            // A resumed run needs its live plan even before the first rolling recap.
            let carried = input
                .carry_plan
                .as_ref()
                .and(current_plan.as_ref())
                .map(|p| plan_status_block(p, lang));
            let guidance = [review, carried.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n");
            let (request, report, breakdown) = compactor.prepare(
                &mut conversation,
                &schemas,
                current_plan.as_ref().filter(|_| carried.is_none()),
                (!guidance.is_empty()).then_some(guidance.as_str()),
                || {
                    handle.update(|snapshot| snapshot.runtime_phase = Some("compacting".into()));
                    let mut event = AgentEvent::new(&input.task_id, "context_compacting");
                    event.runtime_phase = Some("compacting".into());
                    io.emit(event);
                },
            );
            request_tokens = report.after_tokens;
            if request_tokens > context_budget {
                return Err(StopReason::Failed(ui(lang,
                    "压缩后仍超出模型上下文，本轮请求未发送。请缩小引用或附件范围，或选择更大上下文的模型。",
                    "The compressed request still exceeds the model context and was not sent. Reduce references or attachments, or choose a larger context window.")));
            }
            let context = ContextUsage {
                budget: context_budget,
                used: request_tokens,
                report,
                compaction: compactor.stats.clone(),
                cumulative: cumulative.clone(),
                breakdown,
                goal: goal.clone(),
                tool_calls,
            };
            handle.update(|snapshot| {
                snapshot.context = Some(context.clone());
                snapshot.runtime_phase = Some("model_requesting".to_string());
            });
            let mut usage_event = AgentEvent::new(&input.task_id, "context_usage");
            usage_event.context = Some(context);
            usage_event.runtime_phase = Some("model_requesting".to_string());
            io.emit(usage_event);
            let chat_delays = io.chat_reconnect_delays();
            let mut chat_reconnect_idx = 0usize;
            let chat_outcome = loop {
                let emitted_in_attempt = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let delta_seen = emitted_in_attempt.clone();
                let base_delta = on_delta.clone();
                let attempt_delta: Arc<dyn Fn(&str, Option<&str>) + Send + Sync> =
                    Arc::new(move |delta: &str, phase: Option<&str>| {
                        if !delta.trim().is_empty()
                            && !matches!(phase, Some("analysis" | "reasoning"))
                        {
                            delta_seen.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        base_delta(delta, phase);
                    });
                match io
                    .chat(
                        request.clone(),
                        schemas.clone(),
                        handle.cancel(),
                        attempt_delta,
                    )
                    .await
                {
                    Ok(reply) => break Some(reply),
                    Err(error @ AiProviderError::OutputLimit { usage }) => {
                        if let Some((sent, received)) = usage {
                            cumulative.record(&request_model, sent, received, false);
                            report_usage(handle, input, io, &cumulative);
                        }
                        if !summary_only && output_limit_retries < 2 {
                            output_limit_retries += 1;
                            conversation.push(json!({
                                "role": "user",
                                "content": ui(
                                    lang,
                                    "你上一条回复超出了单次输出长度上限被截断，未能发出完整工具调用。请不要写长段说明，精简正文并拆小单次操作后直接调用工具继续。",
                                    "Your previous reply exceeded the output length limit before completing tool calls. Omit long prose, split large edits into smaller calls, and continue directly with the next tool call.",
                                ),
                            }));
                            break None;
                        }
                        return Err(StopReason::Failed(error.user_message()));
                    }
                    Err(AiProviderError::Cancelled) if handle.is_cancelled() => {
                        return Err(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
                    }
                    Err(error)
                        if error.is_retryable()
                            && !emitted_in_attempt.load(std::sync::atomic::Ordering::Relaxed)
                            && chat_reconnect_idx < chat_delays.len() =>
                    {
                        let base_wait = chat_delays[chat_reconnect_idx];
                        chat_reconnect_idx += 1;
                        let wait_secs = match error {
                            AiProviderError::RateLimited {
                                retry_after_seconds: Some(secs),
                            } => secs.clamp(1, 30).max(base_wait),
                            _ => base_wait,
                        };
                        let remaining_secs =
                            MAX_TOTAL_SECONDS.saturating_sub(started.elapsed().as_secs());
                        if remaining_secs <= wait_secs {
                            return Err(StopReason::Failed(error.user_message()));
                        }
                        handle.update(|snapshot| {
                            snapshot.runtime_phase = Some("model_reconnecting".to_string());
                        });
                        let mut reconnect_event = AgentEvent::new(&input.task_id, "context_usage");
                        reconnect_event.runtime_phase = Some("model_reconnecting".to_string());
                        io.emit(reconnect_event);
                        tokio::select! {
                            _ = handle.cancel().cancelled() => {
                                return Err(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
                            }
                            _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
                        }
                        handle.update(|snapshot| {
                            snapshot.runtime_phase = Some("model_requesting".to_string());
                        });
                        let mut resume_event = AgentEvent::new(&input.task_id, "context_usage");
                        resume_event.runtime_phase = Some("model_requesting".to_string());
                        io.emit(resume_event);
                    }
                    Err(error) => return Err(StopReason::Failed(error.user_message())),
                }
            };
            let Some(reply) = chat_outcome else {
                continue;
            };
            reply
        };

        // Count each completed reply once. Context budgeting remains a local estimate.
        if retry.is_none() {
            if let Some(usage) = reply.usage {
                cumulative.record(&request_model, usage.input, usage.output, false);
            } else {
                cumulative.record(
                    &request_model,
                    request_tokens,
                    estimate_tokens(&reply.message),
                    true,
                );
            }
            report_usage(handle, input, io, &cumulative);
        }
        /*
         * 两个来源统一成 `PendingCall`：
         * * 接口的 `tool_calls`（标准 function calling，模型不回文本也能调用）；
         * * 正文里的 `<tool>` / `invoke name="..."`（接口不支持工具时兜底）。
         */
        let native = !reply.tool_calls.is_empty();
        let mut calls: Vec<PendingCall> = if native {
            // assistant 消息必须**原样**回灌，否则后面的 `role: tool` 对不上。
            conversation.push(reply.message.clone());
            reply
                .tool_calls
                .iter()
                .enumerate()
                .map(|(index, call)| PendingCall {
                    id: if call.id.is_empty() {
                        format!("call-{round}-{index}")
                    } else {
                        call.id.clone()
                    },
                    name: call.name.clone(),
                    body: call.arguments.clone(),
                    native: true,
                })
                .collect()
        } else {
            parse_tool_calls(&reply.content)
                .into_iter()
                .map(|raw| PendingCall {
                    id: String::new(),
                    name: raw.name,
                    body: raw.body,
                    native: false,
                })
                .collect()
        };

        if let Some(target) = retry {
            calls.push(PendingCall {
                name: "parallel_readonly_agents".into(),
                id: String::new(),
                native: false,
                body: json!({"tasks": [target]}).to_string(),
            });
        }
        if summary_only && !calls.is_empty() {
            return Err(StopReason::Failed(ui(
                lang,
                "已达只读调查轮次上限，保留已有证据",
                "Read-only investigation limit reached. Evidence retained.",
            )));
        }
        if calls.is_empty() {
            if looks_like_tool_call(&reply.content) {
                // 模型写了调用标记但解析不出来：不能当成"完成 0 步"。
                return Err(StopReason::Failed(ui(
                    lang,
                    "模型这次的回复没有被识别为可执行操作，任务已停止；可以换个说法再发一次",
                    "The model's reply could not be read as an executable action, so the task stopped. Try rephrasing the request",
                )));
            }
            /*
             * 收尾这一轮正好收到补充要求：不能把任务标成功、把这句话吞掉。
             * 把这轮回答留在历史里，下一轮带着新要求继续。
             */
            if handle.has_steers() {
                conversation.push(json!({
                    "role": "assistant",
                    "content": reply.content,
                }));
                continue;
            }
            inventory
                .publish_missing(handle, input, io, &latest_request, lang)
                .await;
            if handle.is_cancelled() {
                return Err(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
            }
            if handle.has_steers() {
                conversation.push(json!({ "role": "assistant", "content": reply.content }));
                continue;
            }
            /*
             * **没有工具调用 ≠ 任务达成**：按真实步骤判定结论。
             *
             * 1. 若模型仍在“我先去查/接下来…”的口头预告阶段，或计划尚有未执行步骤且上一批无报错/拦截，
             *    自动推一把让它把工具调用真正发出来，而不是把预告当最终结论结束任务。
             * 2. 改了东西却没有任何只读验证时，在当前写入阶段催一次只读核对，之后新写入仍能再催。
             */
            let snapshot = handle.snapshot();
            let has_pending_plan = snapshot.plan.as_ref().is_some_and(|plan| {
                plan.steps.iter().any(|step| {
                    !step.superseded && matches!(step.state.as_str(), "pending" | "running")
                })
            });
            let should_continue_work = !summary_only
                && !query_only
                && !input.child_run
                && !input.permission_mode.is_read_only()
                && !last_batch_had_stop_signal
                && continuation_nudges < 2
                && (looks_like_deferred_action(&reply.content)
                    || (has_pending_plan
                        && !snapshot.steps.is_empty()
                        && !reply_reports_blocker_or_question(&reply.content)));
            if should_continue_work {
                continuation_nudges += 1;
                last_readonly_batch = None;
                identical_readonly_batches = 0;
                conversation.push(json!({
                    "role": "assistant",
                    "content": reply.content,
                }));
                let prompt = if has_pending_plan {
                    ui(
                        lang,
                        "当前计划仍有待执行步骤，你刚才只输出了文字说明、未发起工具调用。请直接调用工具继续执行下一步；若确实受阻或需用户确认，请调用 ask_user 或明确说明阻塞原因。",
                        "Pending plan steps remain and no tool call was emitted. Call the tool for the next step now, or call ask_user / state the blocker explicitly.",
                    )
                } else {
                    ui(
                        lang,
                        "你刚才只说明了接下来要做什么，尚未发起工具调用。请直接调用工具开始执行；若需用户提供信息或确认，请调用 ask_user 或明确提问。",
                        "You described what you will check or do next without calling a tool. Emit the tool call now, or call ask_user / ask clearly if input is needed.",
                    )
                };
                conversation.push(json!({"role": "user", "content": prompt}));
                continue;
            }
            let unverified_actions = snapshot
                .plan
                .iter()
                .flat_map(|plan| &plan.steps)
                .filter(|step| {
                    !step.superseded && step.kind == "action" && step.state == "verifying"
                })
                .map(|step| step.id.as_str())
                .collect::<Vec<_>>();
            let mut outcome = evaluate_outcome(&snapshot.steps, query_only, lang);
            let needs_verification = outcome.as_ref().is_some_and(|result| {
                result.level == "partial"
                    && (result.reason.contains("没有只读验证")
                        || result.reason.contains("no read-only verification"))
            });
            let latest_write_index = snapshot
                .steps
                .iter()
                .rev()
                .find(|step| step.state == "success" && !step.stale && step.risk != "read")
                .map(|step| step.index);
            let nudge_target =
                latest_write_index.or_else(|| (!unverified_actions.is_empty()).then_some(u32::MAX));
            if (needs_verification || !unverified_actions.is_empty())
                && verification_nudges < 3
                && nudge_target.is_some()
                && nudge_target != verification_nudged_write
            {
                verification_nudged_write = nudge_target;
                verification_nudges += 1;
                last_readonly_batch = None;
                identical_readonly_batches = 0;
                conversation.push(json!({
                    "role": "assistant",
                    "content": reply.content,
                }));
                let ids = unverified_actions.join(", ");
                let requirement = if ids.is_empty() {
                    ui(lang, "【验证要求】改动已经执行，请先在服务器上用只读命令核对结果，再给结论。确实无法核对时说明原因。",
                        "[Verification required] The change ran. Verify the result on the server with a read-only tool before concluding, or explain why it could not be verified.")
                } else {
                    ui(lang, &format!("【验证要求】计划中的动作 {ids} 仍待验收。执行能证明 verify 条件的只读核对：step 用动作 ID，或用独立验收步骤 ID 并通过 verifies 关联动作。确实无法核对时说明原因。"),
                        &format!("[Verification required] Plan actions {ids} still need verification. Run a read-only check that proves the verify condition. Set step to the action ID, or use a separate check step and link the action with verifies. Explain if verification is unavailable."))
                };
                conversation.push(json!({"role": "user", "content": requirement}));
                continue;
            }
            if !unverified_actions.is_empty()
                && outcome
                    .as_ref()
                    .is_some_and(|result| result.level == "verified")
            {
                if let Some(verified) = outcome.take() {
                    let reason = ui(
                        lang,
                        "部分改动仍缺少对应的验收证据。",
                        "Some changes still lack matching verification evidence.",
                    );
                    outcome = Some(AgentOutcome::partial(reason, verified.evidence));
                }
            }
            handle.update(|snapshot| snapshot.outcome = outcome);
            // 纯聊天 / 单步回答计划：整轮成功才算这一步完成。
            finish_answer_plan(io, handle, &input.task_id);
            return Ok(strip_tool_calls(&reply.content));
        }

        let steps_before = handle.snapshot().steps.len();
        tool_calls += calls.len();
        handle.update(|snapshot| {
            if let Some(context) = snapshot.context.as_mut() {
                context.tool_calls = tool_calls;
            }
        });

        let visible_text = visible_reply_text(&reply.content, native);
        // 模型自己写了执行前说明：这是一组的开头，后续工具沿用这句说明。
        if !visible_text.is_empty() {
            stages.boundary();
        }
        let mut tool_messages: Vec<Value> = Vec::new();
        let mut deferred = investigation::PendingDispatch::default();
        let mut round_mutated = false;
        for raw in &mut calls {
            // Only independent, policy-checked reads may overlap an investigation.
            if !matches!(raw.name.trim(), "list_dir" | "read_file" | "run_shell") {
                deferred.finish(&mut tool_messages).await;
            }
            if handle.is_cancelled() {
                return Err(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
            }
            // Catalog lookups only select definitions for the next model request.
            // Actual calls still go through normal plan, permission and binding checks.
            if let Some(receipt) = catalog.lookup(raw, io, handle.cancel()).await {
                tool_messages.push(receipt);
                continue;
            }
            let prepared = match super::call_setup::prepare_call(
                raw,
                round,
                handle,
                input,
                io,
                lang,
                &mut plan,
                &mut plan_service_ids,
                &mut inventory,
                &mut next_index,
                &mut round_mutated,
                &mut tool_messages,
            )
            .await
            {
                super::call_setup::SetupOutcome::Handled => continue,
                super::call_setup::SetupOutcome::Stop(stop) => return Err(stop),
                super::call_setup::SetupOutcome::Ready(prepared) => prepared,
            };
            let super::call_setup::PreparedCall {
                index,
                mut call_id,
                args,
                plan_step_id,
            } = prepared;
            let parallel_outcome = super::parallel::handle_parallel_agents(
                raw,
                &args,
                index,
                &call_id,
                &plan_step_id,
                handle,
                input,
                io,
                lang,
                &plan,
                &mut next_index,
                &mut delegated_children,
                &mut stages,
                &mut deferred,
                &mut tool_messages,
                resolved_effort,
            )
            .await;
            match parallel_outcome {
                super::parallel::ParallelOutcome::NotApplicable => {}
                super::parallel::ParallelOutcome::Handled => continue,
                super::parallel::ParallelOutcome::Stop(stop) => return Err(stop),
                super::parallel::ParallelOutcome::Done(result) => return result,
            }
            let authorized = match super::authorize::authorize_call(
                raw,
                &args,
                index,
                &call_id,
                &plan_step_id,
                handle,
                input,
                io,
                lang,
                &visible_text,
                &backup_policy,
                &git_grants,
                query_only,
                &decided_ops,
                &mut asked_unknown,
                &mut unknown_bounces,
                &mut uncertain_ops,
                &completed_ops,
                &op_attempts,
                read_ok_round,
                &mut last_archive,
                &mut noted_groups,
                &mut stages,
                &mut deferred,
                &mut tool_messages,
            )
            .await
            {
                super::authorize::AuthOutcome::Skip => continue,
                super::authorize::AuthOutcome::Stop(stop) => return Err(stop),
                super::authorize::AuthOutcome::Ready(call) => call,
            };
            let super::authorize::PreparedToolCall {
                planned,
                git_call,
                risk,
                display_command,
                script,
                op_signature,
                call_id: authorized_call_id,
                change_id: preview_change_id,
                prior_plan_state,
                needs_approval,
            } = authorized;
            call_id = authorized_call_id;
            let mut change_id = preview_change_id;
            if needs_approval {
                let approval = super::approval::handle_approval(
                    raw,
                    &args,
                    index,
                    handle,
                    input,
                    io,
                    lang,
                    &planned,
                    risk,
                    &display_command,
                    &script,
                    &op_signature,
                    &call_id,
                    change_id,
                    &mut decided_ops,
                    &mut tool_messages,
                )
                .await;
                match approval {
                    super::approval::ApprovalOutcome::Skip => continue,
                    super::approval::ApprovalOutcome::Stop(stop) => return Err(stop),
                    super::approval::ApprovalOutcome::Proceed {
                        call_id: new_call_id,
                        change_id: new_change_id,
                    } => {
                        call_id = new_call_id;
                        change_id = new_change_id;
                    }
                }
            }
            let auto_allowed = decided_ops.get(&op_signature).copied() == Some(true);
            let outcome = super::execute::execute_call(
                raw,
                &args,
                index,
                handle,
                input,
                io,
                lang,
                db,
                started,
                round,
                &plan_step_id,
                &planned,
                git_call,
                risk,
                &display_command,
                &op_signature,
                &call_id,
                &change_id,
                &prior_plan_state,
                auto_allowed,
                &mut tool_messages,
                &mut deferred,
                &mut op_attempts,
                &mut round_mutated,
                &mut total_bytes,
                &mut completed_ops,
                &mut uncertain_ops,
                &mut read_ok_round,
            )
            .await;
            if let Err(stop) = outcome {
                return Err(stop);
            }
        }

        deferred.finish(&mut tool_messages).await;
        if handle.is_cancelled() {
            return Err(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
        }
        {
            let batch_steps = &handle.snapshot().steps;
            let new_steps = batch_steps.get(steps_before..).unwrap_or(&[]);
            let batch_stopped = new_steps.iter().any(|step| {
                step.state == "failed"
                    || matches!(
                        step.category,
                        Some(StepCategory::Denied | StepCategory::Internal)
                    )
            });
            last_batch_had_stop_signal = batch_stopped;
            if !batch_stopped && !new_steps.is_empty() {
                continuation_nudges = 0;
                output_limit_retries = 0;
            }
        }
        // 原生调用轮的 assistant 消息（含 `tool_calls`）在解析时就已原样入列。
        if !native {
            conversation.push(json!({ "role": "assistant", "content": reply.content }));
        }
        let batch_outputs: Vec<String> = if !round_mutated && rounds == 0 && !calls.is_empty() {
            tool_messages
                .iter()
                .map(|message| {
                    message
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string()
                })
                .collect()
        } else {
            Vec::new()
        };
        conversation.extend(tool_messages);
        // The whole tool batch is complete. Individual tool results can arrive
        // while the remaining calls in this batch are still being executed.
        io.emit(AgentEvent::new(&input.task_id, "tool_batch_finished"));
        if round_mutated {
            last_readonly_batch = None;
            identical_readonly_batches = 0;
        } else if rounds == 0 && !calls.is_empty() {
            let batch_requests: Vec<(String, String)> = calls
                .iter()
                .map(|call| (call.name.trim().to_string(), call.body.trim().to_string()))
                .collect();
            let current_batch = (batch_requests, batch_outputs);
            if last_readonly_batch.as_ref() == Some(&current_batch) {
                identical_readonly_batches += 1;
            } else {
                last_readonly_batch = Some(current_batch);
                identical_readonly_batches = 1;
            }
            if identical_readonly_batches >= 3 {
                return Err(StopReason::Failed(ui(
                    lang,
                    "同一只读操作连续三次返回完全相同的结果，已停止重复调用。请核对结果后继续。",
                    "The same read-only operation returned identical results 3 times in a row; repeated calls have stopped. Review the results before continuing.",
                )));
            }
        }
    }

    Err(StopReason::Failed(match lang {
        Lang::Zh => format!(
            "这次任务已经尝试了 {} 轮，仍未得出结论，先停在这里{}",
            rounds,
            last_step_hint(handle, lang)
        ),
        Lang::En => format!(
            "This task ran {} rounds without reaching a conclusion; stopping here{}",
            rounds,
            last_step_hint(handle, lang)
        ),
    }))
}
