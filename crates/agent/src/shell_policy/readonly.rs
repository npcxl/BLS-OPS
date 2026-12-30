//! Read-only diagnostic and inspection command classifier.
//! Covers everyday Linux/macOS ops, DNS/TLS/network, service, package, and
//! local repository inspection commands without weakening mutation guardrails.
use super::{critical_path, first_positional, flags_with_value, severe_write, unknown, write};
use crate::permission::CommandRisk;

/// Some inspection programs accept output destinations, scripts or destructive
/// switches. Check these before taking the normal read-only path.
pub(super) fn review_options(exe: &str, args: &[String]) -> Option<CommandRisk> {
    let options = &args[..args.iter().position(|s| s == "--").unwrap_or(args.len())];
    let flag = |long: &str| {
        options
            .iter()
            .any(|v| v == long || v.strip_prefix(long).is_some_and(|s| s.starts_with('=')))
    };
    let short = |c: char| {
        options.iter().any(|v| {
            v.strip_prefix('-')
                .is_some_and(|s| !s.starts_with('-') && s.contains(c))
        })
    };
    let external = match exe {
        "fd" | "fdfind" => short('x') || short('X') || flag("--exec") || flag("--exec-batch"),
        "rg" => flag("--hostname-bin") || flag("--pre") || flag("--pre-glob"),
        "sort" => flag("--compress-program"),
        "dpkg" => flag("--pre-invoke") || flag("--post-invoke"),
        "file" => short('C') || flag("--compile"),
        "rpm" => {
            flag("--pipe")
                || flag("--eval")
                || flag("--define")
                || flag("--macros")
                || flag("--rcfile")
                || flag("--scripts") && flag("--verify")
        }
        "openssl" => args.iter().any(|s| {
            matches!(
                s.as_str(),
                "-provider" | "-provider-path" | "-engine" | "-config"
            )
        }),
        "sed" => options
            .iter()
            .any(|s| s == "--file" || s.starts_with("--file=") || s.starts_with("-f")),
        "awk" | "gawk" | "mawk" => args.iter().any(|s| {
            let flat: String = s.chars().filter(|c| !c.is_whitespace()).collect();
            flat.contains("system(")
                || flat.contains('|')
                || s.starts_with("--load")
                || s.starts_with("-l")
                || s.starts_with("--file")
                || s.starts_with("-f")
                || s.starts_with("--include")
                || s.starts_with("-i")
                || s.starts_with("-W")
        }),
        _ => false,
    };
    if external {
        return Some(unknown(format!(
            "{exe} 的参数可能加载脚本、执行外部程序或改变运行方式。"
        )));
    }
    let mutation = match exe {
        "dmesg" => {
            short('C')
                || short('c')
                || short('D')
                || short('E')
                || short('n')
                || [
                    "--clear",
                    "--read-clear",
                    "--console-off",
                    "--console-on",
                    "--console-level",
                ]
                .iter()
                .any(|v| flag(v))
        }
        "lastlog" => short('C') || short('S') || flag("--clear") || flag("--set"),
        "sensors" => short('s') || flag("--set"),
        "hostnamectl" => super::verb_and_rest(args, &["-H", "--host", "-M", "--machine"])
            .is_some_and(|(verb, tail)| {
                verb == "hostname" && tail.iter().any(|s| !s.starts_with('-'))
            }),
        "journalctl" => {
            flag("--rotate")
                || flag("--sync")
                || flag("--flush")
                || flag("--relinquish-var")
                || flag("--setup-keys")
                || flag("--smart-relinquish-var")
                || flag("--update-catalog")
        }
        "sysctl" => flag("--load") || short('p') || short('w'),
        "systemd-analyze" => {
            matches!(
                first_positional(args, &[]),
                Some("log-level" | "log-target" | "service-watchdogs")
            ) && args.iter().filter(|a| !a.starts_with('-')).count() > 1
        }
        _ => false,
    };
    if mutation {
        return Some(write(format!("{exe} 这些选项会修改系统状态。")));
    }

    let output = match exe {
        "tree" => short('o') || flag("--output"),
        "fd" | "fdfind" => flag("--output"),
        "base64" => short('o') || flag("--output"),
        "ss" => short('D') || flag("--diag"),
        "sort" => sort_output(options),
        "sar" => short('o'),
        "dmidecode" => flag("--dump-bin"),
        "nvidia-smi" => options.iter().any(|a| a.starts_with("-f")) || flag("--filename"),
        "openssl" => args.iter().any(|v| {
            matches!(
                v.as_str(),
                "-out"
                    | "-keylogfile"
                    | "-sess_out"
                    | "-msgfile"
                    | "-writerand"
                    | "-CAcreateserial"
                    | "-CAserial"
                    | "-keyout"
                    | "-signkey"
                    | "-extfile"
            ) || v.starts_with("-out=")
        }),
        "xxd" => xxd_writes(args),
        "yq" => short('i') || short('s') || flag("--inplace") || flag("--split-exp"),
        "xmllint" => flag("--output"),
        "redis-cli" => flag("--rdb") || flag("--functions-rdb") || flag("--pipe") || flag("--eval"),
        "dpkg" => flag("--log"),
        _ => false,
    };
    if output {
        let protected = args.iter().any(|v| {
            let path = v.split_once('=').map_or(v.as_str(), |(_, path)| path);
            let path = if v.starts_with('-') {
                path.find('/').map_or(path, |idx| &path[idx..])
            } else {
                path
            };
            path.starts_with('/') && critical_path(path)
        });
        return Some(if protected {
            severe_write(format!("{exe} 的写入参数可能影响系统关键路径。"))
        } else {
            write(format!("{exe} 的参数可能生成文件或修改数据。"))
        });
    }
    None
}

