use super::*;
pub fn agent_snapshot(state: &AppState, task_id: String) -> OpsResult<Option<AgentSnapshot>> {
    Ok(state.agents.snapshot(&task_id))
}

/// 一条任务的写操作审计链（按发生顺序）：历史页按 `operation_id` 串联展示。
pub fn agent_operation_list(state: &AppState, task_id: String) -> OpsResult<Vec<OperationRecord>> {
    let conn = state
        .db
        .open()
        .map_err(|error| OpsError::new("io", error.to_string()))?;
    crate::agent::list_task_operations(&conn, &task_id)
        .map_err(|error| OpsError::new("io", error.to_string()))
}

/// 用户对一条挂起命令的表态。`false` = 拒绝（或已经超时/结束了）。
pub fn agent_approve(
    state: &AppState,
    task_id: String,
    call_id: String,
    allow: bool,
) -> OpsResult<bool> {
    match state.agents.get(&task_id) {
        Some(handle) => Ok(handle.resolve_approval(&call_id, allow)),
        None => Ok(false),
    }
}

/// 回答 AI 挂起的选择题。只接受第一次提交；已回答 / 已超时返回错误。
pub fn agent_answer_question(
    state: &AppState,
    task_id: String,
    question_id: String,
    selected: Vec<String>,
    custom: Option<String>,
) -> OpsResult<bool> {
    let Some(handle) = state.agents.get(&task_id) else {
        return Err(OpsError::new("agent", "任务已经结束，无法回答"));
    };
    let Some(question) = handle
        .pending_question()
        .filter(|question| question.question_id == question_id)
    else {
        return Err(OpsError::new("agent", "这个问题已经回答或已过期"));
    };
    let answer = question
        .validate_answer(&selected, custom.as_deref())
        .map_err(|reason| OpsError::new("input", reason))?;
    if !handle.resolve_answer(&question_id, answer) {
        return Err(OpsError::new("agent", "这个问题已经回答或已过期"));
    }
    Ok(true)
}

/// Control only a live child registered by this parent.
pub fn agent_child_control(
    state: &AppState,
    task_id: String,
    run_id: String,
    action: String,
    text: Option<String>,
) -> bool {
    state.agents.get(&task_id).is_some_and(|parent| {
        parent.control_child(&run_id, &action, text.as_deref().unwrap_or_default())
    })
}

/// 运行中补一句要求（「更新当前任务」）。
///
/// 返回 `false` = 这条任务已经结束，前端应改为新发一条消息。限制长度不是
/// 走形式：这条文本会原样进模型上下文，太长的粘贴（几 MB 日志）会把窗口撑爆。
pub fn agent_steer(state: &AppState, task_id: String, text: String) -> OpsResult<bool> {
    let text = text.trim();
    if text.is_empty() {
        return Err(OpsError::new("config", "补充要求不能为空"));
    }
    if text.chars().count() > 4000 {
        return Err(OpsError::new("config", "补充要求最多 4000 字"));
    }
    let Some(handle) = state.agents.get(&task_id) else {
        return Ok(false);
    };
    if handle.snapshot().terminal() {
        return Ok(false);
    }
    // `push_steer` 内部再原子地检查一次"是否已结束"：返回 false = 没接收，
    // 前端必须提示重新发送，不能当作已生效。
    Ok(handle.push_steer(text))
}

/// 停止（协作式）：当前命令跑完再停，历史落 `cancelled`。
pub fn agent_cancel(state: &AppState, task_id: String) -> OpsResult<bool> {
    if let Some(handle) = state.agents.get(&task_id) {
        handle.cancel().cancel();
        return Ok(true);
    }
    Ok(state.ai_reviews.cancel(&task_id))
}

/// 强制结束：后端没能确认停止时由用户明确选择。
///
/// 只停止**跟踪**并把快照收敛成 `cancelled`；已经发到服务器上的命令无法撤回，
/// 所以原因会写进 `error`，界面必须原样说明。返回 `None` = 后端已经没有这条
/// 运行（应用重启 / 记录被清理），前端应按本地"已停止"收尾。
pub fn agent_abandon(state: &AppState, task_id: String) -> OpsResult<Option<AgentSnapshot>> {
    let reason =
        "用户强制结束了这次运行：不再等待后端确认。服务器上已经发出的命令可能仍在执行，请先核对。";
    let snapshot = state.agents.abandon(&task_id, reason);
    state.ai_reviews.forget(&task_id);
    Ok(snapshot)
}

