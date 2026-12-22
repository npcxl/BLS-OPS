use super::*;

pub(super) enum Decision {
    Allow,
    Deny,
    Cancelled,
    Timeout,
}

pub(super) enum QuestionDecision {
    Answered(QuestionAnswer),
    Cancelled,
    Timeout,
}

pub(super) async fn wait_question(
    handle: &AgentHandle,
    question_id: &str,
    deadline: i64,
    receiver: &mut oneshot::Receiver<QuestionAnswer>,
) -> QuestionDecision {
    let remaining = (deadline - crate::db::AppDb::now()).max(0) as u64;
    tokio::select! {
        _ = handle.cancel().cancelled() => {
            handle.forget_answer(question_id);
            QuestionDecision::Cancelled
        }
        result = tokio::time::timeout(Duration::from_millis(remaining), &mut *receiver) => {
            match result {
                Ok(Ok(answer)) => QuestionDecision::Answered(answer),
                // 通道 drop（任务结束 / 进程退出）按超时处理。
                Ok(Err(_)) | Err(_) => QuestionDecision::Timeout,
            }
        }
    }
}

pub(super) fn prepare_question(
    input: &AgentInput,
    // 调用方拿到的是**待执行的调用**（`PendingCall`：原生 tool_calls 与文本
    // `<tool>` 统一后的形态），参数原文在 `body` 里，不是解析后的 `ToolCall.args`。
    raw: &PendingCall,
    round: u32,
) -> Result<PendingQuestion, String> {
    let lang = Lang::from_locale(input.locale.as_deref());
    let draft: AskUserDraft =
        serde_json::from_str(raw.body.trim()).map_err(|error| match lang {
            Lang::Zh => format!("ask_user 参数不合法：{error}"),
            Lang::En => format!("Invalid ask_user arguments: {error}"),
        })?;
    let question = draft.question.trim();
    if question.is_empty() {
        return Err(ui(
            lang,
            "ask_user 需要提供问题内容",
            "ask_user requires the question text",
        ));
    }
    if question.chars().count() > 2000 {
        return Err(ui(
            lang,
            "ask_user 的问题过长（上限 2000 字）",
            "The ask_user question is too long (limit 2000 characters)",
        ));
    }
    let kind = draft.kind.trim().to_ascii_lowercase();
    if kind != "single" && kind != "multi" {
        return Err(ui(
            lang,
            "ask_user 的 kind 只能是 single 或 multi",
            "ask_user kind must be single or multi",
        ));
    }
    if draft.options.len() > 20 {
        return Err(ui(
            lang,
            "ask_user 最多提供 20 个选项",
            "ask_user accepts at most 20 options",
        ));
    }
    let mut options = Vec::with_capacity(draft.options.len());
    let mut seen = std::collections::HashSet::new();
    for option in draft.options {
        let id = option.id.trim();
        let label = option.label.trim();
        if id.is_empty() || label.is_empty() {
            return Err(ui(
                lang,
                "ask_user 的每个选项都需要 id 和名称",
                "Every ask_user option needs both an id and a label",
            ));
        }
        if id.chars().count() > 120 || label.chars().count() > 200 {
            return Err(ui(
                lang,
                "ask_user 的选项 id 或名称过长",
                "An ask_user option id or label is too long",
            ));
        }
        if !seen.insert(id.to_string()) {
            return Err(match lang {
                Lang::Zh => format!("ask_user 的选项 id 重复：{id}"),
                Lang::En => format!("Duplicate ask_user option id: {id}"),
            });
        }
        options.push(QuestionOption {
            id: id.to_string(),
            label: label.to_string(),
        });
    }
    if options.is_empty() && !draft.allow_custom {
        return Err(ui(
            lang,
            "ask_user 至少需要一个预设选项，或允许自定义回答",
            "ask_user needs at least one preset option, or must allow a custom answer",
        ));
    }
    let question_id = if raw.id.trim().is_empty() {
        let seq = QUESTION_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("q-{}-{round}-{seq}", input.task_id)
    } else {
        format!("q-{}-{round}-{}", input.task_id, raw.id)
    };
    let deadline = crate::db::AppDb::now() + (QUESTION_SECONDS as i64) * 1000;
    Ok(PendingQuestion {
        question_id,
        task_id: input.task_id.clone(),
        workspace_id: input.workspace_id.clone(),
        server_id: input.server_id.clone(),
        question: question.to_string(),
        kind,
        options,
        allow_custom: draft.allow_custom,
        deadline,
    })
}

