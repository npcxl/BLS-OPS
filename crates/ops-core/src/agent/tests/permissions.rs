/// 等循环挂起后表态（循环先登记再发事件，所以轮询是稳妥的握手方式）。
fn decide_later(handle: Arc<AgentHandle>, call_id: &'static str, allow: bool) {
    tokio::spawn(async move {
        for _ in 0..400 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if handle.resolve_approval(call_id, allow) {
                return;
            }
        }
    });
}

/// 连续允许接下来两次挂起（callId 随轮次变化，测试不硬编码）。
fn allow_two_later(handle: Arc<AgentHandle>) {
    tokio::spawn(async move {
        let mut resolved = 0u8;
        for _ in 0..800 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if let Some(call_id) = handle.pending_approval() {
                if handle.resolve_approval(&call_id, true) {
                    resolved += 1;
                    if resolved >= 2 {
                        return;
                    }
                }
            }
        }
    });
}

fn cancel_later(handle: Arc<AgentHandle>) {
    tokio::spawn(async move {
        for _ in 0..400 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if handle.pending_approval().is_some() {
                handle.cancel().cancel();
                return;
            }
        }
    });
}

/// 等循环挂起问题后提交回答（questionId 由后端生成，测试不硬编码）。
fn answer_later(handle: Arc<AgentHandle>, selected: Vec<String>, custom: Option<String>) {
    tokio::spawn(async move {
        for _ in 0..400 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if let Some(question) = handle.pending_question() {
                let answer = question
                    .validate_answer(&selected, custom.as_deref())
                    .expect("测试回答应通过校验");
                if handle.resolve_answer(&question.question_id, answer) {
                    return;
                }
            }
        }
    });
}

/// 等循环挂起后补一句要求（模拟用户在执行中改方向）。
fn steer_later(handle: Arc<AgentHandle>, text: &'static str) {
    tokio::spawn(async move {
        for _ in 0..400 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if handle.pending_approval().is_some() {
                assert!(!handle.push_steer(text));
                let call = handle.pending_approval().expect("approval still pending");
                assert!(handle.resolve_approval(&call, false));
                return;
            }
        }
    });
}

const ASK_CALL: &str = r#"<tool name="ask_user">{"question":"查哪些环境？","kind":"multi","options":[{"id":"prod","label":"生产"},{"id":"test","label":"测试"}],"allowCustom":true}</tool>"#;
const READ_CALL: &str = r#"<tool name="run_shell">{"command":"uname -a"}</tool>"#;
const WRITE_CALL: &str =
    r#"<tool name="run_shell">{"command":"systemctl restart nginx"}</tool>"#;
const SUDO_CALL: &str =
    r#"<tool name="run_shell">{"command":"sudo systemctl restart nginx"}</tool>"#;
const UNZIP_CALL: &str =
    r#"<tool name="run_shell">{"command":"unzip -o /tmp/dist.zip -d /srv/app/staging"}</tool>"#;
const UNZIP_EQUIVALENT_CALL: &str = r#"<tool name="run_shell">{"command":"cd /srv/app && unzip -o /tmp/dist.zip -d staging"}</tool>"#;
const UNZIP_ONLINE_CALL: &str =
    r#"<tool name="run_shell">{"command":"unzip -o /tmp/dist.zip -d /srv/app/online"}</tool>"#;

#[tokio::test]
async fn a_read_command_runs_without_asking_and_reports_back() {
    let io = FakeIo::new(&[READ_CALL, "是一台 Linux 机器。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "是一台 Linux 机器。");
    // 只读命令自动执行一次，且真的发到了会话上。
    assert_eq!(io.executed().len(), 1);
    assert!(io.executed()[0].contains("uname -a"));
    let steps = handle.snapshot().steps;
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].risk, "read");
    assert_eq!(steps[0].state, "success");
    // 事件按顺序：开始 → 结束，且没有确认。
    let kinds = io.kinds();
    assert!(kinds.contains(&"tool_started".to_string()));
    assert!(kinds.contains(&"tool_finished".to_string()));
    assert!(!kinds.contains(&"approval_required".to_string()));
}

