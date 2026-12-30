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
    let separates = |s: &AgentToolStep| {
        matches!(
            s.tool.as_str(),
            "service_snapshot" | "inspect_database" | "ask_user" | "parallel_inspections"
        )
    };
    separates(previous) || separates(next)
}
// One visible objective can contain several bounded sections. Only an
// explicit common objective may join them. Keep decisions and result cards
// in place and preserve the original ranges for expansion and output links.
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
        matches!(
            s.tool.as_str(),
            "service_snapshot" | "inspect_database" | "ask_user" | "parallel_inspections"
        ) || waiting(s)
    };
    if !steps[first.clone()].iter().any(&separate) {
        for part in parts {
            let Part::Activity(next) = part else { break };
            let Some(other) = steps[next.start].context.as_ref() else {
                break;
            };
            if next.start != combined.end
                || other.server != goal.server
                || other.phase != goal.phase
                || other.read_only != goal.read_only
                || other.deployment != goal.deployment
                || steps[next.clone()].iter().any(&separate)
            {
                break;
            }
            combined.end = next.end;
            sections += 1;
        }
    }
    (combined, sections)
}

pub(super) fn section_title(steps: &[AgentToolStep], live: bool, l: Language) -> String {
    let counts = describe(steps, live, false, l, false);
    let first = &steps[0];
    let context = first.context.as_ref();
    let label = match context.and_then(|c| c.read_only) {
        Some(true) => read_topic(first, l)
            .filter(|title| steps[1..].iter().all(|s| read_topic(s, l) == Some(*title)))
            .unwrap_or_else(|| l.pick("只读检查", "Read-only checks")),
        Some(false) => l.pick("变更操作", "Change operations"),
        None => return counts,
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

pub(super) fn heading(steps: &[AgentToolStep], live: bool, pending: bool, l: Language) -> String {
    let counts = if super::progress::quiet_checks(steps) {
        if l == Language::En {
            format!("{} checks", steps.len())
        } else {
            format!("{} 项检查", steps.len())
        }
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
        match stage {
            DeploymentStage::Build => l.pick("准备发布文件", "Prepare build"),
            DeploymentStage::Publish => l.pick("发布变更", "Publish changes"),
            DeploymentStage::Verify => l.pick("核验上线结果", "Verify deployment"),
            DeploymentStage::Rollback => l.pick("回滚变更", "Roll back"),
        }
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
            heading(&steps[..17], false, false, Language::Zh),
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
        assert_eq!(
            objective(&sections[1..], &steps, &(0..8), |_| false),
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
        let line = heading(&steps, false, false, Language::Zh);
        assert!(line.starts_with("检查磁盘空间") && !line.contains("private"));
        steps[1].summary = "du /private | head".into();
        assert!(heading(&steps, false, false, Language::Zh).starts_with("只读检查"));
        steps[1].summary = "ls /private".into();
        assert!(heading(&steps, false, false, Language::Zh).starts_with("只读检查"));
    }

    #[test]
    fn split_read_change_and_verification_and_keep_failures_visible() {
        let mut steps = calls(5);
        steps[2].context.as_mut().unwrap().read_only = Some(false);
        steps[3].context.as_mut().unwrap().deployment = Some(DeploymentStage::Verify);
        steps[4].context.as_mut().unwrap().skill_id = Some("logs".into());
        assert_eq!(ranges(&steps), [0..2, 2..3, 3..4, 4..5]);
        steps[1].status = AgentToolStatus::Failed;
        let line = heading(&steps[..2], false, false, Language::Zh);
        assert!(line.contains("只读检查") && !line.contains("失败") && !line.contains("hidden"));
        assert!(section_title(&steps[..2], false, Language::Zh).contains("1 项失败"));
        steps[0].status = AgentToolStatus::Failed;
        assert!(heading(&steps[..2], false, false, Language::Zh).contains("2 项失败"));
        assert!(heading(&steps[3..4], false, false, Language::En).contains("Verify deployment"));
        assert!(heading(&steps[4..], false, false, Language::Zh).contains("日志分析"));
    }
}
