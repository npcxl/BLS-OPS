/// 用量归到 taskId：每请求累计、工具次数、构成与目标都在快照里。
#[tokio::test]
async fn usage_is_attributed_to_the_task_and_accumulates() {
    // 用原生调用：结果以 `role: tool` 回灌，才测得到 tools 这一类构成。
    let io = FakeIo {
        replies: Mutex::new(VecDeque::from(vec![
            FakeReply::Native {
                id: "c1".to_string(),
                name: "run_shell".to_string(),
                arguments: r#"{"command":"uname -a"}"#.to_string(),
            },
            FakeReply::Text("完成。".to_string()),
        ])),
        executed: Mutex::new(Vec::new()),
        events: Arc::new(Mutex::new(Vec::new())),
        sent: Mutex::new(Vec::new()),
        connected: true,
        server_ok: true,
        failures: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "完成。");

    let context = handle.snapshot().context.expect("应当记录上下文用量");
    assert_eq!(context.goal, "处理这台机器");
    let events = io.events.lock().unwrap();
    let receipts: Vec<_> = events
        .iter()
        .filter(|e| e.kind == "model_usage")
        .map(|e| e.context.as_ref().unwrap().cumulative.requests)
        .collect();
    assert_eq!(receipts, [1, 2]);
    assert_eq!(context.cumulative.requests, 2, "工具轮 + 收尾轮");
    let rows = &context.cumulative.by_model;
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].estimated);
    assert_eq!((rows[0].input_tokens, rows[0].output_tokens), (120, 18));
    assert!(rows[1].estimated);
    assert_eq!(context.cumulative.input_tokens, 120 + rows[1].input_tokens);
    assert_eq!(context.cumulative.output_tokens, 18 + rows[1].output_tokens);
    assert!(context.cumulative.input_tokens > 0);
    assert!(context.cumulative.output_tokens > 0);
    assert_eq!(context.tool_calls, 1);
    assert!(context.breakdown.system > 0);
    assert!(context.breakdown.history > 0);
    assert!(context.breakdown.tools > 0);
}

/// 续跑同一个 taskId 时，累计用量从 carry_usage 接着加，不重新从 0 开始。
#[tokio::test]
async fn carried_usage_continues_on_the_same_task() {
    let io = FakeIo::new(&["继续。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.carry_usage = Some(TokenUsage {
        requests: 4,
        input_tokens: 1000,
        output_tokens: 200,
        ..Default::default()
    });

    run_loop(&handle, &input, &io, None, None).await.unwrap();
    let context = handle.snapshot().context.expect("应当记录上下文用量");
    assert_eq!(context.cumulative.requests, 5);
    assert_eq!(context.cumulative.by_model[0].requests, 4);
    assert!(context.cumulative.by_model[0].estimated);
    assert!(context.cumulative.input_tokens > 1000);
    assert!(context.cumulative.output_tokens > 200);
}

/// 混合目标：不能因为一个"只查"就把整条消息锁成只读，也不能因为一个
/// "重启"就把纯查询当成改动。
#[test]
fn query_scope_handles_mixed_goals_instead_of_one_keyword() {
    let turn = |text: &str| AgentTurn {
        role: "user".to_string(),
        content: text.to_string(),
    };
    // 明确要改另一项 → 整体不是只查询（写操作照常走权限，由用户决定）。
    assert!(!is_query_only(&[turn(
        "只查 nginx 的状态，然后重启 api 服务"
    )]));
    assert!(!is_query_only(&[turn("先查一下磁盘占用，再清理旧日志")]));
    assert!(!is_query_only(&[turn("查看日志并删除旧文件")]));
    assert!(!is_query_only(&[turn("看看状态，然后把旧日志清掉")]));
    // 动词只是宾语 / 被否定 → 仍然是纯查询。
    assert!(is_query_only(&[turn("查一下最近的重启记录")]));
    assert!(is_query_only(&[turn("只查 nginx 状态")]));
    assert!(is_query_only(&[turn("不要重启 nginx，先看看状态")]));
    assert!(is_query_only(&[turn("不要动任何东西，只读检查")]));
}