/// SSH 断线重连后把同一台服务器上仍在运行的 Agent 任务切换到新会话。
pub async fn agent_rebind_session(
    state: &AppState,
    server: String,
    server_id: Option<String>,
    session_id: String,
) -> OpsResult<usize> {
    let session_id = session_id.trim().to_string();
    if session_id.is_empty() || !state.ssh.is_connected(&session_id).await {
        return Ok(0);
    }
    // Rebind only to the server recorded for this live session. A display
    // name alone cannot distinguish two saved servers with the same label.
    let expected = server_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let server = server.trim();
    let connected = state.db.open().ok().and_then(|conn| {
        conn.query_row(
            "SELECT server_id FROM ssh_sessions
             WHERE id = ?1 AND (TRIM(server_name) = ?2 OR TRIM(server_host) = ?2)",
            [session_id.as_str(), server],
            |row| row.get::<_, String>(0),
        )
        .ok()
    });
    let Some(id) = connected.filter(|id| {
        !server.is_empty() && !id.is_empty() && expected.is_none_or(|value| value == id.as_str())
    }) else {
        return Err(OpsError::new(
            "ssh",
            "无法核对重连后的服务器，未切换任务连接。",
        ));
    };
    Ok(state
        .agents
        .rebind_server_session(Some(&id), server, &session_id))
}

/// 文件变更列表：**只返回标识与摘要**，Diff 正文按需用 `agent_file_change_detail` 取。
///
/// 两条筛选可以同时给：对话 + 任务 = 某次运行；只给对话 = 这条对话的全部记录
/// （含之前几次运行，界面用来做"运行"下拉）。记录只存在内存里，应用重启后为空。
pub fn agent_file_changes(
    state: &AppState,
    workspace_id: Option<String>,
    task_id: Option<String>,
) -> OpsResult<Vec<FileChangeSummary>> {
    let mut list = state
        .changes
        .list(workspace_id.as_deref(), task_id.as_deref());
    /*
     * 应用重启后内存注册表是空的：给定了任务就回落到任务历史里那份脱敏记录。
     * 只按单个任务回落，不做全表扫描 —— 右栏"本次运行"就够用。
     */
    if list.is_empty() {
        if let Some(task) = task_id.as_deref() {
            if let Ok(Some(json)) = crate::commands::extreme::load_task_changes(state, task) {
                if let Ok(stored) = serde_json::from_str::<Vec<StoredChange>>(&json) {
                    state.changes.remember(stored);
                    list = state
                        .changes
                        .list(workspace_id.as_deref(), task_id.as_deref());
                }
            }
        }
    }
    Ok(list)
}

/// 本轮**净变化**：同一路径只留一条（首次操作前 → 最后一次验证后）。
///
/// 与 `agent_file_changes` 分开是有意的：净变化为空可能表示"本轮真的没变"，
/// 也可能表示"内存里没有本轮记录"。`available` 把这两种情况分开，界面
/// 据此决定显示「本轮无文件净变化」还是回落到逐条历史 —— 空数组不会再
/// 让原来的逐步记录重新冒出来。
pub fn agent_file_changes_net(
    state: &AppState,
    workspace_id: Option<String>,
    task_id: String,
) -> OpsResult<NetChangeSet> {
    Ok(state.changes.net_changes(workspace_id.as_deref(), &task_id))
}

/// 把这轮运行的变更（摘要 + 脱敏 Diff）写进任务历史。
///
/// 由前端在任务进入终态时调用：跑的过程中不落库，避免每一步都写一次。
pub fn agent_task_changes_save(state: &AppState, task_id: String) -> OpsResult<usize> {
    let stored: Vec<StoredChange> = state
        .changes
        .records_for_task(&task_id)
        .iter()
        .map(StoredChange::from_record)
        .collect();
    if stored.is_empty() {
        return Ok(0);
    }
    let json = serde_json::to_string(&stored)
        .map_err(|error| OpsError::new("config", format!("变更记录序列化失败：{error}")))?;
    crate::commands::extreme::save_task_changes(state, &task_id, &json)
        .map_err(|error| OpsError::new("db", format!("变更记录落库失败：{error}")))?;
    Ok(stored.len())
}

/// 计划执行器 / 手工写入登记一条变更。
///
/// Agent 自己的 `write_file` 有前后回读；计划里的上传步骤由前端知道目标与
/// 正文，直接交回来即可生成同样的 Diff。`before` 读不到时传 `null`，
/// 记录会标成"未采集差异"，而不是编一份"全新增"的假 Diff。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeRecordRequest {
    pub task_id: String,
    #[serde(default)]
    pub workspace_id: Option<String>,
    pub server: String,
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub tool: String,
    pub path: String,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
    /// `written` / `unchanged` / `write_failed` / `unavailable`
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub step_index: Option<u32>,
}

