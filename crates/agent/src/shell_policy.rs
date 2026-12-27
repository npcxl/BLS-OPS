//! Conservative shell command classifier for read-only operations.

use super::permission::CommandRisk;

/// Classifies a shell command as read-only or not.
///
/// Commands are split into pipeline/list segments. Every segment must be a
/// known read-only executable with safe arguments; shell redirection into
/// files, background jobs, command substitution, nested shells and unknown
/// executables are rejected with a specific reason.
pub fn classify_command(command: &str) -> CommandRisk {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return CommandRisk::Unknown {
            reason: "命令为空".to_owned(),
        };
    }
    let segments = match split_segments(trimmed) {
        Ok(segments) => segments,
        Err(reason) => return unknown(reason),
    };
    if segments.is_empty() {
        return CommandRisk::Unknown {
            reason: "没有可判定的命令".to_owned(),
        };
    }
    let mut first_failure: Option<CommandRisk> = None;
    for segment in &segments {
        let risk = classify_segment(segment);
        if matches!(risk, CommandRisk::Write { severe: true, .. }) {
            return risk;
        }
        if risk != CommandRisk::ReadOnly
            && (first_failure.is_none() || matches!(risk, CommandRisk::Unknown { .. }))
        {
            first_failure = Some(risk)
        }
    }
    first_failure.unwrap_or(CommandRisk::ReadOnly)
}

fn write(reason: impl Into<String>) -> CommandRisk {
    CommandRisk::Write {
        severe: false,
        reason: reason.into(),
    }
}

fn severe_write(reason: impl Into<String>) -> CommandRisk {
    CommandRisk::Write {
        severe: true,
        reason: reason.into(),
    }
}

fn unknown(reason: impl Into<String>) -> CommandRisk {
    CommandRisk::Unknown {
        reason: reason.into(),
    }
}

/// Candidates for exact, one-time batch approval. No pipes or redirected output.
pub(crate) fn single_operation(input: &str) -> bool {
    split_segments(input).is_ok_and(|segments| {
        if segments.len() != 1 {
            return false;
        }
        let Some(argv) = segment_without_env(&segments[0]) else {
            return false;
        };
        match argv.first().map(String::as_str) {
            Some("git") => {
                let args = &argv[1..];
                let cmd = if args.first().is_some_and(|arg| arg == "-C") {
                    args.get(2)
                } else {
                    args.first()
                };
                matches!(
                    cmd.map(String::as_str),
                    Some(
                        "status"
                            | "ls-remote"
                            | "branch"
                            | "remote"
                            | "rev-parse"
                            | "log"
                            | "diff"
                            | "show"
                            | "fetch"
                            | "pull"
                            | "rev-list"
                            | "describe"
                    )
                ) && !args.iter().any(|a| {
                    matches!(a.as_str(), "-d" | "-D" | "delete" | "remove" | "rm")
                        || a.starts_with("--delete")
                })
            }
            Some(
                "mkdir" | "touch" | "cp" | "mv" | "install" | "tar" | "unzip" | "docker"
                | "systemctl" | "npm" | "pnpm" | "yarn" | "cargo" | "make",
            ) => !argv.iter().any(|s| {
                matches!(
                    s.as_str(),
                    "rm" | "prune" | "delete" | "rmi" | "reboot" | "poweroff" | "exec" | "run"
                )
            }),
            _ => false,
        }
    })
}

mod split;
use split::split_segments;

fn base_name(command: &str) -> &str {
    command.rsplit('/').next().unwrap_or(command)
}

fn flags_with_value(name: &str) -> &'static [&'static str] {
    match name {
        "systemctl" => &[
            "-H",
            "--host",
            "-t",
            "--type",
            "-p",
            "--property",
            "-n",
            "--lines",
            "-o",
            "--output",
            "--state",
            "--signal",
        ],
        "docker" | "podman" => &["-H", "--host", "--context", "--config", "--log-level", "-c"],
        "kubectl" => &[
            "-n",
            "--namespace",
            "--context",
            "--kubeconfig",
            "-s",
            "--server",
            "--token",
            "--user",
            "--cluster",
            "-o",
            "--output",
            "-l",
            "--selector",
        ],
        "ip" => &["-n", "-netns", "-f", "-family"],
        _ => &[],
    }
}