/// AI 声明"只读"但命令里有写：平台把冲突回给模型，不直接问用户。
#[tokio::test]
async fn a_read_declaration_on_a_write_command_is_bounced_back() {
    let io = FakeIo {
        replies: Mutex::new(VecDeque::from(vec![
            FakeReply::Native {
                id: "call_1".to_string(),
                name: "run_shell".to_string(),
                arguments:
                    r#"{"command":"rm -f /srv/app/x","intent":"read","purpose":"看看目录"}"#
                        .to_string(),
            },
            FakeReply::Native {
                id: "call_2".to_string(),
                name: "run_shell".to_string(),
                // 改成真的只读，并且这次声明对得上。
                arguments: r#"{"command":"docker ps","intent":"read","purpose":"列出容器"}"#
                    .to_string(),
            },
            FakeReply::Text("容器正常。".to_string()),
        ])),
        executed: Mutex::new(Vec::new()),
        events: Arc::new(Mutex::new(Vec::new())),
        sent: Mutex::new(Vec::new()),
        connected: true,
        server_ok: true,
        failures: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "容器正常。");

    let executed = io.executed();
    assert_eq!(executed.len(), 1, "写命令不该被执行：{executed:?}");
    assert!(executed[0].contains("docker ps"), "{executed:?}");

    let sent = io.sent.lock().expect("sent");
    let tool_text = sent
        .iter()
        .flatten()
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("tool"))
        .filter_map(|message| message.get("content").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(tool_text.contains("intent=read"), "{tool_text}");
    assert!(tool_text.contains("写操作"), "{tool_text}");
    assert!(!io.kinds().contains(&"approval_required".to_string()));

    /*
     * 打回是**内部纠错**：命令没执行，步骤不能落成用户可见的"执行失败"，
     * 否则聊天里会刷一张红色失败卡，看起来像服务器报错。
     */
    let steps = handle.snapshot().steps;
    assert_eq!(steps[0].state, "skipped");
    assert_eq!(steps[0].category, Some(StepCategory::Internal));
    assert!(
        steps.iter().all(|step| step.state != "failed"),
        "内部纠错不能标成失败：{steps:?}"
    );
}

/// 看不懂的命令**先打回给模型**（不直接弹确认）；模型改成只读命令后正常执行。
#[tokio::test]
async fn unclear_commands_are_bounced_back_to_the_model_before_asking() {
    let io = FakeIo {
        replies: Mutex::new(VecDeque::from(vec![
            FakeReply::Native {
                id: "call_1".to_string(),
                name: "run_shell".to_string(),
                arguments: r#"{"command":"frobnicate --do-stuff"}"#.to_string(),
            },
            FakeReply::Native {
                id: "call_2".to_string(),
                name: "run_shell".to_string(),
                arguments: r#"{"command":"docker ps"}"#.to_string(),
            },
            FakeReply::Text("容器正常。".to_string()),
        ])),
        executed: Mutex::new(Vec::new()),
        events: Arc::new(Mutex::new(Vec::new())),
        sent: Mutex::new(Vec::new()),
        connected: true,
        server_ok: true,
        failures: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "容器正常。");

    // 只有第二条（只读）真的下发；看不懂的那条被拦下。
    let executed = io.executed();
    assert_eq!(executed.len(), 1, "{executed:?}");
    assert!(executed[0].contains("docker ps"), "{executed:?}");

    // 模型拿到了原因和片段，而且**没有**弹确认打扰用户。
    let sent = io.sent.lock().expect("sent");
    let tool_text = sent
        .iter()
        .flatten()
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("tool"))
        .filter_map(|message| message.get("content").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(tool_text.contains("无法判断"), "{tool_text}");
    assert!(tool_text.contains("frobnicate"), "{tool_text}");
    assert!(!io.kinds().contains(&"approval_required".to_string()));

    // 同样是内部纠错：保留完整原因，但不显示成服务器执行失败。
    let steps = handle.snapshot().steps;
    assert_eq!(steps[0].state, "skipped");
    assert_eq!(steps[0].category, Some(StepCategory::Internal));
    assert!(
        steps[0].stderr.contains("无法判断"),
        "{:?}",
        steps[0].stderr
    );
}

