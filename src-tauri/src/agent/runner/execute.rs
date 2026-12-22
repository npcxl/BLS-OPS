//! 工具调用的执行与结果入账：资源锁、变更采集、命令运行、计划推进与结果回灌。
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_call(
    raw: &PendingCall,
    args: &Value,
    index: u32,
    handle: &AgentHandle,
    input: &AgentInput,
    io: &dyn AgentIo,
    lang: Lang,
    db: Option<&crate::db::AppDb>,
    started: Instant,
    round: u32,
    plan_step_id: &Option<String>,
    planned: &PlannedTool,
    git_call: Option<(&crate::git_access::Grant, crate::git_access::Operation)>,
    risk: ToolRisk,
    display_command: &str,
    op_signature: &str,
    call_id: &str,
    change_id: &Option<String>,
    prior_plan_state: &Option<String>,
    auto_allowed: bool,
    tool_messages: &mut Vec<Value>,
    deferred: &mut investigation::PendingDispatch<'_>,
    op_attempts: &mut HashMap<String, u32>,
    round_mutated: &mut bool,
    total_bytes: &mut usize,
    completed_ops: &mut HashMap<String, (bool, String)>,
    uncertain_ops: &mut HashMap<String, u32>,
    read_ok_round: &mut u32,
) -> Result<(), StopReason> {
    // 到这一步才真的会执行：记一次尝试；成功 / 失败结果在下面回填。
    if risk != ToolRisk::Read {
        *round_mutated = true;
        *op_attempts.entry(op_signature.to_string()).or_insert(0) += 1;
    }

    /*
     * 写锁：能确定目标的文件写只锁该资源；影响无法判定的命令锁整台服务器。
     * 锁覆盖后面的备份、写入与结果记录，离开本轮作用域时自动释放。
     * 等待超时说明另一个任务正占着目标：明确告诉用户，不静默排队。
     */
    let _write_lock = if risk != ToolRisk::Read {
        let server_id = input.server_id.as_deref().unwrap_or(&input.server);
        let resource = super::super::operation_trace::lock_key_of(
            &planned.call.name,
            planned.path.as_deref(),
            &planned.display,
        );
        match super::super::locks::ResourceLocks::shared()
            .acquire(
                server_id,
                resource.as_deref(),
                &input.task_id,
                Duration::from_secs(120),
            )
            .await
        {
            Ok(guard) => Some(guard),
            Err(error) => {
                let reason = error.to_string();
                fail_step_denied(io, handle, index, &reason, "lock-timeout");
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return Ok(());
            }
        }
    } else {
        None
    };

    /*
     * 普通 shell 的写操作：拿不到明确目标与前后快照。
     *
     * 这里**不猜**改了哪个文件（`sed -i` / `tee` / 脚本里的重定向都可能
     * 改一堆文件），只登记一条"未采集差异"，让面板如实显示。
     */
    /*
     * 命令里能解析出**确定的写目标**时，直接生成真实 Diff：
     * 执行前读一份、执行后回读一份，面板就能看到 `sed -i` / `>` 到底
     * 改了哪几行；解析不出来才退回"未采集"占位。
     */
    let mut shell_before: Vec<(String, FileSnapshot)> = Vec::new();
    if planned.call.name == "run_shell" && risk != ToolRisk::Read {
        let base_cwd = handle.snapshot().cwd;
        shell_before = shell_baseline(io, input, &planned, &base_cwd).await;
        /*
         * 只有**可能改文件**的命令才留"未采集"占位：`nl … | sed -n`、
         * `curl -D -` 这类只是要看配置/响应头，风险等级虽被保守地判成
         * write（有 `$()` 或未知命令），但并没有写任何文件 —— 全记下来
         * 会让变更面板变成一屏"未采集差异"。
         */
        if shell_before.is_empty() && super::super::tools::shell_may_write(&planned.display) {
            record_uncollected(io, input, &planned, index, call_id);
        }
    }

    /*
     * 同一服务器、同一资源的写操作在**执行层**串行。
     *
     * 第二条任务不弹确认、也不失败：它显示"等待该服务上的操作完成"，
     * 拿到锁后继续。等待期间收到停止请求会立刻放弃这一步。
     */
    let _resource_guard = if risk == ToolRisk::Read {
        None
    } else {
        let key = resource_key(input, &planned);
        let waiting_summary = ui(
            lang,
            "等待该服务上的操作完成",
            "Waiting for the operation on this service to finish",
        );
        handle.patch_step(index, |step| {
            step.summary = Some(waiting_summary);
        });
        if let Some(step) = handle.step(index) {
            io.emit(AgentEvent::from_step(&input.task_id, "tool_started", &step));
        }
        tokio::select! {
            guard = acquire_resource(key) => {
                handle.patch_step(index, |step| {
                    step.summary = planned.summary.clone();
                });
                Some(guard)
            }
            _ = handle.cancel().cancelled() => {
                let reason = ui(
                    lang,
                    "等待该服务上的操作完成时被取消，这一步没有执行。",
                    "Cancelled while waiting for the operation on this service; this step did not run.",
                );
                skip_step(io, handle, &input.task_id, index, &reason, "cancelled");
                tool_messages.push(tool_error_message(
                    &raw.id,
                    raw.native,
                    &raw.name,
                    &reason,
                ));
                return Ok(());
            }
        }
    };

    let mut active_session = handle.session_id();
    if !io.connected(&active_session).await {
        handle.update(|snapshot| {
            snapshot.runtime_phase = Some("ssh_reconnecting".to_string());
        });
        let mut reconnect_event = AgentEvent::new(&input.task_id, "context_usage");
        reconnect_event.runtime_phase = Some("ssh_reconnecting".to_string());
        io.emit(reconnect_event);
        if let Some(rebound) = io
            .wait_for_reconnect(handle, Duration::from_secs(25))
            .await
        {
            active_session = rebound;
            handle.update(|snapshot| {
                snapshot.runtime_phase = Some("executing".to_string());
            });
            let mut resumed_event = AgentEvent::new(&input.task_id, "context_usage");
            resumed_event.runtime_phase = Some("executing".to_string());
            io.emit(resumed_event);
        } else {
            /*
             * 连接中断 ≠ 命令失败：断开时这条命令可能已经发出去了。
             * 不伪装成"执行失败"，也不假装确定，直接说明结果未知。
             */
            let reason = ui(
                lang,
                "连接已中断：无法确认这一步是否已经在服务器上执行。重新连接后先核对目标文件 / 服务状态，再决定是否重试。",
                "The connection was lost: it is unknown whether this step already ran on the server. Reconnect, verify the target file or service, then decide whether to retry.",
            );
            fail_step(io, handle, index, &reason);
            return Err(StopReason::Failed(reason));
        }
    }
    // 每条命令执行前再核对一次服务器绑定（切服后绝不误发）。
    if let Err(reason) = io.verify_server(&active_session, &input.server) {
        fail_step(io, handle, index, &reason);
        return Err(StopReason::Failed(reason));
    }

    if input.child_run && handle.is_cancelled() {
        let reason = ui(
            lang,
            "任务已停止，这一步未执行。",
            "Stopped before this operation was sent.",
        );
        skip_step(io, handle, &input.task_id, index, &reason, "cancelled");
        return Err(StopReason::Cancelled(reason));
    }
    let remaining = Duration::from_secs(MAX_TOTAL_SECONDS)
        .saturating_sub(started.elapsed())
        .max(Duration::from_secs(1));
    let cmd_timeout = input
        .command_timeout_seconds
        .map(|secs| Duration::from_secs(secs.clamp(30, 3600)))
        .unwrap_or(planned.timeout);
    let timeout = cmd_timeout.min(remaining);
    /*
     * 写操作在**发出之前**先落一条记录：进程崩溃 / 断线时，这条 intent
     * 是"到底发没发出去"的唯一依据。记录失败不影响执行（旁路）。
     */
    /*
     * 锁内最终复查：等待锁的这段时间里，预览依赖的文件可能又被别的
     * 会话改过。已确认的预览只对当时那一版有效，过期就不再写入。
     */
    if risk != ToolRisk::Read {
        if let Some(id) = change_id.as_deref() {
            let stale = match io.changes().record(id) {
                Some(record) => match (planned.path.as_deref(), record.before.clone()) {
                    (Some(path), Some(before)) => {
                        match io.read_snapshot(&active_session, path).await {
                            Ok(Some(current)) => {
                                before.exists != current.exists || before.sha != current.sha
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                },
                None => false,
            };
            if stale {
                let reason = ui(
                lang,
                "等待写入期间目标文件被修改，已停止这次写入（请重新发起修改）",
                "The target file changed while waiting to write; the write was stopped (start the change again)",
            );
                fail_step_denied(io, handle, index, &reason, "preview_stale");
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return Ok(());
            }
        }
    }

    let operation_trace = if risk != ToolRisk::Read {
        super::super::operation_trace::begin_write(
            db,
            &input.task_id,
            input.workspace_id.as_deref(),
            input.server_id.as_deref().unwrap_or(&input.server),
            &planned.call.name,
            &planned.display,
            planned.path.as_deref(),
            auto_allowed,
            input.permission_mode.as_wire(),
            crate::db::AppDb::now(),
        )
    } else {
        None
    };
    let began = Instant::now();

    /*
     * 边跑边回显：SSH 每读到一段就 emit 一次（`docker compose up` 跑三分钟
     * 时界面不会一直白着）。转发上限 256 KB —— 再多的部分由结束事件的
     * 完整输出兜底，不拿事件通道去搬几兆。
     */
    let output = if let Some((grant, op)) = git_call {
        match io.git(&active_session, &grant.id, &op, timeout).await {
            Ok(output) => Ok(output),
            Err(reason) => {
                super::super::operation_trace::finish_write(
                    db,
                    operation_trace,
                    false,
                    true,
                    None,
                    &reason,
                    crate::db::AppDb::now(),
                );
                fail_step_denied(io, handle, index, &reason, "permission");
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return Ok(());
            }
        }
    } else if let Some(mut binding) = planned.mcp.clone() {
        /*
         * 执行前复查（TOCTOU）：服务被停用 / 工具被取消启用 / 授权撤销 /
         * 只读声明变化后，本轮剩余调用立即禁止。
         *
         * 这里必须给模型回一条 tool 结果：原生 tool_calls 少一条
         * `role: tool` 会让下一轮请求直接 400，也会让子任务「静默失败」。
         */
        let declared_read = binding.effect() == crate::mcp::McpEffect::DeclaredReadOnly;
        let mut rejected: Option<(String, &'static str)> = None;
        match crate::mcp::revalidate_binding(input.db.as_deref(), &mut binding, input.child_run) {
            Ok(()) => {
                // 批准的是"只读"，执行时却变成了写入 / 未知：不能放行。
                if declared_read && binding.effect() != crate::mcp::McpEffect::DeclaredReadOnly {
                    rejected = Some((
                    ui(
                        lang,
                        "该 MCP 工具在确认后改变了只读声明：这次调用没有执行，请重新评估。",
                        "This MCP tool changed its read-only declaration after approval, so the call did not run; re-evaluate before retrying.",
                    ),
                    "permission",
                ));
                }
            }
            Err(reject) => {
                rejected = Some((
                    reject.reason_lang(lang, input.child_run),
                    reject.blocked_code(),
                ))
            }
        }
        if let Some((reason, blocked)) = rejected {
            fail_step_denied(io, handle, index, &reason, blocked);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return Ok(());
        }
        // MCP 没有 SSH 流式输出：一次调用结束后把结果交给现有步骤。
        match io.call_mcp(&binding, &planned.call.args).await {
            Ok(text) => Ok(ExecOutput {
                stdout: text,
                stderr: String::new(),
                exit_code: Some(0),
                truncated: false,
            }),
            Err(error) => Ok(ExecOutput {
                stdout: String::new(),
                stderr: match lang {
                    Lang::Zh => format!("MCP 调用失败：{error}"),
                    Lang::En => format!("MCP call failed: {error}"),
                },
                exit_code: Some(1),
                truncated: false,
            }),
        }
    } else {
        let (sink, mut chunks) = tokio::sync::mpsc::unbounded_channel::<ExecChunk>();
        let forward = {
            let emitter = io.sink();
            let task_id = input.task_id.clone();
            let step_cwd = handle.snapshot().cwd;
            tokio::spawn(async move {
                let mut decoder = Utf8StreamDecoder::new();
                // 实时回显也要脱敏：按行缓冲，密钥跨块也不会漏。
                let mut stdout_sanitizer = StreamSanitizer::new();
                let mut stderr_sanitizer = StreamSanitizer::new();
                let mut sent = 0usize;
                let mut last_stderr = false;
                let emit = |sent: usize, to_stderr: bool, piece: String| -> usize {
                    if piece.is_empty() || sent >= LIVE_OUTPUT_LIMIT {
                        return sent;
                    }
                    let mut take = piece.len().min(LIVE_OUTPUT_LIMIT - sent);
                    while take < piece.len() && !piece.is_char_boundary(take) {
                        take -= 1;
                    }
                    if take == 0 {
                        return sent;
                    }
                    let next = sent + take;
                    let mut event = AgentEvent::new(&task_id, "tool_output");
                    event.step_index = Some(index);
                    event.cwd = Some(step_cwd.clone());
                    // 字节切片按字符边界切过，`take` 处一定是合法边界。
                    let piece = piece[..take].to_string();
                    if to_stderr {
                        event.stderr = Some(piece);
                    } else {
                        event.stdout = Some(piece);
                    }
                    emitter(event);
                    next
                };
                while let Some(chunk) = chunks.recv().await {
                    let (to_stderr, bytes) = match chunk {
                        ExecChunk::Stdout(bytes) => (false, bytes),
                        ExecChunk::Stderr(bytes) => (true, bytes),
                    };
                    last_stderr = to_stderr;
                    let text = decoder.feed(&bytes);
                    if text.is_empty() || sent >= LIVE_OUTPUT_LIMIT {
                        continue;
                    }
                    let clean = if to_stderr {
                        stderr_sanitizer.push(&text)
                    } else {
                        stdout_sanitizer.push(&text)
                    };
                    sent = emit(sent, to_stderr, clean);
                }
                // 解码器残留按最后一条流归属；半行也要在流结束时吐出来。
                let tail = decoder.flush();
                if sent < LIVE_OUTPUT_LIMIT && !tail.is_empty() {
                    let clean = if last_stderr {
                        stderr_sanitizer.push(&tail)
                    } else {
                        stdout_sanitizer.push(&tail)
                    };
                    sent = emit(sent, last_stderr, clean);
                }
                if sent < LIVE_OUTPUT_LIMIT {
                    sent = emit(sent, false, stdout_sanitizer.finish());
                    sent = emit(sent, true, stderr_sanitizer.finish());
                }
            })
        };
        let output = deferred
            .alongside(
                tool_messages,
                io.exec(&active_session, &planned.command, timeout, sink),
            )
            .await;
        // `exec_stream` 拿走 sink，返回时它已被 drop → 转发任务自然结束。
        let _ = forward.await;
        output
    };
    let elapsed_ms = began.elapsed().as_millis() as u64;

    let (ok, stdout, stderr, exit_code, cwd, truncated, backup) = match output {
        Ok(output) => {
            let marked = strip_markers(&output.stdout);
            let cwd = marked.cwd.clone().unwrap_or_else(|| handle.snapshot().cwd);
            if marked.cwd.is_some() {
                handle.set_cwd(&cwd);
            }
            let mut stderr = output.stderr.clone();
            if marked.pwd_failed {
                stderr.push_str(match lang {
                Lang::Zh => "\n目标目录不存在或不可进入，命令未执行（先用 list_dir 确认路径）",
                Lang::En => "\nThe working directory does not exist or cannot be entered; the command did not run (confirm the path with list_dir first).",
            });
            }
            if marked.backup_failed {
                stderr.push_str(match lang {
                Lang::Zh => "\n备份失败，已取消写入（没有改动原文件）",
                Lang::En => "\nBackup failed; the write was cancelled (the original file was not changed).",
            });
            }
            /*
             * 归档失败不能只看退出码里的一个特征串：
             * * 管道会吞掉 `unzip` 的退出码 —— 由 `wrap_with_cwd` 的
             *   `pipefail` 把失败传回来（缺包 / 坏包 / 非零退出）；
             * * `Usage: unzip` 是参数错误的一种表现，仍然保留这层兜底；
             * * `unzip -p` 以 0 退出却没有任何输出，同样不是"读到了"。
             */
            let archive_usage = planned.display.contains("unzip")
                && (marked.stdout.contains("Usage: unzip") || stderr.contains("Usage: unzip"));
            if archive_usage {
                stderr.push_str(match lang {
                    Lang::Zh => "\n未能打开归档，请检查归档路径和参数。",
                    Lang::En => "\nThe archive could not be opened; check its path and flags.",
                });
            }
            let archive_empty = archive_read_is_empty(&planned.display, &marked.stdout);
            if archive_empty {
                stderr.push_str(match lang {
                Lang::Zh => "\n没有从归档里读到内容（可能条目不存在或归档损坏）。",
                Lang::En => "\nNothing was read from the archive (the entry may not exist, or the archive is corrupt).",
            });
            }
            // 退出码被管道吞掉时，stderr 仍然是缺包 / 坏包的证据。
            let archive_hint = archive_error_hint_lang(&planned.display, &stderr, lang);
            if let Some(reason) = archive_hint {
                stderr.push('\n');
                stderr.push_str(reason);
                stderr.push_str(match lang {
                    Lang::Zh => "，这一步没有完成。",
                    Lang::En => "; this step did not complete.",
                });
            }
            let ok = output.exit_code == Some(0)
                && !marked.pwd_failed
                && !marked.backup_failed
                && !archive_usage
                && !archive_empty
                && archive_hint.is_none();
            *total_bytes += marked.stdout.len() + stderr.len();
            (
                ok,
                marked.stdout,
                stderr,
                output.exit_code.map(|code| code as i32),
                cwd,
                output.truncated || *total_bytes > STEP_OUTPUT_LIMIT,
                marked.backup,
            )
        }
        Err(error) => (
            false,
            String::new(),
            error.to_string(),
            None,
            handle.snapshot().cwd,
            false,
            None,
        ),
    };

    // 进入步骤快照（会落历史、进导出）前统一脱敏：密钥值 + 私钥块。
    let (stored_stdout, _) = sanitize(&stdout);
    let (stored_stderr, _) = sanitize(&stderr);
    let unconfirmed =
        matches!(planned.call.name.as_str(), "run_shell" | "git_repository") && exit_code.is_none();
    handle.patch_step(index, |step| {
        step.state = if ok { "success" } else { "failed" }.to_string();
        // 工具真的跑过：成功 / 失败由 state 与退出码说明，类别不再是内部纠错。
        step.category = Some(StepCategory::Executed);
        step.stdout = stored_stdout.clone();
        step.stderr = stored_stderr.clone();
        step.exit_code = exit_code;
        step.stale = unconfirmed;
        step.cwd = cwd.clone();
        step.truncated = truncated;
        if backup.is_some() {
            step.backup_path = backup.clone();
        }
        step.elapsed_ms = elapsed_ms;
    });
    /*
     * 结果是否"确定"：
     * * 只读成功 → 记下轮次，供"不确定的写"判断是否已经核对过；
     * * 写操作没有退出码（连接中断 / 超时）→ 记成不确定，禁止自动重放；
     * * 明确的退出码 → 无论成功失败，结果都已知，不再是"不确定"。
     */
    if risk == ToolRisk::Read {
        if ok {
            *read_ok_round = round;
        }
    } else if exit_code.is_none() {
        uncertain_ops.insert(op_signature.to_string(), round);
    } else {
        uncertain_ops.remove(op_signature);
    }
    // 操作记录：有退出码 = 执行结果已知（成功/失败）；没有 = 待核实。
    let backup_ref = handle.step(index).and_then(|step| step.backup_path);
    let evidence_line = if ok {
        first_line(&stored_stdout, 160)
    } else {
        first_line(&stored_stderr, 160)
    };
    super::super::operation_trace::finish_write(
        db,
        operation_trace,
        ok,
        exit_code.is_some(),
        backup_ref.as_deref(),
        &evidence_line,
        crate::db::AppDb::now(),
    );
    // 计划步骤的状态只认这条真实结果：成功 / 失败，证据取真实输出首行。
    let plan_evidence = if ok {
        first_line(&stored_stdout, 120)
    } else {
        first_line(&stored_stderr, 120)
    };
    /*
     * 计划步骤按**真实执行 + 验证证据**推进（见 `AgentPlan::next_step_state`）：
     * 探测成功不能完成写入步骤；写入成功停在 `verifying`，等这一步要求
     * 的只读核对真的跑过一次才算完成。
     */
    let next_state = if unconfirmed {
        Some("verifying")
    } else {
        let snapshot = handle.snapshot();
        plan_step_id.as_deref().and_then(|id| {
            snapshot
                .plan
                .map(|mut current| {
                    if let (Some(previous), Some(step)) = (
                        prior_plan_state.as_deref(),
                        current
                            .steps
                            .iter_mut()
                            .find(|step| step.id == id && !step.superseded),
                    ) {
                        step.state = previous.to_string();
                    }
                    current.next_step_state(id, ok, risk == ToolRisk::Read)
                })
                .flatten()
        })
    };
    if let Some(state) = next_state {
        sync_plan_step(
            io,
            handle,
            &input.task_id,
            index,
            state,
            Some(&plan_evidence),
        );
    }
    if ok
        && risk == ToolRisk::Read
        && matches!(
            planned.call.name.as_str(),
            "run_shell" | "read_file" | "git_repository"
        )
    {
        if let (Some(probe), Some(action)) = (
            plan_step_id.as_deref(),
            args.get("verifies").and_then(Value::as_str).map(str::trim),
        ) {
            let snapshot = handle.snapshot();
            let checks_pending_action = snapshot.plan.as_ref().is_some_and(|plan| {
                plan.step(probe).is_some_and(|step| step.kind == "probe")
                    && plan
                        .step(action)
                        .is_some_and(|step| step.kind == "action" && step.state == "verifying")
            });
            let successful_write = snapshot
                .steps
                .iter()
                .rev()
                .find(|step| {
                    step.plan_step_id.as_deref() == Some(action)
                        && step.index < index
                        && matches!(step.risk.as_str(), "write" | "danger")
                        && step.category == Some(StepCategory::Executed)
                })
                .is_some_and(|step| {
                    step.state == "success"
                        && !step.stale
                        && if step.tool == "git_repository" {
                            snapshot
                                .steps
                                .iter()
                                .find(|s| s.index == index)
                                .is_some_and(|probe| evidence_matches(step, probe))
                        } else {
                            planned.call.name != "git_repository"
                                && matches!(step.tool.as_str(), "run_shell" | "write_file")
                        }
                });
            if checks_pending_action && successful_write {
                let evidence = if plan_evidence.trim().is_empty() {
                    display_command
                } else {
                    plan_evidence.as_str()
                };
                update_plan_step(io, handle, &input.task_id, action, "done", Some(evidence));
            }
        }
    }

    /*
     * 写入之后回读一次：**实际 Diff 只来自服务器上的回读结果**。
     *
     * 写入失败 / 回读失败 / 内容完全没变，三种情况分别落不同的状态，
     * 不能用"备份存在"或"命令退出码 0"代替证据。
     */
    if let Some(id) = change_id.clone() {
        let failure = (!ok)
            .then(|| first_line(&stderr, 200))
            .filter(|line| !line.is_empty());
        finish_change(
            io,
            input,
            &id,
            &planned,
            ok,
            failure.as_deref(),
            backup.as_deref(),
        )
        .await;
    }

    // shell 写目标：回读执行后的内容，与执行前的快照生成真实 Diff。
    if !shell_before.is_empty() {
        let failure = (!ok)
            .then(|| first_line(&stderr, 200))
            .filter(|line| !line.is_empty());
        record_shell_changes(
            io,
            input,
            &planned,
            index,
            call_id,
            shell_before,
            ok,
            failure.as_deref(),
        )
        .await;
    }

    // 实时片段已在命令运行期间由转发任务发出（见上面的 `forward`）。
    if truncated {
        let mut event = AgentEvent::new(&input.task_id, "tool_output");
        event.step_index = Some(index);
        event.cwd = Some(cwd.clone());
        event.stderr = Some(match lang {
            Lang::Zh => "\n…（输出过长，已截断）\n".to_string(),
            Lang::En => "\n… (output too long; truncated)\n".to_string(),
        });
        io.emit(event);
    }
    if let Some(step) = handle.step(index) {
        io.emit(AgentEvent::from_step(
            &input.task_id,
            "tool_finished",
            &step,
        ));
    }

    let clean = if ok {
        [stdout.trim_end(), stderr.trim_end()]
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        format!(
            "{}\n(exit {})",
            stderr.trim_end(),
            exit_code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "signal".to_string())
        )
    };
    let (clean, _) = sanitize(&clean);
    let (body, cut) = tail_truncate(&clean, MODEL_OUTPUT_LIMIT);
    let mut result = format!(
        "<tool_result tool=\"{}\" ok=\"{}\" exit=\"{}\" cwd=\"{}\"{}{}>\n{}\n</tool_result>",
        planned.call.name,
        ok,
        exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "signal".to_string()),
        cwd,
        if truncated { " truncated=\"true\"" } else { "" },
        if cut { " cut=\"tail\"" } else { "" },
        if body.trim().is_empty() {
            "(无输出)".to_string()
        } else {
            body
        }
    );
    if let Some(path) = &planned.path {
        result.push_str(&format!("\n（涉及文件：{path}）"));
    }
    if let Some(backup) = &backup {
        result.push_str(&format!("\n（原文件已备份到：{backup}）"));
    }
    if risk != ToolRisk::Read {
        completed_ops.insert(op_signature.to_string(), (ok, result.clone()));
    }
    tool_messages.push(if raw.native {
        // 标准 function calling：结果必须以 `role: tool` + 原 call id 回灌。
        json!({ "role": "tool", "tool_call_id": raw.id, "content": result })
    } else {
        json!({ "role": "user", "content": result })
    });

    Ok(())
}
