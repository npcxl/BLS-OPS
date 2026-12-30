//! Explicit query grammars for commands that can also sever the SSH session.
//! Unknown network operations require review even with full access.
use super::{severe_write, CommandRisk};

pub(super) fn classify(exe: &str, args: &[String]) -> Option<CommandRisk> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let args = a.as_slice();
    let read = match exe {
        "ip" => ip_query(args),
        "ifconfig" => {
            matches!(args, [] | ["-a" | "-s" | "--version"])
                || matches!(args, [dev] | ["-a" | "-s", dev] if !dev.starts_with('-'))
        }
        "route" => {
            matches!(args, ["get", ..])
                || args.iter().all(|s| {
                    matches!(
                        *s,
                        "-n" | "-e"
                            | "-ee"
                            | "-v"
                            | "-4"
                            | "-6"
                            | "-F"
                            | "-C"
                            | "-ne"
                            | "--numeric"
                            | "--version"
                    )
                })
        }
        "arp" => {
            matches!(
                args,
                [] | ["-n" | "-a" | "-an" | "-na" | "-e" | "-v" | "--version"]
            ) || matches!(args, ["-a" | "-n", addr] if !addr.starts_with('-'))
        }
        "ethtool" => {
            matches!(args, ["-i" | "--driver" | "-k" | "--show-features" |
            "-g" | "--show-ring" | "-c" | "--show-coalesce" | "-a" | "--show-pause" |
            "-l" | "--show-channels" | "-S" | "--statistics" | "-T" | "--show-time-stamping" |
            "-P" | "--show-permaddr" | "-m" | "--show-module" | "--show-eee", dev] if !dev.starts_with('-'))
                || matches!(args, [dev] if !dev.starts_with('-') || *dev=="--version")
        }
        "nmcli" => nmcli_query(args),
        "resolvectl" => matches!(
            args,
            [] | [
                "status" | "statistics" | "query" | "show-cache" | "--version",
                ..
            ] | ["dns" | "domain" | "default-route" | "llmnr" | "mdns" | "dnssec"]
                | [
                    "dns" | "domain" | "default-route" | "llmnr" | "mdns" | "dnssec",
                    _
                ]
        ),
        "networkctl" => matches!(
            args,
            [] | ["list" | "status" | "lldp" | "label" | "--version", ..]
        ),
        "netplan" => matches!(args, ["get" | "status" | "info", ..]),
        "ifup"
        | "ifdown"
        | "ifreload"
        | "dhclient"
        | "dhcpcd"
        | "iptables-restore"
        | "ip6tables-restore"
        | "iptables-nft-restore"
        | "iptables-legacy-restore"
        | "ip6tables-nft-restore"
        | "ip6tables-legacy-restore"
        | "netfilter-persistent"
        | "ebtables"
        | "arptables"
        | "firewall-offline-cmd"
        | "ipfw"
        | "pfctl" => false,
        "iptables" | "ip6tables" | "iptables-nft" | "ip6tables-nft" | "iptables-legacy"
        | "ip6tables-legacy" => iptables_query(args),
        "iptables-save" | "ip6tables-save" => {
            matches!(args, [] | ["-c"] | ["-t", _] | ["-c", "-t", _])
        }
        "nft" => nft_query(args),
        "ufw" => matches!(
            args,
            ["status" | "version"]
                | ["status", "verbose" | "numbered"]
                | [
                    "show",
                    "raw"
                        | "builtins"
                        | "before-rules"
                        | "user-rules"
                        | "after-rules"
                        | "logging-rules"
                        | "listening"
                        | "added"
                ]
        ),
        "firewall-cmd" => firewall_query(args),
        "ipset" => matches!(args, ["list" | "test" | "version", ..]),
        "tc" => matches!(
            args,
            [
                "qdisc" | "class" | "filter" | "chain" | "action",
                "show" | "list",
                ..
            ]
        ),
        "ss" if args.iter().any(|v| {
            matches!(*v, "--kill" | "--destroy")
                || v.strip_prefix('-')
                    .is_some_and(|f| !f.starts_with('-') && f.contains('K'))
        }) =>
        {
            false
        }
        "sysctl"
            if args.iter().any(|v| {
                matches!(*v, "--system" | "--load" | "--write")
                    || v.starts_with("--load=")
                    || v.starts_with("-p")
                    || v.contains('=')
                    || v.strip_prefix('-')
                        .is_some_and(|f| !f.starts_with('-') && f.contains('w'))
            }) && args.iter().any(|v| {
                v.starts_with("net.")
                    || v.starts_with("net/")
                    || v.starts_with("--load")
                    || v.starts_with("-p")
                    || *v == "--system"
            }) =>
        {
            false
        }
        _ => return None,
    };
    Some(if read {
        CommandRisk::ReadOnly
    } else {
        severe_write(format!(
            "{exe} 可能更改网络、接口或访问规则，导致当前连接中断。"
        ))
    })
}

