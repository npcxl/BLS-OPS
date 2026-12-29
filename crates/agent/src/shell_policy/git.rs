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
    if matches!(cmd, "clean" | "filter-branch" | "filter-repo" | "rm")
        || (cmd == "reset" && has(&["--hard"]))
        || (cmd == "worktree" && matches!(sub, "remove" | "prune"))
        || (cmd == "stash" && matches!(sub, "drop" | "clear"))
        || (matches!(cmd, "push" | "branch" | "tag" | "checkout" | "switch")
            && (forced || has(&["--delete", "-d", "--discard-changes"])))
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
        "branch" => rest.iter().all(|a| {
            matches!(
                a.as_str(),
                "--show-current"
                    | "-a"
                    | "--all"
                    | "-r"
                    | "--remotes"
                    | "-v"
                    | "-vv"
                    | "--list"
                    | "--no-color"
            )
        }),
        "remote" => matches!(sub, "" | "-v" | "--verbose" | "get-url" | "show"),
        "tag" => rest.is_empty() || has(&["-l", "--list"]),
        "config" => {
            (matches!(sub, "get" | "list")
                || has(&["--get", "--get-all", "--get-regexp", "--list", "-l"]))
                && !has(&[
                    "--unset",
                    "--unset-all",
                    "--add",
                    "--replace-all",
                    "--remove-section",
                    "--edit",
                ])
        }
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
            "rm -rf /opt/app/dist && mv /tmp/dist /opt/app/dist",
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
