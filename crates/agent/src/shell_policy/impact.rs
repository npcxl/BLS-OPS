//! Additional full-access checks. Keep the same protected paths for SFTP and the shell.
pub(crate) fn critical_path(s: &str) -> bool {
    let s = s.trim_end_matches('/');
    matches!(
        s,
        "" | "/etc"
            | "/root"
            | "/usr"
            | "/bin"
            | "/sbin"
            | "/lib"
            | "/lib64"
            | "/home"
            | "/var"
            | "/*"
            | "/etc/fstab"
            | "/etc/crypttab"
            | "/etc/passwd"
            | "/etc/group"
            | "/etc/shadow"
            | "/etc/gshadow"
            | "/etc/hosts"
            | "/etc/resolv.conf"
            | "/etc/nftables.conf"
            | "/etc/sudoers"
    ) || s.contains("/.ssh/")
        || s.ends_with("/.ssh")
        || s.contains("/../")
        || s.contains("//")
        || (s.starts_with("/dev/")
            && !matches!(s, "/dev/null" | "/dev/stderr" | "/dev/stdout" | "/dev/tty")
            && !s.starts_with("/dev/shm/"))
        || [
            "/boot",
            "/sys",
            "/proc",
            "/etc/ssh",
            "/etc/ufw",
            "/etc/network",
            "/etc/netplan",
            "/etc/NetworkManager",
            "/etc/systemd/network",
            "/etc/iptables",
            "/etc/nftables",
            "/etc/firewalld",
            "/etc/pam.d",
            "/etc/sysconfig/network-scripts",
            "/etc/sudoers.d",
        ]
        .iter()
        .any(|p| s == *p || s.strip_prefix(p).is_some_and(|v| v.starts_with('/')))
}

pub(super) fn access_hazard(cmd: &str, args: &[String]) -> bool {
    if matches!(
        cmd,
        "wipefs"
            | "sfdisk"
            | "blkdiscard"
            | "mkswap"
            | "partprobe"
            | "umount"
            | "grub-install"
            | "lvremove"
            | "vgremove"
            | "zpool"
    ) || (cmd == "mount" && args.iter().any(|a| !a.starts_with('-')))
        || cmd.starts_with("mkfs.")
    {
        return true;
    }
    if matches!(cmd, "systemctl" | "service" | "killall" | "pkill")
        && args.iter().any(|s| {
            matches!(
                s.to_ascii_lowercase().split('.').next(),
                Some(
                    "sshd"
                        | "ssh"
                        | "networking"
                        | "network"
                        | "networkmanager"
                        | "systemd-networkd"
                        | "systemd-resolved"
                        | "nftables"
                        | "iptables"
                        | "ip6tables"
                        | "dbus"
                        | "firewalld"
                        | "ufw"
                )
            )
        })
        && (matches!(cmd, "killall" | "pkill")
            || args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "restart" | "stop" | "disable" | "mask" | "kill" | "reload-or-restart"
                )
            }))
    {
        return true;
    }
    if !matches!(
        cmd,
        "mv" | "cp"
            | "touch"
            | "rm"
            | "truncate"
            | "tee"
            | "chmod"
            | "chown"
            | "install"
            | "git"
            | "tar"
            | "unzip"
            | "curl"
            | "wget"
            | "rsync"
            | "scp"
            | "ln"
            | "rmdir"
    ) {
        return false;
    }
    args.iter().any(|a| {
        let s = a.rsplit_once('=').map_or(a.as_str(), |(_, v)| v);
        let s = if matches!(cmd, "curl" | "wget") {
            s.strip_prefix("-o")
                .or_else(|| s.strip_prefix("-O"))
                .unwrap_or(s)
        } else {
            s
        };
        (s.starts_with('/') && critical_path(s))
            || s.contains("/.ssh/")
            || s.ends_with("/.ssh")
            || matches!(cmd, "mv" | "truncate" | "rmdir" | "rm")
                && [
                    "/etc/",
                    "/usr/lib/systemd/",
                    "/lib/systemd/",
                    "/usr/local/nginx/conf/",
                    "/var/spool/cron/",
                ]
                .iter()
                .any(|p| s.starts_with(p))
    })
}

