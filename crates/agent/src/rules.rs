//! Additional policy pinned to the target for this run.
use crate::{
    evaluate_invocation, permission::classify_invocation, Decision, PermissionMode, ToolInvocation,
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
    let p = pattern.trim_end_matches('/');
    if p.is_empty() {
        return pattern == "/";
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
}
impl Policy {
    pub fn evaluate(&self, mode: PermissionMode, op: &ToolInvocation) -> Decision {
        let base = evaluate_invocation(mode, op);
        if matches!(base, Decision::Deny(_)) {
            return base;
        }
        let confirm = || Decision::Confirm("命中 Airlock 审阅策略，请核对操作与目标。".into());
        let risk = classify_invocation(op);
        let write = risk.risk == crate::ToolRisk::Write;
        match op {
            ToolInvocation::FileChange { path, .. }
                if self.review || self.paths.iter().any(|p| protected(path, p)) =>
            {
                return confirm()
            }
            ToolInvocation::RunCommand { command, .. } => {
                let has = |rules: &[String]| {
                    rules.iter().any(|rule| {
                        command
                            .split([';', '|', '&', '\n', '(', ')', '\x60'])
                            .any(|chunk| {
                                let s = chunk.trim_start();
                                let s = s.strip_prefix("sudo ").unwrap_or(s).trim_start();
                                let exe = s.split_whitespace().next().unwrap_or("");
                                let name = exe.rsplit('/').next().unwrap_or(exe);
                                prefix(s, rule) || prefix(&s[exe.len() - name.len()..], rule)
                            })
                    })
                };
                if has(&self.deny) {
                    return Decision::Deny("此命令已由 Airlock 禁止规则拦截。".into());
                }
                if has(&self.ask)
                    || (write
                        && (self.review
                            || self.paths.iter().any(|p| {
                                command
                                    .split([' ', '\t', '\n', '\'', '"', ';', '>', '='])
                                    .any(|arg| protected(arg, p))
                            })))
                {
                    return confirm();
                }
                if !risk.unknown
                    && !risk.severe
                    && !command.contains([
                        ';', '|', '&', '\n', '(', ')', '$', '\x60', '>', '<', '\\', '\'', '"',
                    ])
                    && self.allow.iter().any(|p| prefix(command, p))
                {
                    return Decision::Allow;
                }
            }
            _ => {}
        }
        base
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
