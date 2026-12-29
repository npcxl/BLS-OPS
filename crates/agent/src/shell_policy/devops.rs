//! DevOps, runtime, firewall, shell-wrapper, and privilege-wrapper classification.
use super::{
    classify_command, classify_segment, critical_path, first_positional, severe_write, unknown,
    write,
};
use crate::permission::CommandRisk;

pub(super) fn classify(executable: &str, args: &[String]) -> Option<CommandRisk> {
    let risk = match executable {
        "ufw" => {
            let action = first_positional(args, &[]).unwrap_or("");
            if matches!(action, "status" | "version" | "show") {
                CommandRisk::ReadOnly
            } else {
                severe_write("ufw 防火墙规则修改可能中断 SSH 或服务访问")
            }
        }
        "firewall-cmd" => {
            let mutating = args.iter().any(|arg| {
                arg.starts_with("--add-")
                    || arg.starts_with("--remove-")
                    || arg.starts_with("--set-")
                    || arg.starts_with("--change-")
                    || matches!(
                        arg.as_str(),
                        "--reload" | "--complete-reload" | "--panic-on" | "--panic-off"
                    )
            });
            let safe = args.iter().all(|arg| {
                arg.starts_with("--list-")
                    || arg.starts_with("--get-")
                    || arg.starts_with("--query-")
                    || matches!(arg.as_str(), "--state" | "--version" | "--help")
                    || arg.starts_with("--zone=")
            });
            if !mutating && !args.is_empty() && safe {
                CommandRisk::ReadOnly
            } else {
                severe_write("firewall-cmd 防火墙变更可能影响服务器连通性")
            }
        }
        "sudo" | "doas" => classify_sudo(args),
        "su" => unknown("不允许通过 su 切换用户执行命令"),
        "timeout" => classify_timeout(args),
        "stdbuf" | "nice" | "ionice" | "nohup" => classify_transparent_wrapper(executable, args),
        "xargs" => classify_xargs(args),
        "sh" | "bash" | "zsh" | "dash" | "ash" => classify_shell(executable, args),
        "ksh" | "fish" | "csh" | "tcsh" => unknown("不允许在当前命令中嵌套调用 shell 解释器"),
        "watch" => unknown("watch 会持续循环执行命令，请确认"),
        // Shell control-flow keywords & builtins encountered when splitting multi-statement scripts.
        "for" | "while" | "until" | "if" | "elif" | "then" | "else" | "do" => {
            classify_control_keyword(executable, args)
        }
        "done" | "fi" | "esac" | "{" | "}" | "local" | "readonly" | "unset" | "shift"
        | "return" | "exit" | "break" | "continue" | "sleep" | "wait" | "read" | "umask"
        | "hash" | "ulimit" => write("shell 控制流或内置命令。"),
        "sed" | "awk" | "gawk" | "mawk" | "python" | "python3" | "node" | "ruby" | "php"
        | "perl" | "deno" | "tsx" | "ts-node" => {
            if args.iter().any(|a| {
                critical_path(a)
                    || a.contains("/etc/ssh")
                    || a.contains("/etc/sudoers")
                    || a.contains("/etc/shadow")
                    || a.contains("/.ssh/")
            }) {
                severe_write(format!("{executable} 涉及敏感系统路径，请确认目标。"))
            } else {
                write(format!("{executable} 可能读取或修改应用数据。"))
            }
        }
        "pm2"
        | "supervisorctl"
        | "caddy"
        | "haproxy"
        | "traefik"
        | "apache2ctl"
        | "apachectl"
        | "httpd"
        | "uvicorn"
        | "gunicorn"
        | "celery"
        | "certbot"
        | "acme.sh"
        | "openssl"
        | "mysql"
        | "mysqldump"
        | "psql"
        | "pg_dump"
        | "pg_restore"
        | "redis-cli"
        | "mongosh"
        | "sqlite3"
        | "helm"
        | "kustomize"
        | "crictl"
        | "nerdctl"
        | "ctr"
        | "docker-compose"
        | "podman-compose"
        | "terraform"
        | "tofu"
        | "ansible"
        | "ansible-playbook"
        | "gzip"
        | "gunzip"
        | "bzip2"
        | "bunzip2"
        | "xz"
        | "unxz"
        | "zstd"
        | "unzstd"
        | "7z"
        | "patch"
        | "envsubst"
        | "dos2unix"
        | "iconv"
        | "split"
        | "csplit"
        | "mktemp"
        | "logrotate"
        | "flock"
        | "fuser"
        | "renice"
        | "update-ca-certificates"
        | "update-ca-trust"
        | "ldconfig"
        | "uv"
        | "poetry"
        | "pipenv"
        | "conda"
        | "vite"
        | "tsc"
        | "eslint"
        | "prettier"
        | "jest"
        | "vitest"
        | "pytest"
        | "playwright"
        | "mvn"
        | "gradle"
        | "dotnet"
        | "composer"
        | "bundle"
        | "rustup"
        | "rustc"
        | "gcc"
        | "g++"
        | "clang"
        | "ninja"
        | "meson"
        | "gh"
        | "glab"
        | "aws"
        | "gcloud"
        | "az"
        | "aliyun"
        | "tccli"
        | "ossutil"
        | "coscli"
        | "rclone"
        | "mc"
        | "s3cmd"
        | "etcdctl" => {
            if args.iter().any(|a| critical_path(a)) {
                severe_write(format!("{executable} 涉及系统关键路径，请确认。"))
            } else {
                write(format!("{executable} 会操作服务、构建或应用数据。"))
            }
        }
        "nc" | "ncat"
            if args.iter().any(|a| a == "-z" || a.starts_with("-z"))
                && !args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-e" | "-c" | "-l" | "--exec" | "--sh-exec")) =>
        {
            write("网络端口连通性探测。")
        }
        _ => return None,
    };
    Some(risk)
}

