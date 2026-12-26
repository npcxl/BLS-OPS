/// 文件变更审阅：预览 / 外部改动 / 回读 / 失败 / 未采集（独立子模块，见
/// `src/agent/tests/change_tests.rs`）。
#[test]
fn question_answers_follow_single_multi_and_custom_rules() {
    let question = super::protocol::PendingQuestion {
        question_id: "q1".to_string(),
        task_id: "task".to_string(),
        workspace_id: None,
        server_id: None,
        question: "选哪个？".to_string(),
        kind: "single".to_string(),
        options: vec![
            super::protocol::QuestionOption {
                id: "a".to_string(),
                label: "A".to_string(),
            },
            super::protocol::QuestionOption {
                id: "b".to_string(),
                label: "B".to_string(),
            },
        ],
        allow_custom: true,
        deadline: i64::MAX,
    };
    assert_eq!(
        question
            .validate_answer(&["a".to_string()], None)
            .unwrap()
            .selected,
        vec!["a".to_string()]
    );
    assert_eq!(
        question
            .validate_answer(&[], Some("  自定义  "))
            .unwrap()
            .custom,
        Some("自定义".to_string())
    );
    assert!(question
        .validate_answer(&["a".to_string()], Some("x"))
        .is_err());
    assert!(question.validate_answer(&[], None).is_err());
    assert!(question
        .validate_answer(&["missing".to_string()], None)
        .is_err());

    let multi = super::protocol::PendingQuestion {
        kind: "multi".to_string(),
        ..question
    };
    let both = multi
        .validate_answer(
            &["a".to_string(), "b".to_string(), "a".to_string()],
            Some("补充"),
        )
        .unwrap();
    assert_eq!(both.selected, vec!["a", "b"]);
    assert_eq!(both.custom.as_deref(), Some("补充"));
    assert!(multi.validate_answer(&[], None).is_err());
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod change_tests;

#[cfg(test)]
mod permission_decision_tests {
    use super::super::runner::{permission_decision, PermissionDecision, PermissionMode};
    use super::plan_tool;
    use serde_json::json;

    fn read() -> super::super::tools::PlannedTool {
        plan_tool("read_file", &json!({"path": "/tmp/a"}), "/tmp", 1).unwrap()
    }

    fn write() -> super::super::tools::PlannedTool {
        plan_tool(
            "write_file",
            &json!({"path": "/tmp/a", "content": "x"}),
            "/tmp",
            1,
        )
        .unwrap()
    }

    fn severe() -> super::super::tools::PlannedTool {
        plan_tool(
            "run_shell",
            &json!({"command": "systemctl restart ssh"}),
            "/tmp",
            1,
        )
        .unwrap()
    }

    #[test]
    fn three_modes_follow_the_matrix() {
        assert_eq!(
            permission_decision(PermissionMode::ReadOnly, &read(), false),
            PermissionDecision::Allow
        );
        assert_eq!(
            permission_decision(PermissionMode::ReadOnly, &write(), false),
            PermissionDecision::Block
        );
        assert_eq!(
            permission_decision(PermissionMode::Ask, &read(), false),
            PermissionDecision::Allow
        );
        assert_eq!(
            permission_decision(PermissionMode::Ask, &write(), false),
            PermissionDecision::Confirm
        );
        assert_eq!(
            permission_decision(PermissionMode::Full, &write(), true),
            PermissionDecision::Allow
        );
        // 完全访问下严重操作仍然单独确认。
        assert_eq!(
            permission_decision(PermissionMode::Full, &severe(), true),
            PermissionDecision::Confirm
        );
    }
}

#[test]
fn plan_fallback_stays_under_failed_goal_and_preserves_siblings() {
    use super::protocol::{merge_plan, PlanDraft};
    let draft =
        |steps| serde_json::from_value::<PlanDraft>(serde_json::json!({"steps": steps})).unwrap();
    let mut plan = merge_plan(None, draft(serde_json::json!([
        {"phase":"调查","id":"a","title":"检查","action":"查看","verify":"已查"},
        {"phase":"发布","id":"b","title":"更新","action":"写入","kind":"action","verify":"已生效"},
        {"phase":"验收","id":"c","title":"测试","action":"检查","verify":"成功"}
    ])), 1).unwrap();
    plan.steps[0].state = "done".into();
    plan.steps[1].state = "failed".into();
    plan.steps[1].evidence = Some("error".into());
    let alternative = |id, from, kind| {
        draft(serde_json::json!([{
            "phase":"其他","fallbackFor":from,"id":id,"title":"替代","action":"改用另一方法","kind":kind,"verify":"已生效"
        }]))
    };
    assert!(merge_plan(Some(&plan), alternative("d", "a", "action"), 2).is_err());
    assert!(merge_plan(Some(&plan), alternative("d", "b", "probe"), 2).is_err());
    let mut next = merge_plan(Some(&plan), alternative("d", "b", "action"), 2).unwrap();
    assert_eq!(next.steps[0], plan.steps[0]);
    assert_eq!(next.steps[2], plan.steps[2]);
    assert_eq!(next.steps[1].phase, "发布");
    assert_eq!(next.steps[1].state, "pending");
    assert_eq!(next.next_step_state("d", true, false), Some("verifying"));
    assert!(next.step("b").is_none());
    assert_eq!(next.steps[3].evidence.as_deref(), Some("error"));
    next.steps[1].state = "failed".into();
    let retry = merge_plan(Some(&next), alternative("e", "d", "action"), 3).unwrap();
    assert_eq!(retry.steps[1].phase, "发布");
    assert_eq!(retry.steps[1].fallback_for.as_deref(), Some("d"));
    assert_eq!(retry.steps.iter().filter(|s| !s.superseded).count(), 3);
}

/// 计划步骤只按真实执行 + 验证证据推进。
#[test]
fn plan_steps_need_write_then_verification() {
    use super::protocol::{AgentPlan, PlanStep};

    let mut plan = AgentPlan {
        steps: vec![
            PlanStep {
                id: "s1".to_string(),
                title: "替换站点".to_string(),
                action: "unzip dist.zip".to_string(),
                verify: "index.html 存在".to_string(),
                kind: "action".to_string(),
                state: "pending".to_string(),
                ..PlanStep::default()
            },
            PlanStep {
                id: "s2".to_string(),
                title: "查看目录".to_string(),
                action: "ls".to_string(),
                verify: "看到文件".to_string(),
                kind: "probe".to_string(),
                state: "pending".to_string(),
                ..PlanStep::default()
            },
        ],
        ..AgentPlan::default()
    };

    // 探测成功不能完成写入步骤。
    assert_eq!(plan.next_step_state("s1", true, true), Some("pending"));
    plan.steps[0].state = "running".to_string();
    assert_eq!(plan.next_step_state("s1", true, true), Some("pending"));
    plan.steps[0].state = "pending".to_string();
    // 写入成功也不直接算完成：等验证。
    assert_eq!(plan.next_step_state("s1", true, false), Some("verifying"));
    plan.steps[0].state = "verifying".to_string();
    // 写入之后再跑一次只读核对，才是这一步要求的验证证据。
    assert_eq!(plan.next_step_state("s1", true, true), Some("done"));
    // 失败优先于一切（包括已经写成功过）。
    assert_eq!(plan.next_step_state("s1", false, false), Some("failed"));

    // 探查步骤成功即完成。
    assert_eq!(plan.next_step_state("s2", true, true), Some("done"));
    // 不存在的步骤不推进。
    assert_eq!(plan.next_step_state("s3", true, true), None);
}

/// 归档管道必须传播失败；普通管道不能因为"没匹配到"被误判。
#[test]
fn archive_pipelines_propagate_failures_only() {
    use super::tools::wrap_with_cwd;

    let archive = wrap_with_cwd("/var/www", "unzip -o dist.zip -d . | tail -n 5");
    assert!(archive.contains("pipefail"), "{archive}");

    let plain = wrap_with_cwd("/var/www", "ps aux | grep nginx");
    assert!(!plain.contains("pipefail"), "{plain}");
}

/// 缺包 / 坏包：即使管道把退出码吞掉，也要从 stderr 认出失败。
#[test]
fn archive_errors_are_detected_from_stderr() {
    use super::tools::archive_error_hint;

    assert!(archive_error_hint(
        "unzip -o dist.zip -d /var/www | tail -n 3",
        "unzip:  cannot find or open dist.zip, dist.zip.zip or dist.zip.ZIP."
    )
    .is_some());
    assert!(archive_error_hint(
        "unzip -o dist.zip -d /var/www",
        "End-of-central-directory signature not found"
    )
    .is_some());
    assert!(archive_error_hint("unzip -o dist.zip -d /var/www", "error:  not a zipfile").is_some());
    // 普通命令的 stderr 不参与这条判定。
    assert!(archive_error_hint("systemctl restart nginx", "Job failed").is_none());
}

/// `unzip -p` 退出 0 却没有任何输出，不能当成"读到了内容"。
#[test]
fn empty_archive_read_is_not_success() {
    use super::tools::archive_read_is_empty;

    assert!(archive_read_is_empty(
        "unzip -p /opt/dist.zip index.html",
        ""
    ));
    assert!(!archive_read_is_empty(
        "unzip -p /opt/dist.zip index.html",
        "<html>"
    ));
    // 经过 grep / head 过滤时，空输出是正常的。
    assert!(!archive_read_is_empty(
        "unzip -p /opt/dist.zip index.html | grep -q root",
        ""
    ));
}

/// 归档命令按**真实动作**命名：看清单 / 校验 / 读内容 / 解压，不能一律叫"解压归档"。
#[test]
fn archive_commands_are_named_by_what_they_do() {
    use super::tools::describe_operation;
    use super::ToolRisk;

    let cases = [
        ("unzip -l /opt/dist.zip", "查看归档清单 /opt/dist.zip"),
        ("unzip -t /opt/dist.zip", "校验归档 /opt/dist.zip"),
        (
            "unzip -p /opt/dist.zip index.html",
            "读取归档内容 /opt/dist.zip",
        ),
        // zipinfo / `unzip -Z` 只是看清单，不能叫"解压归档"。
        ("zipinfo -1 /opt/dist.zip", "查看归档清单 /opt/dist.zip"),
        ("unzip -Z1 /opt/dist.zip", "查看归档清单 /opt/dist.zip"),
        // 复合只读：先 cd 再管道过滤，名称仍按归档本身。
        (
            "cd /opt && unzip -l dist.zip | head",
            "查看归档清单 /opt/dist.zip",
        ),
        (
            "unzip -o /opt/dist.zip -d /var/www",
            "将 /opt/dist.zip 解压到 /var/www",
        ),
        // 读内容 + 写重定向：确实落盘了，不能叫"读取归档内容"。
        (
            "unzip -p /opt/dist.zip index.html > /srv/index.html",
            "读取归档内容并写入文件",
        ),
        // 发布后的复合检查：主要是验证线上，不能因为末尾 unzip -p 叫成"读取归档"。
        (
            "curl -s http://example.com/ | grep -q ok; unzip -p /opt/dist.zip index.html",
            "验证发布结果",
        ),
    ];
    for (command, want) in cases {
        assert_eq!(
            describe_operation(command, ToolRisk::Write, None).as_deref(),
            Some(want),
            "{command}"
        );
    }
}

#[test]
fn matched_protected_path_matches_exact_subpath_traversal_and_shell_writes() {
    use super::runner::matched_protected_path;
    let protected = vec!["/etc/nginx/".to_string(), "/srv/prod".to_string()];

    // Direct write_file inside protected directory
    let planned_write = plan_tool(
        "write_file",
        &json!({ "path": "/etc/nginx/conf.d/app.conf", "content": "server {}" }),
        "/root",
        1,
    )
    .expect("plan write_file");
    assert_eq!(
        matched_protected_path(&protected, &planned_write, "/root").as_deref(),
        Some("/etc/nginx")
    );

    // Sibling prefix must NOT match (/etc/nginx2 != /etc/nginx)
    let planned_sibling = plan_tool(
        "write_file",
        &json!({ "path": "/etc/nginx2/app.conf", "content": "server {}" }),
        "/root",
        1,
    )
    .expect("plan sibling");
    assert_eq!(
        matched_protected_path(&protected, &planned_sibling, "/root"),
        None
    );

    // Shell redirection with traversal normalization (/tmp/../srv/prod/.env -> /srv/prod/.env)
    let planned_traversal = plan_tool(
        "run_shell",
        &json!({ "command": "echo A=1 > /tmp/../srv/prod/.env" }),
        "/root",
        1,
    )
    .expect("plan traversal");
    assert_eq!(
        matched_protected_path(&protected, &planned_traversal, "/root").as_deref(),
        Some("/srv/prod")
    );

    // Shell redirection target
    let planned_shell = plan_tool(
        "run_shell",
        &json!({ "command": "echo hi > /srv/prod/release.txt" }),
        "/root",
        1,
    )
    .expect("plan shell");
    assert_eq!(
        matched_protected_path(&protected, &planned_shell, "/root").as_deref(),
        Some("/srv/prod")
    );
}