/// Removing a named temporary artifact is not a system operation. Keep bulk,
/// dynamic and relative targets outside this exception.
pub(super) fn disposable(args: &[String]) -> bool {
    let mut found = false;
    for arg in args {
        if matches!(
            arg.as_str(),
            "--" | "-f" | "-rf" | "-fr" | "-r" | "--recursive" | "--force"
        ) {
            continue;
        }
        if !arg.is_ascii()
            || !arg
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/-._".contains(&c))
            || arg.split('/').any(|v| matches!(v, "." | ".."))
        {
            return false;
        }
        let Some((dir, name)) = arg.rsplit_once('/') else {
            return false;
        };
        if !(dir == "/tmp"
            || dir.starts_with("/tmp/")
            || dir.starts_with("/opt/")
            || dir.starts_with("/srv/")
            || dir.starts_with("/var/www/"))
            || name.is_empty()
        {
            return false;
        }
        if !(name.ends_with(".tmp")
            || name.ends_with(".bak")
            || name.contains(".bls-bak.")
            || name.ends_with(".part"))
        {
            return false;
        }
        found = true;
    }
    found
}

/// Check service actions, not service names or strings printed by a command.
pub(super) fn stops_service(cmd: &str, args: &[String]) -> bool {
    use super::{first_positional, flags_with_value};
    let is_stop = |verb: &str| {
        matches!(
            verb,
            "stop" | "kill" | "down" | "pause" | "shutdown" | "quit"
        )
    };
    let compose = [
        "-f",
        "--file",
        "-p",
        "--project-name",
        "--env-file",
        "--project-directory",
        "--profile",
        "--ansi",
        "--progress",
    ];
    match cmd {
        "systemctl" => first_positional(args, flags_with_value(cmd)).is_some_and(|v| {
            is_stop(v) || v == "mask" || (v == "disable" && args.iter().any(|f| f == "--now"))
        }),
        "service" => args.get(1).is_some_and(|s| is_stop(s)),
        "docker" | "podman" | "nerdctl" => {
            let Some(verb) = first_positional(args, flags_with_value(cmd)) else {
                return false;
            };
            if !matches!(verb, "compose" | "container" | "service") {
                return is_stop(verb);
            }
            let start = args.iter().position(|v| v == verb).unwrap() + 1;
            first_positional(&args[start..], &compose).is_some_and(|v| {
                is_stop(v)
                    || (verb == "service" && v == "rm")
                    || (verb == "container"
                        && v == "rm"
                        && args.iter().any(|o| o == "-f" || o == "--force"))
            })
        }
        "docker-compose" | "podman-compose" => {
            first_positional(args, &compose).is_some_and(is_stop)
        }
        "nginx" | "openresty" => args
            .windows(2)
            .any(|pair| pair[0] == "-s" && is_stop(&pair[1])),
        "pm2" | "supervisorctl" | "apachectl" | "apache2ctl" | "caddy" => {
            first_positional(args, &[]).is_some_and(|s| is_stop(s) || s == "delete")
        }
        "kill" | "killall" | "pkill" => {
            !args.is_empty()
                && !args
                    .iter()
                    .any(|v| matches!(v.as_str(), "-0" | "-l" | "--list"))
        }
        _ => false,
    }
}

/// An explicit dist/build swap, not a general exemption for recursive deletes.
/// Both locations must be literal, and the next operation is still classified.
pub(super) fn replace_build_output(rm: &[String], next: &[String]) -> bool {
    let [cmd, flag, rest @ ..] = rm else {
        return false;
    };
    let rest = if rest.first().is_some_and(|s| s == "--") {
        &rest[1..]
    } else {
        rest
    };
    let [target] = rest else { return false };
    if cmd != "rm" || !matches!(flag.as_str(), "-rf" | "-fr" | "-r") {
        return false;
    }
    let [action, args @ ..] = next else {
        return false;
    };
    let [source, dest] = (if args.first().is_some_and(|s| s == "--") {
        &args[1..]
    } else {
        args
    }) else {
        return false;
    };
    let literal = |path: &str| {
        path.starts_with('/')
            && !critical_path(path)
            && path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b))
            && !path.split('/').any(|part| matches!(part, "." | ".."))
    };
    let target = target.trim_end_matches('/');
    action == "mv"
        && dest.trim_end_matches('/') == target
        && literal(source)
        && literal(target)
        && !source.starts_with(&format!("{target}/"))
        && source.trim_end_matches('/') != target
        && ["/opt/", "/srv/", "/var/www/"].iter().any(|base| {
            target
                .strip_prefix(base)
                .and_then(|p| p.rsplit_once('/'))
                .is_some_and(|(app, name)| {
                    !app.is_empty() && matches!(name, "dist" | "build" | "out")
                })
        })
}