/// Returns the first positional argument, skipping flags and their values.
fn first_positional<'a>(args: &'a [String], flags: &[&str]) -> Option<&'a str> {
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            return args.get(index + 1).map(String::as_str);
        }
        if arg.starts_with('-') {
            if flags.contains(&arg) {
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        return Some(arg);
    }
    None
}

fn segment_without_env(args: &[String]) -> Option<&[String]> {
    let start = args.iter().position(|arg| {
        !(arg.contains('=')
            && !arg.starts_with('-')
            && arg.split_once('=').is_some_and(|(name, _)| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                    && !name.chars().next().is_some_and(|ch| ch.is_ascii_digit())
            }))
    })?;
    Some(&args[start..])
}

fn disrupts_access(args: &[String]) -> bool {
    let Some(verb) = first_positional(args, flags_with_value("systemctl")) else {
        return false;
    };
    if matches!(
        verb,
        "poweroff" | "reboot" | "halt" | "suspend" | "hibernate" | "isolate"
    ) {
        return true;
    }
    matches!(
        verb,
        "stop" | "restart" | "try-restart" | "reload-or-restart" | "kill" | "mask" | "disable"
    ) && args.iter().any(|a| {
        let name = a.split(['.', '@']).next().unwrap_or_default();
        matches!(
            name.to_ascii_lowercase().as_str(),
            "sshd"
                | "ssh"
                | "networkmanager"
                | "network"
                | "networking"
                | "systemd-networkd"
                | "sshd-keygen"
        )
    })
}

fn standard_git(args: &[String]) -> bool {
    let cmd = if args.first().is_some_and(|s| s == "-C") {
        args.get(2)
    } else {
        args.first()
    };
    matches!(
        cmd.map(String::as_str),
        Some(
            "branch"
                | "remote"
                | "log"
                | "diff"
                | "status"
                | "ls-files"
                | "ls-tree"
                | "ls-remote"
                | "rev-parse"
                | "rev-list"
                | "describe"
                | "show"
                | "pull"
                | "fetch"
                | "clone"
                | "checkout"
                | "switch"
                | "submodule"
                | "worktree"
                | "tag"
                | "merge-base"
                | "symbolic-ref"
                | "restore"
                | "add"
                | "commit"
                | "merge"
                | "config"
        )
    ) && !args.iter().any(|a| {
        matches!(
            a.as_str(),
            "remove" | "prune" | "-D" | "-d" | "--force" | "-f" | "--ext-diff"
        ) || a.starts_with("ext::")
            || a.starts_with("--config")
            || a.starts_with("--receive-pack")
    })
}
mod impact;
use impact::access_hazard;
pub(crate) use impact::critical_path;

