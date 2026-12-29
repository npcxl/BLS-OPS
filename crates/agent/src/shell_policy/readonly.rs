//! Read-only diagnostic and inspection command classifier.
//! Covers everyday Linux/macOS ops, DNS/TLS/network, service, package, and
//! local repository inspection commands without weakening mutation guardrails.
use super::first_positional;
use crate::permission::CommandRisk;

pub(super) fn classify(executable: &str, args: &[String]) -> Option<CommandRisk> {
    if is_version_only(executable, args) {
        return Some(CommandRisk::ReadOnly);
    }
    match executable {
        // Pure text, filesystem, compression-read, checksum, process, and DNS/network diagnostics.
        "dig" | "nslookup" | "host" | "ping" | "ping6" | "traceroute" | "traceroute6"
        | "tracepath" | "whois" | "arp" | "lsb_release" | "arch" | "locale" | "lsmod"
        | "modinfo" | "lsattr" | "getfacl" | "tree" | "fd" | "zcat" | "gzcat" | "bzcat"
        | "xzcat" | "lzcat" | "zgrep" | "zegrep" | "zfgrep" | "bzgrep" | "xzgrep" | "cksum"
        | "b2sum" | "xxd" | "rev" | "fold" | "fmt" | "paste" | "join" | "expand" | "unexpand"
        | "seq" | "cal" | "expr" | "bc" | "sar" | "pidstat" | "sensors" | "dmidecode"
        | "sestatus" | "aa-status" | "getsebool" | "printenv" | "type" | "readelf" | "objdump"
        | "nm" | "ldd" | "pkg-config" | "dpkg-query" | "apt-cache" | "lastb" | "ac" | "["
        | "[[" => Some(CommandRisk::ReadOnly),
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
        "resolvectl" => {
            let sub = first_positional(args, &[]).unwrap_or("status");
            matches!(
                sub,
                "status"
                    | "statistics"
                    | "dns"
                    | "domain"
                    | "default-route"
                    | "llmnr"
                    | "mdns"
                    | "dnssec"
                    | "query"
                    | "show-cache"
            )
            .then_some(CommandRisk::ReadOnly)
        }
        "hostnamectl" | "localectl" => {
            let sub = first_positional(args, &[]).unwrap_or("status");
            matches!(sub, "status" | "hostname" | "list-locales" | "list-keymaps")
                .then_some(CommandRisk::ReadOnly)
        }
        "loginctl" => {
            let sub = first_positional(args, &[]).unwrap_or("list-sessions");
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
        "ifconfig" => {
            let mutating = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "up" | "down"
                        | "add"
                        | "del"
                        | "netmask"
                        | "broadcast"
                        | "mtu"
                        | "hw"
                        | "promisc"
                        | "-promisc"
                        | "metric"
                ) || a.contains('.')
                    || a.contains(':')
            });
            (!mutating && args.len() <= 2).then_some(CommandRisk::ReadOnly)
        }
        "route" => {
            let mutating = args
                .iter()
                .any(|a| matches!(a.as_str(), "add" | "del" | "delete" | "flush" | "change"));
            (!mutating).then_some(CommandRisk::ReadOnly)
        }
        "ethtool" => {
            let mutating = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "-s" | "-K"
                        | "-G"
                        | "-C"
                        | "-A"
                        | "-L"
                        | "-N"
                        | "-U"
                        | "-X"
                        | "-W"
                        | "-r"
                        | "-p"
                        | "--change"
                        | "--offload"
                        | "--reset"
                )
            });
            (!mutating).then_some(CommandRisk::ReadOnly)
        }
        "nmcli" => {
            let sub = first_positional(args, &["-t", "-f", "-m", "-c"]).unwrap_or("");
            let second = args
                .iter()
                .filter(|a| !a.starts_with('-'))
                .nth(1)
                .map(String::as_str);
            let safe = matches!(sub, "general" | "g" | "networking" | "n" | "radio" | "r")
                && matches!(
                    second,
                    None | Some("status" | "hostname" | "permissions" | "all")
                )
                || (matches!(sub, "device" | "d" | "dev" | "connection" | "c" | "con")
                    && matches!(second, None | Some("status" | "show" | "llp")));
            safe.then_some(CommandRisk::ReadOnly)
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
            let sub = first_positional(args, &[]).unwrap_or("");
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
            let sub = first_positional(args, &["-c", "--configuration"]).unwrap_or("");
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
            let sub = first_positional(
                args,
                &[
                    "-h", "-p", "-n", "-a", "--user", "--pass", "-u", "-s", "--cacert",
                ],
            )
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
        "ssh-keygen" => {
            let inspect = args
                .iter()
                .any(|a| matches!(a.as_str(), "-l" | "-F" | "-y"));
            let mutate = args
                .iter()
                .any(|a| matches!(a.as_str(), "-t" | "-R" | "-p" | "-N" | "-f") && !inspect);
            (inspect && !mutate).then_some(CommandRisk::ReadOnly)
        }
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

fn is_version_only(executable: &str, args: &[String]) -> bool {
    matches!(
        executable,
        "python"
            | "python3"
            | "node"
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
    ) && matches!(
        args,
        [flag] if matches!(flag.as_str(), "-v" | "-V" | "--version" | "-version" | "version")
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
            !s.contains('w')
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
