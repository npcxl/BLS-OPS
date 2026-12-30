//! Distinguish inspections, ordinary repository changes and destructive operations.
//! Global options and pathspecs are not subcommands. Never run aliases to classify them.
use super::{severe_write, unknown, write, CommandRisk};

fn invocation(mut args: &[String]) -> Option<(&str, &[String])> {
    while let Some((arg, rest)) = args.split_first() {
        args = match arg.as_str() {
            "-C" | "--git-dir" | "--work-tree" => rest.get(1..)?,
            "-c" => {
                let (value, rest) = rest.split_first()?;
                let (key, _) = value.split_once('=')?;
                if !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "core.quotepath"
                        | "color.ui"
                        | "color.status"
                        | "color.diff"
                        | "log.showsignature"
                        | "advice.detachedhead"
                ) {
                    return None;
                }
                rest
            }
            "--bare"
            | "--no-pager"
            | "-P"
            | "--literal-pathspecs"
            | "--no-optional-locks"
            | "--no-replace-objects"
            | "--no-lazy-fetch" => rest,
            flag if flag.starts_with("--work-tree=") || flag.starts_with("--git-dir=") => rest,
            flag if flag.starts_with('-') => return None,
            cmd => return Some((cmd, rest)),
        };
    }
    None
}

// Dry-run must be an actual option, not a pathspec or the operand of -e.
// Reject option negation, interactive clean and unfamiliar short flag clusters.
fn clean_preview(mut args: &[String]) -> bool {
    let mut preview = false;
    while let Some((arg, rest)) = args.split_first() {
        args = rest;
        match arg.as_str() {
            "--" => break,
            "--dry-run" => preview = true,
            "--force" | "--quiet" => (),
            "-e" | "--exclude" => {
                let Some((value, tail)) = args.split_first() else {
                    return false;
                };
                if value.starts_with('-') {
                    return false;
                }
                args = tail;
            }
            s if s.starts_with("--exclude=") => (),
            s if s.starts_with('-') => {
                if !s[1..].chars().all(|c| "dnfxXq".contains(c)) {
                    return false;
                }
                preview |= s.contains('n');
            }
            _ => (),
        }
    }
    preview
}

fn config_query(mut args: &[String]) -> bool {
    let mut fields = Vec::new();
    let mut mode = None;
    while let Some((arg, rest)) = args.split_first() {
        args = rest;
        match arg.as_str() {
            "--system" | "--global" | "--local" | "--worktree" | "--show-origin"
            | "--show-scope" | "--includes" | "--no-includes" | "--name-only" | "-z" | "--null"
            | "--bool" | "--int" | "--bool-or-int" | "--path" | "--fixed-value" | "--all"
            | "--regexp" | "--get-colorbool" => (),
            "--type" | "--file" | "-f" | "--blob" | "--default" => {
                let Some((value, tail)) = args.split_first() else {
                    return false;
                };
                if value.starts_with('-') {
                    return false;
                }
                args = tail;
            }
            s if ["--file=", "--type=", "--default=", "--blob="]
                .iter()
                .any(|p| s.starts_with(p)) =>
            {
                ()
            }
            "--list" | "-l" | "--get" | "--get-all" | "--get-regexp" | "--get-urlmatch" => {
                if mode.replace(arg.as_str()).is_some() {
                    return false;
                }
            }
            v if !v.starts_with('-') => fields.push(v),
            _ => return false,
        }
    }
    match (mode, fields.as_slice()) {
        (Some("--list" | "-l"), []) | (None, ["list"]) => true,
        (Some("--get" | "--get-all" | "--get-regexp" | "--get-urlmatch"), [_] | [_, _]) => true,
        (None, ["get", _] | ["get", _, _]) => true,
        (None, [key]) => key
            .split_once('.')
            .is_some_and(|(s, k)| !s.is_empty() && !k.is_empty()),
        _ => false,
    }
}

fn branch_query(args: &[String]) -> bool {
    let mut list = false;
    for arg in args {
        match arg.as_str() {
            "--list" | "-l" => list = true,
            "--show-current" | "--all" | "--remotes" | "--no-color" | "--verbose"
            | "--no-column" | "--no-abbrev" | "--no-merged" | "--merged" | "--contains" => (),
            v if v.starts_with("--sort=") || v.starts_with("--format=") => (),
            v if v.starts_with('-') && v[1..].chars().all(|c| "arv".contains(c)) => (),
            v if list && !v.starts_with('-') => (),
            _ => return false,
        }
    }
    true
}

