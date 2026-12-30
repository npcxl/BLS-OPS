//! Conservative shell command classifier for read-only operations.

use super::permission::{CommandRisk, UnknownCause};

mod ast;
pub(crate) mod paths;
pub(crate) use ast::command_words;

/// Resolve Bash syntax before classifying individual operations. A parse
/// error never falls back to trusting the first program in a pipeline.
pub fn classify_command(command: &str) -> CommandRisk {
    ast::classify(command)
}

pub(super) fn write(reason: impl Into<String>) -> CommandRisk {
    CommandRisk::Write {
        severe: false,
        reason: reason.into(),
    }
}

pub(super) fn severe_write(reason: impl Into<String>) -> CommandRisk {
    CommandRisk::Write {
        severe: true,
        reason: reason.into(),
    }
}

pub(super) fn unknown(reason: impl Into<String>) -> CommandRisk {
    CommandRisk::Unknown {
        cause: UnknownCause::Uncertain,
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
        "supervisorctl" => &[
            "-c",
            "--configuration",
            "-s",
            "--serverurl",
            "-u",
            "--username",
            "-p",
            "--password",
        ],
        "pm2" => &[
            "-n",
            "--name",
            "--namespace",
            "--only",
            "--env",
            "--lines",
            "--cwd",
            "--interpreter",
            "-i",
            "--instances",
        ],
        "redis-cli" => &[
            "-h",
            "-p",
            "-n",
            "-a",
            "--user",
            "--pass",
            "-u",
            "-s",
            "--cacert",
            "--cacertdir",
            "--sni",
            "--cert",
            "--key",
            "--tls-ciphers",
            "--tls-ciphersuites",
            "-r",
            "-i",
            "-d",
            "-D",
            "--pattern",
            "--count",
        ],
        "loginctl" => &[
            "-H",
            "--host",
            "-M",
            "--machine",
            "-p",
            "--property",
            "--signal",
            "--kill-whom",
            "-s",
        ],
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
            "--machine",
            "-M",
            "--root",
            "--image",
            "--job-mode",
            "--kill-whom",
            "--output-fields",
        ],
        "docker" | "podman" | "nerdctl" => &[
            "-H",
            "--host",
            "--context",
            "--config",
            "--log-level",
            "-c",
            "-l",
            "--tlscacert",
            "--tlscert",
            "--tlskey",
            "--url",
            "--connection",
            "--root",
            "--runroot",
            "--namespace",
            "-n",
            "--address",
            "--runtime",
            "--storage-driver",
            "--network-config-dir",
        ],
        "compose" => &[
            "-f",
            "--file",
            "-p",
            "--project-name",
            "--env-file",
            "--project-directory",
            "--profile",
            "--ansi",
            "--progress",
            "--parallel",
            "--log-level",
            "--host",
            "-H",
        ],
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
            "--as",
            "--as-group",
            "--as-uid",
            "--cache-dir",
            "--certificate-authority",
            "--client-certificate",
            "--client-key",
            "--request-timeout",
            "--tls-server-name",
            "--profile",
            "--profile-output",
            "--v",
            "-v",
            "--vmodule",
            "--password",
            "--username",
            "-o",
            "--output",
            "-l",
            "--selector",
        ],
        _ => &[],
    }
}

/// Returns the first positional argument, skipping flags and their values.
pub(super) fn first_positional<'a>(args: &'a [String], flags: &[&str]) -> Option<&'a str> {
    verb_and_rest(args, flags).map(|(v, _)| v)
}

// Return the real position, not the first occurrence of the verb's spelling:
// e.g. "--context container container rm -f app".
fn verb_and_rest<'a>(args: &'a [String], flags: &[&str]) -> Option<(&'a str, &'a [String])> {
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            return Some((args.get(index + 1)?.as_str(), &args[index + 2..]));
        }
        if arg.starts_with('-') {
            if flags.contains(&arg) {
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        return Some((arg, &args[index + 1..]));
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
        "poweroff"
            | "reboot"
            | "halt"
            | "suspend"
            | "hibernate"
            | "isolate"
            | "kexec"
            | "soft-reboot"
            | "exit"
            | "emergency"
            | "rescue"
            | "hybrid-sleep"
            | "suspend-then-hibernate"
    ) {
        return true;
    }
    matches!(
        verb,
        "stop"
            | "restart"
            | "try-restart"
            | "reload-or-restart"
            | "kill"
            | "mask"
            | "disable"
            | "reload"
            | "reload-or-try-restart"
            | "freeze"
            | "start"
    ) && args.iter().any(|a| {
        if a.contains(['$', '*', '?', '[']) || a.is_empty() {
            return true; // The target could be the service holding this SSH connection.
        }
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
                | "systemd-resolved"
                | "network-manager"
                | "connman"
                | "firewalld"
                | "nftables"
                | "iptables"
                | "ip6tables"
                | "ufw"
                | "poweroff"
                | "halt"
                | "reboot"
                | "shutdown"
                | "rescue"
                | "emergency"
        )
    })
}