fn sort_output(options: &[String]) -> bool {
    options.iter().any(|arg| {
        if arg.starts_with("--output") {
            return true;
        }
        let Some(flags) = arg.strip_prefix('-').filter(|v| !v.starts_with('-')) else {
            return false;
        };
        // -k, -t, -S and -T consume the rest of a short-option cluster.
        flags
            .chars()
            .take_while(|c| !"ktST".contains(*c))
            .any(|c| c == 'o')
    })
}

fn xxd_writes(mut args: &[String]) -> bool {
    while let Some((opt, tail)) = args.split_first() {
        args = match opt.as_str() {
            "--" => tail,
            "-l" | "-s" | "-c" | "-g" | "-o" | "-n" | "-cols" | "-len" | "-seek" | "-groupsize" => {
                match tail {
                    [value, more @ ..] if !value.starts_with('-') => more,
                    _ => return true,
                }
            }
            v if v.starts_with('-') && v != "-" => tail,
            _ => return !tail.is_empty(),
        };
        if opt == "--" {
            break;
        }
    }
    args.len() > 1
}

pub(super) fn classify(executable: &str, args: &[String]) -> Option<CommandRisk> {
    match executable {
        // Pure text, filesystem, compression-read, checksum, process, and DNS/network diagnostics.
        "dig" | "nslookup" | "host" | "ping" | "ping6" | "traceroute" | "traceroute6"
        | "tracepath" | "whois" | "lsb_release" | "arch" | "locale" | "lsmod" | "modinfo"
        | "lsattr" | "getfacl" | "tree" | "fd" | "zgrep" | "zegrep" | "zfgrep" | "bzgrep"
        | "xzgrep" | "cksum" | "b2sum" | "xxd" | "rev" | "fold" | "fmt" | "paste" | "join"
        | "expand" | "unexpand" | "seq" | "cal" | "expr" | "bc" | "sar" | "pidstat" | "sensors"
        | "dmidecode" | "sestatus" | "aa-status" | "getsebool" | "printenv" | "type"
        | "readelf" | "objdump" | "nm" | "ldd" | "pkg-config" | "dpkg-query" | "apt-cache"
        | "lastb" | "ac" | "[" | "[[" => Some(CommandRisk::ReadOnly),
        "top"
            if args
                .iter()
                .any(|a| a == "-b" || a == "-bn1" || a.starts_with("-b")) =>
        {
            Some(CommandRisk::ReadOnly)
        }
        "mtr"
            if args
                .iter()
                .any(|a| a == "-r" || a == "--report" || a == "-rw") =>
        {
            Some(CommandRisk::ReadOnly)
        }
        "hostnamectl" | "localectl" => {
            let sub = first_positional(args, &[]).unwrap_or("status");
            matches!(sub, "status" | "hostname" | "list-locales" | "list-keymaps")
                .then_some(CommandRisk::ReadOnly)
        }
        "loginctl" => {
            let sub =
                first_positional(args, flags_with_value(executable)).unwrap_or("list-sessions");
            matches!(
                sub,
                "list-sessions"
                    | "list-users"
                    | "list-seats"
                    | "show-session"
                    | "show-user"
                    | "session-status"
                    | "user-status"
                    | "seat-status"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "nvidia-smi" => {
            let mutating = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-pm" | "-pl" | "-ac" | "-rac" | "-rgc" | "-lgc" | "-r" | "--gpu-reset" | "-c"
                ) || a.starts_with("--persistence-mode")
                    || a.starts_with("--power-limit")
            });
            (!mutating).then_some(CommandRisk::ReadOnly)
        }
        "smartctl" => {
            let query = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-i" | "-H"
                        | "-A"
                        | "-a"
                        | "-x"
                        | "-l"
                        | "--info"
                        | "--health"
                        | "--all"
                        | "--scan"
                )
            });
            let mutate = args
                .iter()
                .any(|a| matches!(a.as_str(), "-t" | "-s" | "-S" | "-X" | "--test"));
            (query && !mutate).then_some(CommandRisk::ReadOnly)
        }
        "nvme" => {
            let sub = first_positional(args, &[]).unwrap_or("");
            matches!(
                sub,
                "list" | "smart-log" | "id-ctrl" | "id-ns" | "error-log" | "version"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "dpkg" => {
            let safe = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-l" | "-L"
                        | "-s"
                        | "-S"
                        | "--list"
                        | "--listfiles"
                        | "--status"
                        | "--search"
                        | "--print-architecture"
                )
            });
            let mutate = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-i" | "-r"
                        | "-P"
                        | "--install"
                        | "--remove"
                        | "--purge"
                        | "--configure"
                        | "--unpack"
                )
            });
            (safe && !mutate).then_some(CommandRisk::ReadOnly)
        }
        "rpm" => {
            let query = args.iter().any(|a| {
                a == "-q" || a.starts_with("-q") || a == "--query" || a == "-V" || a == "--verify"
            });
            let mutate = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-i" | "-U" | "-F" | "-e" | "--install" | "--upgrade" | "--erase"
                )
            });
            (query && !mutate).then_some(CommandRisk::ReadOnly)
        }
        "apt" | "yum" | "dnf" => {
            let sub = first_positional(args, &[]).unwrap_or("");
            matches!(
                sub,
                "list" | "show" | "search" | "info" | "policy" | "check-update"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "apk" => {
            let sub = first_positional(args, &[]).unwrap_or("");
            matches!(sub, "info" | "list" | "search" | "policy" | "version")
                .then_some(CommandRisk::ReadOnly)
        }
        "apache2ctl" | "apachectl" | "httpd" => {
            let safe = !args.is_empty()
                && args.iter().all(|a| {
                    matches!(
                        a.as_str(),
                        "-t" | "-S"
                            | "-M"
                            | "-V"
                            | "-v"
                            | "-l"
                            | "-D"
                            | "configtest"
                            | "status"
                            | "fullstatus"
                    )
                });
            safe.then_some(CommandRisk::ReadOnly)
        }
        "caddy" => {
            let sub = first_positional(args, &[]).unwrap_or("");
            matches!(sub, "version" | "validate" | "list-modules" | "environ")
                .then_some(CommandRisk::ReadOnly)
        }
        "haproxy" => {
            let check = args
                .iter()
                .any(|a| matches!(a.as_str(), "-c" | "-v" | "-vv"));
            let mutate = args
                .iter()
                .any(|a| matches!(a.as_str(), "-D" | "-sf" | "-st" | "-W"));
            (check && !mutate).then_some(CommandRisk::ReadOnly)
        }
        "certbot" => {
            let sub = first_positional(args, &[]).unwrap_or("");
            matches!(sub, "certificates" | "plugins").then_some(CommandRisk::ReadOnly)
        }
        "openssl" => {
            let sub = first_positional(args, &[]).unwrap_or("");
            let writes_file = args.iter().any(|a| a == "-out" || a.starts_with("-out="));
            (!writes_file
                && matches!(
                    sub,
                    "version"
                        | "x509"
                        | "s_client"
                        | "verify"
                        | "ciphers"
                        | "crl"
                        | "asn1parse"
                        | "dgst"
                        | "md5"
                        | "sha1"
                        | "sha256"
                        | "sha512"
                        | "list"
                ))
            .then_some(CommandRisk::ReadOnly)
        }
        "pm2" => {
            let sub = first_positional(args, flags_with_value(executable)).unwrap_or("");
            let safe = matches!(
                sub,
                "list"
                    | "ls"
                    | "l"
                    | "status"
                    | "jlist"
                    | "prettylist"
                    | "describe"
                    | "desc"
                    | "show"
                    | "info"
                    | "id"
                    | "pid"
                    | "env"
            ) || (sub == "logs" && args.iter().any(|a| a == "--nostream"));
            safe.then_some(CommandRisk::ReadOnly)
        }
        "supervisorctl" => {
            let sub = first_positional(args, flags_with_value(executable)).unwrap_or("");
            matches!(sub, "status" | "pid" | "avail" | "version" | "tail")
                .then_some(CommandRisk::ReadOnly)
        }
        "crictl" | "nerdctl" => {
            let sub = first_positional(args, &["-n", "--namespace", "-r", "--runtime-endpoint"])
                .unwrap_or("");
            matches!(
                sub,
                "ps" | "images"
                    | "inspect"
                    | "inspectp"
                    | "inspecti"
                    | "logs"
                    | "pods"
                    | "stats"
                    | "statsp"
                    | "info"
                    | "version"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "helm" => {
            let sub = first_positional(
                args,
                &["-n", "--namespace", "--kubeconfig", "--kube-context"],
            )
            .unwrap_or("");
            matches!(
                sub,
                "list" | "ls" | "status" | "get" | "history" | "show" | "version" | "env"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "redis-cli" => {
            let sub = first_positional(args, flags_with_value(executable))
                .unwrap_or("")
                .to_ascii_lowercase();
            matches!(
                sub.as_str(),
                "ping"
                    | "info"
                    | "dbsize"
                    | "get"
                    | "mget"
                    | "ttl"
                    | "pttl"
                    | "type"
                    | "exists"
                    | "strlen"
                    | "llen"
                    | "scard"
                    | "zcard"
                    | "hlen"
                    | "hget"
                    | "hgetall"
                    | "hkeys"
                    | "keys"
                    | "scan"
                    | "time"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "namei" => args
            .iter()
            .all(|v| {
                !v.starts_with('-')
                    || matches!(
                        v.as_str(),
                        "--help"
                            | "--version"
                            | "--long"
                            | "--owners"
                            | "--modes"
                            | "--mountpoints"
                            | "--nosymlinks"
                            | "--"
                    )
                    || v[1..].chars().all(|c| "lomnxvZ".contains(c))
            })
            .then_some(CommandRisk::ReadOnly),
        "systemd-detect-virt" => args
            .iter()
            .all(|v| {
                matches!(
                    v.as_str(),
                    "--quiet"
                        | "-q"
                        | "--vm"
                        | "-v"
                        | "--container"
                        | "-c"
                        | "--chroot"
                        | "-r"
                        | "--private-users"
                        | "--cvm"
                        | "--list"
                        | "--list-cvm"
                        | "--version"
                        | "--help"
                )
            })
            .then_some(CommandRisk::ReadOnly),
        "ssh-keygen" => key_inspection(args).then_some(CommandRisk::ReadOnly),
        "awk" | "gawk" | "mawk" => is_readonly_awk(args).then_some(CommandRisk::ReadOnly),
        "sed" => is_readonly_sed(args).then_some(CommandRisk::ReadOnly),
        "yq" | "xmllint" => {
            let mutate = args
                .iter()
                .any(|a| matches!(a.as_str(), "-i" | "--inplace" | "-o" | "--output"));
            (!mutate).then_some(CommandRisk::ReadOnly)
        }
        "ulimit" => {
            let has_value = args.iter().any(|a| !a.starts_with('-'));
            (!has_value).then_some(CommandRisk::ReadOnly)
        }
        _ => None,
    }
}

// -f selects input for -l/-F, but is a write destination in generation mode.
fn key_inspection(mut args: &[String]) -> bool {
    let mut query = false;
    let mut file = false;
    while let Some((arg, tail)) = args.split_first() {
        args = tail;
        match arg.as_str() {
            "-E" => {
                let Some((algo, rest)) = args.split_first() else {
                    return false;
                };
                if !matches!(algo.to_ascii_lowercase().as_str(), "sha256" | "md5") {
                    return false;
                }
                args = rest;
            }
            "-F" => {
                let Some((host, rest)) = args.split_first() else {
                    return false;
                };
                if host.starts_with('-') {
                    return false;
                }
                args = rest;
                query = true;
            }
            option if option.starts_with('-') => {
                let mut flags = option[1..].chars().peekable();
                while let Some(c) = flags.next() {
                    match c {
                        'l' | 'L' => query = true,
                        'v' | 'q' => (),
                        'f' if !file && flags.peek().is_none() => {
                            let Some((path, rest)) = args.split_first() else {
                                return false;
                            };
                            if path.is_empty() || path.starts_with('-') && path != "-" {
                                return false;
                            }
                            args = rest;
                            file = true;
                        }
                        _ => return false,
                    }
                }
            }
            _ => return false,
        }
    }
    query
}

// With no verb systemctl defaults to list-units. Consume only documented
// listing options, so --type's operand cannot be mistaken for the verb.
pub(super) fn systemctl_listing(mut args: &[String]) -> bool {
    while let Some((arg, tail)) = args.split_first() {
        args = tail;
        match arg.as_str() {
            "--failed" | "--all" | "-a" | "--no-pager" | "--no-legend" | "--plain" | "--full"
            | "-l" | "--version" | "--help" | "--user" | "--system" | "--quiet" | "-q" => (),
            "--type" | "-t" | "--state" | "--property" | "-p" | "--output" | "-o" | "--lines"
            | "-n" => {
                let Some((value, rest)) = args.split_first() else {
                    return false;
                };
                if value.starts_with('-') || value.is_empty() {
                    return false;
                }
                args = rest;
            }
            flag if [
                "--type=",
                "--state=",
                "--property=",
                "--output=",
                "--lines=",
            ]
            .iter()
            .any(|prefix| flag.strip_prefix(prefix).is_some_and(|v| !v.is_empty())) =>
            {
                ()
            }
            _ => return false,
        }
    }
    true
}

pub(super) fn is_version_only(executable: &str, args: &[String]) -> bool {
    let [flag] = args else { return false };
    // Bare "version" can be a script or filename (e.g. node version).
    match flag.as_str() {
        "version" => {
            return matches!(
                executable,
                "git"
                    | "go"
                    | "docker"
                    | "docker-compose"
                    | "podman"
                    | "podman-compose"
                    | "kubectl"
                    | "helm"
                    | "openssl"
                    | "caddy"
                    | "terraform"
            )
        }
        "-version" => return matches!(executable, "java" | "javac" | "terraform"),
        "-v" => {
            return matches!(
                executable,
                "node"
                    | "nodejs"
                    | "npm"
                    | "pnpm"
                    | "npx"
                    | "corepack"
                    | "yarn"
                    | "bun"
                    | "ruby"
                    | "php"
                    | "perl"
                    | "git"
                    | "docker"
                    | "docker-compose"
                    | "podman"
                    | "podman-compose"
                    | "nginx"
                    | "pm2"
                    | "redis-cli"
                    | "sqlite3"
            )
        }
        "-V" => {
            return matches!(
                executable,
                "python"
                    | "python3"
                    | "rustc"
                    | "cargo"
                    | "nginx"
                    | "mysql"
                    | "psql"
                    | "curl"
                    | "wget"
                    | "ssh"
                    | "rsync"
                    | "pip"
                    | "pip3"
                    | "uv"
                    | "composer"
            )
        }
        "--version" => (),
        _ => return false,
    }

    matches!(
        executable,
        "python"
            | "python3"
            | "node"
            | "nodejs"
            | "npx"
            | "corepack"
            | "docker-compose"
            | "podman-compose"
            | "npm"
            | "pnpm"
            | "yarn"
            | "bun"
            | "deno"
            | "ruby"
            | "php"
            | "perl"
            | "java"
            | "javac"
            | "go"
            | "rustc"
            | "cargo"
            | "git"
            | "docker"
            | "podman"
            | "kubectl"
            | "helm"
            | "nginx"
            | "caddy"
            | "pm2"
            | "mysql"
            | "psql"
            | "sqlite3"
            | "redis-cli"
            | "mongosh"
            | "curl"
            | "wget"
            | "tar"
            | "rsync"
            | "ssh"
            | "certbot"
            | "openssl"
            | "composer"
            | "pip"
            | "pip3"
            | "uv"
            | "terraform"
            | "ansible"
    )
}

fn is_readonly_awk(args: &[String]) -> bool {
    if args.is_empty() {
        return false;
    }
    for arg in args {
        if arg == "-i" || arg.starts_with("-i") || arg == "--inplace" || arg == "-f" {
            return false;
        }
        let lower = arg.to_ascii_lowercase();
        if lower.contains("system(")
            || lower.contains("system (")
            || lower.contains("getline")
            || lower.contains('|')
            || lower.contains('>')
        {
            return false;
        }
    }
    true
}

fn is_readonly_sed(args: &[String]) -> bool {
    if args.is_empty() {
        return false;
    }
    let mut i = 0;
    let mut scripts = Vec::new();
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-i" || arg.starts_with("-i") || arg.starts_with("--in-place") || arg == "-f" {
            return false;
        }
        if matches!(arg, "-e" | "--expression") {
            let Some(expr) = args.get(i + 1) else {
                return false;
            };
            scripts.push(expr.as_str());
            i += 2;
            continue;
        }
        if matches!(
            arg,
            "-n" | "--quiet" | "--silent" | "-E" | "-r" | "--regexp-extended" | "--posix"
        ) {
            i += 1;
            continue;
        }
        if arg.starts_with('-') {
            return false;
        }
        if scripts.is_empty() {
            scripts.push(arg);
        }
        i += 1;
    }
    !scripts.is_empty()
        && scripts.iter().all(|s| {
            // A plain /pattern/p address contains no sed program after the
            // regex. Do not treat the letters in "error" as commands.
            s.strip_prefix('/')
                .and_then(|r| r.strip_suffix("/p"))
                .is_some_and(|pat| !pat.contains(['/', '\\', '\n', '\r', ';']))
                || !s.contains('w')
                    && !s.contains('W')
                    && !s.contains('e')
                    && !s.contains('r')
                    && !s.contains('R')
                || s.strip_suffix('p').is_some_and(|range| {
                    range
                        .bytes()
                        .all(|c| c.is_ascii_digit() || b",$".contains(&c))
                })
        })
}