pub(super) fn classify(args: &[String]) -> CommandRisk {
    let Some((cmd, rest)) = invocation(args) else {
        return unknown("无法确认 Git 的全局选项或执行配置，请核对配置及仓库。");
    };
    let flags = &rest[..rest.iter().position(|a| a == "--").unwrap_or(rest.len())];
    let has = |names: &[&str]| flags.iter().any(|s| names.contains(&s.as_str()));
    let sub = flags.first().map(String::as_str).unwrap_or("");
    let forced = has(&["-f", "--force", "-D", "--mirror"])
        || flags
            .iter()
            .any(|s| s.starts_with("--force-") || s.starts_with('+') || s.starts_with(':'));
    if cmd == "clean" && clean_preview(rest) {
        return CommandRisk::ReadOnly;
    }
    if matches!(cmd, "clean" | "filter-branch" | "filter-repo" | "rm")
        || (cmd == "reset" && has(&["--hard"]))
        || (cmd == "worktree" && matches!(sub, "remove" | "prune"))
        || (cmd == "stash" && matches!(sub, "drop" | "clear"))
        || (matches!(cmd, "push" | "branch" | "tag" | "checkout" | "switch")
            && (forced
                || has(&["--delete", "-d", "--discard-changes"])
                || flags.iter().any(|v| {
                    v.starts_with('-')
                        && !v.starts_with("--")
                        && (v.contains('f')
                            || (cmd == "branch" && v.contains(['d', 'D', 'M', 'C'])))
                })))
    {
        return severe_write("此 Git 操作可能覆盖历史、丢弃本地改动或删除文件，请核对目标。");
    }
    if flags.iter().any(|a| {
        a.starts_with("ext::")
            || a.starts_with("--upload-pack")
            || a.starts_with("--receive-pack")
            || a.starts_with("--exec")
            || a.starts_with("--config")
            || a.starts_with("--open-files-in-pager")
            || (cmd == "grep" && a.starts_with("-O"))
            || (cmd == "clone" && (a.starts_with("-c") || a.starts_with("-u")))
            || matches!(a.as_str(), "--ext-diff" | "--textconv" | "--server-option")
    }) || (cmd == "submodule" && sub == "foreach")
    {
        return unknown("Git 参数包含自定义命令、配置或外部程序，请核对实际执行内容。");
    }
    let read = match cmd {
        "status" | "log" | "diff" | "diff-files" | "diff-index" | "diff-tree" | "show"
        | "rev-parse" | "rev-list" | "describe" | "ls-files" | "ls-tree" | "merge-base"
        | "shortlog" | "blame" | "cat-file" | "check-attr" | "check-ignore"
        | "check-ref-format" | "for-each-ref" | "show-ref" | "name-rev" | "count-objects"
        | "version" | "grep" | "show-branch" | "verify-pack" | "cherry" | "range-diff"
        | "whatchanged" => true,
        "worktree" => sub == "list",
        "stash" => matches!(sub, "list" | "show"),
        "reflog" => matches!(sub, "" | "show" | "exists" | "list"),
        "submodule" => matches!(sub, "" | "status" | "summary"),
        "symbolic-ref" => {
            !has(&["-d", "--delete", "-m"])
                && rest.iter().filter(|a| !a.starts_with('-')).count() == 1
        }
        "branch" => branch_query(rest),
        "remote" => {
            matches!(sub, "show" | "get-url")
                || rest
                    .iter()
                    .all(|s| matches!(s.as_str(), "-v" | "--verbose"))
        }
        "tag" => {
            rest.is_empty()
                || has(&["-l", "--list"])
                || matches!(rest,[arg,object] if arg=="--points-at" && !object.starts_with('-'))
        }
        "check-mailmap" => rest.iter().all(|v| !v.starts_with('-') || v == "--stdin"),
        "fsck" => rest.iter().all(|v| {
            matches!(
                v.as_str(),
                "--no-progress"
                    | "--connectivity-only"
                    | "--full"
                    | "--strict"
                    | "--no-reflogs"
                    | "--unreachable"
                    | "--no-dangling"
            )
        }),
        "config" => config_query(rest),
        "pull" | "fetch" | "clone" | "ls-remote" | "checkout" | "switch" | "restore" | "add"
        | "commit" | "merge" | "push" | "rebase" | "cherry-pick" | "reset" | "init" | "archive"
        | "apply" | "revert" | "sparse-checkout" | "update-index" | "maintenance" | "gc"
        | "hash-object" | "bundle" | "update-ref" | "read-tree" => false,
        _ => return unknown("未识别的 Git 子命令可能指向自定义别名或扩展程序，请核对实际操作。"),
    };
    if read
        && !flags.iter().any(|a| {
            a.starts_with("--output")
                || a.starts_with("-O")
                || a.starts_with("--open-files")
                || a.starts_with("--filters")
                || a.starts_with("--recurse-submodules")
        })
    {
        CommandRisk::ReadOnly
    } else {
        write("Git 操作可能访问远端或更改工作区，请核对仓库和分支。")
    }
}

