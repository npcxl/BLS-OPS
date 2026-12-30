//! Conservative interpretation of shell diagnostics. A successful final
//! pipeline or trailing printf must not hide a failed prerequisite.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Query<'a> {
    Locate(&'a str),
    Version(&'a str),
}

/// Accept only ordinary executable names, never paths, arguments, shell
/// expressions, aliases with whitespace, base64 strings or credentials.
pub(super) fn simple_name(value: &str) -> bool {
    value.len() <= 40
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
        && !value.contains("..")
        && ![
            "sk-",
            "sk_",
            "ghp_",
            "github_pat_",
            "glpat-",
            "xox",
            "akia",
            "asia",
            "eyj",
        ]
        .iter()
        .any(|p| value.to_ascii_lowercase().starts_with(p))
        && value.split(['.', '-', '_']).all(|part| part.len() <= 24)
        && rust_ops_common::redact::redact_str(value) == value
        && rust_ops_common::opskey::mask(value) == value
}

pub(super) fn query(command: &str) -> Option<Query<'_>> {
    let line = command.trim_matches([' ', '\t']);
    if line.len() > 80 || line.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
        return None;
    }
    let mut words = line.split_ascii_whitespace();
    match (words.next()?, words.next()?, words.next(), words.next()) {
        ("command", "-v", Some(name), None) if simple_name(name) => Some(Query::Locate(name)),
        (name, "--version" | "-V" | "-v", None, None) if simple_name(name) => {
            Some(Query::Version(name))
        }
        _ => None,
    }
}

pub(super) fn tool_path(name: &str, raw: &str) -> bool {
    raw.starts_with('/')
        && raw.len() <= 192
        && raw.rsplit('/').next() == Some(name)
        && raw.split('/').skip(1).all(|s| {
            let folder = s.strip_prefix('.').unwrap_or(s);
            !matches!(folder, "ssh" | "gnupg" | "secrets" | "credentials")
                && (simple_name(folder) || valid_version(folder))
        })
}

pub(super) fn valid_version(value: &str) -> bool {
    (3..=30).contains(&value.len())
        && (1..=4).contains(&value.matches('.').count())
        && value
            .split('.')
            .all(|s| !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Retain only the numeric dotted version, never a banner, arbitrary output
/// tokens, build hashes or user-specific metadata.
pub(super) fn version(tool: &str, output: &ExecOutput) -> Option<String> {
    if output.truncated || output.exit_code != Some(0) {
        return None;
    }
    let raw = if output.stdout.trim().is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    let line = raw.lines().next()?.trim();
    if line.len() > 256 {
        return None;
    }
    let mut words = line.split_ascii_whitespace().take(5);
    let first = words.next()?;
    let named = first.trim_end_matches(':').eq_ignore_ascii_case(tool);
    if !named && words.clone().next().is_some() {
        return None;
    }
    let mut part = if named { words.next()? } else { first };
    if part.trim_end_matches(':').eq_ignore_ascii_case("version") {
        part = words.next()?;
    }
    if let Some((label, value)) = part.split_once('/') {
        if !label.eq_ignore_ascii_case(tool) {
            return None;
        }
        part = value;
    }
    let token = part.trim_end_matches(',');
    let token = token.strip_prefix('v').unwrap_or(token);
    valid_version(token).then(|| token.to_owned())
}

/// POSIX command -v returns a nonzero status when the name is absent. Only
/// clean misses are reusable; malformed / decorated output is inconclusive.
pub(super) fn absent(output: &ExecOutput) -> bool {
    !output.truncated
        // 127 can also mean the lookup itself was unavailable.
        && output.exit_code == Some(1)
        && output.stdout.trim().is_empty()
        && output.stderr.trim().is_empty()
}

fn diagnostic(line: &str) -> Option<(&str, bool)> {
    // An actual shell prefix allows us to recognize a missing interpreter
    // inside a script even if its name is not a top-level command.
    static DIAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:(-?(?:/(?:usr/)?bin/)?(?:ba|da|z|k|a)?sh):\s*(?:(?:line )?[0-9]+:\s*)?)?(?:exec:\s*)?([a-zA-Z0-9_+./-]{1,160}): (?:command )?not found$"
    ).expect("shell diagnostic")
    });
    let line = line.trim();
    if line.len() > 256 {
        return None;
    }
    static ZSH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:/bin/)?zsh:(?:[0-9]+:)?\s*command not found: ([a-zA-Z0-9_+./-]{1,160})$")
            .expect("zsh diagnostic")
    });
    if let Some(cap) = ZSH.captures(line) {
        return Some((cap.get(1)?.as_str(), true));
    }
    let cap = DIAG.captures(line)?;
    Some((cap.get(2)?.as_str(), cap.get(1).is_some()))
}

