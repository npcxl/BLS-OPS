//! Additional policy pinned to the target for this run.
use crate::{
    permission::{classify_invocation, decide, InvocationRisk},
    shell_policy::{command_words, paths},
    Decision, PermissionMode, ToolInvocation, ToolRisk,
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub deny: Vec<String>,
    pub ask: Vec<String>,
    pub allow: Vec<String>,
    pub paths: Vec<String>,
    pub review: bool,
}
fn prefix(command: &str, rule: &str) -> bool {
    let mut words = command.split_whitespace();
    !rule.trim().is_empty() && rule.split_whitespace().all(|p| words.next() == Some(p))
}
fn protected(path: &str, pattern: &str) -> bool {
    let pattern = paths::lexical(pattern);
    let normalized = paths::lexical(path);
    matches_pattern(path, &pattern)
        || (normalized != path && matches_pattern(&normalized, &pattern))
}

fn matches_pattern(path: &str, pattern: &str) -> bool {
    let p = pattern.trim_end_matches('/');
    if p.is_empty() {
        return pattern == "/" && path.starts_with('/');
    }
    if !p.contains('*') {
        return path == p || path.strip_prefix(p).is_some_and(|s| s.starts_with('/'));
    }
    let mut parts = p.split('*');
    let first = parts.next().unwrap();
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };
    let last = parts.next_back().unwrap();
    for part in parts {
        let Some((_, next)) = rest.split_once(part) else {
            return false;
        };
        rest = next;
    }
    rest.ends_with(last)
        || rest
            .match_indices(last)
            .any(|(i, _)| rest[i + last.len()..].starts_with('/'))
}
/// Stable attribution, shared by UI diagnostics and the live runner. No
/// authorization decision may depend on the localized explanation text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Invalid,
    Read,
    Mode,
    Severe,
    Uncertain,
    External,
    Denied,
    Ask,
    Review,
    Protected,
    Allowed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub decision: Decision,
    pub source: Origin,
    /// Zero-based position within the effective list for this origin.
    /// No command text or matched secret is included in diagnostics.
    pub rule_index: Option<usize>,
    pub risk: InvocationRisk,
}

impl Evaluation {
    fn at(mut self, index: usize) -> Self {
        self.rule_index = Some(index);
        self
    }
    pub fn needs_evidence(&self, mode: PermissionMode) -> bool {
        matches!(mode, PermissionMode::Full | PermissionMode::Ask)
            && self.source == Origin::Uncertain
            && matches!(self.decision, Decision::Confirm(_))
    }
    pub fn ordinary_review(&self) -> bool {
        matches!(self.decision, Decision::Confirm(_))
            && self.source == Origin::Mode
            && !self.risk.unknown
            && !self.risk.severe
    }
}

fn matched_rule(command: &str, words: &[Vec<String>], rules: &[String]) -> Option<usize> {
    rules.iter().position(|rule| {
        if rule.trim().is_empty() {
            return false;
        }
        if prefix(command, rule) {
            return true;
        }
        if words.iter().any(|args| {
            let mut actual = args.iter().map(String::as_str);
            rule.split_whitespace()
                .all(|part| actual.next() == Some(part))
        }) {
            return true;
        }
        // Retain the conservative pre-AST matching for incomplete input.
        words.is_empty()
            && command
                .split([';', '|', '&', '\n', '(', ')', '\x60'])
                .any(|s| {
                    let chunk = s
                        .trim_start()
                        .strip_prefix("sudo ")
                        .unwrap_or(s)
                        .trim_start();
                    let exe = chunk.split_whitespace().next().unwrap_or("");
                    let name = exe.rsplit('/').next().unwrap_or(exe);
                    prefix(chunk, rule) || prefix(&chunk[exe.len() - name.len()..], rule)
                })
    })
}

fn path_match(command: &str, words: &[Vec<String>], pattern: &str) -> bool {
    let mut locations = paths::Locations::default();
    for argv in words {
        if !locations.observe(argv)
            && locations.touches(argv.get(1..).unwrap_or_default(), |path| {
                protected(path, pattern)
            })
        {
            return true;
        }
    }
    let matches = |arg: &str| {
        let value = paths::operand(arg);
        protected(value, pattern) || protected(arg, pattern)
    };
    words.iter().flatten().any(|s| matches(s))
        || command
            .split([' ', '\t', '\n', '\'', '"', ';', '>', '='])
            .any(matches)
}

impl Policy {
    pub fn evaluate(&self, mode: PermissionMode, op: &ToolInvocation) -> Decision {
        self.report(mode, op).decision
    }

