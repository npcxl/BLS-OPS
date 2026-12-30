//! Additional full-access checks. Keep the same protected paths for SFTP and the shell.
pub(crate) fn critical_path(s: &str) -> bool {
    if s.split('/').any(|part| part == "..") {
        return true;
    }
    let normalized = super::paths::lexical(s);
    let s = normalized.as_ref();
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
        || s.starts_with(".ssh/")
        || s == ".ssh"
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

fn mount_listing(mut args: &[String]) -> bool {
    while let Some((arg, more)) = args.split_first() {
        args = match arg.as_str() {
            "-l" | "--show-labels" | "-v" | "--verbose" | "-V" | "--version" | "--help" => more,
            "-t" | "--types" => match more {
                [types, tail @ ..] if !types.is_empty() && !types.starts_with('-') => tail,
                _ => return false,
            },
            f if f.starts_with("--types=") => more,
            _ => return false,
        }
    }
    true
}

pub(super) fn signal_query(args: &[String]) -> bool {
    match args {
        [list] | [list, _] if matches!(list.as_str(), "-l" | "--list" | "-L") => true,
        [signal, rest @ ..] if signal == "-0" => {
            !rest.is_empty() && rest.iter().all(|v| v.parse::<u32>().is_ok())
        }
        _ => false,
    }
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
    ) || (cmd == "mount" && !mount_listing(args))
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
                        | "network-manager"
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
                    "restart"
                        | "stop"
                        | "disable"
                        | "mask"
                        | "kill"
                        | "reload-or-restart"
                        | "reload"
                        | "try-restart"
                        | "force-reload"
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
        let s = super::paths::operand(a);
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
                .any(|p| super::paths::lexical(s).starts_with(p))
    })
}

/// Removing a named temporary artifact is not a system operation. Keep bulk,
/// dynamic and relative targets outside this exception.
pub(super) fn disposable(args: &[String]) -> bool {
    let mut found = false;
    for arg in args {
        if matches!(arg.as_str(), "--" | "-f" | "--force") {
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
            || dir == "/var/tmp"
            || dir.starts_with("/var/tmp/"))
            || found
            || name.is_empty()
        {
            return false;
        }
        if !(name.ends_with(".tmp") || name.ends_with(".part")) {
            return false;
        }
        found = true;
    }
    found
}

/// A find expression can have several actions. Do not stop after the first
/// write, since a later action may terminate a process or invoke another tool.
pub(super) fn find(args: &[String]) -> super::CommandRisk {
    use super::{classify_segment, severe_write, unknown, write, CommandRisk};
    let mut risk = CommandRisk::ReadOnly;
    let mut skip_until = 0;
    for (i, opt) in args.iter().enumerate() {
        if i < skip_until {
            continue;
        }
        match opt.as_str() {
            "-delete" => return severe_write("find -delete 会批量删除匹配的路径，请核对范围。"),
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let rest = &args[i + 1..];
                let n = rest
                    .iter()
                    .enumerate()
                    .position(|(j, v)| v == ";" || (v == "+" && j > 0 && rest[j - 1] == "{}"))
                    .unwrap_or(rest.len());
                // The child command owns its operands. Re-parsing them as outer
                // actions duplicates recursive work for nested find commands.
                skip_until = i + 2 + n;
                match classify_segment(&rest[..n]) {
                    severe @ CommandRisk::Write { severe: true, .. } => return severe,
                    CommandRisk::ReadOnly if !matches!(risk, CommandRisk::Unknown { .. }) => {
                        risk = write("find 将按匹配结果执行外部程序。");
                    }
                    _ => risk = unknown("find 的执行目标由匹配结果决定，请核对实际操作。"),
                }
            }
            "-fprint" | "-fprint0" | "-fprintf" | "-fls" => {
                if args.get(i + 1).is_some_and(|s| critical_path(s)) {
                    return severe_write("find 的输出会写入系统关键路径。");
                }
                if risk == CommandRisk::ReadOnly {
                    risk = write("find 将写入查询结果。");
                }
            }
            _ => (),
        }
    }
    risk
}

