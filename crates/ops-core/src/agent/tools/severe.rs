//! Extra approval in Full mode is about the target and effect of an operation.
//! The ordinary risk classifier still controls Ask, read-only and audit records.
use super::{
    base_command, collect_vars, docker_exec_inner, expand, normalize_abs, parse_archive_operation,
    parse_words, resolve_archive_path, shell_c_inner, shell_write_targets, skip_options,
    split_command_segments, strip_wrappers, take_word, tr, Lang, PlannedTool, ToolRisk,
};

pub(in crate::agent) fn access_service(unit: &str) -> bool {
    let name = unit.to_ascii_lowercase();
    let stem = name
        .strip_suffix(".service")
        .or_else(|| name.strip_suffix(".socket"))
        .unwrap_or(&name);
    matches!(
        stem,
        "ssh"
            | "sshd"
            | "network"
            | "networking"
            | "networkmanager"
            | "systemd-networkd"
            | "systemd-resolved"
            | "firewalld"
            | "ufw"
            | "iptables"
            | "ip6tables"
            | "nftables"
            | "dbus"
    ) || stem.starts_with("sshd@")
}

#[derive(Clone, Copy)]
enum Hazard {
    Config,
    System,
    Disk,
    Power,
    Access,
}

impl Hazard {
    fn explain(self, lang: Lang) -> String {
        match self {
            Self::Config => tr(
                lang,
                "会删除或移走重要的服务器配置文件，执行前请确认",
                "Deletes or moves important server configuration. Confirm before proceeding.",
            ),
            Self::System => tr(
                lang,
                "操作涉及系统关键目录，可能导致系统无法启动或数据丢失",
                "A critical system directory is affected. The host may fail to boot or lose data.",
            ),
            Self::Disk => tr(
                lang,
                "会直接改动磁盘、分区或文件系统，数据可能无法恢复",
                "Changes a disk, partition or filesystem. Data may be unrecoverable.",
            ),
            Self::Power => tr(
                lang,
                "会关机或重启服务器，正在运行的服务会中断",
                "Powers off or reboots the server, interrupting running services.",
            ),
            Self::Access => tr(
                lang,
                "可能中断 SSH、网络或系统登录，导致服务器失联",
                "May interrupt SSH, networking or login access and disconnect the server.",
            ),
        }
    }
}