/// 范围判据只看最后一条**真人**消息；平台回执不改变范围。
#[test]
fn query_scope_follows_the_last_human_message() {
    let turn = |text: &str| AgentTurn {
        role: "user".to_string(),
        content: text.to_string(),
    };
    assert!(is_query_only(&[turn("查一下当前跑了哪些服务")]));
    assert!(is_query_only(&[turn("看看 nginx 状态，不要改")]));
    assert!(!is_query_only(&[turn("重启 OPS 服务")]));
    assert!(!is_query_only(&[turn("查一下然后重启 nginx")]));
    assert!(is_query_only(&[
        turn("查一下当前跑了哪些服务"),
        turn("【执行结果】\n命令已执行"),
    ]));
}

/// 原生 `tool_calls`（标准 function calling）走同一条执行路径，
/// 结果必须以 `role: tool` + 原 call id 回灌。
#[tokio::test]
async fn native_tool_calls_run_and_feed_back_as_tool_messages() {
    let io = FakeIo {
        replies: Mutex::new(VecDeque::from(vec![
            FakeReply::Native {
                id: "call_abc".to_string(),
                name: "run_shell".to_string(),
                arguments: r#"{"command":"uname -a"}"#.to_string(),
            },
            FakeReply::Text("机器正常。".to_string()),
        ])),
        executed: Mutex::new(Vec::new()),
        events: Arc::new(Mutex::new(Vec::new())),
        sent: Mutex::new(Vec::new()),
        connected: true,
        server_ok: true,
        failures: Mutex::new(Vec::new()),
    };
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "机器正常。");
    assert_eq!(io.executed().len(), 1);
    assert_eq!(handle.snapshot().steps[0].call_id, "call_abc");
    let roles = io.last_roles();
    assert!(
        roles.contains(&"tool".to_string()),
        "原生调用必须用 role: tool 回灌：{roles:?}"
    );
}

#[tokio::test]
async fn ask_user_waits_pauses_execution_and_continues_with_the_answer() {
    let io = FakeIo::new(&[ASK_CALL, "按生产环境继续。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    answer_later(
        handle.clone(),
        vec!["prod".to_string()],
        Some("  先看最近一小时  ".to_string()),
    );

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "按生产环境继续。");
    // 问题不是命令：挂起期间什么都不能下发。
    assert!(io.executed().is_empty());
    let kinds = io.kinds();
    assert!(kinds.contains(&"question_required".to_string()));
    assert!(kinds.contains(&"question_answered".to_string()));
    // 回答（选项 id + 自定义文字）必须回灌给模型。
    let sent = io.last_messages();
    let text = serde_json::to_string(&sent).unwrap();
    assert!(text.contains("prod"), "{text}");
    assert!(text.contains("先看最近一小时"), "{text}");
    assert!(handle.snapshot().pending_question.is_none());
}

