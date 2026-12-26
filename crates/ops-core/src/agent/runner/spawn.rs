use super::*;

/**
 * 循环异常退出时的兜底收尾。
 *
 * 正常路径（`run_loop` 返回）会在下面显式写终态、发事件并把 `armed` 置
 * false。只有**没走到收尾**（panic / future 被丢弃）才会在 Drop 里补一条
 * failed 终态 —— 否则句柄永远停在 `running`，前端重进会接到一个停不掉的
 * 僵尸任务，`agent_resume` 与历史删除也都会被它挡住。
 */
pub(super) struct RunGuard {
    pub(super) app: crate::host::Host,
    pub(super) state: AppState,
    pub(super) handle: Arc<AgentHandle>,
    pub(super) task_id: String,
    pub(super) armed: bool,
    pub(super) lang: Lang,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if !self.handle.snapshot().terminal() {
            self.handle.update(|snapshot| {
                snapshot.status = "failed".to_string();
                snapshot.error = Some(ui(
                    self.lang,
                    "任务异常终止：执行循环退出但没有留下结果，请核对服务器状态后重试。",
                    "The task ended unexpectedly: the loop exited without a result. Check the server state and retry.",
                ));
                snapshot.pending_approval = None;
            });
            let snapshot = self.handle.snapshot();
            let mut event = AgentEvent::new(&self.task_id, "failed");
            event.message = snapshot.error.clone();
            event.cwd = Some(snapshot.cwd.clone());
            emit(&self.app, event);
        }
        self.state.ai_reviews.forget(&self.task_id);
        self.state.agents.finish(&self.task_id);
    }
}

/// 启动一个 Agent 任务（立刻返回初始快照；真正的循环在后台跑）。
pub(super) fn ui(lang: Lang, zh: &str, en: &str) -> String {
    match lang {
        Lang::Zh => zh.to_string(),
        Lang::En => en.to_string(),
    }
}

