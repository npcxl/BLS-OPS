//! Presentation groups never change which calls run, their order or approval.
use super::{describe, skill_tag, AgentToolStep, Language, Part};
use rust_ops_common::events::DeploymentStage;

// Same upper bound as dev's step-progress.ts, including histories without a plan.
pub(super) const MAX_ACTIONS: usize = 8;

pub(super) fn boundary(previous: &AgentToolStep, next: &AgentToolStep) -> bool {
    match (&previous.context, &next.context) {
        (Some(a), Some(b))
            if a.server != b.server
                || a.phase != b.phase
                || a.deployment != b.deployment
                || a.read_only != b.read_only
                || a.skill_id != b.skill_id =>
        {
            return true
        }
        (Some(a), Some(b))
            if previous.tool == "parallel_inspections" && previous.tool == next.tool =>
        {
            return a.batch != b.batch
        }
        (Some(_), None) | (None, Some(_)) => return true,
        _ => {}
    }
    standalone(previous) || standalone(next)
}

fn standalone(s: &AgentToolStep) -> bool {
    matches!(
        s.tool.as_str(),
        "service_snapshot" | "inspect_database" | "ask_user" | "parallel_inspections"
    )
}

// Read/write, deployment stage and skill split the details, not the goal row.
// Only join adjacent sections with the same explicit phase (id and title)
// on the same server. Never fold a pending approval or a result card into it.
pub(in crate::gpui_chat) fn objective(
    parts: &[Part],
    steps: &[AgentToolStep],
    first: &std::ops::Range<usize>,
    waiting: impl Fn(&AgentToolStep) -> bool,
) -> (std::ops::Range<usize>, usize) {
    let mut combined = first.clone();
    let mut sections = 1;
    let Some(goal) = steps[first.start]
        .context
        .as_ref()
        .filter(|c| c.phase.is_some())
    else {
        return (combined, sections);
    };
    let separate = |s: &AgentToolStep| {
        standalone(s)
            || s.context
                .as_ref()
                .is_none_or(|c| c.server != goal.server || c.phase != goal.phase)
            || waiting(s)
    };
    if !steps[first.clone()].iter().any(&separate) {
        for part in parts {
            let Part::Activity(next) = part else { break };
            if next.start != combined.end || steps[next.clone()].iter().any(&separate) {
                break;
            }
            combined.end = next.end;
            sections += 1;
        }
    }
    (combined, sections)
}

fn deployment_label(stage: DeploymentStage, l: Language) -> &'static str {
    match stage {
        DeploymentStage::Build => l.pick("准备发布文件", "Prepare build"),
        DeploymentStage::Publish => l.pick("发布变更", "Publish changes"),
        DeploymentStage::Verify => l.pick("核验上线结果", "Verify deployment"),
        DeploymentStage::Rollback => l.pick("回滚变更", "Roll back"),
    }
}

pub(super) fn section_title(steps: &[AgentToolStep], live: bool, l: Language) -> String {
    let counts = describe(steps, live, false, l, false);
    let first = &steps[0];
    let context = first.context.as_ref();
    let label = match (
        context.and_then(|c| c.deployment),
        context.and_then(|c| c.read_only),
    ) {
        (Some(stage), _) => deployment_label(stage, l),
        (_, Some(true)) => read_topic(first, l)
            .filter(|title| steps[1..].iter().all(|s| read_topic(s, l) == Some(*title)))
            .unwrap_or_else(|| l.pick("只读检查", "Read-only checks")),
        (_, Some(false)) => l.pick("变更操作", "Change operations"),
        _ => return counts,
    };
    format!("{label} · {counts}")
}

// For silent rounds use a short, public description only when all simple
// commands agree. Never echo arguments, infer success or classify permissions.
fn read_topic(step: &AgentToolStep, l: Language) -> Option<&'static str> {
    if step.tool != "run_command"
        || step
            .summary
            .contains([';', '|', '&', '$', '>', '<', '\n', '`'])
    {
        return None;
    }
    Some(match step.summary.split_whitespace().next()? {
        "df" | "du" | "lsblk" => l.pick("检查磁盘空间", "Check disk usage"),
        "ls" | "stat" | "find" | "pwd" => l.pick("核对文件与目录", "Check files and directories"),
        "ps" | "pgrep" | "pidof" => l.pick("查看进程", "Inspect processes"),
        "free" | "uptime" | "vmstat" | "top" => l.pick("检查系统负载", "Check system load"),
        "ss" | "netstat" | "ip" => l.pick("检查网络状态", "Check network state"),
        "journalctl" | "dmesg" => l.pick("查看系统日志", "Inspect system logs"),
        "systemctl" => l.pick("核对系统服务", "Inspect system services"),
        "docker" => l.pick("检查 Docker", "Inspect Docker"),
        "nginx" => l.pick("核对 Nginx", "Inspect Nginx"),
        _ => return None,
    })
}