/// Check service actions, not service names or strings printed by a command.
pub(super) fn stops_service(cmd: &str, args: &[String]) -> bool {
    use super::{first_positional, flags_with_value, verb_and_rest};
    let is_stop = |verb: &str| {
        matches!(
            verb,
            "stop" | "kill" | "down" | "pause" | "shutdown" | "quit"
        )
    };
    let forced = |rest: &[String]| {
        rest.iter().take_while(|v| *v != "--").any(|opt| {
            opt == "--force"
                || opt.strip_prefix("--force=").is_some_and(|v| {
                    !matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "f")
                })
                || opt
                    .strip_prefix('-')
                    .is_some_and(|cluster| !cluster.starts_with('-') && cluster.contains('f'))
        })
    };
    let compose_stops = |args: &[String]| {
        verb_and_rest(args, flags_with_value("compose")).is_some_and(|(verb, tail)| {
            is_stop(verb)
                || (verb == "rm"
                    && (forced(tail)
                        || tail.iter().any(|o| {
                            o == "--stop"
                                || o.strip_prefix('-')
                                    .is_some_and(|s| !s.starts_with('-') && s.contains('s'))
                        })))
        })
    };
    match cmd {
        "systemctl" => first_positional(args, flags_with_value(cmd)).is_some_and(|v| {
            is_stop(v)
                || matches!(v, "mask" | "freeze")
                || (v == "disable" && args.iter().any(|f| f == "--now"))
        }),
        "service" => args.get(1).is_some_and(|s| is_stop(s)),
        "docker" | "podman" | "nerdctl" | "crictl" => {
            let Some((verb, rest)) = verb_and_rest(args, flags_with_value(cmd)) else {
                return false;
            };
            match verb {
                "compose" => compose_stops(rest),
                "rm" | "remove" => forced(rest),
                "container" | "service" | "network" | "pod" | "stack" => verb_and_rest(rest, &[])
                    .is_some_and(|(sub, tail)| {
                        is_stop(sub)
                            || (sub == "disconnect" && verb == "network")
                            || (matches!(sub, "rm" | "remove")
                                && (matches!(verb, "service" | "stack") || forced(tail)))
                            || (sub == "scale" && tail.iter().any(|a| a.ends_with("=0")))
                    }),
                _ => is_stop(verb),
            }
        }
        "docker-compose" | "podman-compose" => compose_stops(args),
        "kubectl" => {
            verb_and_rest(args, flags_with_value(cmd)).is_some_and(|(verb, tail)| match verb {
                "delete" | "drain" => true,
                "replace" => forced(tail),
                "scale" => tail.iter().enumerate().any(|(i, a)| {
                    let count = a.strip_prefix("--replicas=").or_else(|| {
                        (a == "--replicas")
                            .then(|| tail.get(i + 1).map(String::as_str))
                            .flatten()
                    });
                    count.is_some_and(|s| s.parse::<u64>().unwrap_or_default() == 0)
                }),
                "apply" => tail.iter().any(|f| f == "--prune" || f == "--prune=true"),
                _ => false,
            })
        }
        "helm" => first_positional(
            args,
            &[
                "-n",
                "--namespace",
                "--kube-context",
                "--kubeconfig",
                "--kube-apiserver",
            ],
        )
        .is_some_and(|s| matches!(s, "delete" | "uninstall")),
        "nginx" | "openresty" => {
            args.windows(2)
                .any(|pair| pair[0] == "-s" && is_stop(&pair[1]))
                || args
                    .iter()
                    .any(|s| matches!(s.as_str(), "-squit" | "-sstop"))
        }
        "pm2" | "supervisorctl" | "caddy" => first_positional(args, flags_with_value(cmd))
            .is_some_and(|s| is_stop(s) || matches!(s, "delete" | "killDaemon")),
        "apachectl" | "apache2ctl" | "httpd" | "apache2" => {
            first_positional(args, &["-f", "-d", "-C", "-D", "-c"])
                .is_some_and(|s| is_stop(s) || s == "graceful-stop")
                || args
                    .iter()
                    .any(|a| matches!(a.as_str(), "-kstop" | "-kgraceful-stop"))
        }
        "loginctl" => first_positional(args, flags_with_value(cmd)).is_some_and(|s| {
            matches!(
                s,
                "terminate-user"
                    | "terminate-session"
                    | "terminate-seat"
                    | "kill-user"
                    | "kill-session"
            )
        }),
        "redis-cli" => first_positional(args, flags_with_value(cmd)).is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "shutdown" | "flushdb" | "flushall" | "replicaof" | "slaveof"
            )
        }),
        "fuser" => args.iter().take_while(|v| *v != "--").any(|o| {
            o == "--kill"
                || o.strip_prefix('-')
                    .is_some_and(|s| !s.starts_with('-') && s.contains('k'))
        }),
        "kill" => !args.is_empty() && !signal_query(args),
        "killall" | "pkill" => {
            !args.is_empty() && !matches!(args,[list] if matches!(list.as_str(), "-l"|"--list"))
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
