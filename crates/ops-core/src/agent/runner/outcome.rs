use super::*;

/// 一条步骤的可读标签（证据列表用）。
pub(super) fn step_label(step: &AgentStep) -> String {
    let what = if !step.command.trim().is_empty() {
        first_line(&step.command, 60)
    } else if let Some(path) = step.path.as_deref() {
        path.to_string()
    } else {
        step.tool.clone()
    };
    format!("#{} {what}", step.index + 1)
}

/// 由**真实步骤**判断任务结论，而不是由"模型回了话"判断。
///
/// 规则：
/// * 有成功的写入 / 修改，但之后没有任何成功的只读步骤 → `partial`
///   （部署 / 排障里"改完没验证"最危险，不能算已验证）；
/// * 没有任何成功步骤（或只读任务一步都没跑）→ `needs_info`；
/// * 最后一次失败之后没有成功步骤 → `partial`（结论只覆盖了前面成功的部分）；
/// * 其余 → `verified`，证据取写入与验证步骤的命令首行。
/// 验证步骤必须与写入**指向同一目标**：同一个文件，或同一个 systemd 单元 /
/// 容器身份。无关的只读检查（看磁盘、看别的服务）不能把改动标成已验证。
///
/// 写入没有可确定的目标（例如 `bash deploy.sh`）时一律不匹配：影响范围不明，
/// 不能凭一次随便的只读检查就宣布完成。
pub(super) fn evidence_matches(write: &AgentStep, check: &AgentStep) -> bool {
    if write.tool == "git_repository" && write.command.starts_with("Git push ") {
        return check.tool == "git_repository"
            && crate::git_access::push_verified(&write.command, &check.command, &check.stdout);
    }
    if let Some(path) = write.path.as_deref() {
        if check.path.as_deref() == Some(path) {
            return true;
        }
        // `run_shell` 的只读核对没有 path 字段（如 `cat /tmp/x`）：命令里出现
        // 同一路径，才算核对了这个文件。
        return check.tool == "run_shell" && command_mentions_path(&check.command, path);
    }
    // A shell mkdir has no structured path. Match only a single literal
    // absolute operand and a successful directory check on the same host.
    if write.tool == "run_shell" && write.command.starts_with("mkdir ") {
        return directory_verified(write, check);
    }
    match (
        super::super::operation_trace::service_key(&write.command),
        super::super::operation_trace::service_key(&check.command),
    ) {
        (Some(expected), Some(actual)) => expected == actual,
        _ => false,
    }
}

fn directory_verified(write: &AgentStep, check: &AgentStep) -> bool {
    if check.tool != "run_shell" || write.server_id != check.server_id {
        return false;
    }
    let Some(path) = write.command.strip_prefix("mkdir ") else {
        return false;
    };
    let path = path.strip_prefix("-p ").unwrap_or(path);
    if !path.starts_with('/')
        || path
            .split('/')
            .skip(1)
            .any(|p| matches!(p, "" | "." | ".."))
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b))
    {
        return false;
    }
    check.command == format!("test -d {path}")
        || (check.command == format!("ls -ld {path}")
            && check.stdout.starts_with('d')
            && check.stdout.lines().count() == 1
            && check.stdout.split_whitespace().last() == Some(path))
}

/// 命令（按空白切分）里是否有与目标完全一致的路径 token。
pub(super) fn command_mentions_path(command: &str, path: &str) -> bool {
    command.split_whitespace().any(|token| {
        token.trim_matches(|ch: char| matches!(ch, '\'' | '"' | ';' | '(' | ')' | ',')) == path
    })
}