fn classify_segment(tokens: &[String]) -> CommandRisk {
    let Some(tokens) = segment_without_env(tokens) else {
        return unknown("只有环境变量赋值，没有可判定的命令");
    };
    let Some(first) = tokens.first() else {
        return unknown("空命令段");
    };
    let executable = base_name(first);
    let args = &tokens[1..];
    if access_hazard(executable, args) {
        return severe_write("操作可能影响系统磁盘、关键配置、网络或 SSH 连接，请核对目标。");
    }
    match executable {
        "cat" | "tac" | "head" | "tail" | "nl" | "ls" | "stat" | "file" | "readlink"
        | "realpath" | "basename" | "dirname" | "wc" | "grep" | "egrep" | "fgrep" | "cut"
        | "tr" | "column" | "od" | "hexdump" | "strings" | "md5sum" | "sha1sum" | "sha256sum"
        | "sha512sum" | "cmp" | "diff" | "comm" | "jq" | "ps" | "pstree" | "pgrep" | "pidof"
        | "uptime" | "uname" | "whoami" | "id" | "groups" | "w" | "who" | "last" | "lastlog"
        | "free" | "df" | "du" | "lsblk" | "blkid" | "findmnt" | "lscpu" | "lsmem" | "lsusb"
        | "lspci" | "vmstat" | "iostat" | "mpstat" | "nproc" | "getconf" | "dmesg" | "ss"
        | "netstat" | "lsof" | "echo" | "pwd" | "printf" | "test" | "true" | "false" | "which"
        | "whereis" | "base64" | "systemd-analyze" | "getent" => CommandRisk::ReadOnly,
        "nsenter" => unknown("nsenter 可进入其他命名空间执行命令，不属于只读工具"),
        "rg" => {
            for arg in args {
                if arg == "--pre" || arg.starts_with("--pre=") || arg == "--pre-glob" {
                    return unknown("rg --pre 会执行外部命令，无法判定为只读");
                }
            }
            CommandRisk::ReadOnly
        }
        "sort" => {
            for arg in args {
                if arg == "-o"
                    || arg.starts_with("--output")
                    || (arg.starts_with("-o") && arg.len() > 2)
                {
                    return write("sort -o/--output 会写入文件");
                }
            }
            CommandRisk::ReadOnly
        }
        "uniq" => {
            let positional = args.iter().filter(|arg| !arg.starts_with('-')).count();
            if positional >= 2 {
                write("uniq 带两个位置参数会把结果写入输出文件")
            } else {
                CommandRisk::ReadOnly
            }
        }
        "find" => {
            for arg in args {
                if matches!(
                    arg.as_str(),
                    "-delete"
                        | "-exec"
                        | "-execdir"
                        | "-ok"
                        | "-okdir"
                        | "-fprint"
                        | "-fprint0"
                        | "-fprintf"
                        | "-fls"
                ) {
                    return write(format!("find 参数 {arg} 会修改文件或执行命令"));
                }
            }
            CommandRisk::ReadOnly
        }
        "systemctl" if disrupts_access(args) => severe_write("操作可能中断 SSH 或服务器网络连接"),
        "systemctl" => classify_subcommand(
            "systemctl",
            args,
            &[
                "status",
                "show",
                "list-units",
                "list-unit-files",
                "is-active",
                "is-enabled",
                "is-failed",
                "cat",
                "list-timers",
                "list-sockets",
                "list-services",
                "list-dependencies",
                "show-environment",
                "is-system-running",
            ],
            &[
                "start",
                "stop",
                "restart",
                "reload",
                "try-restart",
                "reload-or-restart",
                "enable",
                "disable",
                "mask",
                "unmask",
                "daemon-reload",
                "daemon-reexec",
                "edit",
                "set-property",
                "kill",
                "reset-failed",
                "poweroff",
                "reboot",
                "halt",
                "suspend",
                "hibernate",
                "isolate",
                "preset",
                "revert",
            ],
            &[
                "--version",
                "--help",
                "--no-pager",
                "--failed",
                "--all",
                "-a",
                "-l",
                "--no-legend",
            ],
        ),
        "service" => {
            let positional: Vec<&str> = args
                .iter()
                .map(String::as_str)
                .filter(|arg| !arg.starts_with('-'))
                .collect();
            if positional == ["--status-all"]
                || (positional.len() == 2 && positional[1] == "status")
            {
                CommandRisk::ReadOnly
            } else {
                write("service 只允许 `--status-all` 或 `<name> status` 查询")
            }
        }
        "docker" | "podman" => classify_container_cli(executable, args),
        "kubectl" => {
            let action = first_positional(args, flags_with_value("kubectl")).unwrap_or("");
            match action {
                "get" | "describe" | "logs" | "top" | "version" | "api-resources"
                | "api-versions" | "explain" | "cluster-info" => CommandRisk::ReadOnly,
                "auth" => {
                    let rest_start = args
                        .iter()
                        .position(|arg| arg == "auth")
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    if first_positional(&args[rest_start..], &[])
                        .is_some_and(|sub| sub == "can-i" || sub == "whoami")
                    {
                        CommandRisk::ReadOnly
                    } else {
                        write("kubectl auth 只允许 can-i/whoami 查询")
                    }
                }
                "config" => {
                    let rest_start = args
                        .iter()
                        .position(|arg| arg == "config")
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    if first_positional(&args[rest_start..], &[]).is_some_and(|sub| {
                        matches!(
                            sub,
                            "view"
                                | "get-contexts"
                                | "current-context"
                                | "get-clusters"
                                | "get-users"
                        )
                    }) {
                        CommandRisk::ReadOnly
                    } else {
                        write("kubectl config 只允许查看类子命令")
                    }
                }
                "apply" | "create" | "delete" | "edit" | "patch" | "replace" | "scale" | "exec"
                | "cp" | "drain" | "cordon" | "uncordon" | "taint" | "label" | "annotate"
                | "run" | "expose" | "set" | "rollout" | "autoscale" | "attach" => {
                    write(format!("kubectl {action} 会修改集群或容器状态"))
                }
                other => unknown(format!("kubectl 子命令 `{other}` 不在只读安全清单内")),
            }
        }
        "ip" => {
            let flags = flags_with_value("ip");
            let mut positional = Vec::new();
            let mut index = 0;
            while index < args.len() {
                let arg = args[index].as_str();
                if flags.contains(&arg) {
                    index += 2;
                } else if arg.starts_with('-') {
                    index += 1;
                } else {
                    positional.push(arg);
                    index += 1;
                }
            }
            let action = positional.get(1).copied().unwrap_or("");
            match positional.first().copied() {
                Some(
                    "addr" | "address" | "a" | "link" | "l" | "route" | "r" | "neigh" | "neighbour"
                    | "n" | "rule" | "ru" | "maddr" | "mroute" | "tunnel" | "tun" | "netns"
                    | "tuntap",
                ) => {
                    if matches!(action, "" | "show" | "list" | "ls" | "get" | "help")
                        || positional.first() == Some(&"address")
                        || positional.first() == Some(&"route")
                        || positional.first() == Some(&"neigh")
                        || positional.first() == Some(&"rule")
                        || positional.first() == Some(&"tunnel")
                        || positional.first() == Some(&"link")
                    {
                        if matches!(
                            action,
                            "set"
                                | "add"
                                | "del"
                                | "delete"
                                | "change"
                                | "replace"
                                | "flush"
                                | "append"
                                | "prepend"
                        ) {
                            write(format!("ip {action} 会修改网络配置"))
                        } else {
                            CommandRisk::ReadOnly
                        }
                    } else {
                        write(format!("ip 子操作 {action} 可能修改网络配置"))
                    }
                }
                _ => unknown("无法判定该 ip 子命令为只读"),
            }
        }
        "mount" => {
            let has_positional = args.iter().any(|arg| !arg.starts_with('-'));
            if has_positional {
                write("mount 带设备或挂载点参数会挂载文件系统")
            } else {
                CommandRisk::ReadOnly
            }
        }
        "hostname" => {
            let safe_flags = [
                "-f",
                "-s",
                "-d",
                "-i",
                "-I",
                "--fqdn",
                "--short",
                "--domain",
                "--ip-address",
                "--all-ip-addresses",
            ];
            if args.iter().all(|arg| safe_flags.contains(&arg.as_str())) {
                CommandRisk::ReadOnly
            } else {
                write("hostname 带参数可能修改主机名")
            }
        }
        "sysctl" => {
            for arg in args {
                if arg == "-w"
                    || arg == "--write"
                    || arg == "--system"
                    || arg == "-p"
                    || arg.contains('=')
                {
                    return write(format!("sysctl 参数 {arg} 会修改内核参数"));
                }
            }
            CommandRisk::ReadOnly
        }
        "journalctl" => {
            for arg in args {
                if arg.starts_with("--vacuum")
                    || matches!(
                        arg.as_str(),
                        "--rotate" | "--flush" | "--sync" | "--relinquish-var" | "--setup-keys"
                    )
                {
                    return write(format!("journalctl 参数 {arg} 会修改日志存储"));
                }
            }
            CommandRisk::ReadOnly
        }
        "crontab" => {
            if args.iter().any(|arg| arg == "-l")
                && args
                    .iter()
                    .all(|arg| matches!(arg.as_str(), "-l" | "-u") || !arg.starts_with('-'))
                && args.iter().filter(|arg| !arg.starts_with('-')).count() <= 1
            {
                // `crontab -l` plus optional `-u user`
                CommandRisk::ReadOnly
            } else {
                write("crontab 只允许 -l 查看，编辑或替换会被拒绝")
            }
        }
        "date" => {
            if args
                .iter()
                .any(|arg| arg == "-s" || arg.starts_with("--set"))
            {
                write("date -s/--set 会修改系统时间")
            } else {
                let mut index = 0;
                let mut positional = false;
                while index < args.len() {
                    let arg = args[index].as_str();
                    if matches!(arg, "-d" | "--date" | "-r" | "--reference") {
                        index += 2;
                    } else if arg.starts_with('-') {
                        index += 1;
                    } else {
                        positional = true;
                        break;
                    }
                }
                if positional {
                    write("date 带位置参数可能修改系统时间；读取时间请使用 date 或 date -d ...")
                } else {
                    CommandRisk::ReadOnly
                }
            }
        }
        "timedatectl" => {
            let action = first_positional(args, &[]).unwrap_or("status");
            match action {
                "status" | "show" | "list-timezones" | "timesync-status" | "show-timesync"
                | "help" | "list" => CommandRisk::ReadOnly,
                "set-time" | "set-timezone" | "set-ntp" | "set-local-rtc" => {
                    write("timedatectl 修改系统时间或时区")
                }
                other => write(format!("timedatectl {other} 可能修改系统配置")),
            }
        }
        "iptables" | "ip6tables" => {
            let list = args
                .iter()
                .any(|arg| matches!(arg.as_str(), "-L" | "--list" | "-S" | "--list-rules"));
            let mutate = args.iter().any(|arg| {
                matches!(
                    arg.as_str(),
                    "-A" | "-I"
                        | "-D"
                        | "-R"
                        | "-F"
                        | "-Z"
                        | "-N"
                        | "-X"
                        | "-P"
                        | "-E"
                        | "--append"
                        | "--insert"
                        | "--delete"
                        | "--flush"
                        | "--policy"
                )
            });
            if list && !mutate {
                CommandRisk::ReadOnly
            } else {
                write("iptables 只允许列表查询（-L/-S），其他操作会修改防火墙")
            }
        }
        "nft" => {
            let action = first_positional(args, &[]).unwrap_or("");
            if action == "list" {
                CommandRisk::ReadOnly
            } else if matches!(action, "add" | "delete" | "flush" | "insert" | "replace") {
                write(format!("nft {action} 会修改防火墙规则"))
            } else {
                unknown("nft 只允许 list 查询")
            }
        }
        "nginx" => {
            let safe = args
                .iter()
                .all(|arg| matches!(arg.as_str(), "-t" | "-T" | "-v" | "-V" | "-q"));
            if !args.is_empty() && safe {
                CommandRisk::ReadOnly
            } else {
                write("nginx 只允许配置检查/版本参数（-t/-T/-v/-V），其他参数可能启动或控制服务")
            }
        }
        "env" => {
            if args.is_empty() || args.iter().all(|arg| arg.starts_with('-')) {
                CommandRisk::ReadOnly
            } else {
                unknown("env 带参数会执行子命令，请直接调用只读命令")
            }
        }
        "command" => {
            if args.first().is_some_and(|arg| arg == "-v" || arg == "-V") {
                CommandRisk::ReadOnly
            } else {
                unknown("command 仅支持 -v/-V 查询")
            }
        }
        "tar" => {
            let listing = args.iter().any(|arg| {
                arg == "-t" || arg == "-tf" || arg == "--list" || arg.starts_with("--list")
            });
            let mutate = args.iter().any(|arg| {
                arg == "-x"
                    || arg == "-c"
                    || arg == "-C"
                    || arg.starts_with("--extract")
                    || arg.starts_with("--create")
            });
            if listing && !mutate {
                CommandRisk::ReadOnly
            } else {
                write("tar 只允许列表查看（-t/--list）")
            }
        }
        "unzip" => {
            if args.iter().any(|arg| arg == "-l" || arg == "-Z") {
                CommandRisk::ReadOnly
            } else {
                write("unzip 只允许列表查看（-l/-Z）")
            }
        }
        "sudo" | "su" | "doas" => unknown("不允许通过 sudo/su 提权执行命令"),
        "sh" | "bash" if args.len() == 2 && args[0] == "-n" && args[1].starts_with('/') => {
            write("检查脚本语法。")
        }
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "csh" | "tcsh" | "ash" => {
            unknown("不允许在当前命令中嵌套调用 shell 解释器")
        }
        "rm" if impact::disposable(args) => write("清理指定的临时文件或备份。"),
        "sed"
            if args.len() >= 2
                && args[0] == "-n"
                && args[1].strip_suffix('p').is_some_and(|range| {
                    range
                        .bytes()
                        .all(|c| c.is_ascii_digit() || b",$".contains(&c))
                })
                && args[2..].iter().all(|file| !file.starts_with('-')) =>
        {
            CommandRisk::ReadOnly
        }
        "watch" | "xargs" | "awk" | "gawk" | "mawk" | "sed" | "perl" | "python" | "python3"
        | "node" | "ruby" | "php" => unknown(format!(
            "{executable} 可以执行任意代码或写入文件，无法判定为只读"
        )),
        "rm" | "rmdir" | "mv" | "cp" | "ln" | "install" | "touch" | "mkdir" | "truncate"
        | "shred" | "tee" | "dd" | "chmod" | "chown" | "chgrp" | "chattr" | "setfacl" | "kill"
        | "pkill" | "killall" | "apt" | "apt-get" | "yum" | "dnf" | "apk" | "pacman" | "pip"
        | "pip3" | "npm" | "pnpm" | "yarn" | "cargo" | "gem" | "go" | "make" | "cmake"
        | "systemd-run" | "useradd" | "usermod" | "userdel" | "passwd" | "visudo" | "chpasswd"
        | "fdisk" | "parted" | "mkfs" | "swapoff" | "swapon" => {
            if matches!(
                executable,
                "rm" | "mkfs" | "fdisk" | "parted" | "shred" | "dd"
            ) {
                severe_write(format!(
                    "{executable} 可能删除数据或影响系统运行，请核对目标和影响范围。"
                ))
            } else {
                write(format!("{executable} 会修改服务器上的数据，请核对目标。"))
            }
        }
        "reboot" | "shutdown" | "poweroff" | "halt" | "init" | "telinit" => {
            severe_write(format!("{executable} 会中断或重启系统"))
        }
        "git"
            if standard_git(args)
                && !args.iter().any(|s| {
                    matches!(
                        s.as_str(),
                        "clean"
                            | "reset"
                            | "push"
                            | "gc"
                            | "filter-branch"
                            | "--hard"
                            | "-c"
                            | "--delete"
                    ) || s.starts_with("--upload-pack")
                        || s.starts_with("--exec")
                }) =>
        {
            write("Git 操作可能访问远端或更改工作区，请核对仓库和分支。")
        }
        "curl" | "wget"
            if !args.iter().any(|s| {
                s.starts_with('@')
                    || s.starts_with("--config")
                    || s.starts_with("-K")
                    || s.starts_with("--upload-file")
                    || s.starts_with("-T")
                    || s.starts_with("--data")
                    || s.starts_with("-d")
                    || s.starts_with("-F")
                    || s.starts_with("-X")
                    || s.starts_with("--request")
                    || s.starts_with("--post")
                    || s.contains("file://")
            }) =>
        {
            write("请求将访问网络，请核对目标地址。")
        }
        "cd" | "export" | "set" | "zip" | "rsync" | "scp" | "npx" | "bun" | "corepack" => {
            write("部署步骤可能更改文件或运行环境。")
        }
        "curl" | "wget" | "nc" | "ncat" | "telnet" | "ssh" | "sftp" | "ftp" | "socat" | "git" => {
            unknown(format!(
                "{executable} 可以访问网络、传输文件或修改仓库，无法判定为只读"
            ))
        }
        other => unknown(format!(
            "命令 `{other}` 不在只读安全清单内，无法确认不会修改系统或数据"
        )),
    }
}