fn classify_shell(executable: &str, args: &[String]) -> CommandRisk {
    if args.is_empty() {
        return severe_write("通过管道向 shell 传入未知脚本属于高危操作，请确认。");
    }
    let mut index = 0;
    let mut syntax_only = false;
    let mut inline_cmd: Option<&str> = None;
    let mut reads_stdin = false;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            index += 1;
            break;
        }
        if matches!(arg, "-o" | "+o") {
            index += 2;
            continue;
        }
        if matches!(arg, "--login" | "--noprofile" | "--norc" | "--posix") {
            index += 1;
            continue;
        }
        if arg == "-c" {
            inline_cmd = args.get(index + 1).map(String::as_str);
            index += 2;
            break;
        }
        if arg == "-s" {
            reads_stdin = true;
            index += 1;
            continue;
        }
        if arg == "-n" {
            syntax_only = true;
            index += 1;
            continue;
        }
        if arg.starts_with('-') && arg.len() > 1 && !arg.starts_with("--") {
            let flags = &arg[1..];
            if flags.chars().all(|c| {
                matches!(
                    c,
                    'e' | 'u'
                        | 'x'
                        | 'v'
                        | 'f'
                        | 'l'
                        | 'p'
                        | 'r'
                        | 'h'
                        | 'a'
                        | 'b'
                        | 'm'
                        | 'n'
                        | 'C'
                        | 'E'
                        | 'T'
                        | 'B'
                        | 'H'
                        | 'P'
                        | 'o'
                        | 'c'
                        | 's'
                )
            }) {
                let takes_opt = flags.ends_with('o');
                let has_c = flags.contains('c');
                if flags.contains('s') {
                    reads_stdin = true;
                }
                if flags.contains('n') {
                    syntax_only = true;
                }
                index += 1 + usize::from(takes_opt);
                if has_c {
                    inline_cmd = args.get(index).map(String::as_str);
                    index += 1;
                    break;
                }
                continue;
            }
        }
        break;
    }
    if reads_stdin && inline_cmd.is_none() {
        return severe_write("通过管道向 shell 传入未知脚本属于高危操作，请确认。");
    }
    if let Some(script) = inline_cmd {
        if args[index.min(args.len())..]
            .iter()
            .any(|a| critical_path(a))
        {
            return severe_write("内联 shell 命令参数涉及系统关键路径，请确认目标。");
        }
        return match classify_command(script) {
            CommandRisk::Write {
                severe: true,
                reason,
            } => severe_write(reason),
            CommandRisk::Unknown { cause, reason } => CommandRisk::Unknown { cause, reason },
            CommandRisk::ReadOnly | CommandRisk::Write { severe: false, .. } => {
                write("通过 shell 执行内联命令。")
            }
        };
    }
    if syntax_only
        && args
            .get(index)
            .is_some_and(|p| p.starts_with('/') || p.starts_with("./"))
    {
        return write("检查脚本语法。");
    }
    if let Some(script_path) = args.get(index) {
        if (script_path.starts_with('/') || script_path.starts_with("./"))
            && !script_path.starts_with("/dev/")
        {
            return if args[index..].iter().any(|a| critical_path(a)) {
                severe_write("脚本涉及关键系统路径，请确认目标。")
            } else {
                write("执行本地脚本，请确认脚本与目标。")
            };
        }
    }
    unknown(format!("不允许在当前命令中嵌套调用 {executable} 解释器"))
}