    /// Only for application-owned, fixed read-only probes. An interactive
    /// command must always go through report(), including its base risk.
    pub fn inspection(&self, command: &str) -> Decision {
        if self.deny.is_empty() && self.ask.is_empty() {
            return Decision::Allow;
        }
        let words = command_words(command);
        self.command_rule(command, &words)
            .map_or(Decision::Allow, |(_, _, decision)| decision)
    }

    fn command_rule(
        &self,
        command: &str,
        words: &[Vec<String>],
    ) -> Option<(Origin, usize, Decision)> {
        if let Some(index) = matched_rule(command, words, &self.deny) {
            return Some((
                Origin::Denied,
                index,
                Decision::Deny("命中「禁止执行」规则，未派发此操作。".into()),
            ));
        }
        if let Some(index) = matched_rule(command, words, &self.ask) {
            return Some((
                Origin::Ask,
                index,
                Decision::Confirm("命中「始终询问」规则，请核对操作与目标。".into()),
            ));
        }
        None
    }

    pub fn report(&self, mode: PermissionMode, op: &ToolInvocation) -> Evaluation {
        let risk = classify_invocation(op);
        let write = risk.risk == ToolRisk::Write;
        let base = decide(mode, risk.clone());
        let result = |source, decision| Evaluation {
            source,
            decision,
            rule_index: None,
            risk: risk.clone(),
        };
        if crate::permission::ambiguous_preview(op) {
            return result(
                Origin::Invalid,
                Decision::Deny(crate::permission::INVALID_PREVIEW.into()),
            );
        }
        let source = if !write {
            Origin::Read
        } else if mode == PermissionMode::ReadOnly {
            Origin::Mode
        } else if risk.severe {
            Origin::Severe
        } else if matches!(op, ToolInvocation::UseTool { .. }) {
            Origin::External
        } else if risk.unknown {
            Origin::Uncertain
        } else {
            Origin::Mode
        };
        let mut protected_write = None;
        match op {
            ToolInvocation::FileChange { path, .. } => {
                protected_write = self.paths.iter().position(|p| protected(path, p));
            }
            ToolInvocation::RunCommand { command, .. } => {
                if !self.deny.is_empty()
                    || !self.ask.is_empty()
                    || (write && !self.paths.is_empty())
                {
                    let words = command_words(command);
                    if let Some((origin, index, d)) = self.command_rule(command, &words) {
                        if origin == Origin::Denied || !matches!(base, Decision::Deny(_)) {
                            return result(origin, d).at(index);
                        }
                    }
                    if write {
                        protected_write = self
                            .paths
                            .iter()
                            .position(|p| path_match(command, &words, p));
                    }
                }
                if write
                    && mode == PermissionMode::Ask
                    && !self.review
                    && protected_write.is_none()
                    && !risk.unknown
                    && !risk.severe
                    && command
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b" /._=:+,@%-".contains(&b))
                {
                    if let Some(index) = self.allow.iter().position(|p| prefix(command, p)) {
                        return result(Origin::Allowed, Decision::Allow).at(index);
                    }
                }
            }
            _ => return result(source, base),
        }
        if matches!(base, Decision::Deny(_)) {
            return result(source, base);
        }
        if let Some(index) = protected_write {
            return result(
                Origin::Protected,
                Decision::Confirm("涉及设置中指定的保护路径，请核对实际目标。".into()),
            )
            .at(index);
        }
        if write && self.review {
            return result(
                Origin::Review,
                Decision::Confirm("当前审批策略要求写入前询问。".into()),
            );
        }
        result(source, base)
    }
}
#[test]
fn scoped_rules_cannot_elevate_high_risk_or_read_only() {
    let p = Policy {
        deny: vec!["docker rm".into()],
        ask: vec!["docker ps".into()],
        allow: vec!["docker".into(), "rm".into()],
        ..Default::default()
    };
    let run = |s: &str, m| {
        p.evaluate(
            m,
            &ToolInvocation::RunCommand {
                command: s.into(),
                timeout_seconds: 8,
            },
        )
    };
    assert!(matches!(
        run("docker ps; docker rm x", PermissionMode::Full),
        Decision::Deny(_)
    ));
    assert!(matches!(
        run("docker ps", PermissionMode::Full),
        Decision::Confirm(_)
    ));
    assert!(matches!(
        run("rm /etc/ssh/sshd_config", PermissionMode::ReadOnly),
        Decision::Deny(_)
    ));
    assert!(!matches!(
        run("rm -rf /", PermissionMode::Full),
        Decision::Allow
    ));
    assert!(protected("/srv/a/b.conf", "/srv/*.conf"));
    assert!(!protected("/srv/www-other", "/srv/www"));
}
