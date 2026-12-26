use super::Grant;
use crate::{
    agent::{Lang, ToolRisk},
    safe::shell_quote,
};
use serde_json::{json, Value};

pub(super) fn valid_ssh_repository(repo: &str) -> bool {
    let Some((host, path)) = repo.strip_prefix("git@").and_then(|s| s.split_once(':')) else {
        return false;
    };
    repo.len() <= 512
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && path.contains('/')
        && path.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('-')
                && !matches!(s, "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        })
}

pub(super) fn valid_repository(repo: &str) -> bool {
    if repo.starts_with("git@") {
        return valid_ssh_repository(repo);
    }
    let Ok(url) = reqwest::Url::parse(repo) else {
        return false;
    };
    let Some((authority, path)) = repo
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    repo.len() <= 512
        && url.as_str() == repo
        && url.host_str().is_some()
        && !authority.contains('@')
        && url.query().is_none()
        && url.fragment().is_none()
        && path.split('/').all(|s| {
            !s.is_empty()
                && !matches!(s, "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        })
}

pub(crate) fn schema(grants: &[Grant], plan: bool) -> Value {
    let repositories: Vec<_> = grants.iter().map(|g| &g.repository).collect();
    let writable: Vec<_> = grants
        .iter()
        .filter(|g| g.allow_push)
        .map(|g| &g.repository)
        .collect();
    let mut required = vec!["repository", "action"];
    if plan {
        required.push("step");
    }
    let mut actions = vec!["branches", "clone", "pull"];
    if !writable.is_empty() {
        actions.push("push");
    }
    json!({"type":"function","function":{
      "name":"git_repository",
      "description":format!("Use this for authorized HTTPS or SSH Git on the current server. Never request or pass tokens or private keys. Use branches to inspect, clone into a new directory, pull only fast-forward on a clean matching branch. Push only on user request, with the verified HEAD hash and matching branch, never force. Push enabled for: {writable:?}"),
      "parameters":{"type":"object","additionalProperties":false,"required":required,"properties":{
        "action":{"type":"string","enum":actions},
        "repository":{"type":"string","enum":repositories},
        "path":{"type":"string","description":"Absolute remote checkout path. Required except for branches."},
        "branch":{"type":"string","description":"Branch name. Required for pull and push; optional for clone."},
        "commit":{"type":"string","description":"Full verified current HEAD object ID. Required for push."},
        "step":{"type":"string","description":"Plan step ID if a plan is active."},
        "verifies":{"type":"string","description":"For branches only, the plan action ID of the push to verify."}
      }}
    }})
}

pub(crate) struct Operation {
    pub repository: String,
    pub action: String,
    pub path: String,
    branch: String,
    commit: String,
}

impl Operation {
    pub fn parse(args: &Value, lang: Lang) -> Result<Self, String> {
        let invalid = match lang {
            Lang::Zh => "请核对已授权的 Git 仓库、操作、绝对路径与分支。推送需提供完整提交 ID。",
            Lang::En => "Check the authorized Git URL, action, absolute path and branch. Push requires a full commit ID.",
        };
        let fields = args.as_object().ok_or(invalid)?;
        if fields.iter().any(|(k, v)| {
            !matches!(
                k.as_str(),
                "repository"
                    | "action"
                    | "path"
                    | "branch"
                    | "step"
                    | "commit"
                    | "skillId"
                    | "verifies"
            ) || !v.is_string()
        }) {
            return Err(invalid.into());
        }
        let get = |key: &str| args[key].as_str().unwrap_or_default().to_owned();
        let op = Self {
            repository: get("repository"),
            action: get("action"),
            path: get("path"),
            branch: get("branch"),
            commit: get("commit"),
        };
        if !valid_repository(&op.repository)
            || !matches!(op.action.as_str(), "branches" | "clone" | "pull" | "push")
        {
            return Err(invalid.into());
        }
        if op.action == "branches" {
            if !op.path.is_empty() || !op.branch.is_empty() {
                return Err(invalid.into());
            }
        } else if op.path.len() > 2048
            || !op.path.starts_with('/')
            || op.path.trim() != op.path
            || op.path[1..].split('/').any(|s| {
                s.is_empty() || matches!(s, "." | ".." | ".git") || s.chars().any(char::is_control)
            })
        {
            return Err(invalid.into());
        }
        let branch = &op.branch;
        if branch.is_empty() {
            if matches!(op.action.as_str(), "pull" | "push") {
                return Err(invalid.into());
            }
        } else if branch.len() > 200
            || branch.starts_with('-')
            || branch.contains("..")
            || branch.ends_with('.')
            || branch
                .split('/')
                .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
            || !branch
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b))
        {
            return Err(invalid.into());
        }
        if op.action == "push" {
            if !matches!(op.commit.len(), 40 | 64)
                || !op.commit.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(invalid.into());
            }
        } else if !op.commit.is_empty() {
            return Err(invalid.into());
        }
        Ok(op)
    }

    pub fn authorized(&self, g: &Grant) -> bool {
        self.repository == g.repository && (self.action != "push" || g.allow_push)
    }

    pub fn risk(&self) -> ToolRisk {
        match self.action.as_str() {
            "branches" => ToolRisk::Read,
            "push" => ToolRisk::Danger,
            _ => ToolRisk::Write,
        }
    }

    pub fn display(&self) -> String {
        let mut args = vec![
            "Git".to_owned(),
            self.action.clone(),
            self.repository.clone(),
        ];
        // Only the path can contain whitespace. Keep it last for evidence matching.
        for v in [&self.branch, &self.commit] {
            if !v.is_empty() {
                args.push(v.clone());
            }
        }
        if !self.path.is_empty() {
            args.push(shell_quote(&self.path));
        }
        args.join(" ")
    }

    pub(super) fn script(&self) -> String {
        let args = [
            &self.action,
            &self.repository,
            &self.path,
            &self.branch,
            &self.commit,
        ]
        .map(|s| shell_quote(s))
        .join(" ");
        let script = shell_quote(&include_str!("remote.sh").replace("\r\n", "\n"));
        format!("exec /usr/bin/env -i PATH=/usr/bin:/bin HOME=/dev/null LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 GIT_LFS_SKIP_SMUDGE=1 /bin/sh -c {script} git-access {args}")
    }
}

// Both labels are generated by Operation::display. A local HEAD check cannot
// prove that a remote branch advanced, even if it mentions the checkout path.
pub(crate) fn push_verified(write: &str, probe: &str, stdout: &str) -> bool {
    let mut fields = write.split_whitespace();
    let (Some("Git"), Some("push"), Some(url), Some(branch), Some(commit)) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return false;
    };
    let expected = format!("{commit}\trefs/heads/{branch}");
    probe == format!("Git branches {url}") && stdout.lines().any(|line| line == expected)
}
