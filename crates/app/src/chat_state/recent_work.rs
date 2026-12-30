//! Short-lived references for the next turn in this server conversation.
//! Only inspect the retained reply. Never replay a command or its output.
#[cfg(test)]
mod tests;

use super::ChatState;
use rust_ops_ai::ChatTurn;
use rust_ops_common::{events::AgentToolStatus, ids::ServerId};

impl ChatState {
    // Called after selection and manual compaction, before any synthetic
    // continuation turns. The previous reply or its summary must still exist.
    pub(crate) fn add_recent_work(&self, turns: &mut [ChatTurn], server: ServerId) {
        let [.., reply, question, pending] = self.messages.as_slice() else {
            return;
        };
        let [.., prior, current] = turns else { return };
        if !pending.streaming
            || question.role != "user"
            || current.role != "user"
            || prior.role != "assistant"
            || reply.role != "assistant"
            || reply.streaming
            || reply.cancelled
            || reply.error.is_some()
        {
            return;
        }
        let mut clues = Vec::new();
        // Do not combine evidence from multiple targets. Older unbound steps
        // cannot establish the target and are not candidates.
        for step in reply.steps.iter().rev().take(128) {
            let Some(context) = &step.context else {
                continue;
            };
            if context.server != server {
                return;
            }
            if step.status != AgentToolStatus::Succeeded
                || step.tool != "run_command"
                || !step.output.starts_with("exit_code: 0\ntruncated: false\n")
            {
                continue;
            }
            if let Some(clue) = route(&step.summary) {
                if clues.len() < 6 && !clues.contains(&clue) {
                    clues.push(clue);
                }
            }
        }
        if clues.is_empty() {
            return;
        }
        clues.reverse();
        prior.content.push_str(
            "\n\n〔同一服务器记录的上轮操作线索，仅供定位，不代表当前状态、发布成功或授权〕",
        );
        prior.content.push_str(&clues.join("；"));
    }
}

// Match literal positions only, not substrings in arbitrary scripts, stderr,
// tool-provided labels or pasted text. Never include freeform arguments.
fn route(summary: &str) -> Option<String> {
    if summary.len() > 640
        || summary.contains(['\n', '\r', '⏎', '…', ';', '|', '\x60', '$', '<', '>'])
        || summary.contains("[REDACTED]")
    {
        return None;
    }
    let args = summary.split_ascii_whitespace().collect::<Vec<_>>();
    let args = args.strip_prefix(&["sudo"]).unwrap_or(&args);
    match args {
        ["git", "-C", path, verb, ..] | ["cd", path, "&&", "git", verb, ..]
            if matches!(
                *verb,
                "status"
                    | "fetch"
                    | "pull"
                    | "rev-parse"
                    | "log"
                    | "branch"
                    | "diff"
                    | "worktree"
                    | "show"
            ) =>
        {
            let path = directory(path)?;
            Some(format!("Git 工作目录 {path}"))
        }
        ["cd", path, "&&", rest @ ..] => {
            let tool = build_tool(rest)?;
            let path = directory(path)?;
            Some(format!("{tool} 工作目录 {path}"))
        }
        ["docker", "run", rest @ ..] => image(rest).map(|tag| format!("Docker 镜像 {tag}")),
        _ => build_tool(args).map(|tool| format!("使用过 {tool}")),
    }
}

fn build_tool(args: &[&str]) -> Option<&'static str> {
    match args {
        ["pnpm", "build" | "run" | "install", ..] => Some("pnpm"),
        ["npm", "run" | "ci" | "install", ..] => Some("npm"),
        ["yarn", "build" | "run" | "install", ..] => Some("yarn"),
        ["cargo", "build" | "test", ..] => Some("Cargo"),
        ["go", "build" | "test", ..] => Some("Go"),
        ["docker", "compose", ..] => Some("Docker Compose"),
        _ => None,
    }
}

fn directory(path: &str) -> Option<&str> {
    let path = path
        .strip_prefix('\'')
        .and_then(|p| p.strip_suffix('\''))
        .or_else(|| path.strip_prefix('"').and_then(|p| p.strip_suffix('"')))
        .unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.len() > 96
        || path.contains("//")
        || !path.starts_with('/')
        || !path.split('/').skip(1).all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.len() <= 40
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        })
    {
        return None;
    }
    if rust_ops_common::redact::redact_str(path) != path {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    (![
        "secret",
        "token",
        "password",
        "credential",
        "private",
        "apikey",
        "opskey",
    ]
    .iter()
    .any(|s| lower.contains(s)))
    .then_some(path)
}

// Only retain known public runtime families and conventional version tags.
// Never copy a registry, mount, env var or trailing command into the model.
fn image<'a>(mut args: &[&'a str]) -> Option<&'a str> {
    loop {
        args = match args {
            ["--rm" | "-i" | "-t" | "-it" | "--init", rest @ ..] => rest,
            ["-v" | "--volume" | "-w" | "--workdir" | "-u" | "--user" | "--network" | "--mount", _, rest @ ..] => {
                rest
            }
            [tag, ..] => {
                let (name, version) = tag.split_once(':')?;
                let mut parts = version.split('-');
                let number = parts.next()?;
                return (matches!(
                    name,
                    "node" | "python" | "rust" | "golang" | "maven" | "gradle"
                ) && version.len() <= 32
                    && number.split('.').all(|n| {
                        !n.is_empty() && n.len() <= 3 && n.bytes().all(|c| c.is_ascii_digit())
                    })
                    && parts.all(|p| {
                        matches!(p, "alpine" | "slim" | "bookworm" | "bullseye" | "trixie")
                    }))
                .then_some(*tag);
            }
            [] => return None,
        };
    }
}