fn classify_control_keyword(keyword: &str, args: &[String]) -> CommandRisk {
    match keyword {
        "for" => write("shell 循环语句。"),
        "if" | "elif" | "then" | "else" | "do" | "while" | "until" => {
            if args.is_empty() {
                return write("shell 控制流语句。");
            }
            match classify_segment(args) {
                CommandRisk::Write {
                    severe: true,
                    reason,
                } => severe_write(reason),
                CommandRisk::Unknown { cause, reason } => CommandRisk::Unknown { cause, reason },
                CommandRisk::ReadOnly | CommandRisk::Write { severe: false, .. } => {
                    write("shell 控制流语句。")
                }
            }
        }
        _ => write("shell 控制流语句。"),
    }
}

fn classify_timeout(args: &[String]) -> CommandRisk {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            i += 1;
            break;
        }
        if matches!(arg, "-k" | "-s" | "--kill-after" | "--signal") {
            i += 2;
        } else if arg.starts_with('-') {
            i += 1;
        } else {
            break;
        }
    }
    // Skip duration argument, then classify the wrapped command.
    let inner = args.get(i + 1..).unwrap_or(&[]);
    if inner.is_empty() {
        return unknown("timeout 缺少可判定的目标命令");
    }
    classify_segment(inner)
}

fn classify_transparent_wrapper(executable: &str, args: &[String]) -> CommandRisk {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            i += 1;
            break;
        }
        let takes_val = match executable {
            "stdbuf" => matches!(arg, "-i" | "-o" | "-e"),
            "nice" => arg == "-n",
            "ionice" => matches!(arg, "-c" | "-n"),
            _ => false,
        };
        if takes_val {
            i += 2;
        } else if arg.starts_with('-') {
            i += 1;
        } else {
            break;
        }
    }
    let inner = args.get(i..).unwrap_or(&[]);
    if inner.is_empty() {
        return unknown(format!("{executable} 缺少可判定的子命令"));
    }
    let inner_risk = classify_segment(inner);
    if executable == "nohup" && inner_risk == CommandRisk::ReadOnly {
        write("通过 nohup 启动后台命令。")
    } else {
        inner_risk
    }
}

fn classify_xargs(args: &[String]) -> CommandRisk {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            i += 1;
            break;
        }
        if matches!(
            arg,
            "-I" | "-J"
                | "-L"
                | "-n"
                | "-P"
                | "-s"
                | "-d"
                | "-E"
                | "-a"
                | "--replace"
                | "--max-args"
                | "--max-procs"
                | "--delimiter"
                | "--arg-file"
        ) {
            i += 2;
        } else if arg.starts_with('-') {
            i += 1;
        } else {
            break;
        }
    }
    let inner = args.get(i..).unwrap_or(&[]);
    if inner.is_empty() {
        return write("xargs 格式化输出。");
    }
    if inner.iter().any(|a| {
        matches!(
            a.trim_end_matches('/'),
            "/etc/shadow" | "/etc/gshadow" | "/etc/sudoers"
        ) || a.starts_with("/etc/sudoers.d/")
    }) {
        return severe_write("通过 sudo 访问系统凭据或 sudoers 配置需要确认。");
    }
    match classify_segment(inner) {
        CommandRisk::Write {
            severe: true,
            reason,
        } => severe_write(reason),
        CommandRisk::Unknown { cause, reason } => CommandRisk::Unknown { cause, reason },
        CommandRisk::ReadOnly => write("通过 xargs 批量执行只读检查。"),
        CommandRisk::Write { severe: false, .. } => write("通过 xargs 批量执行命令。"),
    }
}

fn classify_sudo(args: &[String]) -> CommandRisk {
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "--" {
            index += 1;
            break;
        }
        if matches!(arg, "-u" | "-g" | "-p" | "-C" | "-h" | "-T" | "-D") {
            index += 2;
            continue;
        }
        if matches!(arg, "-i" | "-s" | "--login" | "--shell") {
            return unknown("sudo 交互式 shell 需要手动确认");
        }
        if arg.starts_with('-') {
            index += 1;
            continue;
        }
        break;
    }
    let inner = &args[index..];
    if inner.is_empty() {
        return unknown("sudo 缺少可判定的子命令");
    }
    if inner.iter().any(|a| {
        matches!(
            a.trim_end_matches('/'),
            "/etc/shadow" | "/etc/gshadow" | "/etc/sudoers"
        ) || a.starts_with("/etc/sudoers.d/")
    }) {
        return severe_write("通过 sudo 访问系统凭据或 sudoers 配置需要确认。");
    }
    match classify_segment(inner) {
        CommandRisk::Write {
            severe: true,
            reason,
        } => severe_write(reason),
        CommandRisk::Unknown { cause, reason } => CommandRisk::Unknown { cause, reason },
        CommandRisk::ReadOnly | CommandRisk::Write { severe: false, .. } => {
            write("通过 sudo 执行提权操作。")
        }
    }
}