pub(super) fn question_answer_text(question: &PendingQuestion, answer: &QuestionAnswer) -> String {
    let selected = if answer.selected.is_empty() {
        "无".to_string()
    } else {
        answer
            .selected
            .iter()
            .map(|id| {
                let label = question
                    .options
                    .iter()
                    .find(|option| &option.id == id)
                    .map(|option| option.label.as_str())
                    .unwrap_or(id.as_str());
                format!("{label}（id: {id}）")
            })
            .collect::<Vec<_>>()
            .join("、")
    };
    let custom = answer
        .custom
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("无");
    format!(
        "用户已回答问题「{}」。\n已选选项：{selected}\n自定义内容：{custom}\n请根据这个实际选择继续当前任务。",
        question.question
    )
}

pub(super) async fn wait_approval(
    handle: &AgentHandle,
    call_id: &str,
    deadline: i64,
    receiver: tokio::sync::oneshot::Receiver<bool>,
) -> Decision {
    if deadline <= 0 {
        return tokio::select! {
            _ = handle.cancel().cancelled() => {
                handle.forget_approval(call_id);
                Decision::Cancelled
            }
            result = receiver => {
                match result {
                    Ok(true) => Decision::Allow,
                    Ok(false) => Decision::Deny,
                    Err(_) => Decision::Timeout,
                }
            }
        };
    }
    // 按截止时刻算剩余：从"挂起"到"开始等待"之间还有事件广播等开销，
    // 固定 5 分钟会让实际超时比界面倒计时晚一截。
    let remaining = (deadline - crate::db::AppDb::now()).max(0) as u64;
    tokio::select! {
        _ = handle.cancel().cancelled() => {
            handle.forget_approval(call_id);
            Decision::Cancelled
        }
        result = tokio::time::timeout(Duration::from_millis(remaining), receiver) => {
            match result {
                Ok(Ok(true)) => Decision::Allow,
                Ok(Ok(false)) => Decision::Deny,
                // 通道被 drop（运行结束 / 进程退出）：按超时处理，绝不放行。
                Ok(Err(_)) | Err(_) => Decision::Timeout,
            }
        }
    }
}

pub(super) fn start_step(handle: &AgentHandle, index: u32, call_id: &str, tool: &str) {
    handle.push_step(AgentStep {
        index,
        call_id: call_id.to_string(),
        tool: tool.to_string(),
        risk: "read".to_string(),
        state: "running".to_string(),
        cwd: handle.snapshot().cwd,
        ..Default::default()
    });
}

/// 计划状态只从**真实工具事件**推进：这里更新快照并广播完整计划。
pub(super) fn update_plan_step(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    task_id: &str,
    plan_step_id: &str,
    state: &str,
    evidence: Option<&str>,
) {
    let mut updated: Option<AgentPlan> = None;
    handle.update(|snapshot| {
        let Some(plan) = snapshot.plan.as_mut() else {
            return;
        };
        let Some(step) = plan.steps.iter_mut().find(|step| step.id == plan_step_id) else {
            return;
        };
        let mut changed = false;
        if step.state != state {
            step.state = state.to_string();
            changed = true;
        }
        if let Some(evidence) = evidence.map(str::trim).filter(|text| !text.is_empty()) {
            if step.evidence.as_deref() != Some(evidence) {
                step.evidence = Some(evidence.chars().take(160).collect());
                changed = true;
            }
        }
        if changed {
            // Two state transitions can occur in the same millisecond. Keep
            // their order so a delayed event cannot restore an older state.
            plan.updated_at = crate::db::AppDb::now().max(plan.updated_at.saturating_add(1));
            updated = Some(plan.clone());
        }
    });
    if let Some(plan) = updated {
        let mut event = AgentEvent::new(task_id, "plan_updated");
        event.plan = Some(plan);
        io.emit(event);
    }
}

/// 按某条工具步骤绑定的计划 id 推进状态（没有计划 / 没绑定 → 静默跳过）。
pub(super) fn sync_plan_step(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    task_id: &str,
    index: u32,
    state: &str,
    evidence: Option<&str>,
) {
    let Some(step) = handle.step(index) else {
        return;
    };
    let Some(plan_step_id) = step.plan_step_id else {
        return;
    };
    update_plan_step(io, handle, task_id, &plan_step_id, state, evidence);
}