fn ip_query(mut argv: &[&str]) -> bool {
    while let Some((arg, tail)) = argv.split_first() {
        argv = match *arg {
            "-4" | "-6" | "-br" | "-brief" | "-o" | "-oneline" | "-j" | "-json" | "-s"
            | "-stats" | "-statistics" | "-d" | "-details" | "-p" | "-pretty" | "-c" | "-color"
            | "-h" | "-human" | "-r" | "-resolve" => tail,
            "-n" | "-netns" | "-f" | "-family" => match tail {
                [v, more @ ..] if !v.starts_with('-') => more,
                _ => return false,
            },
            "-V" | "-Version" => return tail.is_empty(),
            _ => break,
        };
    }
    match argv {
        ["addr" | "address" | "a" | "link" | "l" | "route" | "r" | "neigh" | "neighbour" | "n"
        | "rule" | "ru" | "maddr" | "mroute" | "tunnel" | "tun" | "netns" | "tuntap" | "vrf", rest @ ..] =>
        {
            matches!(rest, [] | ["show" | "list" | "ls" | "get" | "help", ..])
        }
        _ => false,
    }
}

fn nmcli_query(mut argv: &[&str]) -> bool {
    while let Some((arg, tail)) = argv.split_first() {
        argv = match *arg {
            "-t" | "--terse" | "-p" | "--pretty" => tail,
            "-f" | "--fields" | "-g" | "--get-values" | "-m" | "--mode" | "-c" | "--colors"
            | "-w" | "--wait" => match tail {
                [v, more @ ..] if !v.starts_with('-') => more,
                _ => return false,
            },
            _ => break,
        };
    }
    matches!(
        argv,
        [] | ["general"
            | "g"
            | "networking"
            | "n"
            | "radio"
            | "r"
            | "device"
            | "dev"
            | "d"
            | "connection"
            | "c"
            | "con"
            | "--version"]
            | [
                "general" | "g",
                "status" | "hostname" | "permissions" | "logging"
            ]
            | ["radio" | "r", "all" | "wifi" | "wwan"]
            | ["device" | "d" | "dev", "status" | "show" | "lldp", ..]
            | ["connection" | "c" | "con", "show", ..]
    )
}

fn iptables_query(mut argv: &[&str]) -> bool {
    let mut listing = false;
    while let Some((arg, tail)) = argv.split_first() {
        argv = match *arg {
            "--version" | "-V" => return tail.is_empty(),
            "--list" | "--list-rules" => {
                listing = true;
                tail
            }
            "--numeric" | "--verbose" | "--line-numbers" | "--exact" | "-w" | "--wait" => tail,
            "-t" | "--table" => match tail {
                [v, more @ ..] if !v.starts_with('-') => more,
                _ => return false,
            },
            v if v.starts_with('-') => {
                let Some(short) = v
                    .strip_prefix('-')
                    .filter(|v| !v.is_empty() && v.chars().all(|c| "nLvxS".contains(c)))
                else {
                    return false;
                };
                listing |= short.contains(['L', 'S']);
                tail
            }
            _ => tail,
        };
    }
    listing
}

fn nft_query(mut argv: &[&str]) -> bool {
    while let Some((arg, tail)) = argv.split_first() {
        if *arg == "list" {
            // nft reparses its arguments as a command language, including separators inside quotes.
            return !tail.is_empty()
                && tail.iter().all(|v| {
                    !v.is_empty()
                        && !v.starts_with('-')
                        && v.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
                });
        }
        if !matches!(
            *arg,
            "-a" | "-n"
                | "-j"
                | "-nn"
                | "-s"
                | "-nnn"
                | "--handle"
                | "--numeric"
                | "--json"
                | "--stateless"
        ) {
            return false;
        }
        argv = tail;
    }
    false
}

fn firewall_query(mut argv: &[&str]) -> bool {
    let mut query = false;
    while let Some((arg, tail)) = argv.split_first() {
        argv = match *arg {
            "--zone" | "--policy" => match tail {
                [v, more @ ..] if !v.starts_with('-') => more,
                _ => return false,
            },
            "--permanent" => tail,
            v if v.starts_with("--zone=") || v.starts_with("--policy=") => tail,
            v if matches!(v, "--state" | "--version" | "--help" | "--query-panic")
                || ["--list-", "--get-", "--query-"]
                    .iter()
                    .any(|s| v.starts_with(s)) =>
            {
                query = true;
                tail
            }
            _ => return false,
        };
    }
    query
}