fn under(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn system_root(path: &str) -> bool {
    matches!(
        path.trim_end_matches("/*").trim_end_matches('/'),
        "" | "/etc"
            | "/usr"
            | "/var"
            | "/bin"
            | "/sbin"
            | "/lib"
            | "/lib64"
            | "/home"
            | "/boot"
            | "/dev"
            | "/root"
            | "/usr/bin"
            | "/usr/sbin"
    )
}

fn critical_write(path: &str) -> Option<Hazard> {
    if under(path, "/dev")
        && !matches!(
            path,
            "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty"
        )
        && !under(path, "/dev/shm")
        && !under(path, "/dev/fd")
    {
        return Some(Hazard::Disk);
    }
    if under(path, "/boot") || matches!(path, "/etc/fstab" | "/etc/crypttab") {
        return Some(Hazard::System);
    }
    if path.ends_with("/.ssh")
        || (path.contains("/.ssh/")
            && matches!(
                path.rsplit('/').next(),
                Some("authorized_keys" | "authorized_keys2" | "environment" | "rc" | "*")
            ))
        || matches!(
            path,
            "/etc/passwd"
                | "/etc/group"
                | "/etc/shadow"
                | "/etc/gshadow"
                | "/etc/hosts"
                | "/etc/resolv.conf"
                | "/etc/nftables.conf"
                | "/etc/sudoers"
        )
        || [
            "/etc/ssh",
            "/etc/sudoers.d",
            "/etc/iptables",
            "/etc/nftables",
            "/etc/firewalld",
            "/etc/ufw",
            "/etc/network",
            "/etc/netplan",
            "/etc/systemd/network",
            "/etc/NetworkManager",
            "/etc/sysconfig/network-scripts",
            "/etc/pam.d",
        ]
        .iter()
        .any(|root| under(path, root))
    {
        return Some(Hazard::Access);
    }
    None
}

fn important_config(path: &str) -> bool {
    if path.ends_with(".bak") || path.contains(".bls-bak.") || path.ends_with(".tmp") {
        return false;
    }
    if under(path, "/etc") {
        return path.ends_with(".conf")
            || path.ends_with(".cnf")
            || path.starts_with("/etc/cron")
            || path.starts_with("/etc/sysctl")
            || [
                "nginx",
                "systemd",
                "haproxy",
                "caddy",
                "apache2",
                "httpd",
                "mysql",
                "postgresql",
                "redis",
                "kubernetes",
                "docker",
                "containerd",
                "init.d",
                "supervisor",
                "traefik",
            ]
            .contains(&path.split('/').nth(2).unwrap_or(""));
    }
    under(path, "/usr/lib/systemd/system")
        || under(path, "/lib/systemd/system")
        || under(path, "/usr/local/nginx/conf")
        || under(path, "/var/spool/cron")
}

pub(super) fn reason(plan: &PlannedTool, lang: Lang) -> Option<String> {
    if plan.call.risk == ToolRisk::Read {
        return None;
    }
    let hazard = match plan.call.name.as_str() {
        "write_file" => {
            let path = normalize_abs(plan.path.as_deref()?)?;
            if system_root(&path) {
                Some(Hazard::System)
            } else {
                critical_write(&path)
            }
        }
        "run_shell" | "shell" => {
            let cwd = plan
                .call
                .args
                .get("cwd")
                .and_then(|v| v.as_str())
                .unwrap_or("/");
            shell_hazard(&plan.display, cwd, 0)
        }
        _ => None,
    };
    hazard.map(|risk| risk.explain(lang))
}

fn command_body(mut segment: &str) -> &str {
    loop {
        segment = segment.trim_start_matches(|c: char| c.is_whitespace() || c == '(' || c == '{');
        let (first, rest) = take_word(segment);
        if first.is_empty() {
            return "";
        }
        if matches!(
            first,
            "then" | "else" | "if" | "elif" | "do" | "while" | "until" | "!"
        ) || super::is_env_assignment(first)
        {
            segment = rest;
        } else if base_command(first) == "sudo" {
            segment = skip_options(rest, &["-u", "-g", "--user", "--group"]).unwrap_or("");
        } else {
            let inner = strip_wrappers(segment).unwrap_or(segment);
            if inner == segment {
                return segment;
            }
            segment = inner;
        }
    }
}

fn shell_hazard(command: &str, base: &str, depth: usize) -> Option<Hazard> {
    if depth > 8 {
        return Some(Hazard::System);
    }
    let mut cwd = base.to_owned();
    let segments = split_command_segments(command);
    let mut vars = std::collections::HashMap::new();
    for segment in &segments {
        let expanded = expand(segment, &vars);
        vars.extend(collect_vars(std::slice::from_ref(&expanded)));
        let body = command_body(&expanded);
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        if let Some(inner) = shell_c_inner(body).or_else(|| docker_exec_inner(body)) {
            if let Some(reason) = shell_hazard(&inner, &cwd, depth + 1) {
                return Some(reason);
            }
        }
        let words = parse_words(body, true)
            .unwrap_or_else(|| body.split_whitespace().map(str::to_owned).collect());
        let Some(first) = words.first() else { continue };
        let cmd = base_command(first).trim_end_matches(')');
        let args: Vec<_> = words.iter().skip(1).map(String::as_str).collect();
        if cmd == "cd" {
            if let Some(path) = args
                .iter()
                .find(|s| !s.starts_with('-'))
                .and_then(|s| resolve_archive_path(s, &cwd))
            {
                cwd = path;
            }
            continue;
        }
        if let Some(hazard) = command_hazard(cmd, &args, body, &cwd) {
            return Some(hazard);
        }
    }
    None
}

fn command_hazard(cmd: &str, args: &[&str], body: &str, cwd: &str) -> Option<Hazard> {
    let has = |word: &str| args.contains(&word);
    if matches!(cmd, "shutdown" | "reboot" | "poweroff" | "halt" | "kexec")
        || (matches!(cmd, "init" | "telinit") && (has("0") || has("6")))
        || (matches!(cmd, "systemctl" | "loginctl")
            && args.iter().any(|s| {
                matches!(
                    *s,
                    "poweroff"
                        | "reboot"
                        | "halt"
                        | "suspend"
                        | "hibernate"
                        | "rescue"
                        | "emergency"
                )
            }))
    {
        return Some(Hazard::Power);
    }
    if cmd.starts_with("mkfs")
        || matches!(
            cmd,
            "mkswap" | "blkdiscard" | "parted" | "sfdisk" | "sgdisk" | "pvremove" | "lvremove"
        )
        || (matches!(cmd, "fdisk" | "gdisk") && !has("-l") && !has("--list"))
        || (cmd == "wipefs" && (has("-a") || has("--all") || has("-o") || has("--offset")))
        || (cmd == "dd"
            && args
                .iter()
                .filter_map(|s| s.strip_prefix("of="))
                .any(|p| critical_write(p).is_some()))
    {
        return Some(Hazard::Disk);
    }
    if body.starts_with(":(){")
        || (matches!(
            cmd,
            "iptables" | "ip6tables" | "iptables-restore" | "ip6tables-restore"
        ) && !args
            .iter()
            .any(|s| matches!(*s, "-S" | "-L" | "-nL" | "-Ln" | "--list" | "--list-rules")))
        || (cmd == "nft" && !has("list"))
        || (cmd == "ufw" && !has("status") && !has("show"))
        || (cmd == "firewall-cmd"
            && !args.iter().any(|s| {
                s.starts_with("--list") || s.starts_with("--get") || s.starts_with("--query")
            }))
        || (matches!(cmd, "systemctl" | "service" | "rc-service")
            && args.iter().any(|s| access_service(s))
            && args.iter().any(|s| {
                matches!(
                    *s,
                    "stop"
                        | "restart"
                        | "reload"
                        | "reload-or-restart"
                        | "disable"
                        | "mask"
                        | "kill"
                        | "try-restart"
                )
            }))
        || (cmd == "ip" && (has("down") || has("flush") || has("del") || has("delete")))
        || cmd == "ifdown"
        || (matches!(cmd, "ifconfig" | "nmcli") && (has("down") || has("off") || has("disconnect")))
        || matches!(
            cmd,
            "killall5" | "visudo" | "passwd" | "chpasswd" | "userdel"
        )
        || (cmd == "kill" && (has("1") || has("-1")) && !has("-0"))
        || (matches!(cmd, "killall" | "pkill") && args.iter().any(|s| access_service(s)))
    {
        return Some(Hazard::Access);
    }
    if let Some(op) = parse_archive_operation(body, cwd) {
        if !op.listing && op.target.as_deref().is_some_and(system_root) {
            return Some(Hazard::System);
        }
    }
    let find_delete = cmd == "find"
        && (has("-delete")
            || ((has("-exec") || has("-execdir"))
                && args
                    .iter()
                    .any(|s| matches!(base_command(s), "rm" | "unlink" | "shred"))));
    let deleting = matches!(cmd, "rm" | "rmdir" | "unlink" | "shred" | "truncate") || find_delete;
    let mut paths: Vec<_> = args
        .iter()
        .copied()
        .filter(|a| !a.starts_with('-'))
        .collect();
    if find_delete {
        paths = args
            .iter()
            .copied()
            .take_while(|a| !a.starts_with('-'))
            .collect();
        if paths.is_empty() {
            paths.push(".");
        }
    }
    if cmd == "mv"
        && !args
            .iter()
            .any(|s| *s == "-t" || s.starts_with("--target-directory"))
    {
        paths.pop(); // replacing a regular config in place is an update
    }
    if deleting || cmd == "mv" || matches!(cmd, "chmod" | "chown" | "chgrp") {
        for target in paths {
            let Some(path) = resolve_archive_path(target, cwd) else {
                continue;
            };
            if system_root(&path) {
                return Some(Hazard::System);
            }
            if let Some(hazard) = critical_write(&path) {
                return Some(hazard);
            }
            if (deleting || cmd == "mv") && important_config(&path) {
                return Some(Hazard::Config);
            }
        }
    }
    if cmd == "rsync" && args.iter().any(|a| a.starts_with("--delete")) {
        if let Some(path) = args.last().and_then(|s| resolve_archive_path(s, cwd)) {
            if system_root(&path) || important_config(&path) {
                return Some(Hazard::Config);
            }
        }
    }
    // Also catch redirects attached to the preceding word, e.g. echo value>/etc/ssh/...
    for word in body.split_whitespace() {
        if let Some((_, dest)) = word.rsplit_once('>') {
            let dest = dest.trim_matches(['\'', '"']);
            if let Some(path) = resolve_archive_path(dest, cwd) {
                if let Some(hazard) = critical_write(&path) {
                    return Some(hazard);
                }
            }
        }
    }
    // Inspect actual destinations, not arbitrary path fragments in log queries or documentation.
    for path in shell_write_targets(body, cwd) {
        if let Some(hazard) = critical_write(&path) {
            return Some(hazard);
        }
    }
    None
}