fn classify_container_cli(executable: &str, args: &[String]) -> CommandRisk {
    let action = match first_positional(args, flags_with_value(executable)) {
        Some(action) => action,
        None => return unknown(format!("{executable} 缺少子命令")),
    };
    let rest_start = args
        .iter()
        .position(|arg| arg == action)
        .map(|index| index + 1)
        .unwrap_or(0);
    let rest = &args[rest_start..];
    match action {
        "ps" | "images" | "inspect" | "logs" | "stats" | "version" | "info" | "top" | "port"
        | "diff" | "history" | "events" => CommandRisk::ReadOnly,
        "image" | "container" | "network" | "volume" | "system" | "compose" | "service" => {
            let sub = first_positional(rest, &[]).unwrap_or("");
            let safe = match action {
                "image" | "container" => {
                    matches!(
                        sub,
                        "ls" | "list"
                            | "inspect"
                            | "logs"
                            | "stats"
                            | "top"
                            | "port"
                            | "diff"
                            | "history"
                    )
                }
                "network" | "volume" => matches!(sub, "ls" | "list" | "inspect"),
                "system" => matches!(sub, "df" | "info" | "events"),
                "compose" => matches!(sub, "ps" | "logs" | "config" | "ls" | "top" | "version"),
                "service" => matches!(sub, "ls" | "logs"),
                _ => false,
            };
            if safe {
                CommandRisk::ReadOnly
            } else {
                write(format!("{executable} {action} {sub} 不是只读子命令"))
            }
        }
        "run" | "exec" | "rm" | "rmi" | "restart" | "stop" | "start" | "kill" | "build"
        | "pull" | "push" | "prune" | "create" | "update" | "commit" | "tag" | "login"
        | "logout" | "load" | "save" | "import" | "export" | "cp" | "rename" | "pause"
        | "unpause" => write(format!(
            "{executable} {action} 会修改容器、镜像或宿主机状态"
        )),
        other => unknown(format!("{executable} 子命令 {other} 不在只读安全清单内")),
    }
}

fn classify_subcommand(
    executable: &str,
    args: &[String],
    safe: &[&str],
    mutating: &[&str],
    safe_flags: &[&str],
) -> CommandRisk {
    let flags = flags_with_value(executable);
    let positional = first_positional(args, flags);
    match positional {
        Some(action) if safe.contains(&action) => CommandRisk::ReadOnly,
        Some(action) if mutating.contains(&action) => {
            write(format!("{executable} {action} 会修改系统或服务状态"))
        }
        Some(action) => unknown(format!(
            "{executable} 子命令 `{action}` 不在只读安全清单内，无法确认其影响"
        )),
        None => {
            // Only global flags such as --version/--help/--failed listing.
            if args.is_empty()
                || args
                    .iter()
                    .all(|arg| safe_flags.contains(&arg.as_str()) || arg.starts_with("--"))
            {
                if args.iter().all(|arg| {
                    safe_flags.contains(&arg.as_str())
                        || matches!(arg.as_str(), "--help" | "--version" | "--no-pager")
                }) {
                    CommandRisk::ReadOnly
                } else {
                    unknown(format!("{executable} 缺少可判定的只读子命令"))
                }
            } else {
                unknown(format!("{executable} 缺少可判定的只读子命令"))
            }
        }
    }
}
