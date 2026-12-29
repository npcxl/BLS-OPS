//! Assignment-only shell segments. Never apply this exception to a wrapper's
//! argument list or to a substituted command used as an executable.
use super::{critical_path, unknown, write, CommandRisk};

pub(super) fn classify(words: &[String]) -> CommandRisk {
    for word in words {
        let Some((key, value)) = word.split_once('=') else {
            return unknown("无法识别变量赋值");
        };
        if matches!(
            key,
            "PATH"
                | "IFS"
                | "CDPATH"
                | "ENV"
                | "BASH_ENV"
                | "SHELLOPTS"
                | "BASHOPTS"
                | "PS4"
                | "PROMPT_COMMAND"
                | "GIT_SSH_COMMAND"
                | "GIT_EXEC_PATH"
                | "GIT_SSH"
        ) || key.starts_with("LD_")
            || key.starts_with("DYLD_")
            || key.starts_with("GIT_CONFIG")
        {
            return unknown("变量会改变命令查找或程序加载方式，请核对执行环境");
        }
        if value.starts_with('/') && critical_path(value) {
            return unknown("变量指向系统关键路径，请核对操作目标");
        }
    }
    write("设置当前脚本的工作变量")
}

#[cfg(test)]
mod tests {
    use crate::permission::{evaluate_invocation, Decision, PermissionMode};
    use crate::tools::ToolInvocation;

    fn decision(mode: PermissionMode, command: &str) -> Decision {
        evaluate_invocation(
            mode,
            &ToolInvocation::RunCommand {
                command: command.into(),
                timeout_seconds: 60,
            },
        )
    }

    #[test]
    fn worktree_and_temporary_release_variables_respect_access() {
        for command in [
            r#"w=$(mktemp -d /opt/opsweb-redeploy-4ef6973.XXXXXX) && git -C /root/opsweb worktree add --detach "$w" 4ef697324c38e8c1b407bbe0c8e1724dcf6229d1 && git -C "$w" status --short --branch && printf 'WORKTREE=%s\n' "$w""#,
            r#"release="/opt/site" rev=$(git rev-parse HEAD) && printf '%s' "$rev""#,
            r#"dir="$(mktemp -d)" && git -C "$dir" status --short"#,
        ] {
            assert_eq!(
                decision(PermissionMode::Full, command),
                Decision::Allow,
                "{command}"
            );
            assert!(matches!(
                decision(PermissionMode::ReadOnly, command),
                Decision::Deny(_)
            ));
            assert!(matches!(
                decision(PermissionMode::Ask, command),
                Decision::Confirm(_)
            ));
        }
    }

    #[test]
    fn worktree_still_honors_explicit_review_and_deny_rules() {
        let request = ToolInvocation::RunCommand {
            command: r#"dir=$(mktemp -d) && git worktree add --detach "$dir" HEAD"#.into(),
            timeout_seconds: 60,
        };
        let mut policy = crate::rules::Policy::default();
        assert_eq!(
            policy.evaluate(PermissionMode::Full, &request),
            Decision::Allow
        );
        policy.ask.push("git worktree add".into());
        assert!(matches!(
            policy.evaluate(PermissionMode::Full, &request),
            Decision::Confirm(_)
        ));
        policy.deny.push("mktemp".into());
        assert!(matches!(
            policy.evaluate(PermissionMode::Full, &request),
            Decision::Deny(_)
        ));
    }

    #[test]
    fn assignments_do_not_authorize_nested_or_following_actions() {
        for command in [
            "w=$(reboot) && git status",
            "x=$(echo $(rm /etc/ssh/sshd_config))",
            "x=$(unrecognized-action) && git status",
            "w=$(mktemp -d) && git reset --hard HEAD",
            "w=$(mktemp -d) && shutdown now",
            "w=$(mktemp -d) && systemctl restart sshd",
            r#"svc=sshd; systemctl stop "$svc""#,
            "PATH=/tmp; git status",
            "LD_PRELOAD=/tmp/hook; git status",
            "f=/etc/ssh/sshd_config; cp config $f",
        ] {
            assert!(
                matches!(
                    decision(PermissionMode::Full, command),
                    Decision::Confirm(_)
                ),
                "{command}"
            );
        }
    }
}