/// Only a directly guarded, optional command may leave a zero exit
/// successful. A missing required tool behind a pipeline stays a failure.
fn requirement(command: &str, tool: &str) -> Option<bool> {
    let mut optional = false;
    // File-descriptor duplication is not a background operation. Count
    // a direct "tool 2>&1 || true" as optional, but not a pipeline.
    let normalized = command.replace("2>&1", " ").replace("1>&2", " ");
    for group in normalized.split(['\n', ';']) {
        let mut pieces = group.split("||").peekable();
        while let Some(piece) = pieces.next() {
            let mut found = false;
            let mut last = false;
            let mut segments = piece.split("&&").peekable();
            while let Some(segment) = segments.next() {
                last = segments.peek().is_none() && !segment.contains(['&', '|']);
                for segment in segment.split(['&', '|']) {
                    let mut words = segment.split_ascii_whitespace();
                    let exe = words.find(|word| {
                        !word.contains('=')
                            && !matches!(*word, "if" | "then" | "else" | "do" | "!" | "command")
                    });
                    if exe.is_some_and(|s| s.trim_matches(['\'', '"']) == tool) {
                        found = true;
                        break;
                    }
                }
                if found {
                    break;
                }
            }
            if found {
                let direct_guard = pieces.peek().is_some_and(|next| {
                    let code = next.split_once(" #").map_or(*next, |(before, _)| before);
                    matches!(code.trim(), "true" | ":")
                });
                if last && direct_guard {
                    optional = true;
                } else {
                    return Some(true);
                }
            }
        }
    }
    optional.then_some(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Missing {
    Required,
    Optional,
    Status127,
}

pub(super) fn missing(command: &str, output: &ExecOutput) -> Option<Missing> {
    if output.exit_code == Some(127) {
        return Some(Missing::Status127);
    }
    let mut optional = false;
    let mut checked = std::collections::HashMap::new();
    for (data, stderr) in [(&output.stderr, true), (&output.stdout, false)] {
        if !data.contains("not found") {
            continue;
        }
        for line in data.lines().filter(|s| s.contains("not found")) {
            let Some((tool, shell)) = diagnostic(line) else {
                continue;
            };
            // Bound repeated parsing on large or adversarial logs. Do not
            // hide a late failure after many unrelated "not found" lines.
            if checked.len() >= 64 && !checked.contains_key(tool) {
                if stderr && shell {
                    return Some(Missing::Required);
                }
                continue;
            }
            match *checked
                .entry(tool)
                .or_insert_with(|| requirement(command, tool))
            {
                Some(false) => optional = true,
                Some(true) => return Some(Missing::Required),
                None if shell && stderr => return Some(Missing::Required),
                None => {}
            }
        }
    }
    optional.then_some(Missing::Optional)
}

pub(super) fn safe(text: &str) -> String {
    let mut masked = rust_ops_common::redact::redact_str(&rust_ops_common::opskey::mask(text));
    // A truncated PEM has no END line for the regular redactor to match.
    if let Some(index) = masked.find("-----BEGIN ") {
        let header = masked[index..].lines().next().unwrap_or_default();
        if header.contains("PRIVATE KEY") {
            masked.truncate(index);
            masked.push_str("[REDACTED PRIVATE KEY]");
        }
    }
    masked
}

pub(super) fn outcome(command: &str, output: &ExecOutput) -> ToolOutcome {
    // Mask the streams independently so an incomplete secret cannot discard
    // the actual exit code, the truncation flag or the other stream.
    let receipt = ExecOutput {
        exit_code: output.exit_code,
        truncated: output.truncated,
        stdout: safe(&output.stdout),
        stderr: safe(&output.stderr),
    };
    let (mut success, mut text) = format_exec_output(&receipt);
    let lookup = matches!(query(command), Some(Query::Locate(_)));
    match missing(command, output) {
        Some(Missing::Status127) if lookup => {
            success = false;
            text.push_str("\n位置查询本身返回 127，无法确认目标工具是否存在。");
        }
        Some(Missing::Required) => {
            success = false;
            text.push_str("\n检测到命令缺失，末尾退出码不能证明整步完成。请核对可用路径或等价工具，先检查已有变更，勿重复写入。");
        }
        Some(Missing::Status127) => {
            success = false;
            text.push_str(
                "\n退出码 127，可能缺少命令或解释器。请先核实工具及实际变更，勿重复写入。",
            );
        }
        Some(Missing::Optional) => {
            text.push_str("\n有可选命令缺失，相关结果未获取，其余步骤仍需按输出判断。")
        }
        None if absent(output) && lookup => {
            text.push_str("\n当前非交互 SSH 环境未找到该工具，可核实其他路径或等价工具。")
        }
        None if lookup && (output.stdout.trim().is_empty() || output.truncated) => {
            success = false;
            text.push_str("\n位置查询没有提供完整结果，无法确认工具是否存在。");
        }
        None if output.stdout.trim().is_empty()
            && command.split_once("||").is_some_and(|(left, right)| {
                matches!(query(left), Some(Query::Locate(_)))
                    && matches!(right.trim(), "true" | ":")
            }) =>
        {
            text.push_str("\n可选位置查询未返回结果，退出码不能证明该工具存在。");
        }
        None => {}
    }
    if success {
        ToolOutcome::success(text)
    } else {
        ToolOutcome::failure(text)
    }
}
