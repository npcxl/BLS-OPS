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
            | "mount"
            | "grub-install"
            | "lvremove"
            | "vgremove"
            | "zpool"
    ) || cmd.starts_with("mkfs.")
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
