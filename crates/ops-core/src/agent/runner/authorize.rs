//! 工具调用的风险识别、权限裁决、重复操作拦截与变更预览准备。
use super::*;

pub(super) struct PreparedToolCall<'g> {
    pub planned: PlannedTool,
    pub git_call: Option<(&'g crate::git_access::Grant, crate::git_access::Operation)>,
    pub risk: ToolRisk,
    pub display_command: String,
    pub script: Option<String>,
    pub op_signature: String,
    pub call_id: String,
    pub change_id: Option<String>,
    pub prior_plan_state: Option<String>,
    pub needs_approval: bool,
}

pub(super) enum AuthOutcome<'g> {
    Skip,
    Stop(StopReason),
    Ready(PreparedToolCall<'g>),
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn authorize_call<'g>(
    raw: &PendingCall,
    args: &Value,
    index: u32,
    call_id: &str,
    plan_step_id: &Option<String>,
    handle: &AgentHandle,
    input: &AgentInput,
    io: &dyn AgentIo,
    lang: Lang,
    visible_text: &str,
    backup_policy: &BackupPolicy,
    git_grants: &'g [crate::git_access::Grant],
    query_only: bool,
    decided_ops: &HashMap<String, bool>,
    asked_unknown: &mut HashSet<String>,
    unknown_bounces: &mut usize,
    uncertain_ops: &mut HashMap<String, u32>,
    completed_ops: &HashMap<String, (bool, String)>,
    op_attempts: &HashMap<String, u32>,
    read_ok_round: u32,
    last_archive: &mut Option<ArchiveOperation>,
    noted_groups: &mut HashSet<String>,
    stages: &mut stages::Stages,
    deferred: &mut investigation::PendingDispatch<'_>,
    tool_messages: &mut Vec<Value>,
) -> AuthOutcome<'g> {
    // sudo 默认禁用：连命令都不构造，直接告诉模型与用户。
    let sudo = args
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(has_sudo);
    if sudo && !input.allow_sudo {
        let reason =
            "sudo 不可用：当前是只读模式，或未开启「允许提权」。请给出不需要 root 的方案。"
                .to_string();
        fail_step_denied(io, handle, index, &reason, "sudo");
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return AuthOutcome::Skip;
    }

    /*
     * MCP 工具走自己的执行分支：只移除平台添加的计划字段，保留服务自身的参数。
     *
     * **风险按调用前的实时声明重算**，不沿用启动时的 `read_only`：
     * 服务停用 / 工具停用 / 授权撤销 / 只读声明被改掉后，这一步必须
     * 重新走确认或直接拦下，不能靠旧绑定"已经是只读"放行。
     */
    let mut mcp_binding = input
        .mcp_tools
        .iter()
        .find(|item| item.exposed_name == raw.name)
        .cloned();
    if let Some(binding) = mcp_binding.as_mut() {
        if let Err(reject) =
            crate::mcp::revalidate_binding(input.db.as_deref(), binding, input.child_run)
        {
            let reason = reject.reason_lang(lang, input.child_run);
            let blocked = reject.blocked_code();
            // 先把这次调用的目标写进步骤：子任务回传写需求 / 展开审计时要看得到。
            handle.patch_step(index, |step| {
                step.risk = "write".into();
                step.command = format!("mcp://{}/{}", binding.server_id, binding.tool);
                step.summary = Some(binding.description.chars().take(120).collect());
                step.server = Some(binding.server_name.clone());
            });
            fail_step_denied(io, handle, index, &reason, blocked);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return AuthOutcome::Skip;
        }
    }
    let mut planned = if let Some(binding) = mcp_binding {
        let step_field = plan_step_field(&binding.exposed_name, &input.mcp_tools);
        let call_args = mcp_call_arguments(args, step_field);
        let args_json = serde_json::to_string(&call_args).unwrap_or_default();
        let args_text: String = args_json.chars().take(300).collect();
        let effect = binding.effect();
        let risk = match effect {
            crate::mcp::McpEffect::DeclaredReadOnly => ToolRisk::Read,
            // 写入 / 影响未知都按写处理：只读模式直接拦，其他模式走确认。
            crate::mcp::McpEffect::Write | crate::mcp::McpEffect::Unknown => ToolRisk::Write,
        };
        let basis = match effect {
        crate::mcp::McpEffect::DeclaredReadOnly => Some(match lang {
            Lang::Zh => "只读依据：MCP 服务声明（Work 模式未独立验证）",
            Lang::En => {
                "Read-only basis: declared by the MCP service (not independently verified)"
            }
        }),
        crate::mcp::McpEffect::Write => Some(match lang {
            Lang::Zh => "MCP 服务声明该工具可能写入",
            Lang::En => "The MCP service declares that this tool may write",
        }),
        crate::mcp::McpEffect::Unknown => Some(match lang {
            Lang::Zh => "MCP 只读声明与工具名称 / 参数冲突，影响未知",
            Lang::En => {
                "The MCP read-only claim conflicts with the tool name/parameters; effect unknown"
            }
        }),
    };
        // MCP 写入的参数里带 `path` 时记下来：写后核对（cat / sha256sum）
        // 需要落到同一个文件上，不能因为目标是 MCP 就没有路径。
        let mcp_path = call_args
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string);
        PlannedTool {
            call: ToolCall {
                id: call_id.to_string(),
                name: binding.exposed_name.clone(),
                args: call_args,
                risk,
            },
            command: format!("mcp://{}/{}", binding.server_id, binding.tool),
            display: format!("MCP · {} · {}", binding.server_name, binding.tool),
            summary: Some(binding.description.chars().take(120).collect::<String>()),
            timeout: Duration::from_secs(120),
            path: mcp_path,
            impact: Some(match (lang, basis) {
                (Lang::Zh, Some(basis)) => format!(
                    "调用 MCP 服务「{}」的工具；参数：{args_text}。{basis}",
                    binding.server_name
                ),
                (Lang::En, Some(basis)) => format!(
                    "Calls an MCP tool on server \"{}\"; arguments: {args_text}. {basis}",
                    binding.server_name
                ),
                (Lang::Zh, None) => format!(
                    "调用 MCP 服务「{}」的工具；参数：{args_text}",
                    binding.server_name
                ),
                (Lang::En, None) => format!(
                    "Calls an MCP tool on server \"{}\"; arguments: {args_text}",
                    binding.server_name
                ),
            }),
            rollback: None,
            backup_path: None,
            // MCP 的影响来自第三方声明，不是平台解析出的命令。
            unknown: None,
            declared: None,
            write_content: None,
            mcp: Some(binding),
        }
    } else {
        let planned_result = plan_tool_for_locale(
            &raw.name,
            args,
            &handle.snapshot().cwd,
            crate::db::AppDb::now() as u64,
            &backup_policy,
            lang,
        )
        .or_else(|err| {
            // 完全访问模式下，不因为动态/通配删除路径无法预先备份而硬拦整个发布流程：
            // 回退到跳过删除前备份并继续执行（重要配置文件删除仍由严重操作规则把关）。
            if input.permission_mode.is_full() && backup_policy.before_delete {
                let relaxed = BackupPolicy {
                    before_delete: false,
                    ..*backup_policy
                };
                plan_tool_for_locale(
                    &raw.name,
                    args,
                    &handle.snapshot().cwd,
                    crate::db::AppDb::now() as u64,
                    &relaxed,
                    lang,
                )
            } else {
                Err(err)
            }
        });
        match planned_result {
            Ok(mut planned) => {
                planned.call.id = call_id.to_string();
                planned
            }
            Err(reason) => {
                // 工具参数不合法：模型自己修正，不属于服务器失败。
                bounce_step(io, handle, &input.task_id, index, &reason);
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return AuthOutcome::Skip;
            }
        }
    };

    // 写 / 危险：先挂起，用户点了才发命令。
    let git_call = if planned.call.name == "git_repository" && planned.mcp.is_none() {
        let authorized = crate::git_access::Operation::parse(&planned.call.args, lang)
            .ok()
            .and_then(|op| {
                git_grants
                    .iter()
                    .find(|g| op.authorized(g))
                    .map(|g| (g, op))
            });
        if authorized.is_none() {
            let reason = ui(lang, "当前服务器未授权此仓库或操作，请检查「设置 → Git 密钥」", "Repository or operation not authorized for this server. Check Settings → Git keys.");
            fail_step_denied(io, handle, index, &reason, "permission");
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return AuthOutcome::Skip;
        }
        authorized
    } else {
        None
    };
    let risk = planned.call.risk;
    /*
     * 事件里给的是**用户可读**的那条命令（`planned.display`）；真正的
     * 执行脚本（`cd` 包装、退出码回传、内部标记）单独放在 `script` 里，
     * 只在确认卡的"调试"区展开。
     *
     * `write_file` 的脚本是整段 base64：塞进事件会让一条步骤消息变成
     * 上百 KB，所以它没有 `script`，内容只走执行通道。
     */
    let display_command = planned.display.clone();
    let script = if planned.call.name == "run_shell" {
        Some(planned.command.clone())
    } else {
        None
    };
    /*
     * 操作标识与"已经表过态"：同一操作只问一次，换写法也不再问。
     * 拒绝过的直接拦下；允许过的直接放行。
     */
    let op_signature = operation_signature(&planned, &handle.snapshot().cwd);
    let decided = decided_ops.get(&op_signature).copied();
    let out_of_scope = query_only && risk != ToolRisk::Read;
    /*
     * 「完全权限」不再等于"跳过所有写入确认"：
     * 日常部署（上传 / mkdir / 解压 / 明确目标配置修改）直接执行；
     * 大范围删除、磁盘写入、SSH / 防火墙改动、关机重启等。
     */
    /*
     * 归档操作换了目标 / 覆盖策略：确认卡要说清和上一版差在哪，
     * 不能只重复一句「解压归档」。
     */
    let archive_now = parse_archive_operation(&planned.display, &handle.snapshot().cwd);
    if let (Some(previous), Some(current)) = (last_archive.as_ref(), &archive_now) {
        if previous.archive == current.archive
            && (previous.target != current.target
                || previous.overwrite != current.overwrite
                || previous.listing != current.listing)
        {
            let mut changes: Vec<String> = Vec::new();
            if previous.target != current.target {
                let previous_target = previous.target.as_deref().unwrap_or(match lang {
                    Lang::Zh => "当前目录",
                    Lang::En => "the current directory",
                });
                let current_target = current.target.as_deref().unwrap_or(match lang {
                    Lang::Zh => "当前目录",
                    Lang::En => "the current directory",
                });
                changes.push(match lang {
                    Lang::Zh => {
                        format!("目标目录从 {previous_target} 改为 {current_target}")
                    }
                    Lang::En => {
                        format!("target changed from {previous_target} to {current_target}")
                    }
                });
            }
            if previous.overwrite != current.overwrite {
                changes.push(match lang {
                    Lang::Zh => format!(
                        "覆盖策略从 {} 改为 {}",
                        previous.overwrite.label_lang(lang),
                        current.overwrite.label_lang(lang)
                    ),
                    Lang::En => format!(
                        "overwrite policy changed from {} to {}",
                        previous.overwrite.label_lang(lang),
                        current.overwrite.label_lang(lang)
                    ),
                });
            }
            if previous.listing != current.listing {
                changes.push(match (lang, current.listing) {
                    (Lang::Zh, true) => "从解压改为只查看归档内容".to_string(),
                    (Lang::Zh, false) => "从查看归档改为真正解压".to_string(),
                    (Lang::En, true) => "changed from extracting to listing only".to_string(),
                    (Lang::En, false) => "changed from listing to actually extracting".to_string(),
                });
            }
            let separator = match lang {
                Lang::Zh => "；",
                Lang::En => "; ",
            };
            let before = planned.impact.take().unwrap_or_default();
            planned.impact = Some(if before.is_empty() {
                changes.join(separator)
            } else {
                match lang {
                    Lang::Zh => {
                        format!("{before}；与上次相比：{}", changes.join(separator))
                    }
                    Lang::En => format!(
                        "{before}; compared with the previous attempt: {}",
                        changes.join(separator)
                    ),
                }
            });
        }
    }
    if archive_now.is_some() {
        *last_archive = archive_now;
    }

    let step_cwd_for_policy = handle.snapshot().cwd;
    let protected_hit = if risk != ToolRisk::Read {
        matched_protected_path(&input.protected_paths, &planned, &step_cwd_for_policy)
    } else {
        None
    };
    let severe = severe_operation_reason_lang(&planned, lang).or_else(|| {
        protected_hit.as_ref().map(|path| match lang {
            Lang::Zh => format!("命中受保护路径 {path}"),
            Lang::En => format!("targets protected path {path}"),
        })
    });
    /*
     * 只读模式不是"每次都确认"，而是**直接拒绝**写 / 危险操作：
     * 不产生审批，也不下发命令；模型拿到原因后应改用只读方案。
     */
    let decision = permission_decision(input.permission_mode, &planned, input.auto_approve_writes);
    let read_only_blocked = decision == PermissionDecision::Block;
    let needs_approval = (decision == PermissionDecision::Confirm
        || (protected_hit.is_some() && !read_only_blocked))
        && decided != Some(true);
    if risk != ToolRisk::Read || needs_approval || read_only_blocked || severe.is_some() {
        deferred.finish(tool_messages).await;
        if handle.is_cancelled() {
            return AuthOutcome::Stop(StopReason::Cancelled(ui(lang, "已停止", "Stopped")));
        }
    }
    if let Some(reason) = &severe {
        planned.impact = Some(match planned.impact.take() {
            Some(impact) if !impact.is_empty() => match lang {
                Lang::Zh => format!("{impact}；需要二次确认：{reason}"),
                Lang::En => format!("{impact}; extra confirmation required: {reason}"),
            },
            _ => match lang {
                Lang::Zh => format!("需要二次确认：{reason}"),
                Lang::En => format!("Extra confirmation required: {reason}"),
            },
        });
    }
    /*
     * AI 自述"这一步只读"，但平台解析出写操作：**先把冲突回给模型**。
     *
     * 权限判定不变（写操作照旧要确认），只是不让用户在确认卡上看到
     * "AI 说是查询、平台说是删除"的矛盾，也让模型自己修正判断。
     */
    if let Some(declaration) = planned.declared.as_ref() {
        if declaration.claims_read()
            && risk != ToolRisk::Read
            && needs_approval
            && !out_of_scope
            && !read_only_blocked
            && *unknown_bounces < 3
            && asked_unknown.insert(format!("intent:{op_signature}"))
        {
            *unknown_bounces += 1;
            let summary = planned.summary.clone().unwrap_or_default();
            let zh = format!(
                "你声明这一步是只读（intent=read），但命令里有写操作：{summary}。\
             请改用纯只读命令（例如 docker ps / sha256sum / stat），\
             或把 intent 改成 change 再提交。"
            );
            let en = format!(
            "You declared this step as read-only (intent=read), but the command contains a write: {summary}. \
             Use a purely read-only command (e.g. docker ps / sha256sum / stat), or submit with intent=change."
        );
            let reason = ui(lang, &zh, &en);
            handle.patch_step(index, |step| {
                step.risk = risk.as_str().to_string();
                step.command = display_command.clone();
                step.summary = planned.summary.clone();
                step.impact = planned.impact.clone();
            });
            // 内部纠错：命令没有执行，用户不需要看到红色失败卡。
            bounce_step(io, handle, &input.task_id, index, &reason);
            tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
            return AuthOutcome::Skip;
        }
    }

    /*
     * 看不懂的命令：**先让模型自己改**。
     *
     * 平台解析不了这条命令时直接弹确认，等于把"猜"的锅甩给用户。先把
     * 具体片段和原因回给模型，让它拆成多条可核对的命令 / 换成明确的
     * 工具；同一条签名第二次出现说明它确实改不了，才按正常审批交给
     * 用户决定（不反复问同一个问题）。
     */
    if let Some(fragment) = planned
        .unknown
        .as_deref()
        .filter(|_| input.child_run && risk == ToolRisk::Write)
    {
        // 未知片段留给子代理拆解；明确的写入仍走原有只读拦截。
        let reason = match lang {
        Lang::Zh => format!(
            "无法验证命令片段 `{fragment}` 是否只读，未执行。请按子任务目标拆成独立的只读命令后重试，\
             例如 `df -h`、`free -h`、`ss -lnt`。若仍无法获取证据，将该项标为未验证。"
        ),
        Lang::En => format!(
            "Could not verify that `{fragment}` is read-only; it was not executed. Retry the relevant query \
             as separate read-only calls, such as `df -h`, `free -h`, or `ss -lnt`. \
             If evidence is still unavailable, report the item as unverified."
        ),
    };
        handle.patch_step(index, |step| {
            step.risk = risk.as_str().to_string();
            step.command = display_command.clone();
            step.summary = Some(ui(
                lang,
                "只读查询需要拆分",
                "Read-only query needs to be split",
            ));
        });
        bounce_step(io, handle, &input.task_id, index, &reason);
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return AuthOutcome::Skip;
    }
    if planned.unknown.is_some()
        && needs_approval
        && !out_of_scope
        && !read_only_blocked
        && *unknown_bounces < 3
        && asked_unknown.insert(op_signature.clone())
    {
        *unknown_bounces += 1;
        let fragment = planned.unknown.clone().unwrap_or_default();
        let zh = format!(
            "无法判断这条命令会做什么：`{fragment}`。\
         请拆成多条可核对的命令，或改用明确的绝对路径 / 专用工具后重试；\
         确实必须原样执行时，说明原因，Work 模式会请用户确认。"
        );
        let en = format!(
        "Cannot determine what this command does: `{fragment}`. \
         Split it into verifiable commands, or use explicit absolute paths / a dedicated tool and retry; \
         if it must run as-is, explain why and the platform will ask the user."
    );
        let reason = ui(lang, &zh, &en);
        handle.patch_step(index, |step| {
            step.risk = risk.as_str().to_string();
            step.command = display_command.clone();
            step.summary = planned.summary.clone();
            step.impact = planned.impact.clone();
        });
        // 看不懂的命令同样是内部纠正：先让模型改写，不当作服务器失败。
        bounce_step(io, handle, &input.task_id, index, &reason);
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return AuthOutcome::Skip;
    }

    // Only operations that reach the real execution/approval path advance a stage.
    let group_id = stages.record(plan_step_id.as_deref(), risk, index);
    handle.patch_step(index, |step| {
        step.state = if read_only_blocked {
            "failed".to_string()
        } else if out_of_scope {
            // 马上会被范围拦下：别让界面闪一下"等待确认"。
            "running".to_string()
        } else if needs_approval {
            "waiting".to_string()
        } else {
            "running".to_string()
        };
        step.risk = risk.as_str().to_string();
        step.command = display_command.clone();
        step.script = script.clone();
        step.summary = planned.summary.clone();
        step.path = planned.path.clone();
        step.impact = planned.impact.clone();
        step.backup_path = planned.backup_path.clone();
        step.rollback = planned.rollback.clone();
        step.plan_step_id = plan_step_id.clone();
        step.group_id = Some(group_id.clone());
    });
    // 运行态只是展示状态；保留开始前的状态，判断只读操作是否真的在验证写入。
    let prior_plan_state = handle.snapshot().plan.as_ref().and_then(|plan| {
        plan_step_id
            .as_deref()
            .and_then(|id| plan.step(id))
            .map(|step| step.state.clone())
    });
    // 计划状态跟着真实事件走：等确认 / 执行中（在任何输出之前）。
    if !read_only_blocked {
        sync_plan_step(
            io,
            handle,
            &input.task_id,
            index,
            if needs_approval { "waiting" } else { "running" },
            None,
        );
    }
    if let Some(step) = handle.step(index) {
        let mut event = AgentEvent::from_step(&input.task_id, "tool_started", &step);
        /*
         * 执行前说明：模型这一轮**没有写正文**时由执行器补一句，
         * 内容来自已校验的 summary / 路径 / 命令首行；同一个操作组
         * 只补一次。说明与工具事件同组 id，前端按组去重。
         */
        if !noted_groups.contains(&group_id) {
            if visible_text.is_empty() {
                // AI 自己说明了这一步的目的就用它；没写才由平台补一句。
                event.note = Some(
                    match planned
                        .declared
                        .as_ref()
                        .and_then(|item| item.purpose.as_deref())
                    {
                        Some(purpose) => purpose.to_string(),
                        None => preamble_text(
                            lang,
                            planned.summary.as_deref(),
                            &planned.call.name,
                            planned.path.as_deref(),
                            &planned.display,
                        ),
                    },
                );
            }
            noted_groups.insert(group_id.clone());
        }
        io.emit(event);
    }

    if read_only_blocked {
        let reason = if input.child_run {
        match lang {
            Lang::Zh => "子任务只读：这条命令会写 / 删除，已拒绝执行。请把目标、命令与预期影响作为 WRITE_REQUEST 返回主 Agent，由主 Agent 走确认流程。",
            Lang::En => "Child agents are read-only: this command may write or delete, so it was not executed. Return the target, command and expected impact as a WRITE_REQUEST for the parent agent to run through its approval flow.",
        }
    } else {
        match lang {
            Lang::Zh => "只读模式：这条命令会写 / 删除，已拒绝执行。切到「按需确认」后才能执行。",
            Lang::En => "Read-only mode: this command may write or delete, so it was not executed. Switch to Ask to run it.",
        }
    }
    .to_string();
        fail_step_denied(io, handle, index, &reason, "read_only");
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return AuthOutcome::Skip;
    }

    /*
     * **查询范围是执行器边界**：用户只要查询时，写 / 改 / 删直接拦下，
     * 不弹确认（两种权限都一样）。模型拿到原因后应改用只读命令。
     */
    if out_of_scope {
        let reason = ui(
        lang,
        "这次任务只要求查询：写 / 改 / 删被拦下。\
         改用只读命令（ps、docker ps、systemctl status、df…）；\
         确实需要改动时，先请用户明确说明。",
        "This task is query-only, so writes/changes/deletes were blocked. Use read-only commands (ps, docker ps, systemctl status, df...); if a change is really needed, ask the user to confirm it explicitly.",
    );
        skip_step(io, handle, &input.task_id, index, &reason, "query_only");
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return AuthOutcome::Skip;
    }
    /*
     * 拒绝过的操作换写法也不再问：直接告给模型，别再试探。
     */
    if decided == Some(false) {
        let reason = ui(
        lang,
        "用户已经拒绝过这个操作：换一种写法也不会执行。\
         先按已有信息汇报，或请用户明确改变要求。",
        "The user already rejected this operation; a different spelling will not run either. Report what you know, or ask the user to change the requirement explicitly.",
    );
        skip_step(io, handle, &input.task_id, index, &reason, "user_denied");
        tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
        return AuthOutcome::Skip;
    }

    /*
     * **同一操作不在一次运行里盲目重跑。**
     *
     * 成功过 → 把真实输出原样回给模型，并要求做只读验证，避免重新解压；
     * 失败过 → 只允许再试一次，第二次仍失败就把真实退出码 / 错误摘要交回去。
     * 解压按归档 + 目标 + 覆盖策略识别，换 `cd`/绝对路径写法也算同一个操作。
     */
    if risk != ToolRisk::Read {
        if let Some((ok, result)) = completed_ops.get(&op_signature).cloned() {
            if ok {
                let cached = match lang {
                Lang::Zh => format!(
                    "{result}\n（同一操作已成功执行，直接复用上次结果；请做只读验证，不要重复解压或写入。）"
                ),
                Lang::En => format!(
                    "{result}\n(The same operation already succeeded; reuse that result and do a read-only verification instead of extracting or writing again.)"
                ),
            };
                let summary = ui(
                    lang,
                    "复用上次成功结果（未重复执行）",
                    "Reused the previous successful result (not executed again)",
                );
                handle.patch_step(index, |step| {
                    step.state = "success".to_string();
                    // 复用成功结果 = 这次写入确实发生过（只是没有重跑）。
                    step.category = Some(StepCategory::Executed);
                    step.summary = Some(summary.clone());
                    step.exit_code = Some(0);
                });
                let evidence = ui(
                    lang,
                    "复用上次成功结果",
                    "Reused the previous successful result",
                );
                // 复用写入结果并不等于验证通过：保留此前的完成/待验证
                // 状态；新的写入步骤仍按其验证要求进入待验证。
                let reused_plan_state = match prior_plan_state.as_deref() {
                    Some("done") => "done",
                    Some("verifying") => "verifying",
                    _ => handle
                        .snapshot()
                        .plan
                        .as_ref()
                        .and_then(|plan| plan_step_id.as_deref().and_then(|id| plan.step(id)))
                        .map(|step| {
                            if step.kind == "action" && !step.verify.trim().is_empty() {
                                "verifying"
                            } else {
                                "done"
                            }
                        })
                        .unwrap_or("done"),
                };
                sync_plan_step(
                    io,
                    handle,
                    &input.task_id,
                    index,
                    reused_plan_state,
                    Some(&evidence),
                );
                if let Some(step) = handle.step(index) {
                    io.emit(AgentEvent::from_step(
                        &input.task_id,
                        "tool_finished",
                        &step,
                    ));
                }
                tool_messages.push(if raw.native {
                    json!({ "role": "tool", "tool_call_id": raw.id, "content": cached })
                } else {
                    json!({ "role": "user", "content": cached })
                });
                return AuthOutcome::Skip;
            }
            if op_attempts.get(&op_signature).copied().unwrap_or(0) >= 2 {
                let reason = ui(
                lang,
                "同一操作已执行两次且都失败；不要再用等价命令重试。\
                 请先读上一条真实错误，向用户说明失败原因。",
                "This operation failed twice; do not retry with an equivalent command. Read the real error and explain the failure to the user.",
            );
                skip_step_internal(io, handle, &input.task_id, index, &reason, "duplicate");
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return AuthOutcome::Skip;
            }
        }
    }

    /*
     * **结果不确定的写操作不自动重放。**
     *
     * SSH 中断 / 超时会让"命令到底执行了没有"没有答案；此时直接重试
     * 可能把同一次部署做两遍。要求先跑一次只读核对（`read_ok_round`
     * 必须晚于那次不确定的失败），模型拿到真实状态后再决定是否重试。
     */
    if risk != ToolRisk::Read {
        if let Some(failed_round) = uncertain_ops.get(&op_signature).copied() {
            if read_ok_round <= failed_round {
                let reason = ui(
                lang,
                "上一次写入的连接中断，无法确认服务器上是否已经执行。\
                 直接重试可能重复写入；请先做只读核对（查看目标文件 / 目录 / 服务状态），\
                 确认实际结果后再决定是否重试。",
                "The previous write lost its connection, so it is unknown whether it ran. \
                 Retrying now could apply it twice; first verify the target file, directory or service (read-only), then decide whether to retry.",
            );
                skip_step_internal(io, handle, &input.task_id, index, &reason, "uncertain");
                tool_messages.push(tool_error_message(&raw.id, raw.native, &raw.name, &reason));
                return AuthOutcome::Skip;
            }
            // 已经核对过真实状态：这次按证据重试，不再算"不确定"。
            uncertain_ops.remove(&op_signature);
        }
    }

    /*
     * 写文件的"拟修改"：**先回读服务器上的原文**，再把这次调用提交的
     * 内容当作 proposedAfter。预览建在这里（即将挂起确认之前），
     * 被范围 / 拒绝 / 重复拦下的调用不会留下空的变更记录。
     */
    let change_id: Option<String> = if planned.call.name == "write_file" {
        create_preview(io, input, &planned, index, call_id).await
    } else {
        None
    };
    if let Some(id) = &change_id {
        handle.patch_step(index, |step| step.change_id = Some(id.clone()));
    }

    AuthOutcome::Ready(PreparedToolCall {
        planned,
        git_call,
        risk,
        display_command,
        script,
        op_signature,
        call_id: call_id.to_string(),
        change_id,
        prior_plan_state,
        needs_approval,
    })
}