pub async fn spawn_agent(
    app: crate::host::Host,
    state: AppState,
    mut input: AgentInput,
) -> Result<AgentSnapshot, String> {
    let lang = Lang::from_locale(input.locale.as_deref());
    if input.task_id.trim().is_empty() {
        return Err(ui(lang, "taskId 不能为空", "taskId must not be empty"));
    }
    if input.session_id.trim().is_empty() {
        return Err(ui(
            lang,
            "没有可用的 SSH 会话",
            "No SSH session is available",
        ));
    }
    if !state.ssh.is_connected(&input.session_id).await {
        return Err(ui(
            lang,
            "SSH 会话已断开，先重新连接再让 AI 操作服务器",
            "The SSH session is disconnected; reconnect before letting the AI operate the server",
        ));
    }
    // 防切服务器误发：库里的会话绑定必须与前端声明的服务器一致。
    verify_session_server(&state, &input.session_id, &input.server, lang)?;
    // 恢复进来的子任务先归一化：未开始 / 结果未知不能被当成成功或仍在运行。
    normalize_carried_steps(&mut input.carry_steps);
    /*
     * 恢复时后端记录是"发没发出去"的唯一依据。只要还有已发出、结果未知的
     * 写操作，就先把核实要求注入对话：模型必须先只读核对，不得直接重放。
     */
    if let Ok(conn) = state.db.open() {
        if let Ok(operations) =
            super::super::operations::list_task_operations(&conn, &input.task_id)
        {
            if let Some(notice) = super::super::recovery::notice(&operations, lang) {
                input.messages.push(AgentTurn {
                    role: "system".to_string(),
                    content: notice,
                });
            }
        }
    }
    let config = {
        let conn = state.db.open().map_err(|error| error.to_string())?;
        crate::db::provider_for(&conn, input.provider_id.as_deref())
            .map_err(|error| error.to_string())?
            .ok_or_else(|| match input.provider_id.as_deref() {
                // 指定的模型被停用/删除了：明确说出来，不静默换回默认。
                Some(_) => ui(
                    lang,
                    "选择的模型已停用或被删除，请重新选择",
                    "The selected model is disabled or deleted; choose another one",
                ),
                None => ui(
                    lang,
                    "还没有配置 AI 模型",
                    "No AI model has been configured yet",
                ),
            })?
    };
    let config = config.for_model(input.model.as_deref())?;
    let model = config.model.clone();
    // 与界面共用同一份手动声明、目录信息和内置型号配置。
    // 命令层不传这份值，避免前端与库里的配置各说一套。
    input.capability = config.model_limits();
    // 档位在**启动时**定下来：同一次运行里的工具续请求不会再变。
    let reasoning_effort = crate::deployment::ai::resolve_effort_with(
        &model,
        input.capability.as_ref(),
        input.reasoning_effort.as_deref(),
    );
    // 行为段用的是**解析后**的档位；请求参数仍由 `LiveIo` 带着同一份值。
    let guidance_effort = reasoning_effort.clone();
    let api_key = crate::keyring::read_secret(&config.keyring_account()).map_err(|_| {
        ui(
            lang,
            "这个提供方还没有保存可用的 API Key",
            "No usable API key has been saved for this provider",
        )
    })?;
    let advisor =
        OpenAiCompatibleAdvisor::new(config, api_key).map_err(|error| error.user_message())?;

    /*
     * **先查重，再登记取消令牌**。
     *
     * `AiReviewRegistry::register` 会覆盖同名条目的令牌：如果同一个 taskId 还在
     * 跑，这里再登记一次就会把**正在运行**那一份的取消令牌换掉 —— 前端点停止
     * 只取消新令牌，旧循环永远停不下来。
     */
    if let Some(existing) = state.agents.get(&input.task_id) {
        if !existing.snapshot().terminal() {
            return Err(ui(
                lang,
                "这条任务还在执行，等它结束或先停止",
                "This task is still running; wait for it to finish or stop it first",
            ));
        }
    }

    // 与 `ai_chat_cancel` 共用注册表：前端点停止仍然只需一个命令。
    let cancel = state.ai_reviews.register(&input.task_id);
    let mut snapshot = AgentSnapshot::new(
        &input.task_id,
        &input.server,
        &input.session_id,
        &input.cwd,
        &model,
    );
    snapshot.server_id = input.server_id.clone();
    // 恢复执行：把上次的步骤带进快照，界面/历史不会从 0 步重新开始。
    snapshot.steps = input.carry_steps.clone();
    snapshot.plan = input.carry_plan.clone();
    snapshot.plan_required = input.plan_required;
    snapshot.effort = reasoning_effort.clone();
    let Some(handle) = state.agents.register(snapshot.clone(), cancel) else {
        state.ai_reviews.forget(&input.task_id);
        return Err(ui(
            lang,
            "这条任务还在执行，等它结束或先停止",
            "This task is still running; wait for it to finish or stop it first",
        ));
    };

    let task_id = input.task_id.clone();
    let registry = state.agents.clone();
    let app_for_run = app.clone();
    tokio::spawn(async move {
        // 先武装兜底：`run_loop` panic 时这一层还在，句柄不会停在 running。
        let mut guard = RunGuard {
            app: app_for_run.clone(),
            state: state.clone(),
            handle: handle.clone(),
            task_id: task_id.clone(),
            armed: true,
            lang,
        };
        let io = LiveIo {
            app: &app_for_run,
            state: &state,
            advisor: &advisor,
            reasoning_effort,
            lang,
        };
        let outcome = run_loop(
            &guard.handle,
            &input,
            &io,
            guidance_effort.as_deref(),
            Some(state.db.as_ref()),
        )
        .await;
        let (kind, message) = match outcome {
            Ok(content) => {
                handle.update(|snapshot| {
                    snapshot.status = "success".to_string();
                    snapshot.content = content.clone();
                    snapshot.error = None;
                });
                ("finished", None)
            }
            Err(StopReason::Cancelled(message)) => {
                handle.update(|snapshot| {
                    snapshot.status = "cancelled".to_string();
                    snapshot.error = Some(message.clone());
                });
                ("cancelled", Some(message))
            }
            Err(StopReason::Failed(message)) => {
                handle.update(|snapshot| {
                    snapshot.status = "failed".to_string();
                    snapshot.error = Some(message.clone());
                });
                ("failed", Some(message))
            }
        };
        handle.update(|snapshot| {
            snapshot.runtime_phase = None;
            if let Some(plan) = snapshot.plan.as_mut() {
                // A terminal task is not evidence of a stage's completion.
                for step in plan.steps.iter_mut() {
                    if !step.superseded {
                        match step.state.as_str() {
                            "running" => step.state = "verifying".to_string(),
                            "waiting" => step.state = "skipped".to_string(),
                            _ => {}
                        }
                    }
                }
                plan.updated_at = crate::db::AppDb::now();
            }
        });
        let snapshot = handle.snapshot();
        let mut event = AgentEvent::new(&task_id, kind);
        event.message = message;
        event.content = (kind == "finished").then_some(snapshot.content.clone());
        event.model = (kind == "finished").then_some(snapshot.model.clone());
        event.cwd = Some(snapshot.cwd);
        event.outcome = snapshot.outcome.clone();
        event.context = snapshot.context;
        event.plan = snapshot.plan.clone();
        emit(&app_for_run, event);
        // 正常收尾已经写过终态：不要让 Drop 再补一条 failed 事件。
        guard.armed = false;
        state.ai_reviews.forget(&task_id);
        registry.finish(&task_id);
    });

    Ok(snapshot)
}

/// 会话 → 服务器绑定校验。
///
/// `ssh_sessions` 里记着这条会话连的是哪台（名字 / 主机）。前端声明的
/// `server` 与它不一致时**直接拒绝**：切服务器后旧面板还在发命令，是最容易
/// 把 `rm` 打到生产机上的路径。
pub(super) fn verify_session_server(
    state: &AppState,
    session_id: &str,
    server: &str,
    lang: Lang,
) -> Result<(), String> {
    let server = server.trim();
    if server.is_empty() {
        return Ok(());
    }
    let Ok(conn) = state.db.open() else {
        // 库打不开不在这里拦：`is_connected` 仍是硬门。
        return Ok(());
    };
    let row = conn.query_row(
        "SELECT server_name, server_host FROM ssh_sessions WHERE id = ?1",
        [session_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    );
    match row {
        Ok((name, host)) => {
            let name = name.trim();
            if name.is_empty() || name == server || host.trim() == server {
                Ok(())
            } else {
                Err(ui(
                    lang,
                    &format!("会话属于「{name}」，不是「{server}」；已拒绝执行，避免把命令发错机器"),
                    &format!(
                        "The session belongs to \"{name}\", not \"{server}\"; the command was rejected to avoid hitting the wrong machine"
                    ),
                ))
            }
        }
        // 没有会话记录（极简环境 / 测试）：不额外拦，交给连接状态判断。
        Err(_) => Ok(()),
    }
}