/// 纯聊天 / 单步回答计划：整轮成功时把唯一一步标成完成。
///
/// 多步计划不套用这条规则 —— 没有工具事件的步骤不能假装做完了。
pub(super) fn finish_answer_plan(io: &dyn AgentIo, handle: &AgentHandle, task_id: &str) {
    let snapshot = handle.snapshot();
    let Some(plan) = snapshot.plan.as_ref() else {
        return;
    };
    let mut active = plan.steps.iter().filter(|step| !step.superseded);
    if let Some(step) = active.next() {
        if active.next().is_none() && step.kind == "answer" && step.state == "pending" {
            update_plan_step(io, handle, task_id, &step.id, "done", None);
        }
    }
}

pub(super) fn fail_step(io: &dyn AgentIo, handle: &AgentHandle, index: u32, reason: &str) {
    mark_step_aborted(io, handle, index, reason);
    sync_plan_step(
        io,
        handle,
        &handle.snapshot().task_id,
        index,
        "failed",
        Some(reason),
    );
}

/// 平台把命令退回给模型（声明冲突 / 无法判断 / 参数不合法）：**没有执行**。
///
/// 这不是服务器失败：步骤落成 `skipped` + `internal`，界面收纳成一条内部调整，
/// 不刷红色失败卡；完整原因仍写进 `stderr`（诊断记录）并原样回给模型。
pub(super) fn bounce_step(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    task_id: &str,
    index: u32,
    reason: &str,
) {
    handle.patch_step(index, |step| {
        step.state = "skipped".to_string();
        step.category = Some(StepCategory::Internal);
        step.stderr = reason.to_string();
    });
    if let Some(step) = handle.step(index) {
        io.emit(AgentEvent::from_step(task_id, "tool_finished", &step));
    }
    sync_plan_step(io, handle, task_id, index, "skipped", Some(reason));
}

/// 一步"没有执行"（范围不允许 / 用户拒绝）：标成跳过并广播给界面。
///
/// `blocked` 是**结构化原因代码**（`read_only` / `query_only` / `user_denied`…），
/// 界面按当前语言写一句可行动的话；`reason` 是给模型和诊断看的完整说明。
pub(super) fn skip_step(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    task_id: &str,
    index: u32,
    reason: &str,
    blocked: &str,
) {
    skip_step_with(
        io,
        handle,
        task_id,
        index,
        reason,
        StepCategory::Denied,
        blocked,
    );
}

/// 平台自身的去重 / 重试边界拦下的步骤：属于内部决策，不是权限拒绝。
pub(super) fn skip_step_internal(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    task_id: &str,
    index: u32,
    reason: &str,
    blocked: &str,
) {
    skip_step_with(
        io,
        handle,
        task_id,
        index,
        reason,
        StepCategory::Internal,
        blocked,
    );
}

pub(super) fn skip_step_with(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    task_id: &str,
    index: u32,
    reason: &str,
    category: StepCategory,
    blocked: &str,
) {
    handle.patch_step(index, |step| {
        step.state = "skipped".to_string();
        step.category = Some(category);
        /*
         * **不把原因写进 `summary`**：`summary` 是界面上的操作名，原来这里写的是
         * 给模型看的指令（"改用只读命令…"），用户会把它当成这一步的标题读一遍。
         * 完整原因留在 `stderr`（展开可见）与计划步骤 evidence 里，审计不丢。
         */
        if !blocked.trim().is_empty() {
            step.blocked = Some(blocked.to_string());
        }
        step.stderr = reason.to_string();
    });
    if let Some(step) = handle.step(index) {
        io.emit(AgentEvent::from_step(task_id, "tool_finished", &step));
    }
    sync_plan_step(io, handle, task_id, index, "skipped", Some(reason));
}

/// 权限 / 审批 / 安全边界拦下的失败：可见，但类别不是"执行失败"。
pub(super) fn fail_step_denied(
    io: &dyn AgentIo,
    handle: &AgentHandle,
    index: u32,
    reason: &str,
    blocked: &str,
) {
    handle.patch_step(index, |step| {
        step.category = Some(StepCategory::Denied);
        if !blocked.trim().is_empty() {
            step.blocked = Some(blocked.to_string());
        }
    });
    fail_step(io, handle, index, reason);
}