pub fn agent_file_change_record(
    app: crate::host::Host,
    state: &AppState,
    request: FileChangeRecordRequest,
) -> OpsResult<FileChangeSummary> {
    let id = uuid::Uuid::new_v4().to_string();
    let status = request.status.as_deref().unwrap_or("written").to_string();
    state.changes.create(
        crate::agent::ChangeDraft {
            id: id.clone(),
            task_id: request.task_id.clone(),
            call_id: request.tool.clone(),
            step_index: request.step_index.unwrap_or(0),
            workspace_id: request.workspace_id.clone(),
            server_id: request.server_id.clone(),
            server: request.server.clone(),
            tool: request.tool.clone(),
            path: request.path.clone(),
        },
        &status,
        "actual",
    );
    state.changes.update(&id, |record| {
        record.before = request.before.as_deref().map(|text| {
            // 空串 = 目标原本不存在（新文件）：按 absent 记，卡片才会标「新增」。
            if text.is_empty() {
                FileSnapshot::absent(&request.path)
            } else {
                FileSnapshot::from_text(&request.path, text)
            }
        });
        record.actual = request
            .after
            .as_deref()
            .map(|text| FileSnapshot::from_text(&request.path, text));
        // 没有前后正文就不做逐行比较：宁可说"未采集"，也不凭空生成全新增。
        if record.before.is_none() || record.actual.is_none() {
            record.stage = "none".to_string();
        }
        record.note = request.note.clone();
        record.recount();
    });
    let summary = state
        .changes
        .get(&id)
        .ok_or_else(|| OpsError::new("config", "变更记录创建失败：记录不在注册表里"))?;
    // 广播同一条记录：面板、任务历史都靠它刷新，不必各自再拉一次。
    let mut event = crate::agent::AgentEvent::new(&summary.task_id, "file_change");
    event.change_id = Some(summary.id.clone());
    event.change = Some(summary.clone());
    let _ = app.emit(crate::agent::AGENT_EVENT, event);
    Ok(summary)
}

