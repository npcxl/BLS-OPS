//! 工具调用前的分派与校验：控制类工具、计划归属与参数检查。
use super::*;

pub(super) struct PreparedCall {
    pub index: u32,
    pub call_id: String,
    pub args: Value,
    pub plan_step_id: Option<String>,
}

pub(super) enum SetupOutcome {
    Handled,
    Ready(PreparedCall),
    Stop(StopReason),
}

/// 处理 `submit_plan` / `discover_services` / `show_service_list` / `ask_user` 等
/// 控制类工具，校验计划归属与参数格式；需要实际执行时返回准备好的调用信息。
#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_call(
    raw: &mut PendingCall,
    round: u32,
    handle: &AgentHandle,
    input: &AgentInput,
    io: &dyn AgentIo,
    lang: Lang,
    plan: &mut Option<AgentPlan>,
    plan_service_ids: &mut HashMap<(u32, String), HashSet<String>>,
    inventory: &mut inventory::Inventory,
    next_index: &mut u32,
    round_mutated: &mut bool,
    tool_messages: &mut Vec<Value>,
) -> SetupOutcome {
    /*
     * 本轮没勾选的能力不下发：前端下栏的 MCP 菜单决定模型能看到哪些
     * 内置工具；这里再拦一次，防止模型凭历史记忆硬调。
     */
    if !builtin_tool_allowed(raw.name.trim(), input.enabled_builtins.as_deref()) {
        tool_messages.push(tool_error_message(
            &raw.id,
            raw.native,
            &raw.name,
            &ui(
                lang,
                "该能力没有在本轮启用：这次调用没有执行。请让用户在下栏 MCP 菜单里勾选对应能力，或改用已启用的工具。",
                "This capability is not enabled for this run, so the call was not executed. Ask the user to tick it in the MCP menu below, or use an enabled tool.",
            ),
        ));
        return SetupOutcome::Handled;
    }
    /*
     * `submit_plan` 是**计划登记**，不是服务器操作：
     * 不占步骤号、不执行命令、不弹确认；提交成功后模型才能继续调用工具。
     */
    if !input.child_run && raw.name.trim() == "submit_plan" {
        *round_mutated = true;
        let merged = serde_json::from_str::<PlanDraft>(raw.body.trim())
            .map_err(|error| match lang {
                Lang::Zh => format!("submit_plan 参数不合法：{error}"),
                Lang::En => format!("Invalid submit_plan arguments: {error}"),
            })
            .and_then(|draft| {
                // Tool events update the live snapshot, not the local
                // copy used for routing. Merge against the live plan so
                // revisions retain the latest step states and evidence.
                let current = handle.snapshot().plan;
                merge_plan(current.as_ref(), draft, crate::db::AppDb::now())
            });
        match merged {
            Ok(next) => {
                *plan = Some(next.clone());
                handle.update(|snapshot| snapshot.plan = Some(next.clone()));
                let mut event = AgentEvent::new(&input.task_id, "plan_updated");
                event.plan = Some(next.clone());
                io.emit(event);
                tool_messages.push(tool_ok_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    &plan_ack_text(&next, lang),
                ));
            }
            Err(reason) => {
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            }
        }
        return SetupOutcome::Handled;
    }
    /*
     * `discover_services`：只读发现当前服务器上的真实服务，登记到后端
     * `ServiceRegistry` 并仅向模型返回脱敏后的 `serviceId` 与摘要。
     */
    if matches!(raw.name.trim(), "discover_services" | "show_service_list")
        && (input.plan_required || plan.is_some())
    {
        let args = serde_json::from_str::<Value>(raw.body.trim()).unwrap_or(Value::Null);
        let requested = args
            .get("step")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let snapshot = handle.snapshot();
        let known = snapshot
            .plan
            .as_ref()
            .map(|plan| {
                plan.steps
                    .iter()
                    .filter(|step| !step.superseded)
                    .map(|step| step.id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if snapshot
            .plan
            .as_ref()
            .and_then(|plan| plan.step(requested))
            .is_none()
        {
            tool_messages.push(tool_error_message(
                &raw.id,
                raw.native,
                &raw.name,
                &plan_step_message(lang, &known),
            ));
            return SetupOutcome::Handled;
        }
    }
    if raw.name.trim() == "discover_services" {
        let req = if raw.body.trim().is_empty() {
            super::super::services::DiscoverServicesRequest::default()
        } else {
            match serde_json::from_str::<super::super::services::DiscoverServicesRequest>(
                raw.body.trim(),
            ) {
                Ok(parsed) => parsed,
                Err(error) => {
                    tool_messages.push(tool_error_message(
                        &raw.id,
                        raw.native,
                        &raw.name,
                        &format!("discover_services 参数不合法：{error}"),
                    ));
                    return SetupOutcome::Handled;
                }
            }
        };
        let mut active_session = handle.session_id();
        if !io.connected(&active_session).await {
            if let Some(rebound) = io
                .wait_for_reconnect(handle, Duration::from_secs(25))
                .await
            {
                active_session = rebound;
            } else {
                tool_messages.push(tool_error_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    &ui(
                        lang,
                        "服务器连接已断开，无法探测服务",
                        "Server session is disconnected",
                    ),
                ));
                return SetupOutcome::Handled;
            }
        }
        let discovered = io
            .discover_services(
                &input.task_id,
                input.workspace_id.as_deref(),
                input.server_id.as_deref(),
                &input.server,
                &active_session,
                input.permission_mode,
                &req,
            )
            .await;
        inventory.remember(&req, &discovered);
        if input.plan_required || plan.is_some() {
            let args = serde_json::from_str::<Value>(raw.body.trim()).unwrap_or(Value::Null);
            if let (Some(id), Some(current)) = (
                args.get("step").and_then(Value::as_str),
                handle.snapshot().plan,
            ) {
                let ids = plan_service_ids
                    .entry((current.revision, id.trim().to_string()))
                    .or_default();
                ids.extend(discovered.iter().map(|item| item.service_id.clone()));
            }
        }
        let summary_items: Vec<Value> = discovered
            .iter()
            .map(|item| {
                let action_list: Vec<_> = item.actions.iter().map(|a| a.action).collect();
                let can_view_config = action_list
                    .contains(&super::super::services::ServiceActionKind::ViewConfig)
                    || matches!(
                        item.kind,
                        super::super::services::ServiceKind::Docker
                            | super::super::services::ServiceKind::Compose
                            | super::super::services::ServiceKind::Systemd
                            | super::super::services::ServiceKind::NginxInstance
                            | super::super::services::ServiceKind::NginxSite
                            | super::super::services::ServiceKind::Supervisor
                            | super::super::services::ServiceKind::Pm2
                    );
                let can_restart = action_list.iter().any(|a| {
                    matches!(
                        a,
                        super::super::services::ServiceActionKind::Restart
                            | super::super::services::ServiceActionKind::Reload
                            | super::super::services::ServiceActionKind::Start
                            | super::super::services::ServiceActionKind::Stop
                    )
                });
                serde_json::json!({
                    "serviceId": item.service_id,
                    "name": item.name,
                    "kind": item.kind,
                    "status": item.status,
                    "statusText": item.status_text,
                    "summary": item.summary,
                    "server": item.server_name,
                    "actions": action_list,
                    "canViewConfig": can_view_config,
                    "canRestart": can_restart,
                })
            })
            .collect();
        let next_step = if summary_items.is_empty() {
            ui(
                lang,
                "未在当前过滤条件下发现已核验服务；可改用 kind=\"all\" 重试或仅用文字如实说明。",
                "No verified services matched this filter; retry with kind=\"all\" or explain honestly in plain text.",
            )
        } else {
            ui(
                lang,
                "请立即调用 show_service_list，把用户查询范围内所有支持查看配置（canViewConfig）或支持重启/启停（canRestart）的 serviceIds 都以可操作服务卡片展示出来；卡片展示成功后正文不要再用 Markdown 表格重复列出这些服务。",
                "Call show_service_list now with all matching serviceIds that support viewing config (canViewConfig) or restarting/controlling (canRestart) so they render as interactive service cards; after it succeeds, do not repeat those services in a Markdown table.",
            )
        };
        let body = serde_json::json!({
            "server": input.server,
            "count": summary_items.len(),
            "services": summary_items,
            "nextStep": next_step,
        })
        .to_string();
        tool_messages.push(tool_ok_message(&raw.id, raw.native, &raw.name, &body));
        return SetupOutcome::Handled;
    }
    /*
     * `show_service_list`：把模型引用的 `serviceIds` 对照后端 `ServiceRegistry`
     * 核验后发布为结构化 `service_list` 事件（`service-list.v1`）。
     * 任何未核验 ID 均剔除并告知模型仅用文字说明。
     */
    if raw.name.trim() == "show_service_list" {
        if input.child_run {
            tool_messages.push(tool_error_message(
                &raw.id,
                raw.native,
                &raw.name,
                "Child agents cannot publish UI service lists directly.",
            ));
            return SetupOutcome::Handled;
        }
        let req = match serde_json::from_str::<super::super::services::ShowServiceListRequest>(
            raw.body.trim(),
        ) {
            Ok(parsed) => parsed,
            Err(error) => {
                tool_messages.push(tool_error_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    &format!("show_service_list 参数不合法：{error}"),
                ));
                return SetupOutcome::Handled;
            }
        };
        if let Some(schema) = req.schema_type.as_deref() {
            if schema != super::super::services::SERVICE_LIST_SCHEMA {
                tool_messages.push(tool_error_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    "type 必须为 service-list.v1",
                ));
                return SetupOutcome::Handled;
            }
        }
        let registry = io.service_registry();
        let (mut valid, rejected) = if req.service_ids.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            registry.resolve_for_display(
                &input.task_id,
                input.workspace_id.as_deref(),
                &req.service_ids,
            )
        };

        // 支持 AI 通过通用工具自主探索后直接提交通用服务结构（services）；
        // 要求本轮至少执行过一次成功的只读/命令探查，杜绝凭空编造卡片。
        if !req.services.is_empty() {
            let has_probe_evidence = handle
                .snapshot()
                .steps
                .iter()
                .any(|step| step.state == "success");
            if !has_probe_evidence && valid.is_empty() {
                tool_messages.push(tool_error_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    &ui(
                        lang,
                        "提交通用服务卡片前请先用只读工具（run_shell / read_file / list_dir / discover_services）实际核查服务器状态，不要凭猜测展示服务。",
                        "Inspect the server with a read-only tool (run_shell / read_file / list_dir / discover_services) before reporting services — never present unverified guesses.",
                    ),
                ));
                return SetupOutcome::Handled;
            }
            let mut active_session = handle.session_id();
            if !io.connected(&active_session).await {
                if let Some(rebound) = io
                    .wait_for_reconnect(handle, Duration::from_secs(25))
                    .await
                {
                    active_session = rebound;
                } else {
                    tool_messages.push(tool_error_message(
                        &raw.id,
                        raw.native,
                        &raw.name,
                        &ui(
                            lang,
                            "服务器连接已断开，无法核验服务信息",
                            "Server session is disconnected; cannot verify reported services",
                        ),
                    ));
                    return SetupOutcome::Handled;
                }
            }
            let verified_reported = io
                .verify_reported_services(
                    &input.task_id,
                    input.workspace_id.as_deref(),
                    input.server_id.as_deref(),
                    &input.server,
                    &active_session,
                    input.permission_mode,
                    &req.services,
                )
                .await;
            valid.extend(verified_reported);
        }

        if valid.is_empty() {
            tool_messages.push(tool_error_message(
                &raw.id,
                raw.native,
                &raw.name,
                &ui(
                    lang,
                    "没有可展示的已核验服务：请先调用 discover_services 获取 serviceId，或在用通用工具实测查证后通过 services 传入已确认的服务信息。",
                    "No verified services to display: call discover_services for serviceIds, or pass verified findings in services after inspecting the server.",
                ),
            ));
            return SetupOutcome::Handled;
        }
        let now = crate::db::AppDb::now();
        let title = req
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| ui(lang, "当前服务器的服务", "Services on this server"));
        let payload = super::super::services::ServiceListPayload {
            schema_type: super::super::services::SERVICE_LIST_SCHEMA.to_string(),
            list_id: registry.next_id("svclist"),
            task_id: input.task_id.clone(),
            title,
            workspace_id: input.workspace_id.clone(),
            server_id: input.server_id.clone(),
            server_name: input.server.clone(),
            session_id: input.session_id.clone(),
            items: valid,
            verified_at: now,
        };
        handle.update(|snapshot| {
            snapshot.service_lists.push(payload.clone());
            snapshot.updated_at = now;
        });
        let mut event = AgentEvent::new(&input.task_id, "service_list");
        event.service_list = Some(payload.clone());
        io.emit(event);
        if (input.plan_required || plan.is_some()) && rejected.is_empty() {
            let args = serde_json::from_str::<Value>(raw.body.trim()).unwrap_or(Value::Null);
            if let (Some(id), Some(current)) = (
                args.get("step").and_then(Value::as_str),
                handle.snapshot().plan,
            ) {
                let id = id.trim();
                let known = plan_service_ids.get(&(current.revision, id.to_string()));
                if current.step(id).is_some_and(|step| step.kind == "probe")
                    && known.is_some_and(|ids| {
                        ids.len() == payload.items.len()
                            && payload
                                .items
                                .iter()
                                .all(|item| ids.contains(&item.service_id))
                    })
                {
                    update_plan_step(
                        io,
                        handle,
                        &input.task_id,
                        id,
                        "done",
                        Some("Service discovery and display completed"),
                    );
                }
            }
        }
        let displayed_names: Vec<&str> = payload
            .items
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        let no_repeat = ui(
            lang,
            "已在界面展示可操作服务卡片（含名称、类型、运行状态与摘要）。正文不要再用 Markdown 表格或逐条清单重复列这批服务；只补充卡片里没有的结论、配置路径、未核验项或风险说明。",
            "The interactive service card (name, type, status, summary) is already displayed in the UI. Do not repeat these services as a Markdown table or bullet list in your prose; only add conclusions, config paths, unverified items, or caveats not shown in the card.",
        );
        let ack = if rejected.is_empty() {
            serde_json::json!({
                "displayed": payload.items.len(),
                "listId": payload.list_id,
                "displayedNames": displayed_names,
                "instruction": no_repeat,
            })
            .to_string()
        } else {
            serde_json::json!({
                "displayed": payload.items.len(),
                "listId": payload.list_id,
                "displayedNames": displayed_names,
                "unverifiedServiceIds": rejected,
                "instruction": no_repeat,
                "note": ui(lang, "未核验的 serviceId 已忽略，请仅用文字说明。", "Unverified serviceIds were omitted; describe them in text only."),
            })
            .to_string()
        };
        tool_messages.push(tool_ok_message(&raw.id, raw.native, &raw.name, &ack));
        return SetupOutcome::Handled;
    }
    /*
     * `ask_user` 是交互控制工具：不占步骤、不执行命令、不弹权限确认；
     * 任务在这里暂停，等用户提交选择后再把答案作为工具结果回给模型。
     */
    if raw.name.trim() == "ask_user" {
        *round_mutated = true;
        if input.child_run {
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, "Child agents cannot ask the user directly; return the missing information to the parent."));
            return SetupOutcome::Handled;
        }
        let question = match prepare_question(&input, raw, round) {
            Ok(question) => question,
            Err(reason) => {
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return SetupOutcome::Handled;
            }
        };
        let mut receiver = handle.wait_answer(&question.question_id);
        if handle.has_steers() {
            handle.forget_answer(&question.question_id);
            tool_messages.push(tool_error_message(
                &raw.id,
                raw.native,
                &raw.name,
                &ui(
                    lang,
                    "用户已补充要求，请重新评估问题。",
                    "Reassess the question after the user's update.",
                ),
            ));
            return SetupOutcome::Handled;
        }
        handle.update(|snapshot| {
            snapshot.pending_question = Some(question.clone());
            snapshot.status = "waiting".to_string();
            snapshot.runtime_phase = Some("waiting".to_string());
            snapshot.updated_at = crate::db::AppDb::now();
        });
        let mut event = AgentEvent::new(&input.task_id, "question_required");
        event.question = Some(question.clone());
        event.runtime_phase = Some("waiting".to_string());
        io.emit(event);

        match wait_question(
            handle,
            &question.question_id,
            question.deadline,
            &mut receiver,
        )
        .await
        {
            QuestionDecision::Answered(answer) => {
                handle.update(|snapshot| {
                    snapshot.pending_question = None;
                    if snapshot.status == "waiting" {
                        snapshot.status = "running".to_string();
                    }
                    snapshot.updated_at = crate::db::AppDb::now();
                });
                let mut event = AgentEvent::new(&input.task_id, "question_answered");
                event.question = Some(question.clone());
                event.answer = Some(answer.clone());
                io.emit(event);
                tool_messages.push(tool_ok_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    &question_answer_text(&question, &answer),
                ));
                return SetupOutcome::Handled;
            }
            QuestionDecision::Cancelled => {
                handle.forget_answer(&question.question_id);
                handle.update(|snapshot| snapshot.pending_question = None);
                return SetupOutcome::Stop(StopReason::Cancelled(ui(
                    lang,
                    "等待用户回答时任务被停止",
                    "The task was stopped while waiting for the user's answer",
                )));
            }
            QuestionDecision::Timeout => {
                handle.forget_answer(&question.question_id);
                handle.update(|snapshot| snapshot.pending_question = None);
                return SetupOutcome::Stop(StopReason::Failed(match lang {
                    Lang::Zh => format!(
                        "等待用户回答超过 {} 分钟，任务已停止",
                        QUESTION_SECONDS / 60
                    ),
                    Lang::En => format!(
                        "Waited more than {} minutes for the user's answer; the task stopped",
                        QUESTION_SECONDS / 60
                    ),
                }));
            }
        }
    }
    /*
     * MAX 强制计划：没有有效计划之前，任何工具都不下发。
     * 模型会拿到「请先提交计划」并改发 submit_plan，服务器不会被动到。
     */
    if input.plan_required && plan.is_none() {
        tool_messages.push(tool_error_message(
            &raw.id,
            raw.native,
            &raw.name,
            plan_required_message(lang),
        ));
        return SetupOutcome::Handled;
    }
    let index = *next_index;
    *next_index += 1;
    if raw.id.is_empty() {
        raw.id = format!("call-{round}-{index}");
    }
    let call_id = raw.id.clone();
    start_step(handle, index, &call_id, &raw.name);

    /*
     * 用户刚补了要求：这条旧计划里的命令不再执行。
     *
     * 模型这一批调用是在收到新要求之前决定的；继续跑等于按旧计划动服务器。
     * 跳过并把原因回给它，下一轮开头新要求会追加进对话。
     */
    if handle.has_steers() {
        let reason = ui(
            lang,
            "用户补充了新要求：这条命令没有执行。\
             等新要求生效后重新判断要做什么，不要按原计划继续。",
            "The user added a new requirement, so this command was not executed. Re-evaluate what to do once it takes effect; do not continue with the old plan.",
        );
        skip_step(io, handle, &input.task_id, index, &reason, "withdrawn");
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return SetupOutcome::Handled;
    }

    // 参数不合法：回一句原因，让模型改写法，不中断任务。
    let args = match serde_json::from_str::<Value>(raw.body.trim()) {
        Ok(value) if value.is_object() => value,
        Ok(_) => {
            let reason = ui(
                lang,
                "参数必须是一个 JSON 对象",
                "Arguments must be a JSON object",
            );
            // 模型自己的参数错误：内部纠正，不是服务器执行失败。
            bounce_step(io, handle, &input.task_id, index, &reason);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return SetupOutcome::Handled;
        }
        Err(error) => {
            let reason = match lang {
                Lang::Zh => format!("参数不是合法 JSON：{error}"),
                Lang::En => format!("Arguments are not valid JSON: {error}"),
            };
            bounce_step(io, handle, &input.task_id, index, &reason);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return SetupOutcome::Handled;
        }
    };

    if let Some(skill) =
        super::super::tools::call_skill(raw.name.trim(), &args, input.enabled_builtins.as_deref())
    {
        handle.patch_step(index, |step| step.skill_id = Some(skill));
    }

    /*
     * 计划模式下，每次工具调用都必须说清它属于哪一步。
     * id 必须是**当前计划**里存在的步骤；否则命令不下发。
     */
    let plan_step_id = if input.plan_required || plan.is_some() {
        let requested = args
            .get(plan_step_field(&raw.name, &input.mcp_tools))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let known: Vec<String> = plan
            .as_ref()
            .map(|plan| {
                plan.steps
                    .iter()
                    .filter(|step| !step.superseded)
                    .map(|step| step.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        if requested.is_empty()
            || plan
                .as_ref()
                .and_then(|plan| plan.step(&requested))
                .is_none()
        {
            let reason = plan_step_message(lang, &known);
            bounce_step(io, handle, &input.task_id, index, &reason);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return SetupOutcome::Handled;
        }
        Some(requested)
    } else {
        None
    };

    SetupOutcome::Ready(PreparedCall {
        index,
        call_id,
        args,
        plan_step_id,
    })
}