#[tokio::test]
async fn read_only_mode_rejects_writes_without_asking() {
    let io = FakeIo::new(&[WRITE_CALL, "那我只查状态。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.permission_mode = crate::agent::PermissionMode::ReadOnly;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert!(io.executed().is_empty(), "只读模式绝不下发写命令");
    assert!(
        !io.kinds().contains(&"approval_required".to_string()),
        "只读模式不产生审批"
    );
    let steps = handle.snapshot().steps;
    assert_eq!(steps[0].state, "failed");
    // 被权限拦下：可见，但不是"执行失败"。
    assert_eq!(steps[0].category, Some(StepCategory::Denied));
    assert!(
        steps[0].stderr.contains("只读"),
        "失败原因要说清：{}",
        steps[0].stderr
    );
    assert_eq!(content, "那我只查状态。");
}

#[tokio::test]
async fn a_denied_write_never_reaches_the_server() {
    let io = FakeIo::new(&[WRITE_CALL, "好的，我不改。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", false);

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(result.is_ok(), "{result:?}");
    assert!(io.executed().is_empty(), "用户拒绝后绝不执行");
    let steps = handle.snapshot().steps;
    assert_eq!(steps[0].state, "failed");
    // 用户拒绝：可见，但类别是"被拦下"，不是服务器执行失败。
    assert_eq!(steps[0].category, Some(StepCategory::Denied));
    assert_eq!(steps[0].blocked.as_deref(), Some("user_denied"));
    assert!(steps[0].stderr.contains("拒绝"), "{}", steps[0].stderr);
    // 拒绝不是失败：模型拿到原因后可以换方案，循环继续到最终答复。
    assert_eq!(result.unwrap(), "好的，我不改。");
}

#[tokio::test]
async fn equivalent_unzip_commands_are_confirmed_and_executed_once() {
    let io = FakeIo::new(&[
        UNZIP_CALL,
        UNZIP_EQUIVALENT_CALL,
        "解压完成，已做只读验证。",
        READ_CALL,
        "验证完成。",
    ]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", true);

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert!(content.contains("验证完成") || content.contains("解压完成"));
    assert_eq!(
        io.executed()
            .iter()
            .filter(|command| command.contains("unzip"))
            .count(),
        1,
        "等价写法只执行一次"
    );
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        1,
        "同一个解压操作只确认一次"
    );
    let steps = handle.snapshot().steps;
    let reused = steps
        .iter()
        .find(|step| {
            step.summary
                .as_deref()
                .is_some_and(|summary| summary.contains("复用"))
        })
        .expect("第二个等价解压应复用结果");
    assert_eq!(reused.state, "success");
}

#[tokio::test]
async fn changing_the_unzip_target_asks_again_and_explains_the_change() {
    let io = FakeIo::new(&[
        UNZIP_CALL,
        UNZIP_ONLINE_CALL,
        "已改为解压到线上目录。",
        READ_CALL,
        "验证完成。",
    ]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    allow_two_later(handle.clone());

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert!(content.contains("线上") || content.contains("验证完成"));
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        2,
        "目标目录变了，必须重新确认"
    );
    let steps = handle.snapshot().steps;
    let second = steps
        .iter()
        .find(|step| step.command.contains("online"))
        .unwrap();
    assert!(
        second
            .impact
            .as_deref()
            .is_some_and(|impact| impact.contains("目标目录从")),
        "新确认卡要说明目标变化：{:?}",
        second.impact
    );
}

#[tokio::test]
async fn a_failed_unzip_returns_the_real_error_and_allows_one_retry() {
    let io = FakeIo::new(&[
        UNZIP_CALL,
        UNZIP_EQUIVALENT_CALL,
        "第一次失败，重试成功。",
        READ_CALL,
        "验证完成。",
    ]);
    io.failures
        .lock()
        .expect("failures")
        .push("unzip".to_string());
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", true);

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert!(content.contains("验证完成") || content.contains("重试成功"));
    let unzip_runs = io
        .executed()
        .iter()
        .filter(|command| command.contains("unzip"))
        .count();
    assert_eq!(unzip_runs, 2, "失败后允许一次真实重试");
    let steps = handle.snapshot().steps;
    let first = steps.first().expect("first step");
    assert_eq!(first.state, "failed");
    // 真的执行过并返回非零：这是用户可见的真实失败。
    assert_eq!(first.category, Some(StepCategory::Executed));
    assert_eq!(first.exit_code, Some(1));
    assert!(first.stderr.contains("模拟失败"), "{}", first.stderr);
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        1,
        "重试同一操作不再重复确认"
    );
}

/// SSH 中断后的写操作结果不确定：必须先只读核对，核对前不允许自动重放。
#[tokio::test]
async fn an_uncertain_write_must_be_verified_before_it_is_retried() {
    let io = FakeIo::new(&[
        UNZIP_CALL,
        // 没有核对就重交等价命令：应当被拦下（不重复写）。
        UNZIP_EQUIVALENT_CALL,
        READ_CALL,
        // 核对后再重试：这次允许真正执行。
        UNZIP_EQUIVALENT_CALL,
        "已核对并完成。",
        // 写入后按平台要求补一次只读验证（只催一次）。
        READ_CALL,
        "验证完成。",
    ]);
    io.failures
        .lock()
        .expect("failures")
        .push("io:unzip".to_string());
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", true);

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    let executed = io.executed();
    assert!(
        result.is_ok(),
        "loop failed: {result:?}; executed={executed:?}"
    );
    let content = result.unwrap();
    assert!(content.contains("核对") || content.contains("完成"));

    // 第一次：连接中断；第二次：被"先核对"拦下；第三次（核对后）：正常执行。
    assert_eq!(
        io.executed()
            .iter()
            .filter(|command| command.contains("unzip"))
            .count(),
        2,
        "不确定的写操作不能自动重放：{:?}",
        io.executed()
    );
    let steps = handle.snapshot().steps;
    let blocked = steps
        .iter()
        .find(|step| step.category == Some(StepCategory::Internal))
        .expect("拦截应标记为内部调整");
    assert_eq!(
        blocked.blocked.as_deref(),
        Some("uncertain"),
        "内部拦截要带结构化原因，界面才能写清为什么没执行"
    );
    /*
     * 给模型看的指令不能变成步骤标题：`summary` 是界面上的操作名，
     * 一旦写进"请先做只读核对…"这类句子，用户会以为这是自己的操作。
     */
    assert!(
        blocked
            .summary
            .as_deref()
            .map(|text| !text.contains("请先"))
            .unwrap_or(true),
        "内部纠错的指令不能写进用户可见标题：{:?}",
        blocked.summary
    );
    assert!(
        blocked.stderr.contains("核对"),
        "完整原因仍要留在可展开的诊断里：{}",
        blocked.stderr
    );
}

#[tokio::test]
async fn a_denied_unzip_cannot_be_resubmitted_with_an_equivalent_command() {
    let io = FakeIo::new(&[UNZIP_CALL, UNZIP_EQUIVALENT_CALL, "好的，不执行解压。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", false);

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "好的，不执行解压。");
    assert!(
        io.executed()
            .iter()
            .all(|command| !command.contains("unzip")),
        "拒绝后等价写法也不能执行"
    );
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        1,
        "拒绝过的等价操作不再重新发起审批"
    );
}

#[tokio::test]
async fn an_approved_write_runs_exactly_once() {
    // 改写后执行器会催一次只读验证：补一条验证命令与最终答复。
    let io = FakeIo::new(&[WRITE_CALL, "已经重启。", READ_CALL, "验证通过：服务正常。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", true);

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert_eq!(result.unwrap(), "验证通过：服务正常。");
    let executed = io.executed();
    assert_eq!(
        executed
            .iter()
            .filter(|command| command.contains("systemctl restart nginx"))
            .count(),
        1,
        "确认之后只执行一次"
    );
    assert!(executed[0].contains("systemctl restart nginx"));
    assert_eq!(handle.snapshot().steps[0].risk, "write");
    assert_eq!(handle.snapshot().steps[0].state, "success");
}

fn outcome_step(index: u32, risk: &str, state: &str, command: &str) -> crate::agent::AgentStep {
    crate::agent::AgentStep {
        index,
        risk: risk.to_string(),
        state: state.to_string(),
        command: command.to_string(),
        ..Default::default()
    }
}

#[test]
fn a_write_without_a_later_read_is_only_partially_verified() {
    let steps = vec![
        outcome_step(0, "read", "success", "cat /etc/nginx/nginx.conf"),
        outcome_step(1, "write", "success", "systemctl restart nginx"),
    ];
    let outcome = evaluate_outcome(&steps, false, Lang::Zh).unwrap();
    assert_eq!(outcome.level, "partial");
    assert!(outcome.reason.contains("没有只读验证"));
    assert!(outcome
        .evidence
        .iter()
        .any(|item| item.contains("systemctl")));
}

#[test]
fn a_write_followed_by_a_read_is_verified() {
    let steps = vec![
        outcome_step(0, "write", "success", "systemctl restart nginx"),
        outcome_step(1, "read", "success", "systemctl status nginx"),
    ];
    let outcome = evaluate_outcome(&steps, false, Lang::Zh).unwrap();
    assert_eq!(outcome.level, "verified");
    assert!(outcome.evidence.iter().any(|item| item.contains("status")));
}

#[test]
fn a_query_without_any_step_has_no_server_evidence() {
    let outcome = evaluate_outcome(&[], true, Lang::Zh).unwrap();
    assert_eq!(outcome.level, "needs_info");
    assert!(outcome.reason.contains("没有执行任何只读检查"));
}

#[test]
fn a_trailing_failure_keeps_the_result_partial() {
    let steps = vec![
        outcome_step(0, "read", "success", "docker ps"),
        outcome_step(1, "read", "failed", "docker inspect ops-web"),
    ];
    let outcome = evaluate_outcome(&steps, false, Lang::Zh).unwrap();
    assert_eq!(outcome.level, "partial");
    assert!(outcome.reason.contains("最后一次失败"));
}

#[test]
fn a_failed_child_dispatch_keeps_the_parent_partial_even_after_a_later_read() {
    let mut dispatch = outcome_step(0, "read", "failed", "parallel_readonly_agents");
    dispatch.tool = "parallel_readonly_agents".into();
    let mut later_batch = outcome_step(1, "read", "success", "parallel_readonly_agents");
    later_batch.tool = "parallel_readonly_agents".into();
    let steps = vec![
        dispatch,
        later_batch,
        outcome_step(2, "read", "success", "curl -fsS localhost/health"),
    ];
    let outcome = evaluate_outcome(&steps, false, Lang::Zh).unwrap();
    assert_eq!(outcome.level, "partial");
    assert!(outcome.reason.contains("子任务"), "{}", outcome.reason);
}

#[test]
fn a_child_on_another_server_does_not_verify_a_parent_write() {
    let mut child = outcome_step(1, "read", "success", "");
    child.tool = "child_agent".into();
    child.server_id = Some("other-server".into());
    let steps = vec![
        outcome_step(0, "write", "success", "systemctl reload nginx"),
        child,
    ];
    let outcome = evaluate_outcome(&steps, false, Lang::En).unwrap();
    assert_eq!(outcome.level, "partial");
    assert!(outcome.reason.contains("no read-only verification"));
}

#[test]
fn stale_child_results_cannot_be_reported_as_verified_current_facts() {
    let mut dispatch = outcome_step(0, "read", "success", "parallel_readonly_agents");
    dispatch.tool = "parallel_readonly_agents".into();
    dispatch.stale = true;
    let steps = vec![
        dispatch,
        outcome_step(1, "read", "success", "curl -fsS localhost/health"),
    ];
    let outcome = evaluate_outcome(&steps, false, Lang::Zh).unwrap();
    assert_eq!(outcome.level, "partial");
    assert!(outcome.reason.contains("中断前"), "{}", outcome.reason);
}

#[tokio::test]
async fn a_steer_cannot_replace_a_pending_write_decision() {
    let io = FakeIo::new(&[WRITE_CALL, "操作已拒绝。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    steer_later(handle.clone(), "只看容器里的");
    let _ = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(io.executed().is_empty());
    assert!(!io.kinds().contains(&"approval_withdrawn".to_string()));
    assert!(!handle.has_steers());
    assert!(handle.pending_approval().is_none());
}

#[tokio::test]
async fn resuming_continues_step_indexes_after_the_checkpoint() {
    let io = FakeIo::new(&[READ_CALL, "从检查点继续完成。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.carry_steps = vec![outcome_step(0, "read", "success", "uname -a")];

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "从检查点继续完成。");
    let steps = handle.snapshot().steps;
    assert_eq!(steps.len(), 1);
    // 历史里已有 #1，新步骤必须从 #2 开始，不能按 index 覆盖旧步骤。
    assert_eq!(steps[0].index, 1);
}

#[tokio::test]
async fn finishing_after_a_write_asks_for_verification_once() {
    // 写入 → 模型直接收尾 → 执行器催一次只读验证 → 模型补验 → 才成功。
    // 验证必须是**针对同一服务**的只读查询；`uname -a` 不能证明 nginx 已恢复。
    let verify = r#"<tool name="run_shell">{"command":"systemctl status nginx"}</tool>"#;
    let io = FakeIo::new(&[WRITE_CALL, "改好了。", verify, "已验证：服务正常。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", true);

    let content = run_loop(&handle, &loop_input(None), &io, None, None)
        .await
        .unwrap();
    assert_eq!(content, "已验证：服务正常。");
    assert_eq!(io.executed().len(), 2, "改写后必须再跑一条只读验证");
    assert!(io.executed()[1].contains("systemctl status nginx"));
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.outcome.unwrap().level, "verified");
    // 催验证是追加给模型的要求，不是把任务判失败。
    assert!(!io.kinds().contains(&"failed".to_string()));
}

#[tokio::test]
async fn cancelling_while_waiting_stops_without_running_anything() {
    let io = FakeIo::new(&[WRITE_CALL]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    cancel_later(handle.clone());

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(
        matches!(result, Err(StopReason::Cancelled(ref message)) if message.contains("已停止")),
        "{result:?}"
    );
    assert!(io.executed().is_empty(), "取消后命令不能发出去");
    assert_eq!(handle.snapshot().steps[0].state, "failed");
}

#[tokio::test]
async fn the_round_limit_fails_and_names_the_last_command() {
    // 每一轮都只要工具，永远给不出结论。
    // 各轮命令必须不同：执行器有"同一命令不跑第二遍"的硬约束，
    // 重复命令会被跳过，测不到轮数上限。
    let io = FakeIo::new(&[
        READ_CALL,
        r#"<tool name="run_shell">{"command":"df -h"}</tool>"#,
        READ_CALL,
        r#"<tool name="run_shell">{"command":"df -h"}</tool>"#,
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let result = run_loop(&handle, &loop_input(Some(2)), &io, None, None).await;
    match result {
        Err(StopReason::Failed(message)) => {
            assert!(message.contains("轮"), "{message}");
            assert!(message.contains("df"), "要说清停在哪条命令：{message}");
        }
        other => panic!("应当是失败：{other:?}"),
    }
    assert_eq!(io.executed().len(), 2, "两轮各执行一条");
}

#[tokio::test]
async fn a_server_mismatch_refuses_before_running_anything() {
    let mut io = FakeIo::new(&[READ_CALL, "算了。"]);
    io.server_ok = false;
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(
        matches!(result, Err(StopReason::Failed(ref message)) if message.contains("不是")),
        "{result:?}"
    );
    assert!(io.executed().is_empty(), "服务器对不上就不许发命令");
}

#[tokio::test]
async fn sudo_is_refused_unless_the_user_allowed_it() {
    let io = FakeIo::new(&[SUDO_CALL, "需要你手动开权限。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(result.is_ok());
    assert!(io.executed().is_empty(), "sudo 默认禁用");
    assert!(handle.snapshot().steps[0].stderr.contains("sudo"));
}

#[tokio::test]
async fn broken_json_is_reported_to_the_model_and_the_loop_continues() {
    let io = FakeIo::new(&[
        r#"<tool name="run_shell">{not json}</tool>"#,
        "抱歉，重来。",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert_eq!(result.unwrap(), "抱歉，重来。");
    assert!(io.executed().is_empty());
    let steps = handle.snapshot().steps;
    // 参数错误是模型自己写错：内部纠正，不是服务器执行失败。
    assert_eq!(steps[0].state, "skipped");
    assert_eq!(steps[0].category, Some(StepCategory::Internal));
    assert!(steps[0].stderr.contains("JSON"), "{}", steps[0].stderr);
}

/// 「完全权限」：写操作**不再逐条确认**，但写文件仍然走备份命令。
#[tokio::test]
async fn full_permission_runs_writes_without_asking() {
    let io = FakeIo::new(&[WRITE_CALL, "已重启。", READ_CALL, "服务正常。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.auto_approve_writes = true;
    input.allow_sudo = true;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "服务正常。");
    assert_eq!(io.executed().len(), 2, "写操作 + 必要的只读验证");
    assert!(
        !io.kinds().contains(&"approval_required".to_string()),
        "完全权限下不该再弹确认"
    );
    assert_eq!(handle.snapshot().steps[0].state, "success");
}

#[tokio::test]
async fn full_permission_direct_file_write_uses_session_mode_and_backup() {
    let io = FakeIo::new(&[
        r#"<tool name="write_file">{"path":"/tmp/work-note.txt","content":"hello"}</tool>"#,
        "已写入。",
        READ_CALL,
        "已核对。",
    ]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.permission_mode = crate::agent::PermissionMode::Full;
    input.messages[0].content = "在 /tmp/work-note.txt 写入 hello".to_string();
    run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert!(io
        .executed()
        .iter()
        .any(|c| c.contains("work-note.txt.bls-bak.")));
    assert!(!io.kinds().iter().any(|kind| kind == "approval_required"));
    assert!(io.last_messages()[0]["content"]
        .as_str()
        .unwrap()
        .contains("当前会话：完全访问"));
}

/// 完全权限：解压发布包属于日常部署，直接执行。
#[tokio::test]
async fn full_permission_runs_routine_unzip_without_asking() {
    let io = FakeIo::new(&[UNZIP_CALL, "解压完成。", READ_CALL, "验证完成。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.auto_approve_writes = true;
    input.allow_sudo = true;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert!(content.contains("验证完成") || content.contains("解压完成"));
    assert_eq!(
        io.executed()
            .iter()
            .filter(|command| command.contains("unzip"))
            .count(),
        1
    );
    assert!(
        !io.kinds().contains(&"approval_required".to_string()),
        "日常解压不该再弹确认"
    );
}

/// 只读查询在两种权限下都是零确认（完全权限也不会把查询变成确认）。
#[tokio::test]
async fn read_only_queries_never_ask_even_under_full_permission() {
    let io = FakeIo::new(&[READ_CALL, "已列出。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.auto_approve_writes = true;
    input.allow_sudo = true;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "已列出。");
    assert_eq!(io.executed().len(), 1, "只读查询应直接执行");
    assert!(
        !io.kinds().contains(&"approval_required".to_string()),
        "只读查询不该弹确认"
    );
}

/// 「完全权限」也不能跳过防火墙这类可能失联的严重操作。
#[tokio::test]
async fn full_permission_still_confirms_firewall_changes() {
    let io = FakeIo::new(&[
        r#"<tool name="run_shell">{"command":"iptables -F"}</tool>"#,
        "已清空防火墙规则。",
        READ_CALL,
        "规则已确认。",
    ]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", true);
    let mut input = loop_input(None);
    input.auto_approve_writes = true;
    input.allow_sudo = true;

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "规则已确认。");
    assert_eq!(io.executed().len(), 2, "危险操作 + 必要的只读验证");
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        1,
        "完全权限下严重操作仍要确认一次"
    );
}

/// 普通权限：危险操作只问一次；拒绝后绝不执行。
#[tokio::test]
async fn danger_needs_one_confirmation_under_normal_permission() {
    let io = FakeIo::new(&[
        r#"<tool name="run_shell">{"command":"iptables -F"}</tool>"#,
        "好的，不改防火墙。",
    ]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", false);

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(result.is_ok());
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        1,
        "同一次操作只问一次"
    );
    assert!(io.executed().is_empty(), "危险操作被拒绝后不能执行");
}

/// 查询范围由后端从最后一条用户消息推导：查询里出现写操作直接拦下，不弹确认。
#[tokio::test]
async fn query_scope_blocks_writes_without_asking() {
    let io = FakeIo::new(&[WRITE_CALL, "只查到 nginx 在跑。"]);
    let handle = AgentHandle::new(loop_snapshot(), AiCancel::new());
    let mut input = loop_input(None);
    input.messages = vec![AgentTurn {
        role: "user".to_string(),
        content: "查一下当前跑了哪些服务".to_string(),
    }];

    let content = run_loop(&handle, &input, &io, None, None).await.unwrap();
    assert_eq!(content, "只查到 nginx 在跑。");
    assert!(io.executed().is_empty(), "只查询任务不许执行写操作");
    assert!(
        !io.kinds().contains(&"approval_required".to_string()),
        "只查询任务零确认"
    );
    assert_eq!(handle.snapshot().steps[0].state, "skipped");
}

/// 拒绝过的操作换一种写法也不再问：直接拦下。
#[tokio::test]
async fn denied_operation_is_not_asked_twice_with_a_different_spelling() {
    let io = FakeIo::new(&[UNZIP_CALL, UNZIP_EQUIVALENT_CALL, "好的，不解压这个包。"]);
    let handle = Arc::new(AgentHandle::new(loop_snapshot(), AiCancel::new()));
    decide_later(handle.clone(), "call-0-0", false);

    let result = run_loop(&handle, &loop_input(None), &io, None, None).await;
    assert!(result.is_ok());
    assert_eq!(
        io.kinds()
            .iter()
            .filter(|kind| kind.as_str() == "approval_required")
            .count(),
        1,
        "同一操作只问一次"
    );
    assert!(io.executed().is_empty(), "被拒绝的操作换写法也不能执行");
}

#[test]
fn directory_receipt_needs_a_successful_check_of_the_exact_directory() {
    let shell = |index, risk: &str, command: &str| {
        let mut step = outcome_step(index, risk, "success", command);
        step.tool = "run_shell".into();
        step
    };
    let verified = |write, check| {
        evaluate_outcome(&[write, check], false, Lang::En)
            .unwrap()
            .level
            == "verified"
    };
    let mkdir = || shell(0, "write", "mkdir /var/tmp/output");
    let check = || shell(1, "read", "test -d /var/tmp/output");
    assert!(verified(mkdir(), check()));
    let mut listing = shell(1, "read", "ls -ld /var/tmp/output");
    listing.stdout = "drwxr-xr-x 2 user group 4096 Jan 1 00:00 /var/tmp/output\n".into();
    assert!(verified(mkdir(), listing.clone()));
    listing.stdout = "-rw-r--r-- 1 user group 0 Jan 1 00:00 /var/tmp/output\n".into();
    assert!(!verified(mkdir(), listing));
    for command in [
        "test -d /var/tmp/output2",
        "echo /var/tmp/output",
        "test -d /var/tmp/output || true",
        "test -d /var/tmp/output\ntrue",
    ] {
        assert!(!verified(mkdir(), shell(1, "read", command)));
    }
    for path in ["/tmp/$USER", "/tmp/../etc", "/tmp/a /tmp/b", "/tmp/a;true"] {
        assert!(!verified(
            shell(0, "write", &format!("mkdir {path}")),
            shell(1, "read", &format!("test -d {path}"))
        ));
    }
    let mut other = check();
    other.server_id = Some("other".into());
    assert!(!verified(mkdir(), other));
    let mut failed = check();
    failed.state = "failed".into();
    assert!(!verified(mkdir(), failed));
}