/// 取一条变更的实际 Diff 与前后快照（已脱敏）。
///
/// 历史记录用的是**当时的快照**：服务器上的文件之后再改，这里也不会变。
pub fn agent_file_change_detail(
    state: &AppState,
    change_id: String,
) -> OpsResult<FileChangeDetail> {
    state.changes.detail(&change_id).ok_or_else(|| {
        OpsError::new(
            "config",
            "找不到这条变更记录：可能已超出保留范围（应用重启后记录会清空）",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::{checkpoint_steps, normalize_carried_steps, StepCategory};

    #[test]
    fn checkpoint_keeps_tool_steps_and_marks_interrupted_ones() {
        let plan = serde_json::json!([
            {
                "kind": "tool",
                "title": "重启 nginx",
                "planStepId": "s1",
                "command": "systemctl restart nginx",
                "risk": "write",
                "state": "success",
                "stdout": "ok",
                "exitCode": 0
            },
            {
                "kind": "tool",
                "title": "改写配置",
                "remotePath": "/etc/nginx/conf.d/ops.conf",
                "risk": "write",
                "state": "running"
            },
            {
                "kind": "upload",
                "title": "上传文件",
                "state": "success"
            }
        ]);
        let steps = checkpoint_steps(&plan.to_string());
        assert_eq!(steps.len(), 2, "部署步骤不混进 Agent 恢复");
        assert_eq!(steps[0].state, "success");
        assert_eq!(steps[0].command, "systemctl restart nginx");
        assert_eq!(steps[0].plan_step_id.as_deref(), Some("s1"));
        assert!(super::super::resume_step_line(&steps[0]).starts_with("[s1] "));
        assert_eq!(steps[1].tool, "write_file");
        // 中断时还在 running：标成失败并写清"可能已生效，先核对"。
        assert_eq!(steps[1].state, "failed");
        assert!(steps[1].stderr.contains("核对"));
    }

    #[test]
    fn checkpoint_preserves_child_identity_and_estimated_usage() {
        let plan = serde_json::json!([{
            "kind": "tool", "title": "检查服务", "sourceTool": "child_agent", "groupId": "children-0",
            "state": "success", "childUsage": { "requests": 2, "inputTokens": 120, "outputTokens": 30 },
            "server": "生产", "serverId": "srv-a", "childId": "svc", "childGoal": "检查服务",
            "childDependsOn": ["disk"], "stale": true
        }]);
        let steps = checkpoint_steps(&plan.to_string());
        assert_eq!(steps[0].tool, "child_agent");
        assert_eq!(steps[0].group_id.as_deref(), Some("children-0"));
        assert_eq!(steps[0].child_usage.as_ref().unwrap().input_tokens, 120);
        // 恢复必须带回子任务身份与服务器：否则会与另一台机器串台。
        assert_eq!(steps[0].server.as_deref(), Some("生产"));
        assert_eq!(steps[0].server_id.as_deref(), Some("srv-a"));
        assert_eq!(steps[0].child_id.as_deref(), Some("svc"));
        assert_eq!(steps[0].child_goal.as_deref(), Some("检查服务"));
        assert_eq!(steps[0].child_depends_on, vec!["disk"]);
        assert!(steps[0].stale);
    }

    #[test]
    fn an_interrupted_child_is_never_restored_as_running_or_success() {
        let plan = serde_json::json!([
            { "kind": "tool", "title": "运行中", "sourceTool": "child_agent", "groupId": "children-0", "state": "running" },
            { "kind": "tool", "title": "排队", "sourceTool": "child_agent", "groupId": "children-0", "state": "pending" },
            { "kind": "tool", "title": "完成", "sourceTool": "child_agent", "groupId": "children-0", "state": "success", "childId": "done", "childGoal": "g" }
        ]);
        let mut steps = checkpoint_steps(&plan.to_string());
        normalize_carried_steps(&mut steps);
        assert_eq!(steps[0].state, "failed");
        assert_eq!(steps[0].blocked.as_deref(), Some("interrupted_unknown"));
        assert_eq!(steps[1].state, "skipped");
        assert_eq!(steps[1].blocked.as_deref(), Some("interrupted_pending"));
        assert_eq!(steps[2].state, "success");
        assert!(steps[2].stale);
    }

    #[test]
    fn checkpoint_ignores_broken_json() {
        assert!(checkpoint_steps("{not json").is_empty());
        assert!(checkpoint_steps("[]").is_empty());
    }

    /// 历史里的类别与"没执行"原因必须带回来：恢复后不能把一次内部纠错
    /// 显示成执行失败，也不能把用户拒绝说成服务器出错。
    #[test]
    fn checkpoint_keeps_step_category_and_blocked_reason() {
        let plan = serde_json::json!([
            {
                "kind": "tool",
                "title": "查看容器",
                "command": "docker ps",
                "risk": "read",
                "state": "skipped",
                "category": "internal",
                "blocked": "duplicate"
            },
            {
                "kind": "tool",
                "title": "重启 nginx",
                "command": "systemctl restart nginx",
                "risk": "write",
                "state": "skipped",
                "category": "denied",
                "blocked": "user_denied"
            },
            {
                "kind": "tool",
                "title": "改写配置",
                "remotePath": "/etc/nginx/ops.conf",
                "risk": "write",
                "state": "running",
                "category": "executed"
            }
        ]);
        let steps = checkpoint_steps(&plan.to_string());
        assert_eq!(steps[0].category, Some(StepCategory::Internal));
        assert_eq!(steps[0].blocked.as_deref(), Some("duplicate"));
        assert_eq!(steps[1].category, Some(StepCategory::Denied));
        assert_eq!(steps[1].blocked.as_deref(), Some("user_denied"));
        /*
         * 中断改写成 failed 的那一步**不继承类别**：上一次可能已经写下去了，
         * 结果未知时按真实执行保守展示，不能标成"内部调整"藏起来。
         */
        assert_eq!(steps[2].state, "failed");
        assert_eq!(steps[2].category, None);
        assert_eq!(steps[2].blocked, None);
    }

    #[test]
    fn resume_extra_instruction_appends_in_zh_and_en() {
        use super::super::{apply_resume_extra_instruction, Lang};
        let mut brief_zh = String::from("原检查点");
        let mut goal_zh = String::from("清理旧备份");
        apply_resume_extra_instruction(
            &mut brief_zh,
            &mut goal_zh,
            Some("  改为保留最近 3 份  "),
            Lang::Zh,
        );
        assert!(brief_zh.contains("【用户补充需求】"));
        assert!(brief_zh.contains("改为保留最近 3 份"));
        assert!(goal_zh.contains("补充需求：改为保留最近 3 份"));

        let mut brief_en = String::from("checkpoint");
        let mut goal_en = String::from("Clean backups");
        apply_resume_extra_instruction(
            &mut brief_en,
            &mut goal_en,
            Some("Keep latest 3"),
            Lang::En,
        );
        assert!(brief_en.contains("[Additional user requirement]"));
        assert!(goal_en.contains("Additional requirement: Keep latest 3"));

        // 空白补充不修改原检查点与目标
        let mut brief_empty = String::from("orig");
        let mut goal_empty = String::from("goal");
        apply_resume_extra_instruction(&mut brief_empty, &mut goal_empty, Some("   "), Lang::Zh);
        assert_eq!(brief_empty, "orig");
        assert_eq!(goal_empty, "goal");
    }
}