/// 把一步标成失败并广播（命令没有真的执行时也走它：用户拒绝 / 超时 / 取消）。
pub(super) fn mark_step_aborted(io: &dyn AgentIo, handle: &AgentHandle, index: u32, reason: &str) {
    handle.patch_step(index, |step| {
        step.state = "failed".to_string();
        step.stderr = reason.to_string();
    });
    if let Some(step) = handle.step(index) {
        io.emit(AgentEvent::from_step(
            &handle.snapshot().task_id,
            "tool_finished",
            &step,
        ));
    }
}

pub(super) fn tool_error(tool: &str, reason: &str) -> Value {
    json!({
        "role": "user",
        "content": format!("<tool_result tool=\"{tool}\" ok=\"false\">\n{reason}\n</tool_result>")
    })
}

/// 工具没执行时的回灌：原生调用必须回 `role: tool` 并带上原 call id。
pub(super) fn tool_error_message(id: &str, native: bool, tool: &str, reason: &str) -> Value {
    if native {
        json!({ "role": "tool", "tool_call_id": id, "content": reason })
    } else {
        tool_error(tool, reason)
    }
}

/// 工具成功回执（原生调用继续用 `role: tool`，文本协议用 `<tool_result>`）。
pub(super) fn tool_ok_message(id: &str, native: bool, tool: &str, content: &str) -> Value {
    if native {
        json!({ "role": "tool", "tool_call_id": id, "content": content })
    } else {
        json!({
            "role": "user",
            "content": format!("<tool_result tool=\"{tool}\" ok=\"true\">\n{content}\n</tool_result>")
        })
    }
}

/// 模型这一轮**真正说给用户**的话（去掉工具块与内部平台标记）。
pub(super) fn visible_reply_text(content: &str, native: bool) -> String {
    let text = if native {
        content.to_string()
    } else {
        strip_tool_calls(content)
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find("[[") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("]]") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

pub(super) fn plan_required_message(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => "请先提交计划：这次调用没有执行。请先调用 submit_plan 提交计划（每步含 id / title / action / verify），再按步骤调用工具；需要先了解服务器时，可以把只读探查写成第一步。",
        Lang::En => "Submit a plan first: this call was not executed. Call submit_plan (each step needs id / title / action / verify), then call tools per step. If you need to understand the server first, make the read-only probe step 1.",
    }
}

/**
 * 这次调用该从哪个参数读"计划步骤"。
 *
 * MCP 工具自己声明了 `step` 业务参数时，平台字段在 schema 里已改成
 * `bls_plan_step`（见 `crate::mcp::append_tool_schemas`）。执行前也必须按
 * 同一规则取舍：不能把服务的业务参数当成平台字段删掉。
 */
pub(super) fn plan_step_field(name: &str, mcp_tools: &[crate::mcp::McpBinding]) -> &'static str {
    let declares_step = mcp_tools
        .iter()
        .find(|binding| binding.exposed_name == name)
        .and_then(|binding| binding.input_schema.get("properties"))
        .and_then(Value::as_object)
        .is_some_and(|properties| properties.contains_key(crate::mcp::PLAN_STEP_FIELD));
    if declares_step {
        crate::mcp::PLAN_STEP_FIELD_COLLISION
    } else {
        crate::mcp::PLAN_STEP_FIELD
    }
}

/**
 * 从模型给的参数里摘掉**平台自己的**计划字段，业务参数原样保留。
 *
 * 平台字段是 `step` 时删 `step`；工具自己声明了 `step` 时平台字段叫
 * `bls_plan_step`，只删后者 —— 服务的业务值不能丢。
 */
pub(super) fn mcp_call_arguments(args: &Value, step_field: &'static str) -> Value {
    let mut call_args = args.clone();
    if let Some(object) = call_args.as_object_mut() {
        object.remove(crate::mcp::PLAN_STEP_FIELD_COLLISION);
        if step_field == crate::mcp::PLAN_STEP_FIELD {
            object.remove(crate::mcp::PLAN_STEP_FIELD);
        }
    }
    call_args
}