mod archives;
mod assignments;
#[cfg(test)]
mod command_tests;
mod devops;
mod git;
mod impact;
#[cfg(test)]
mod matrix;
mod network;
mod readonly;
use impact::access_hazard;
pub(crate) use impact::critical_path;

pub(super) fn classify_segment(words: &[String]) -> CommandRisk {
    // Limit command wrappers independently of Bash syntax depth. A sequence
    // of wrappers is a single flat node to the shell grammar.
    thread_local! {static WRAPPERS: std::cell::Cell<u8>=const{ std::cell::Cell::new(0) };}
    WRAPPERS.with(|depth| {
        let previous = depth.get();
        if previous >= 12 {
            return unknown("命令包装层数过多，无法核实实际执行程序。");
        }
        depth.set(previous + 1);
        let risk = classify_argv(words);
        depth.set(previous);
        risk
    })
}

fn classify_argv(words: &[String]) -> CommandRisk {
    let Some(tokens) = segment_without_env(words) else {
        return unknown("只有环境变量赋值，没有可判定的命令");
    };
    if let Some(risk) = assignments::review(&words[..words.len() - tokens.len()]) {
        return risk;
    }
    let Some(first) = tokens.first() else {
        return unknown("空命令段");
    };
    let executable = base_name(first);
    let args = &tokens[1..];
    if first.contains('/')
        && !matches!(
            first.rsplit_once('/'),
            Some((
                "/usr/bin" | "/bin" | "/sbin" | "/usr/sbin" | "/usr/local/bin" | "/usr/local/sbin",
                _
            ))
        )
    {
        return unknown("程序来自自定义路径，不能根据文件名推断实际行为。请核实程序来源。");
    }
    if matches!(
        executable,
        "systemctl"
            | "service"
            | "docker"
            | "docker-compose"
            | "podman"
            | "kubectl"
            | "pm2"
            | "supervisorctl"
    ) && first_positional(args, flags_with_value(executable))
        .is_some_and(|v| v.contains(['$', '`', '*', '?', '{', '[']) || v.is_empty())
    {
        return unknown("服务操作包含动态子命令或目标，请先核实具体操作。");
    }
    if readonly::is_version_only(executable, args) {
        return CommandRisk::ReadOnly;
    }
    if let Some(risk) = network::classify(executable, args) {
        return risk;
    }
    if impact::stops_service(executable, args) {
        return severe_write("此操作会停止服务或中断正在运行的进程，请核对目标和影响范围。");
    }
    if access_hazard(executable, args) {
        return severe_write("操作可能影响系统磁盘、关键配置、网络或 SSH 连接，请核对目标。");
    }
    if let Some(risk) = readonly::review_options(executable, args) {
        return risk;
    }
    if let Some(risk) = archives::classify(executable, args) {
        return risk;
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
        "find" => impact::find(args),
        "systemctl" if readonly::systemctl_listing(args) => CommandRisk::ReadOnly,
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
            if matches!(args, [flag] if flag == "--status-all")
                || matches!(args, [name, verb] if !name.starts_with('-') && !name.contains('/') && verb == "status")
            {
                CommandRisk::ReadOnly
            } else {
                write("service 只允许 `--status-all` 或 `<name> status` 查询")
            }
        }
        "docker-compose" | "podman-compose"
            if first_positional(args, flags_with_value("compose"))
                .is_some_and(|verb| compose_query(verb, args)) =>
        {
            CommandRisk::ReadOnly
        }
        "docker" | "podman" => classify_container_cli(executable, args),
        "kubectl" => {
            let (action, rest) =
                verb_and_rest(args, flags_with_value("kubectl")).unwrap_or(("", &[]));
            if args
                .iter()
                .any(|s| s == "--profile-output" || s.starts_with("--profile-output="))
                || (action == "cluster-info" && rest.iter().any(|s| s == "dump"))
            {
                return write("kubectl 指定了可能写入本地的输出。");
            }
            match action {
                "get" | "describe" | "logs" | "top" | "version" | "api-resources"
                | "api-versions" | "explain" | "cluster-info" => CommandRisk::ReadOnly,
                "auth" => {
                    if first_positional(rest, flags_with_value("kubectl"))
                        .is_some_and(|sub| sub == "can-i" || sub == "whoami")
                    {
                        CommandRisk::ReadOnly
                    } else {
                        write("kubectl auth 只允许 can-i/whoami 查询")
                    }
                }
                "config" => {
                    if first_positional(rest, flags_with_value("kubectl")).is_some_and(|sub| {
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
                other => write(format!("kubectl {other} 可能修改集群状态")),
            }
        }
        // impact::access_hazard already rejected all non-listing forms.
        "mount" => CommandRisk::ReadOnly,
        "kill" if impact::signal_query(args) => CommandRisk::ReadOnly,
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
                    if matches!(
                        arg,
                        "-d" | "--date" | "-r" | "--reference" | "-f" | "--file"
                    ) {
                        index += 2;
                    } else if arg.starts_with('-') || arg.starts_with('+') {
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
        "nginx" => {
            let mut index = 0;
            let mut has_check = false;
            let mut safe = true;
            while index < args.len() {
                let arg = args[index].as_str();
                if matches!(arg, "-c" | "-p") {
                    if args.get(index + 1).is_none() {
                        safe = false;
                        break;
                    }
                    index += 2;
                } else if matches!(arg, "-t" | "-T" | "-v" | "-V" | "-q") {
                    has_check = true;
                    index += 1;
                } else {
                    safe = false;
                    break;
                }
            }
            if has_check && safe {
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
        "tar" | "unzip" => write("压缩包操作可能提取文件或更改归档内容。"),
        "rm" if impact::disposable(args) => write("清理指定的临时文件。"),
        "cd" if matches!(args, [dir] if dir.starts_with('/') && !dir.contains(['$', '*', '?'])) => {
            CommandRisk::ReadOnly
        }
        "hash" if matches!(args,[flag,name] if flag=="-t" && !name.starts_with('-')) => {
            CommandRisk::ReadOnly
        }
        _ => classify_remaining(executable, args),
    }
}

fn classify_remaining(executable: &str, args: &[String]) -> CommandRisk {
    // Some wrappers recursively classify another command. Evaluate them once.
    if let Some(risk) =
        readonly::classify(executable, args).or_else(|| devops::classify(executable, args))
    {
        return risk;
    }
    match executable {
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
        "git" => git::classify(args),
        "curl" | "wget"
            if !args.iter().any(|s| {
                s.starts_with("--config")
                    || s.starts_with("-K")
                    || s.contains("file://")
                    || (s.starts_with('@') && critical_path(&s[1..]))
            }) =>
        {
            write("请求将访问网络，请核对目标地址。")
        }
        "cd" | "export" | "set" | "zip" | "rsync" | "scp" | "npx" | "bun" | "corepack" => {
            write("部署步骤可能更改文件或运行环境。")
        }
        "curl" | "wget" | "nc" | "ncat" | "telnet" | "ssh" | "sftp" | "ftp" | "socat" => unknown(
            format!("{executable} 可以访问网络、传输文件或修改仓库，无法判定为只读"),
        ),
        other => CommandRisk::Unknown {
            cause: UnknownCause::UnknownProgram,
            reason: format!("暂时无法判断 `{other}` 的行为，请核对程序来源、参数和操作目标。"),
        },
    }
}

fn compose_query(verb: &str, args: &[String]) -> bool {
    matches!(
        verb,
        "ps" | "logs" | "config" | "ls" | "top" | "version" | "images"
    ) && !args.iter().any(|opt| {
        opt.starts_with("--output")
            || opt.starts_with("-o")
            || opt.starts_with("--lock-image-digests")
    })
}

fn classify_container_cli(executable: &str, args: &[String]) -> CommandRisk {
    let Some((action, rest)) = verb_and_rest(args, flags_with_value(executable)) else {
        return unknown(format!("{executable} 缺少子命令"));
    };
    match action {
        "ps" | "images" | "inspect" | "logs" | "stats" | "version" | "info" | "top" | "port"
        | "diff" | "history" | "events" => CommandRisk::ReadOnly,
        "context"
            if matches!(
                rest.first().map(String::as_str),
                Some("ls" | "list" | "show" | "inspect")
            ) =>
        {
            CommandRisk::ReadOnly
        }
        "image" | "container" | "network" | "volume" | "system" | "compose" | "service" => {
            let sub = first_positional(rest, flags_with_value(action)).unwrap_or("");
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
                "compose" => compose_query(sub, rest),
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
        other => write(format!("{executable} {other} 可能更改容器状态")),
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
        Some(action) => write(format!("{executable} {action} 可能改变服务状态")),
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
