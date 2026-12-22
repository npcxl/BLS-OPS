//! 写操作与危险操作的确认流程：挂起、等待用户表态、变更版本核对与重新确认。
use super::*;

pub(super) enum ApprovalOutcome {
    Proceed {
        call_id: String,
        change_id: Option<String>,
    },
    Skip,
    Stop(StopReason),
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_approval(
    raw: &PendingCall,
    args: &Value,
    index: u32,
    handle: &AgentHandle,
    input: &AgentInput,
    io: &dyn AgentIo,
    lang: Lang,
    planned: &PlannedTool,
    risk: ToolRisk,
    display_command: &str,
    script: &Option<String>,
    op_signature: &str,
    call_id: &str,
    initial_change_id: Option<String>,
    decided_ops: &mut HashMap<String, bool>,
    tool_messages: &mut Vec<Value>,
) -> ApprovalOutcome {
    let mut call_id = call_id.to_string();
    let mut change_id = initial_change_id;
    /*
     * 一轮确认 = 登记挂起 → 等用户表态 → 核对文件版本。
     *
     * 版本对不上时**不放行**：作废旧预览、按当前内容生成新预览，
     * 再用新的 callId 重新等确认（旧确认不能用于新版本）。
     * 最多重来两次，避免文件被持续改动时无限循环。
     */
    let mut attempt: u32 = 0;
    loop {
        /*
         * 快照里也留一份"正在等确认"：刷新 / 重进 / 关掉 WebView 再打开
         * 时，界面能凭它把确认条画回来并继续 `agent_approve`。只发事件是
         * 不够的 —— 事件是过去的，重进时收不到。
         */
        let step_cwd = handle.snapshot().cwd;
        // 截止时刻在挂起前定死：事件、快照、等待超时用的是同一个值，
        // 界面倒计时与后端实际放弃的时刻才不会各说各话。0 = 不超时。
        let effective_approval_secs = match input.approval_timeout_seconds {
            Some(0) => 0,
            Some(secs) => secs.clamp(60, 24 * 3600),
            None => APPROVAL_SECONDS,
        };
        let deadline = if effective_approval_secs == 0 {
            0
        } else {
            crate::db::AppDb::now() + (effective_approval_secs as i64) * 1000
        };
        // Register before emitting. An earlier accepted steer invalidates
        // this proposal before it can be offered, never after.
        let receiver = handle.wait_approval(&call_id);
        if handle.has_steers() {
            handle.forget_approval(&call_id);
            let reason = "用户补充了新要求，这一步已撤回；\
                按新要求重新评估后再决定要不要做。"
                .to_string();
            skip_step(io, handle, &input.task_id, index, &reason, "withdrawn");
            if let Some(id) = &change_id {
                io.changes().update(id, |record| {
                    record.status = "withdrawn".to_string();
                    // 保留预览：撤回也要能看到当时准备改什么（但绝不执行）。
                    record.note = Some(ui(
                        lang,
                        "按新的要求撤回，这一步没有执行",
                        "Withdrawn per the new requirement; this step did not run",
                    ));
                });
                if let Some(summary) = io.changes().get(id) {
                    emit_change(io, &input.task_id, summary);
                }
            }
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            let mut event = AgentEvent::new(&input.task_id, "approval_withdrawn");
            event.call_id = Some(call_id.clone());
            event.step_index = Some(index);
            event.message = Some(ui(
                lang,
                "已收到新的要求，撤回了这条待确认操作。",
                "New requirement received; the pending operation was withdrawn.",
            ));
            io.emit(event);
            return ApprovalOutcome::Skip;
        }
        let pending_change = change_id.clone();
        handle.update(|snapshot| {
            // 快照里的状态也要是"在等确认"，否则重进会显示成"执行中"。
            snapshot.status = "waiting".to_string();
            snapshot.pending_approval = Some(PendingApproval {
                call_id: call_id.clone(),
                step_index: index,
                workspace_id: input.workspace_id.clone(),
                server_id: input.server_id.clone(),
                run_id: input.task_id.clone(),
                step_id: call_id.clone(),
                target: Some(format!(
                    "{}\u{1}{}",
                    planned.call.name,
                    planned.display.trim()
                )),
                params: serde_json::to_string(&planned.call.args).unwrap_or_default(),
                tool: planned.call.name.clone(),
                path: planned.path.clone(),
                risk: risk.as_str().to_string(),
                command: display_command.to_string(),
                script: script.clone(),
                summary: planned.summary.clone(),
                impact: planned.impact.clone(),
                backup_path: planned.backup_path.clone(),
                rollback: planned.rollback.clone(),
                change_id: pending_change,
                cwd: step_cwd,
                deadline,
            });
            snapshot.runtime_phase = Some("waiting".to_string());
        });
        let mut event = AgentEvent::new(&input.task_id, "approval_required");
        if let Some(step) = handle.step(index) {
            event = AgentEvent::from_step(&input.task_id, "approval_required", &step);
        }
        event.deadline = Some(deadline);
        io.emit(event);

        let decision = wait_approval(handle, &call_id, deadline, receiver).await;
        handle.update(|snapshot| {
            snapshot.pending_approval = None;
            if snapshot.status == "waiting" {
                snapshot.status = "running".to_string();
            }
        });
        match decision {
            Decision::Allow => {
                decided_ops.insert(op_signature.to_string(), true);
            }
            Decision::Deny => {
                // 记住"这个操作被拒绝过"：换写法也不再弹第二次。
                decided_ops.insert(op_signature.to_string(), false);
                let reason = ui(
                    lang,
                    "用户拒绝执行这条命令",
                    "The user rejected this command",
                );
                fail_step_denied(io, handle, index, &reason, "user_denied");
                // 计划里这一步是「未执行」，不是命令失败。
                let rejected = ui(lang, "用户拒绝执行", "Rejected by the user");
                sync_plan_step(
                    io,
                    handle,
                    &input.task_id,
                    index,
                    "skipped",
                    Some(&rejected),
                );
                if let Some(id) = &change_id {
                    io.changes().update(id, |record| {
                        record.status = "rejected".to_string();
                        record.note = Some(ui(
                            lang,
                            "用户拒绝执行：服务器上的文件没有改动",
                            "Rejected by the user; the server file was not changed",
                        ));
                    });
                    if let Some(summary) = io.changes().get(id) {
                        emit_change(io, &input.task_id, summary);
                    }
                }
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return ApprovalOutcome::Skip;
            }
            Decision::Cancelled => {
                // 用户主动停止：不是执行失败，也不是服务器故障。
                handle.patch_step(index, |step| {
                    step.category = Some(StepCategory::Denied);
                    step.blocked = Some("cancelled".to_string());
                });
                mark_step_aborted(
                    io,
                    handle,
                    index,
                    &ui(
                        lang,
                        "已取消（用户停止），命令没有执行",
                        "Cancelled by the user; the command did not run",
                    ),
                );
                return ApprovalOutcome::Stop(StopReason::Cancelled(match lang {
                    Lang::Zh => format!(
                        "已停止：等待确认时收到停止信号（停在「{}」）",
                        describe_step(&raw.name, args)
                    ),
                    Lang::En => format!(
                        "Stopped: a stop signal arrived while waiting for approval (stopped at \"{}\")",
                        describe_step(&raw.name, args)
                    ),
                }));
            }
            Decision::Timeout => {
                // 确认过期：命令没有执行，不是服务器失败。
                handle.patch_step(index, |step| {
                    step.category = Some(StepCategory::Denied);
                    step.blocked = Some("expired".to_string());
                });
                mark_step_aborted(
                    io,
                    handle,
                    index,
                    &ui(
                        lang,
                        "确认已过期，命令没有执行",
                        "The approval expired; the command did not run",
                    ),
                );
                return ApprovalOutcome::Stop(StopReason::Failed(match lang {
                    Lang::Zh => format!(
                        "确认已过期（等待超过 {} 分钟），已停止（停在「{}」）",
                        (effective_approval_secs / 60).max(1),
                        describe_step(&raw.name, args)
                    ),
                    Lang::En => format!(
                        "The approval expired after {} minutes; stopped (at \"{}\")",
                        (effective_approval_secs / 60).max(1),
                        describe_step(&raw.name, args)
                    ),
                }));
            }
        }

        /*
         * 允许之后**再核对一次文件版本**：确认卡上的 Diff 是发起确认
         * 时读到的，中间可能被别的会话 / 用户改过。
         */
        if let Some(id) = change_id.clone() {
            if attempt >= 2 {
                let reason = ui(
                    lang,
                    "文件在确认期间被反复修改，已停止这次写入",
                    "The file kept changing during approval, so the write was stopped",
                );
                fail_step_denied(io, handle, index, &reason, "preview_stale");
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return ApprovalOutcome::Skip;
            }
            match verify_preview(io, input, &planned, &id, attempt).await {
                PreviewCheck::Verified => {}
                PreviewCheck::Regenerated {
                    change_id: new_id,
                    call_id: new_call,
                } => {
                    change_id = Some(new_id.clone());
                    call_id = new_call;
                    attempt += 1;
                    handle.patch_step(index, |step| {
                        step.change_id = Some(new_id);
                        step.state = "waiting".to_string();
                    });
                    continue;
                }
                PreviewCheck::Failed(reason) => {
                    fail_step(io, handle, index, &reason);
                    tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                    return ApprovalOutcome::Skip;
                }
            }
        }
        break;
    }
    handle.patch_step(index, |step| step.state = "running".to_string());
    sync_plan_step(io, handle, &input.task_id, index, "running", None);
    if let Some(step) = handle.step(index) {
        io.emit(AgentEvent::from_step(&input.task_id, "tool_started", &step));
    }

    ApprovalOutcome::Proceed { call_id, change_id }
}