#[tokio::test]
async fn an_invalid_question_is_returned_to_the_model_without_pausing() {
    let bad = r#"<tool name="ask_user">{"question":"","kind":"single","options":[],"allowCustom":false}</tool>"#;
    let io = FakeIo::new(&[bad, "我改成一句普通回答。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "我改成一句普通回答。");
    assert!(!io.kinds().contains(&"question_required".to_string()));
    assert!(handle.snapshot().pending_question.is_none());
}

/// 确认卡倒计时以后端为准：事件与快照带**同一个**截止时刻，
/// 且 = 挂起时刻 + APPROVAL_SECONDS（重进恢复时不能重新起算 5 分钟）。
#[tokio::test]
async fn pending_approval_carries_a_shared_deadline() {
    let io = FakeIo::new(&[WRITE_CALL, "好的，改完了。", READ_CALL, "验证通过。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    let probe = handle.clone();
    let observed = tokio::spawn(async move {
        for _ in 0..400 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if let Some(pending) = probe.snapshot().pending_approval {
                let resolved = probe.resolve_approval("call-0-0", true);
                return (pending.deadline, resolved);
            }
        }
        panic!("确认一直没有挂起");
    });

    let before = crate::db::AppDb::now();
    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    let (deadline, resolved) = observed.await.unwrap();
    assert!(resolved);

    let span = (super::super::protocol::APPROVAL_SECONDS as i64) * 1000;
    assert!(deadline >= before + span, "deadline 早于挂起时刻 + 5min");
    assert!(
        deadline <= crate::db::AppDb::now() + span,
        "deadline 晚于现在 + 5min"
    );
    let event_deadline = io
        .events
        .lock()
        .unwrap()
        .iter()
        .find(|event| event.kind == "approval_required")
        .and_then(|event| event.deadline);
    assert_eq!(
        event_deadline,
        Some(deadline),
        "事件与快照必须是同一个截止时刻"
    );
}

/* ---------------- MAX 强制计划 / 执行前说明 ---------------- */

const PLAN_CALL: &str = r#"<tool name="submit_plan">{"understanding":"查机器","summary":"先探查","steps":[{"id":"s1","title":"检查机器","action":"uname -a","verify":"拿到内核信息","kind":"probe"}]}</tool>"#;
const STEP_READ_CALL: &str =
    r#"<tool name="run_shell">{"command":"uname -a","step":"s1"}</tool>"#;
const STEP_WRITE_CALL: &str =
    r#"<tool name="run_shell">{"command":"systemctl restart nginx","step":"s1"}</tool>"#;

#[tokio::test]
async fn adaptive_plan_allows_simple_reads_without_a_plan() {
    let io = FakeIo::new(&[READ_CALL, "完成。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(io.executed().len(), 1);
    assert!(handle.snapshot().plan.is_none());
}

#[tokio::test]
async fn adaptive_plan_tracks_an_explicit_plan_and_its_step() {
    let io = FakeIo::new(&[PLAN_CALL, STEP_READ_CALL, "完成。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(io.executed().len(), 1);
    assert_eq!(handle.snapshot().plan.unwrap().steps[0].state, "done");
    assert!(io.kinds().contains(&"plan_updated".to_string()));
}

#[tokio::test]
async fn revising_a_plan_keeps_the_latest_tool_result() {
    let io = FakeIo::new(&[PLAN_CALL, STEP_READ_CALL, PLAN_CALL, "检查完成。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.plan_required = true;

    run_loop(&handle, &input, &io, None, None).await.unwrap();
    let plan = handle.snapshot().plan.expect("plan should be present");
    assert_eq!(plan.revision, 2);
    assert_eq!(plan.steps[0].state, "done");
}

/// MAX：计划之前任何工具都不下发；提交后带 step 的工具才执行。
#[tokio::test]
async fn max_tools_wait_for_a_plan_and_then_run_the_step() {
    let io = FakeIo::new(&[READ_CALL, PLAN_CALL, STEP_READ_CALL, "机器是 Linux。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.plan_required = true;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "机器是 Linux。");
    assert_eq!(io.executed().len(), 1, "计划前的那条命令绝不能下发");
    assert!(
        io.kinds().contains(&"plan_updated".to_string()),
        "计划提交与状态变化都要推给界面"
    );
    let plan = handle.snapshot().plan.expect("快照里要有计划");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].state, "done", "工具成功后计划步骤才算完成");

    let started = io
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.kind == "tool_started")
        .last()
        .cloned()
        .expect("应当有 tool_started");
    assert_eq!(started.plan_step_id.as_deref(), Some("s1"));
    assert_eq!(started.group_id.as_deref(), Some("p-s1"));
    // 模型只发了工具、没有正文：执行器补一句说明，且与工具同组。
    assert!(started.note.is_some(), "无正文时要有执行前说明");
}

/// 计划里不存在的 step id：命令不下发，计划状态不动。
#[tokio::test]
async fn a_tool_with_an_unknown_step_is_not_executed() {
    let io = FakeIo::new(&[
        PLAN_CALL,
        r#"<tool name="run_shell">{"command":"uname -a","step":"s9"}</tool>"#,
        "没有执行。",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.plan_required = true;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "没有执行。");
    assert!(io.executed().is_empty(), "未知步骤的命令不能执行");
    assert_eq!(handle.snapshot().plan.unwrap().steps[0].state, "pending");
    assert!(
        io.last_messages().iter().any(|message| message["content"]
            .as_str()
            .unwrap_or("")
            .contains("缺少有效的 step")),
        "要给模型明确原因"
    );
}

/// 连续几轮都直接调工具：说明只出现一次，组 id 保持不变。
#[tokio::test]
async fn a_tool_only_run_gets_one_preamble_for_the_whole_group() {
    let io = FakeIo::new(&[READ_CALL, READ_CALL, "完成。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(io.executed().len(), 2);
    let started: Vec<_> = io
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.kind == "tool_started")
        .cloned()
        .collect();
    assert_eq!(started.len(), 2);
    assert!(started[0].note.is_some(), "第一组要有执行前说明");
    assert!(started[1].note.is_none(), "同一组不能重复说明");
    assert_eq!(started[0].group_id, started[1].group_id);
}

#[tokio::test]
async fn long_tool_run_refreshes_stages_and_reviews_the_plan_once() {
    let mut replies: Vec<String> = (0..9)
        .map(|index| {
            format!(r#"<tool name="run_shell">{{"command":"ls /tmp/step-{index}"}}</tool>"#)
        })
        .collect();
    replies.push("完成。".to_string());
    let reply_refs: Vec<&str> = replies.iter().map(String::as_str).collect();
    let io = FakeIo::new(&reply_refs);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    let steps = handle.snapshot().steps;
    assert_eq!(steps.len(), 9);
    assert_eq!(steps[0].group_id, steps[7].group_id);
    assert_ne!(steps[0].group_id, steps[8].group_id);
    assert!(steps.iter().all(|step| step.plan_step_id.is_none()));
    let sent = io.sent.lock().unwrap();
    assert_eq!(sent.len(), 10);
    let reviews: Vec<_> = sent
        .iter()
        .enumerate()
        .filter(|(_, request)| request[0]["content"].as_str().unwrap().contains("阶段复核"))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(reviews, vec![6]);
}

/// 模型自己写了说明：执行器不再补一句。
#[tokio::test]
async fn model_text_replaces_the_generated_preamble() {
    let reply = format!("我先查看机器信息，确认系统版本。\n{READ_CALL}");
    let io = FakeIo::new(&[reply.as_str(), "机器正常。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    let started = io
        .events
        .lock()
        .unwrap()
        .iter()
        .find(|event| event.kind == "tool_started")
        .cloned()
        .expect("应当有 tool_started");
    assert!(started.group_id.is_some(), "说明与工具仍要共享组 id");
    assert!(started.note.is_none(), "已有模型说明就不再补");
}

/// 计划 + 写入审批：提交计划本身不弹确认，写入仍按原权限策略确认。
#[tokio::test]
async fn submitting_a_plan_does_not_bypass_write_approval() {
    let io = FakeIo::new(&[
        PLAN_CALL,
        STEP_WRITE_CALL,
        "改好了。",
        STEP_READ_CALL,
        "验证通过。",
    ]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    let mut input = loop_input(None);
    input.plan_required = true;
    // 第 0 轮是提交计划；写入在第 1 轮、步骤 index 0。
    decide_later(handle.clone(), "call-1-0", true);

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "验证通过。");
    assert_eq!(io.executed().len(), 2, "写入 + 只读验证");
    let approvals = io
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.kind == "approval_required")
        .count();
    assert_eq!(approvals, 1, "只有真实写入需要确认");
    assert_eq!(handle.snapshot().plan.unwrap().steps[0].state, "done");
}

#[tokio::test]
async fn a_separate_plan_check_only_completes_the_action_it_verifies() {
    let plan = r#"<tool name="submit_plan">{"steps":[{"id":"restart","title":"重启站点","action":"重启 nginx","verify":"服务恢复 active","kind":"action"},{"id":"verify-site","title":"验证站点","action":"检查状态","verify":"取得实际状态","kind":"probe"}]}</tool>"#;
    let restart = r#"<tool name="run_shell">{"command":"systemctl restart nginx","step":"restart"}</tool>"#;
    let linked = r#"<tool name="run_shell">{"command":"systemctl is-active nginx","step":"verify-site","verifies":"restart"}</tool>"#;
    let unrelated =
        r#"<tool name="run_shell">{"command":"uptime","step":"verify-site"}</tool>"#;

    for (inspect, expected_step, expected_outcome) in [
        (linked, "done", "verified"),
        (unrelated, "verifying", "partial"),
    ] {
        let io = FakeIo::new(&[plan, restart, inspect, "执行结束。", "改动缺少验收证据。"]);
        let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
        let mut input = loop_input(None);
        input.plan_required = true;
        decide_later(handle.clone(), "call-1-0", true);

        run_loop(&handle, &input, &io, None, None).await.unwrap();
        let snapshot = handle.snapshot();
        let plan = snapshot.plan.unwrap();
        assert_eq!(plan.step("restart").unwrap().state, expected_step);
        assert_eq!(plan.step("verify-site").unwrap().state, "done");
        assert_eq!(snapshot.outcome.unwrap().level, expected_outcome);
        assert_eq!(io.executed().len(), 2);
    }
}

/// 修订计划：同 id 保留已完成状态，未再提的已完成步骤也保留。
#[test]
fn plan_revisions_keep_completed_steps() {
    use super::super::protocol::{merge_plan, PlanDraft};

    let draft = |value: Value| serde_json::from_value::<PlanDraft>(value).unwrap();
    let first = merge_plan(
        None,
        draft(json!({
            "understanding": "检查并重启服务",
            "steps": [
                {"id":"s1","title":"检查配置","action":"nginx -t","verify":"语法通过","kind":"probe"},
                {"id":"s2","title":"重启","action":"systemctl restart nginx","verify":"服务 active","kind":"action"}
            ]
        })),
        100,
    )
    .unwrap();
    assert_eq!(first.revision, 1);
    let mut current = first;
    current.steps[0].state = "done".to_string();
    current.steps[0].evidence = Some("syntax is ok".to_string());

    let revised = merge_plan(
        Some(&current),
        draft(json!({
            "steps": [
                {"id":"s2","title":"重启","action":"systemctl restart nginx","verify":"服务 active","kind":"action"},
                {"id":"s3","title":"验证端口","action":"ss -ltnp","verify":"80 在监听","kind":"probe"}
            ]
        })),
        200,
    )
    .unwrap();
    assert_eq!(revised.revision, 2);
    let s1 = revised
        .steps
        .iter()
        .find(|step| step.id == "s1")
        .expect("完成记录要保留");
    assert_eq!(s1.state, "done");
    assert_eq!(s1.evidence.as_deref(), Some("syntax is ok"));
    assert!(revised.steps.iter().any(|step| step.id == "s3"));
}

#[tokio::test]
async fn show_service_list_with_reported_services_requires_probe_evidence_and_emits_card() {
    let report_call = r#"<tool name="show_service_list">{"type":"service-list.v1","title":"已发现服务","services":[{"name":"minio","kind":"process","status":"running","statusText":"检测到进程","summary":"监听 9000、9001 端口","target":{"type":"process"},"configPaths":["/etc/minio/minio.conf","../etc/shadow"],"ports":["9000/tcp"],"evidence":["ps aux","ss -tlnp"]}]}</tool>"#;
    let probe_call = r#"<tool name="run_shell">{"command":"ps aux | grep minio"}</tool>"#;
    let io = FakeIo::new(&[report_call, probe_call, report_call, "已完成 MinIO 核查。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.messages[0].content = "看看服务器上的 MinIO".to_string();
    let _ = run_loop(&handle, &input, &io, None, None).await;

    let snap = handle.snapshot();
    // 1) 首次在无探测证据前上报被拦截；执行 run_shell 成功后再次上报通过并写入快照。
    assert_eq!(snap.service_lists.len(), 1, "{:?}", snap.service_lists);
    let list = &snap.service_lists[0];
    assert_eq!(list.items.len(), 1);
    let item = &list.items[0];
    assert_eq!(item.name, "minio");
    assert_eq!(item.managed_label.as_deref(), Some("进程 · 待确认"));
    assert_eq!(item.config_paths, vec!["/etc/minio/minio.conf"]);
    assert_eq!(item.ports, vec!["9000/tcp"]);
    assert_eq!(item.evidence, vec!["ps aux", "ss -tlnp"]);

    // 2) 确认第一次无证据调用确实被退回给模型而不是静默发布。
    let all_messages = serde_json::to_string(&io.last_messages()).unwrap_or_default();
    assert!(
        all_messages.contains("实际核查服务器状态")
            || all_messages.contains("verify server state"),
        "missing evidence gate feedback in conversation: {all_messages}"
    );
    // 3) 确认事件流只发出了 1 次 service_list 事件。
    let service_list_events = io
        .kinds()
        .into_iter()
        .filter(|k| k == "service_list")
        .count();
    assert_eq!(service_list_events, 1);
}