#[cfg(test)]
mod tests {
    use crate::{evaluate_invocation, Decision, PermissionMode::*, ToolInvocation};
    fn decide(mode: crate::PermissionMode, cmd: &str) -> Decision {
        evaluate_invocation(
            mode,
            &ToolInvocation::RunCommand {
                command: cmd.into(),
                timeout_seconds: 30,
            },
        )
    }
    #[test]
    fn ordinary_checks_and_deployments_use_distinct_permissions() {
        for command in [
            "git -C /root/opsweb check-attr --all -- public/downloads",
            r"git -C /root/opsweb diff --stat 4ef6973 FETCH_HEAD && git -C /root/opsweb grep -n -E 'airlockops\.com|ops\.xlcig\.cn|VITE_SITE|SITE_ORIGIN' FETCH_HEAD -- index.html src/entry-server.tsx scripts/prerender.mjs public/robots.txt src/lib src/App.tsx .github",
            "git --no-pager -C /opt/app -c core.quotepath=false worktree list --porcelain",
            "git -C /srv/web for-each-ref refs/heads",
            "git --git-dir=/opt/app/.git check-ignore -- dist",
            "git diff -- public/clean --hard",
        ] {
            for mode in [Full, Ask, ReadOnly] {
                assert_eq!(decide(mode, command), Decision::Allow, "{command}");
            }
        }
        for command in [
            "git -C /opt/app worktree add --detach /opt/release HEAD",

            "git --no-pager -C /opt/app fetch --prune origin main && git -C /opt/app pull --ff-only",
            "git -C /opt/app diff --output=/tmp/changes",
            "git -C /opt/app symbolic-ref HEAD refs/heads/main",
            "systemctl restart web && docker compose -f /opt/app/compose.yml up -d",
            "set -o pipefail; curl --noproxy '*' --silent --max-time 12 https://example.org | sha256sum",
        ] {
            assert_eq!(decide(Full, command),Decision::Allow,"{command}");
            assert!(matches!(decide(Ask, command), Decision::Confirm(_)), "{command}");
            assert!(matches!(decide(ReadOnly, command),Decision::Deny(_)),"{command}");
        }
    }
    #[test]
    fn compound_commands_still_protect_service_stops_and_data_loss() {
        for command in [
            "git -C /srv/web check-attr --all -- public; systemctl stop app",
            "rm -rf /opt/app/dist && mv /tmp/dist /opt/other/dist",
            "rm -rf /etc/nginx/dist && mv /tmp/dist /etc/nginx/dist",
            "rm -rf /opt/app/dist; mv /tmp/dist /opt/app/dist; shutdown now",
            "docker compose -f /opt/app/compose.yml down",
            "docker stop api",
            "sudo service web stop",
            "pm2 stop all",
            "nginx -s quit",
            "git grep hello; rm /etc/nginx/nginx.conf",
            "git -C /srv/web push --force-with-lease origin main",
            "git status; sudo shutdown now",
            "git -c alias.run=!other run",
            "git -C /srv/app grep --open-files-in-pager=other foo",
            "git fetch --upload-pack=other origin",
            "git -C /srv/app submodule foreach other",
        ] {
            assert!(
                matches!(decide(Full, command), Decision::Confirm(_)),
                "{command}"
            );
        }
    }
}