// Compact only recognized read operations. Never abbreviate a proposal
// that needs user approval. The expanded view keeps the actual command.
pub(super) fn step_label(s: &AgentToolStep, waiting: bool, l: Language) -> String {
    if !waiting && s.context.as_ref().and_then(|c| c.read_only) == Some(true) {
        if let Some(topic) = read_topic(s, l) {
            return format!(
                "{topic} · {}",
                s.summary.split_whitespace().next().unwrap_or_default()
            );
        }
    }
    s.summary.clone()
}

pub(super) fn heading(
    steps: &[AgentToolStep],
    live: bool,
    pending: bool,
    l: Language,
    quiet: bool,
) -> String {
    let counts = if quiet && super::progress::quiet_checks(steps) {
        if l == Language::En {
            format!("{} checks", steps.len())
        } else {
            format!("{} 项检查", steps.len())
        }
    } else if quiet {
        super::action_count(steps.len(), l)
    } else {
        describe(
            steps,
            live,
            pending,
            l,
            steps[0]
                .context
                .as_ref()
                .is_some_and(|ctx| ctx.phase.is_some()),
        )
    };
    let first = &steps[0];
    let Some(context) = &first.context else {
        return counts;
    };
    // An accepted phase is a goal, not evidence that all its calls succeeded.
    let purpose = if let Some((_, title)) = &context.phase {
        title.as_str()
    } else if let Some(stage) = context.deployment {
        deployment_label(stage, l)
    } else if let Some((_, name)) = skill_tag(first, live, pending, l) {
        name
    } else if context.read_only == Some(true) && first.tool == "run_command" {
        read_topic(first, l)
            .filter(|title| steps[1..].iter().all(|s| read_topic(s, l) == Some(*title)))
            .unwrap_or_else(|| l.pick("只读检查", "Read-only checks"))
    } else {
        return counts;
    };
    format!("{purpose} · {counts}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpui_chat::timeline::parts;
    use rust_ops_common::{
        events::{AgentToolStatus, StepContext},
        ids::{ServerId, ToolCallId},
    };

    fn calls(n: usize) -> Vec<AgentToolStep> {
        let host = ServerId::new();
        (0..n)
            .map(|i| AgentToolStep {
                step_id: ToolCallId::new(),
                tool: "run_command".into(),
                summary: "hidden command".into(),
                output: String::new(),
                status: AgentToolStatus::Succeeded,
                content_offset: 0,
                elapsed_ms: None,
                context: Some(StepContext {
                    server: host,
                    phase: None,
                    batch: i / 4,
                    skill_id: None,
                    read_only: Some(true),
                    deployment: None,
                }),
            })
            .collect()
    }

    fn ranges(steps: &[AgentToolStep]) -> Vec<std::ops::Range<usize>> {
        parts("", steps)
            .into_iter()
            .map(|part| match part {
                Part::Activity(range) => range,
                _ => panic!("unexpected narration"),
            })
            .collect()
    }

    #[test]
    fn fifty_calls_preserve_phases_servers_and_order_even_on_replay() {
        let mut steps = calls(50);
        for (i, s) in steps.iter_mut().enumerate() {
            s.context.as_mut().unwrap().phase = Some((i / 17, format!("Goal {}", i / 17)));
        }
        assert_eq!(
            ranges(&steps),
            [0..8, 8..16, 16..17, 17..25, 25..33, 33..34, 34..42, 42..50]
        );
        steps[6].context.as_mut().unwrap().server = ServerId::new();
        assert_eq!(ranges(&steps)[..2], [0..6, 6..7]);
        for s in &mut steps {
            s.context = None;
        }
        assert_eq!(
            ranges(&steps),
            [0..8, 8..16, 16..24, 24..32, 32..40, 40..48, 48..50]
        );
    }

    #[test]
    fn one_row_per_goal_with_bounded_details_and_no_crossing_decisions() {
        let mut steps = calls(50);
        for (i, s) in steps.iter_mut().enumerate() {
            s.context.as_mut().unwrap().phase = Some((i / 17, format!("Goal {}", i / 17)));
        }
        steps[1].tool = "read_file".into();
        steps[2].status = AgentToolStatus::Failed;
        assert_eq!(
            heading(&steps[..17], false, false, Language::Zh, true),
            "Goal 0 · 17 项检查"
        );
        let sections = parts("", &steps);
        let grouped = |i: usize, waiting: Option<usize>| {
            let Part::Activity(range) = &sections[i] else {
                panic!()
            };
            objective(&sections[i + 1..], &steps, range, |s| {
                waiting.is_some_and(|n| steps[n].step_id == s.step_id)
            })
        };
        assert_eq!(grouped(0, None), (0..17, 3));
        assert_eq!(grouped(3, None), (17..34, 3));
        assert_eq!(grouped(6, None), (34..50, 2));
        assert_eq!(grouped(0, Some(12)), (0..8, 1));
        assert_eq!(grouped(1, Some(12)), (8..16, 1));
        steps[8].context.as_mut().unwrap().read_only = Some(false);
        let mixed = parts("", &steps);
        assert_eq!(ranges(&steps)[..3], [0..8, 8..9, 9..17]);
        assert_eq!(
            objective(&mixed[1..], &steps, &(0..8), |_| false),
            (0..17, 3)
        );
        // A new plan item with the same title is a separate goal.
        steps[8].context.as_mut().unwrap().phase = Some((3, "Goal 0".into()));
        assert_eq!(
            objective(&mixed[1..], &steps, &(0..8), |_| false),
            (0..8, 1)
        );
        steps[8].context = steps[0].context.clone();
        steps[8].context.as_mut().unwrap().server = ServerId::new();
        assert_eq!(
            objective(&sections[1..], &steps, &(0..8), |_| false),
            (0..8, 1)
        );
        steps[8].context = steps[0].context.clone();
        steps[8].tool = "inspect_database".into();
        assert_eq!(
            objective(&sections[1..], &steps, &(0..8), |_| false),
            (0..8, 1)
        );
        steps[8].tool = "run_command".into();
        for s in &mut steps[8..] {
            s.content_offset = "再核对".len();
        }
        let with_prose = parts("再核对", &steps);
        assert_eq!(
            objective(&with_prose[1..], &steps, &(0..8), |_| false),
            (0..8, 1)
        );
        for s in &mut steps {
            s.context = None;
        }
        assert_eq!(
            objective(&sections[1..], &steps, &(0..8), |_| false),
            (0..8, 1)
        );
    }

    fn reply(n: usize) -> crate::chat_state::ChatMessageView {
        use rust_ops_common::ids::SessionId;
        let mut state = crate::chat_state::ChatState::default();
        state.current_session = Some(SessionId::new());
        state.begin_assistant_message("fixture".into()).unwrap();
        let mut msg = state.messages.pop().unwrap();
        msg.steps = calls(n);
        msg.streaming = false;
        msg
    }

    #[test]
    fn mixed_goals_keep_one_row_each_during_streaming_and_replay() {
        use crate::gpui_chat::{build_render_message, virtual_rows::ChatRowIndex};
        let mut msg = reply(33);
        msg.streaming = true;
        msg.content = "已确认部署方式，准备更新。".into();
        for (i, step) in msg.steps.iter_mut().enumerate() {
            let ctx = step.context.as_mut().unwrap();
            ctx.phase = Some(if i < 22 {
                (0, "确认 ops 仓库与部署方式".into())
            } else {
                step.content_offset = msg.content.len();
                (1, "备份并更新 ops 服务".into())
            });
            ctx.read_only = Some(!matches!(i, 17 | 22 | 26 | 28 | 31..=32));
            ctx.deployment = match i {
                26 => Some(DeploymentStage::Build),
                28 => Some(DeploymentStage::Publish),
                29..=30 => Some(DeploymentStage::Verify),
                31..=32 => Some(DeploymentStage::Rollback),
                _ => None,
            };
        }
        msg.steps[31].status = AgentToolStatus::Failed;
        msg.steps[32].status = AgentToolStatus::Running;
        let mut rows = ChatRowIndex::default();
        let live = build_render_message(&msg);
        rows.rebuild(std::slice::from_ref(&live), &|_| false);
        // Head, first goal, narration, second goal, tail.
        assert_eq!(rows.len(), 5);
        assert_eq!(
            heading(&live.steps[..22], true, false, Language::Zh, false),
            "确认 ops 仓库与部署方式 · 22 项操作"
        );
        assert_eq!(
            heading(&live.steps[22..], true, false, Language::Zh, false),
            "备份并更新 ops 服务 · 11 项操作 · 1 项失败 · 1 项进行中"
        );
        assert!(section_title(&live.steps[29..31], true, Language::Zh).starts_with("核验上线结果"));
        assert!(section_title(&live.steps[31..], true, Language::En).starts_with("Roll back"));
        for (i, step) in msg.steps.iter().enumerate() {
            assert_eq!(
                rows.activity_row_for_step(0, &live.steps, step.step_id),
                Some(if i < 22 { 1 } else { 3 })
            );
        }
        msg.streaming = false;
        msg.steps[32].status = AgentToolStatus::Succeeded;
        let done = build_render_message(&msg);
        rows.replace_message(0, &done, false, &|_| false);
        assert_eq!(rows.len(), 5);
        assert_eq!(
            heading(&done.steps[22..], false, false, Language::Zh, false),
            "备份并更新 ops 服务 · 11 项操作 · 1 项失败"
        );
        rows.rebuild(std::slice::from_ref(&done), &|_| false);
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn earlier_failures_are_only_muted_in_finished_goal_headers() {
        use crate::gpui_chat::build_render_message;
        let mut msg = reply(44);
        msg.content = "继续核对。".into();
        for (i, step) in msg.steps.iter_mut().enumerate() {
            let c = step.context.as_mut().unwrap();
            c.phase = Some(if i < 22 {
                (0, "确认部署方式".into())
            } else {
                (1, "备份并更新服务".into())
            });
            c.read_only = Some(!matches!(i, 17 | 26 | 36));
            if i >= 38 {
                step.content_offset = msg.content.len();
            }
        }
        for i in [2, 5, 9, 26] {
            msg.steps[i].status = AgentToolStatus::Failed;
        }
        let done = build_render_message(&msg);
        let first = &done.steps[..22];
        let second = &done.steps[22..38];
        assert!(done.quiet_row(first));
        assert!(done.quiet_row(second));
        assert_eq!(
            heading(first, false, false, Language::Zh, done.quiet_row(first)),
            "确认部署方式 · 22 项操作"
        );
        assert_eq!(
            heading(second, false, false, Language::En, done.quiet_row(second)),
            "备份并更新服务 · 16 actions"
        );
        assert_eq!(msg.steps, *done.steps);
        assert!(section_title(&second[4..5], false, Language::Zh).contains("1 项失败"));
        assert_eq!(done.finish, crate::gpui_chat::progress::Finish::Review);
        for status in [
            AgentToolStatus::Failed,
            AgentToolStatus::Running,
            AgentToolStatus::Unapproved,
            AgentToolStatus::Blocked,
        ] {
            msg.steps[43].status = status;
            let unresolved = build_render_message(&msg);
            // A mixed summary is neutral, but its failed change alone has
            // not been recovered by an unrelated or incomplete later call.
            assert!(!unresolved.quiet_row(&unresolved.steps[26..27]));
        }
        msg.steps[43].status = AgentToolStatus::Succeeded;
        for (streaming, cancelled, error) in [
            (true, false, None),
            (false, true, None),
            (false, false, Some("offline".into())),
        ] {
            msg.streaming = streaming;
            msg.cancelled = cancelled;
            msg.error = error;
            let interrupted = build_render_message(&msg);
            assert!(!interrupted.quiet_row(&interrupted.steps[2..3]));
            assert_eq!(interrupted.quiet_row(&interrupted.steps[..22]), streaming);
        }
    }

    #[test]
    fn mixed_activity_is_neutral_without_hiding_failures_in_details() {
        use crate::gpui_chat::build_render_message;
        let mut msg = reply(4);
        for step in &mut msg.steps {
            step.context.as_mut().unwrap().phase = Some((0, "交叉核对进程与 K8s 入口".into()));
        }
        for streaming in [true, false] {
            msg.streaming = streaming;
            for index in 0..4 {
                msg.steps[index].status = AgentToolStatus::Failed;
                let m = build_render_message(&msg);
                let quiet = m.quiet_row(&m.steps);
                assert!(quiet);
                assert_eq!(
                    heading(&m.steps, streaming, false, Language::Zh, quiet),
                    "交叉核对进程与 K8s 入口 · 4 项检查"
                );
                assert!(
                    !heading(&m.steps, streaming, false, Language::En, quiet).contains("failed")
                );
                assert!(section_title(&m.steps, streaming, Language::Zh).contains("1 项失败"));
                assert_eq!(*m.steps, msg.steps);
                msg.steps[index].status = AgentToolStatus::Succeeded;
            }
        }
        msg.steps[0].status = AgentToolStatus::Failed;
        for status in [
            AgentToolStatus::Blocked,
            AgentToolStatus::Unapproved,
            AgentToolStatus::Running,
        ] {
            msg.steps[1].status = status;
            let m = build_render_message(&msg);
            assert!(!m.quiet_row(&m.steps));
        }
        msg.steps[1].status = AgentToolStatus::Succeeded;
        msg.steps[0].context.as_mut().unwrap().deployment = Some(DeploymentStage::Verify);
        let m = build_render_message(&msg);
        assert!(!m.quiet_row(&m.steps));
        for step in &mut msg.steps {
            step.context.as_mut().unwrap().deployment = None;
            step.status = AgentToolStatus::Failed;
        }
        let m = build_render_message(&msg);
        assert!(!m.quiet_row(&m.steps));
    }

    #[test]
    fn unrelated_success_cannot_quiet_a_change_or_unverified_release() {
        use crate::gpui_chat::build_render_message;
        let mut msg = reply(2);
        let quiet = |m: &crate::chat_state::ChatMessageView| {
            let view = build_render_message(m);
            view.quiet_row(&view.steps[..1])
        };
        for s in &mut msg.steps {
            let ctx = s.context.as_mut().unwrap();
            ctx.phase = Some((0, "更新".into()));
            ctx.read_only = Some(false);
        }
        msg.steps[0].status = AgentToolStatus::Failed;
        assert!(!quiet(&msg)); // sibling in the same batch
        let original = msg.steps[0].context.clone().unwrap();
        let next = msg.steps[1].context.as_mut().unwrap();
        next.batch = 1;
        next.read_only = Some(true);
        assert!(!quiet(&msg)); // read after a failed write
        let next = msg.steps[1].context.as_mut().unwrap();
        next.read_only = Some(false);
        next.server = ServerId::new();
        assert!(!quiet(&msg));
        let next = msg.steps[1].context.as_mut().unwrap();
        next.server = original.server;
        next.phase = Some((1, "更新".into()));
        assert!(!quiet(&msg));
        msg.steps[1].context.as_mut().unwrap().phase = original.phase;
        assert!(quiet(&msg));

        for s in &mut msg.steps {
            s.context.as_mut().unwrap().deployment = Some(DeploymentStage::Publish);
        }
        assert!(!quiet(&msg));
        let mut verify = msg.steps[1].clone();
        verify.step_id = ToolCallId::new();
        let ctx = verify.context.as_mut().unwrap();
        ctx.deployment = Some(DeploymentStage::Verify);
        ctx.read_only = Some(true);
        ctx.batch = 2;
        msg.steps.push(verify);
        assert!(quiet(&msg));
        msg.steps[2].context.as_mut().unwrap().phase = Some((1, "其他目标".into()));
        assert!(!quiet(&msg));
        msg.steps[2].context.as_mut().unwrap().phase = Some((0, "更新".into()));
        msg.steps[2].status = AgentToolStatus::Failed;
        assert!(!quiet(&msg));
    }

    #[test]
    fn silent_checks_use_only_a_shared_topic_and_never_print_arguments() {
        let mut steps = calls(2);
        steps[0].summary = "df -h /private".into();
        assert_eq!(
            step_label(&steps[0], false, Language::Zh),
            "检查磁盘空间 · df"
        );
        assert_eq!(step_label(&steps[0], true, Language::Zh), "df -h /private");
        steps[1].summary = "du -sh /private".into();
        let line = heading(&steps, false, false, Language::Zh, false);
        assert!(line.starts_with("检查磁盘空间") && !line.contains("private"));
        steps[1].summary = "du /private | head".into();
        assert!(heading(&steps, false, false, Language::Zh, false).starts_with("只读检查"));
        steps[1].summary = "ls /private".into();
        assert!(heading(&steps, false, false, Language::Zh, false).starts_with("只读检查"));
    }

    #[test]
    fn split_read_change_and_verification_and_keep_failures_visible() {
        let mut steps = calls(5);
        steps[2].context.as_mut().unwrap().read_only = Some(false);
        steps[3].context.as_mut().unwrap().deployment = Some(DeploymentStage::Verify);
        steps[4].context.as_mut().unwrap().skill_id = Some("logs".into());
        assert_eq!(ranges(&steps), [0..2, 2..3, 3..4, 4..5]);
        steps[1].status = AgentToolStatus::Failed;
        let line = heading(&steps[..2], false, false, Language::Zh, false);
        assert!(line.contains("只读检查") && line.contains("1 项失败") && !line.contains("hidden"));
        assert!(section_title(&steps[..2], false, Language::Zh).contains("1 项失败"));
        steps[0].status = AgentToolStatus::Failed;
        assert!(heading(&steps[..2], false, false, Language::Zh, false).contains("2 项失败"));
        assert!(
            heading(&steps[3..4], false, false, Language::En, false).contains("Verify deployment")
        );
        assert!(heading(&steps[4..], false, false, Language::Zh, false).contains("日志分析"));
    }
}