pub(crate) fn evaluate_outcome(
    steps: &[AgentStep],
    query_only: bool,
    lang: Lang,
) -> Option<AgentOutcome> {
    let en = matches!(lang, Lang::En);
    if steps.is_empty() {
        // 一步都没跑：纯问答不需要"验证"标签；只读任务则明确说没有证据。
        return query_only.then(|| {
            AgentOutcome::needs_info(
                if en {
                    "No read-only checks were run: this conclusion has no server evidence."
                } else {
                    "没有执行任何只读检查：这句话没有服务器证据，不能当作结论。"
                },
                Vec::new(),
            )
        });
    }
    let succeeded: Vec<&AgentStep> = steps
        .iter()
        .filter(|step| step.state == "success" && !step.stale)
        .collect();
    let writes: Vec<&AgentStep> = succeeded
        .iter()
        .copied()
        .filter(|step| step.risk != "read")
        .collect();
    let last_write = writes.iter().map(|step| step.index).max();
    // Child results may come from another host or describe a different check.
    let verification = last_write.and_then(|last| {
        let write = steps.iter().find(|step| step.index == last)?;
        succeeded.iter().rev().find(|step| {
            step.index > last
                && step.risk == "read"
                && !step.stale
                && !matches!(
                    step.tool.as_str(),
                    "child_agent" | "parallel_readonly_agents"
                )
                && evidence_matches(write, step)
        })
    });

    let mut evidence: Vec<String> = writes
        .iter()
        .rev()
        .take(3)
        .map(|step| step_label(step))
        .collect();
    if let Some(check) = verification {
        evidence.push(step_label(check));
    }

    if let Some(unknown) = steps.iter().rev().find(|step| {
        step.stale
            && matches!(step.tool.as_str(), "run_shell" | "git_repository")
            && step.category == Some(StepCategory::Executed)
    }) {
        evidence.push(step_label(unknown));
        return Some(AgentOutcome::partial(
            if en {
                "A command has no confirmed exit status."
            } else {
                "有命令未收到明确退出状态，结果待核实。"
            },
            evidence,
        ));
    }

    if last_write.is_some() && verification.is_none() {
        return Some(AgentOutcome::partial(
            if en {
                "Changes were applied, but no read-only verification followed."
            } else {
                "改动已经执行，但之后没有只读验证步骤。"
            },
            evidence,
        ));
    }
    if succeeded.is_empty() {
        return Some(AgentOutcome::needs_info(
            if en {
                "Every step failed; the conclusion has no server evidence."
            } else {
                "所有步骤都没有成功，结论缺少服务器证据。"
            },
            steps
                .iter()
                .rev()
                .take(3)
                .map(|step| step_label(step))
                .collect(),
        ));
    }
    /*
     * 子任务的结果必须进入父任务结论：
     * * 任一批并行委派失败 → 不能被后续无关的成功批次覆盖；
     * * 复用了中断前的结果 → 只能算部分完成，必须重新核实当前状态。
     */
    if let Some(dispatch) = steps.iter().rev().find(|step| {
        step.tool == "parallel_readonly_agents" && (step.state == "failed" || step.stale)
    }) {
        let mut child_evidence: Vec<String> = steps
            .iter()
            .filter(|step| step.tool == "child_agent" && (step.state == "failed" || step.stale))
            .rev()
            .take(3)
            .map(|step| {
                format!(
                    "#{} {}",
                    step.index + 1,
                    step.summary.as_deref().unwrap_or("child_agent")
                )
            })
            .collect();
        child_evidence.extend(evidence.iter().cloned());
        if dispatch.state == "failed" {
            return Some(AgentOutcome::partial(
                if en {
                    "Some investigations are incomplete. Expand them to review evidence and remaining gaps."
                } else {
                    "部分子任务未完成，请展开查看已取得的证据和未核实项。"
                },
                child_evidence,
            ));
        }
        if dispatch.stale {
            return Some(AgentOutcome::partial(
                if en {
                    "Some child results came from before the interruption; re-verify current server state before treating them as facts."
                } else {
                    "部分子任务结果来自中断前，必须先重新核实服务器当前状态，不能直接当成事实。"
                },
                child_evidence,
            ));
        }
    }
    let last_failure = steps
        .iter()
        .filter(|step| step.state == "failed")
        .map(|step| step.index)
        .max();
    let recovered = last_failure.is_none_or(|last| {
        steps
            .iter()
            .any(|step| step.index > last && step.state == "success")
    });
    if !recovered {
        return Some(AgentOutcome::partial(
            if en {
                "Nothing succeeded after the last failure, so the conclusion covers only the completed part."
            } else {
                "最后一次失败之后没有成功步骤，结论只覆盖了已完成的部分。"
            },
            evidence,
        ));
    }

    Some(AgentOutcome::verified(
        match (writes.is_empty(), en) {
            (true, false) => "结论来自只读命令的真实输出。",
            (true, true) => "Verified against the real output of read-only commands.",
            (false, false) => "改动后做了只读验证。",
            (false, true) => "Verified with read-only checks after the change.",
        },
        evidence,
    ))
}