pub(super) fn plan_step_message(lang: Lang, known: &[String]) -> String {
    let known = if known.is_empty() {
        "（空）".to_string()
    } else {
        known.join(", ")
    };
    match lang {
        Lang::Zh => format!(
            "这次调用没有执行：缺少有效的 step（当前计划步骤：{known}）。请按工具参数定义填写计划步骤字段；需要新步骤时先用 submit_plan 更新计划。"
        ),
        Lang::En => format!(
            "This call was not executed: it has no valid plan step (current plan steps: {known}). Use the plan field in the tool schema, or update the plan with submit_plan first."
        ),
    }
}

pub(super) fn plan_ack_text(plan: &AgentPlan, lang: Lang) -> String {
    let ids = plan
        .steps
        .iter()
        .filter(|step| !step.superseded)
        .map(|step| step.id.as_str())
        .collect::<Vec<_>>();
    let count = ids.len();
    let ids = ids.join(", ");
    let mut ack = match lang {
        Lang::Zh => format!(
            "计划已登记（rev {}，{} 步）：{ids}。现在按步骤执行：每个工具调用都必须带 \"step\": \"<步骤 id>\"。",
            plan.revision,
            count
        ),
        Lang::En => format!(
            "Plan recorded (rev {}, {} steps): {ids}. Execute per step from now on: every tool call must include \"step\": \"<step id>\".",
            plan.revision,
            count
        ),
    };
    ack.push_str(match lang {
        Lang::Zh => "遇到已归组且各项需要独立取证的探查，直接分派子代理。几个轻量查询或有先后依赖的检查由主代理直接执行。计划登记和调度细节无需写进正文。",
        Lang::En => " Delegate already-grouped investigations when each needs independent evidence. Run quick or dependent checks directly. Keep plan registration and routing details out of user-facing prose.",
    });
    ack
}

pub(super) fn describe_step(tool: &str, args: &Value) -> String {
    args.get("command")
        .and_then(Value::as_str)
        .or_else(|| args.get("path").and_then(Value::as_str))
        .map(|value| value.chars().take(80).collect::<String>())
        .unwrap_or_else(|| tool.to_string())
}

pub(super) fn last_step_hint(handle: &AgentHandle, lang: Lang) -> String {
    handle
        .snapshot()
        .steps
        .iter()
        .rev()
        .find(|step| !step.command.is_empty())
        .map(|step| {
            let command = step.command.chars().take(80).collect::<String>();
            match lang {
                Lang::Zh => format!("（停在「{command}」）"),
                Lang::En => format!(" (stopped at \"{command}\")"),
            }
        })
        .unwrap_or_default()
}
#[cfg(test)]
mod mcp_step_field_tests {
    use super::{mcp_call_arguments, plan_step_field};
    use serde_json::json;

    fn binding(tool: &str, props: serde_json::Value) -> crate::mcp::McpBinding {
        crate::mcp::McpBinding {
            exposed_name: format!("mcp__s__{tool}"),
            server_id: "server".into(),
            server_name: "server".into(),
            tool: tool.into(),
            description: String::new(),
            input_schema: json!({ "type": "object", "properties": props }),
            read_only: false,
            config: crate::mcp::McpServerConfig::default(),
        }
    }

    #[test]
    fn plan_field_moves_aside_when_the_tool_declares_step() {
        let plain = binding("inspect", json!({ "path": { "type": "string" } }));
        assert_eq!(
            plan_step_field(&plain.exposed_name, std::slice::from_ref(&plain)),
            crate::mcp::PLAN_STEP_FIELD
        );

        let custom = binding("run_pipeline", json!({ "step": { "type": "integer" } }));
        assert_eq!(
            plan_step_field(&custom.exposed_name, std::slice::from_ref(&custom)),
            crate::mcp::PLAN_STEP_FIELD_COLLISION
        );
    }

    #[test]
    fn business_step_argument_survives_while_platform_field_is_removed() {
        let args = json!({ "step": 3, "bls_plan_step": "s1", "pipeline": "deploy" });
        let custom = mcp_call_arguments(&args, crate::mcp::PLAN_STEP_FIELD_COLLISION);
        assert_eq!(custom, json!({ "step": 3, "pipeline": "deploy" }));

        // 没有同名业务参数：平台的 `step` 照旧摘掉，不发给服务端。
        let plain = mcp_call_arguments(&args, crate::mcp::PLAN_STEP_FIELD);
        assert_eq!(plain, json!({ "pipeline": "deploy" }));
    }
}
