/// `docker exec <容器> <命令…>` 里**真正在做事**的那条命令。
///
/// `docker exec` 本身只是"进容器跑一条命令"，改不改服务器取决于里面那条：
/// `docker exec web sh -c 'grep -n foo /etc/nginx/nginx.conf'` 是纯读，
/// `docker exec web sed -i …` 才是写。返回 `None` = 没给命令（交互式 shell）
/// 或这条不是 `docker exec`，交给后面的规则按"要确认"处理。
fn docker_exec_inner(segment: &str) -> Option<String> {
    let (first, rest) = take_word(segment);
    if !first.eq_ignore_ascii_case("docker") {
        return None;
    }
    let (second, mut rest) = take_word(rest);
    if !second.eq_ignore_ascii_case("exec") {
        return None;
    }

    // 选项都在容器名之前；带值的选项（`-u root` / `--env A=1`）要多跳一个词。
    loop {
        let (word, left) = take_word(rest);
        if word.is_empty() {
            return None;
        }
        if !word.starts_with('-') {
            break;
        }
        rest = left;
        if matches!(
            word,
            "-u" | "--user" | "-e" | "--env" | "-w" | "--workdir" | "--detach-keys"
        ) {
            let (_value, left) = take_word(rest);
            rest = left;
        }
    }

    // 容器名之后就是要跑的命令。
    let (container, left) = take_word(rest);
    if container.is_empty() {
        return None;
    }
    let inner = left.trim();
    if inner.is_empty() {
        return None;
    }

    // `sh -c '<正文>'`：取引号里的正文（切段时引号是保留的）。
    let (shell, after_shell) = take_word(inner);
    if is_shell_word(shell) {
        let (flag, payload) = take_word(after_shell);
        if matches!(flag, "-c" | "-lc" | "-ic") {
            let payload = payload.trim();
            return if payload.is_empty() {
                None
            } else {
                Some(unquote(payload))
            };
        }
        // 交互式 shell：等于"没给命令"，不猜。
        return None;
    }
    Some(inner.to_string())
}

/// `sh -c '<正文>'` / `bash -lc '<正文>'` 里**真正执行**的那条命令。
///
/// 返回 `None`：不是 shell 包命令，或者 `-c` 后面没有正文（交互式 shell）。
fn shell_c_inner(segment: &str) -> Option<String> {
    let (first, rest) = take_word(segment);
    if !is_shell_word(first) {
        return None;
    }
    let (flag, payload) = take_word(rest);
    if !matches!(flag, "-c" | "-lc" | "-ic") {
        return None;
    }
    let payload = payload.trim();
    if payload.is_empty() {
        return None;
    }
    Some(unquote(payload))
}

/// 包装器：本身不做事，真正执行的是它**后面**那条命令。
///
/// `env FOO=1 rm -rf /x`、`xargs -0 rm -f`、`nice -n 10 systemctl restart x`
/// 如果只看第一个词，`env` / `xargs` 都在只读表里 —— 写操作就被放行了。
///
/// 返回 `None` = 认得出是包装器，但解析不出它后面那条命令（怪选项 / 只有包装器），
/// 调用方按「无法判断」处理，绝不能当成只读。
fn strip_wrappers(segment: &str) -> Option<&str> {
    let mut current = segment;
    // 包装器套包装器（`env xargs -0 rm`）是有限的，四层足够且防死循环。
    for _ in 0..4 {
        let (word, rest) = take_word(current);
        let rest = rest.trim_start();
        let inner = match base_command(word) {
            "env" => skip_env(rest),
            "xargs" => skip_xargs(rest),
            "command" => skip_command(rest),
            "nice" => skip_options(rest, &["-n", "--adjustment"]),
            "ionice" => skip_options(rest, &["-c", "-n", "-p"]),
            "stdbuf" => skip_options(rest, &["-i", "-o", "-e"]),
            "nohup" | "builtin" | "exec" => skip_options(rest, &[]),
            "timeout" => skip_timeout(rest),
            "time" => skip_options(rest, &[]),
            // 不是包装器：原样返回，后面按普通命令判。
            _ => return Some(current),
        }?;
        // 没有真的剥掉一层（解析不出更多）：不猜，交给上层按"无法判断"处理。
        if inner == current {
            return None;
        }
        current = inner;
    }
    Some(current)
}

fn non_empty(text: &str) -> Option<&str> {
    let trimmed = text.trim_start();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// 剥掉 `env` 的选项目与环境赋值（`-i` / `-u NAME` / `FOO=1`）。
fn skip_env(mut rest: &str) -> Option<&str> {
    rest = rest.trim_start();
    loop {
        let (word, left) = take_word(rest);
        // 只有 `env`：打印环境变量，什么都没改。
        if word.is_empty() {
            return Some("printenv");
        }
        if word == "--" {
            return non_empty(left);
        }
        if word.len() > 1 && word.starts_with('-') {
            rest = left.trim_start();
            // `-u NAME` / `--unset NAME` 会吃掉一个值；`--unset=NAME` 自带值。
            let takes_value = matches!(word, "-u" | "--unset");
            if takes_value {
                let (_, after) = take_word(rest);
                rest = after.trim_start();
            }
            if rest.is_empty() {
                return Some("printenv");
            }
            continue;
        }
        // `FOO=1` 是环境赋值，继续往后找命令。
        if word.contains('=') {
            rest = left.trim_start();
            if rest.is_empty() {
                return Some("printenv");
            }
            continue;
        }
        return Some(rest);
    }
}

/// 剥掉 `xargs` 的选项，返回它要执行的命令（没有命令时是 `echo`）。
fn skip_xargs(mut rest: &str) -> Option<&str> {
    const VALUE_OPTS: &[&str] = &["-n", "-L", "-P", "-s", "-d", "-E", "-a", "-I", "-J"];
    rest = rest.trim_start();
    loop {
        let (word, left) = take_word(rest);
        // `xargs` 不带命令 = `xargs echo`（只把参数打印出来）。
        if word.is_empty() || word == "--" {
            return Some("echo");
        }
        if !word.starts_with('-') {
            return Some(rest);
        }
        rest = left.trim_start();
        if VALUE_OPTS.contains(&word) {
            let (_, after) = take_word(rest);
            rest = after.trim_start();
        }
        if rest.is_empty() {
            return Some("echo");
        }
    }
}

/// `command [-pVv] <命令>`：`-v` / `-V` 是查路径，其余是执行。
fn skip_command(mut rest: &str) -> Option<&str> {
    rest = rest.trim_start();
    let (word, left) = take_word(rest);
    if matches!(word, "-v" | "-V") {
        return Some("which");
    }
    non_empty(left)
}

/// `timeout [-k dur] [-s sig] DURATION <命令>`。
fn skip_timeout(mut rest: &str) -> Option<&str> {
    rest = rest.trim_start();
    loop {
        let (word, left) = take_word(rest);
        if word.is_empty() {
            return None;
        }
        if word.starts_with('-') {
            rest = left.trim_start();
            if matches!(word, "-k" | "-s" | "--kill-after" | "--signal") {
                let (_, after) = take_word(rest);
                rest = after.trim_start();
            }
            continue;
        }
        // 第一个非选项是 DURATION，它后面才是真正要跑的命令。
        return non_empty(left);
    }
}

/// 跳过选项（`takes_value` 里的选项还会吃掉一个值），返回命令起点。
fn skip_options<'a>(mut rest: &'a str, takes_value: &[&str]) -> Option<&'a str> {
    rest = rest.trim_start();
    loop {
        let (word, left) = take_word(rest);
        if word.is_empty() {
            return None;
        }
        if word == "--" {
            return non_empty(left);
        }
        if !word.starts_with('-') {
            return Some(rest);
        }
        rest = left.trim_start();
        if takes_value.contains(&word) {
            let (_, after) = take_word(rest);
            rest = after.trim_start();
        }
        if rest.is_empty() {
            return None;
        }
    }
}

/// 去掉只起语法作用的开头，返回**真正要执行**的那一段。
///
/// `for h in a b c; do …; done` 里的 `for` / `do` / `done` 都不是可执行文件：
/// 按"未知命令"处理会把一条纯读的循环说成"影响未知"（用户看到的
/// 「执行 for · 影响未知」就是这么来的）。返回 `None` = 整段只是语法。
fn strip_syntax(segment: &str) -> Option<&str> {
    let mut rest = segment.trim();
    loop {
        // `!` / `(` / `{` 是前缀，不是命令名。
        let bare = rest.trim_start_matches(['!', '(', '{']).trim_start();
        if bare.len() != rest.len() {
            rest = bare;
            if rest.is_empty() {
                return None;
            }
        }
        let (word, left) = take_word(rest);
        if word.is_empty() {
            return None;
        }
        let tail = left.trim();
        match word {
            // 结句关键字：后面没东西 = 纯语法（`done` / `fi` / `esac`）。
            "done" | "fi" | "esac" | "}" | ")" | ";;" => {
                if tail.is_empty() {
                    return None;
                }
                rest = tail;
            }
            // 引导关键字：跳过它，看后面真正跑的那条。
            "do" | "then" | "else" | "elif" | "time" => {
                if tail.is_empty() {
                    return None;
                }
                rest = tail;
            }
            // 循环头本身不执行命令（`for x in a b c` / `for ((…))`）。
            "for" | "select" => return None,
            // `while <条件>` / `until <条件>` / `if <条件>`：条件就是命令。
            "while" | "until" | "if" => {
                if tail.is_empty() {
                    return None;
                }
                rest = tail;
            }
            _ => {
                // `< /tmp/in`：输入重定向不写任何东西，跳过它的操作数。
                if word.starts_with('<') && !word.starts_with("<(") {
                    if tail.is_empty() {
                        return None;
                    }
                    let (_, after) = take_word(tail);
                    if after.trim().is_empty() {
                        return None;
                    }
                    rest = after.trim();
                    continue;
                }
                return Some(rest);
            }
        }
    }
}

fn is_read_command(first: &str, second: &str) -> bool {
    const READ: &[&str] = &[
        "ls",
        "ll",
        // 只切换工作目录，不改变服务器状态；`cd x && docker ps` 不该被当成写。
        "cd",
        "pushd",
        "popd",
        "cat",
        "head",
        "tail",
        // 带行号打印 / 只读计算：`nl -ba $F | sed -n '1,30p'` 是最常见的"看配置"手法。
        "nl",
        "od",
        "xxd",
        "md5sum",
        "sha1sum",
        "sha256sum",
        "base64",
        "basename",
        "dirname",
        "readlink",
        "realpath",
        "diff",
        "cmp",
        "tree",
        "jq",
        "grep",
        "egrep",
        "fgrep",
        "zgrep",
        "wc",
        "file",
        "stat",
        "du",
        "df",
        "free",
        "uptime",
        "uname",
        "hostname",
        "id",
        "whoami",
        "pwd",
        "date",
        "ps",
        "pgrep",
        "ss",
        "netstat",
        "ip",
        "dig",
        "nslookup",
        "host",
        "ping",
        "curl",
        "echo",
        "printf",
        "test",
        "env",
        "printenv",
        "which",
        "type",
        "command",
        "journalctl",
        "nginx",
        "awk",
        "sed",
        "sort",
        "uniq",
        "cut",
        "tr",
        "xargs",
        "lsblk",
        "lsof",
        "iostat",
        "vmstat",
        "mpstat",
        "dmesg",
        "getent",
        "timedatectl",
        "hostnamectl",
        "find",
        "git",
        "docker",
        // 只读的子命令在下面 exclude 列表与写模式里单独排除（get / describe / logs 等）。
        "kubectl",
        "helm",
        "systemctl",
        "service",
        "apt",
        "apt-get",
        "yum",
        "dnf",
        "rpm",
        "dpkg",
        "pip",
        "npm",
        "crontab",
        "sqlite3",
        "redis-cli",
        "mysql",
        "psql",
        // shell 内建：只判断/读取，不改变服务器上的任何东西。
        "[",
        "[[",
        "test",
        "true",
        "false",
        ":",
        "read",
        "wait",
    ];
    if !READ.contains(&first) {
        return false;
    }
    // 同一条命令里可能出现"只读子命令 + 写子命令"，写的那部分先由写规则拦下；
    // 这里额外排除几个首词是只读工具、但当前子命令会改状态的组合。
    !matches!(
        (first, second),
        ("docker", "run")
            | ("docker", "rm")
            | ("docker", "rmi")
            | ("docker", "stop")
            | ("docker", "restart")
            | ("docker", "kill")
            | ("docker", "prune")
            | ("docker", "exec")
            | ("systemctl", "daemon-reload")
    )
}

/// 一个命令段的判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SegmentVerdict {
    risk: ToolRisk,
    /// `false` = 这条命令我们**不认识**：风险是按"写"兜底的，不是真的检测到写。
    ///
    /// 界面据此显示「无法判断这条命令会做什么」，而不是「将修改 …」。
    known: bool,
}

impl SegmentVerdict {
    fn read() -> Self {
        Self {
            risk: ToolRisk::Read,
            known: true,
        }
    }

    fn known(risk: ToolRisk) -> Self {
        Self { risk, known: true }
    }

    /// 看不懂的命令：按写兜底，但如实标记"不是检测到写"。
    fn unknown(risk: ToolRisk) -> Self {
        Self { risk, known: false }
    }
}

/// 单个命令段的风险。
fn classify_segment(segment: &str) -> SegmentVerdict {
    match strip_syntax(segment) {
        // 整段只是 shell 语法（`done` / `fi` / `for x in …`）。循环头里仍可能
        // 藏 `$(…)`：`for x in $(rm -rf /tmp/x)` 照样按写算。
        None => {
            let lower = segment.to_ascii_lowercase();
            return if has_unknown_escape(&lower) {
                SegmentVerdict::unknown(ToolRisk::Write)
            } else if has_execution_escape(&lower) {
                SegmentVerdict::known(ToolRisk::Write)
            } else {
                SegmentVerdict::read()
            };
        }
        // 脱掉了 `do` / `then` / `if` / `!` 这类前缀：按剩下那条命令判。
        Some(body) if body != segment.trim() => return classify_segment(body),
        Some(_) => {}
    }

    /*
     * 包装器（`env` / `xargs` / `nice` / `timeout` / `command` / `nohup`…）：
     * 真正执行的是它后面那条命令。先剥掉再判，否则 `env FOO=1 rm -rf /x`
     * 会因为首词 `env` 在只读表里被整条放行。
     */
    match strip_wrappers(segment) {
        Some(inner) if inner != segment.trim() => return classify_segment(inner),
        Some(_) => {}
        // 认得出是包装器却拆不出里面的命令：不猜，按"无法判断"要确认。
        None => return SegmentVerdict::unknown(ToolRisk::Write),
    }

    // 空白先归一化成单空格：`systemctl  restart nginx` 与 `docker compose -f x up`
    // 都要能和下面的模式对上，否则一个多余的空白就能把写操作判成只读。
    let lower: String = segment
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let words: Vec<&str> = segment.split_whitespace().collect();
    let first = first_word(segment);
    let second = words.get(1).copied().unwrap_or("");

    /*
     * 纯变量赋值（`F=/etc/nginx/nginx.conf`）：只是给 shell 记忆一个值，不执行
     * 任何命令。`first_word` 会跳过带 `=` 的词，所以这种段的"命令名"是空的 ——
     * 以前它会落进"不认识的命令"，把 `F=…; sha256sum "$F"` 判成无法判断。
     */
    if first.is_empty() && !words.is_empty() && words.iter().all(|word| word.contains('=')) {
        return SegmentVerdict::read();
    }

    // ---- 只读的归档查看：`unzip -l`、`tar -tf` 不写服务器 ----
    if archive_list_only(segment) {
        return SegmentVerdict::read();
    }

    /*
     * `sudo` 本身不是风险：`sudo grep` 只读、`sudo cp` 与普通 cp 一样是写。
     * 真正定级看**被 sudo 包住的那条命令**；是否允许 sudo 另由 `allow_sudo` 控制。
     */
    if first == "sudo" {
        let Some(words) = shell_words(segment) else {
            // 解析不了 sudo 包住的命令：保守按危险处理，绝不自动放行。
            return SegmentVerdict::known(ToolRisk::Danger);
        };
        let mut index = 1usize;
        while index < words.len() && words[index].starts_with('-') {
            // `sudo -u root` / `-g group` / `-p prompt` 会吃掉下一个词。
            let takes_value = matches!(
                words[index].as_str(),
                "-u" | "-g" | "-p" | "-C" | "-h" | "-r" | "-t" | "-U"
            );
            index += 1;
            if takes_value {
                index += 1;
            }
        }
        if index >= words.len() {
            // 整段被引号包住、拆不出真实命令：保守按危险处理。
            return SegmentVerdict::known(ToolRisk::Danger);
        }
        let Some(inner) = words.get(index..) else {
            return SegmentVerdict::known(ToolRisk::Danger);
        };
        let inner = inner.join(" ");
        if inner.trim().is_empty() {
            return SegmentVerdict::known(ToolRisk::Write);
        }
        return classify_segment(&inner);
    }
    // 只看命令名（第一个词），不看参数：`grep passwd /etc/passwd` 是只读的，
    // 参数里出现 "passwd" 不该升级成危险操作。
    let dangerous_first = matches!(
        first,
        "fdisk"
            | "parted"
            | "shutdown"
            | "reboot"
            | "poweroff"
            | "halt"
            | "init"
            | "iptables"
            | "ip6tables"
            | "nft"
            | "ufw"
            | "firewall-cmd"
            | "passwd"
            | "visudo"
            | "useradd"
            | "usermod"
            | "userdel"
            | "groupadd"
            | "groupdel"
            | "chpasswd"
            | "mkswap"
    ) || first.starts_with("mkfs");
    if dangerous_first {
        return SegmentVerdict::known(ToolRisk::Danger);
    }
    /*
     * `docker exec` 按**里面那条命令**定级。
     *
     * 以前它被写死成"写"，再加上 /etc 的放大规则，`docker exec web sh -c
     * 'grep … /etc/nginx/nginx.conf'` 这种纯读的命令也会被标成"危险 · 修改
     * 系统配置"，用户每次都得点一次「允许本次」。
     */
    if let Some(inner) = docker_exec_inner(segment) {
        return classify_shell_verdict(&inner);
    }
    /*
     * `sh -c '<正文>'` / `bash -lc '<正文>'`：真正执行的是正文，**逐层**按正文
     * 定级。以前它被 `has_execution_escape` 一律当成写，`sh -c 'sha256sum /x'`
     * 也要用户点一次确认。
     */
    if let Some(inner) = shell_c_inner(segment) {
        return classify_shell_verdict(&inner);
    }
    if first == "dd"
        && (lower.contains("of=/dev/")
            || lower.contains("if=/dev/zero")
            || lower.contains("if=/dev/urandom"))
    {
        return SegmentVerdict::known(ToolRisk::Danger);
    }
    if lower.contains("rm -rf /") || lower.contains("rm -fr /") {
        // `rm -rf /tmp/x` 仍然危险，但 `/tmp` 属于业务范围；只把"根"与
        // 通配放大当作灾难级。
        let at = lower
            .find("rm -rf /")
            .or_else(|| lower.find("rm -fr /"))
            .unwrap_or(0);
        let rest = &lower[at + "rm -rf /".len()..];
        if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('*') {
            return SegmentVerdict::known(ToolRisk::Danger);
        }
    }
    if lower.contains("> /dev/sd") || lower.contains("of=/dev/sd") || lower.contains("> /dev/nvme")
    {
        return SegmentVerdict::known(ToolRisk::Danger);
    }
    if lower.contains("chmod 777 /")
        || lower.contains("chown -r /")
        || lower.contains("chmod -r 777 /")
    {
        return SegmentVerdict::known(ToolRisk::Danger);
    }
    if lower.contains("kill -9 1") || lower.contains("killall5") || lower.contains(":(){") {
        return SegmentVerdict::known(ToolRisk::Danger);
    }

    // 读敏感文件也要确认：`cat /etc/shadow` 与 `read_file /etc/shadow` 是同一件事。
    if [
        "/etc/shadow",
        "/etc/gshadow",
        "/etc/ssl/private",
        "/.ssh/id_",
        "id_rsa",
        "id_ed25519",
        ".pem",
        "/.env",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return SegmentVerdict::known(ToolRisk::Write);
    }

    // ---- 写：任何会改服务器状态的动词 / 重定向 ----
    //
    // 短动词（rm / cp / mkdir…）只认**命令位置**，不做整串包含：文件名或参数
    // 里出现 "rm " 不该被当成删除（例如 `systemctl status nginx.service` 里
    // 的 ".service " 曾经把只读查询误判成写）。
    const WRITE_FIRST: &[&str] = &[
        "rm", "mv", "cp", "tee", "touch", "mkdir", "rmdir", "chmod", "chown", "chgrp", "ln",
        "install", "truncate", "dd", "rsync", "scp", "unzip", "tar", "patch", "setfacl", "chattr",
        "service", "crontab", "sqlite3",
    ];
    /*
     * `/etc/` 不再一律升级成危险：那会让 `sudo sed -i` 改一个明确的应用配置
     * 每次都要额外确认。只有 SSH / 防火墙 / sudoers 这类可能失联的路径升级；
     * 其余按写入处理，完全权限下直接执行并保留备份。
     */
    let critical_config = [
        "/etc/ssh/",
        "/etc/sudoers",
        "/etc/passwd",
        "/etc/group",
        "/etc/shadow",
        "/etc/iptables",
        "/etc/nftables",
        "/etc/firewalld",
        "/etc/ufw",
        "/etc/network/",
        "/etc/systemd/network/",
        "/etc/resolv.conf",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    let write_risk = if critical_config {
        ToolRisk::Danger
    } else {
        ToolRisk::Write
    };
    if WRITE_FIRST.contains(&first) {
        // 少数确实只读的子命令。
        let read_only = matches!(
            (first, second),
            ("service", "--status-all")
                | ("crontab", "-l")
                | ("tar", "-tf")
                | ("tar", "-tzf")
                | ("tar", "tf")
                | ("unzip", "-l")
                | ("sqlite3", "-readonly")
        );
        if !read_only {
            return SegmentVerdict::known(write_risk);
        }
    }
    const WRITE_PATTERNS: &[&str] = &[
        "sed -i",
        "sed --in-place",
        "perl -i",
        "docker run",
        "docker rm",
        "docker rmi",
        "docker stop",
        "docker restart",
        "docker kill",
        "docker prune",
        "docker exec",
        "docker cp ",
        "docker compose up",
        "docker compose down",
        "docker compose restart",
        "docker compose rm",
        "docker compose pull",
        "docker compose build",
        "docker compose push",
        "docker build",
        "systemctl start",
        "systemctl stop",
        "systemctl restart",
        "systemctl reload",
        "systemctl enable",
        "systemctl disable",
        "systemctl mask",
        "systemctl unmask",
        "systemctl edit",
        "nginx -s reload",
        "nginx -s stop",
        "nginx -s quit",
        "apt install",
        "apt-get install",
        "apt remove",
        "apt-get remove",
        "apt upgrade",
        "yum install",
        "yum remove",
        "dnf install",
        "dnf remove",
        "rpm -i",
        "rpm -e",
        "dpkg -i",
        "dpkg -r",
        "pip install",
        "npm install",
        "npm i -g",
        "git pull",
        "git clone",
        "git checkout",
        "git reset",
        "git clean",
        "git commit",
        "git push",
        // Kubernetes / Helm 的写操作：查询（get/describe/logs/top/version）保持只读。
        "kubectl apply",
        "kubectl delete",
        "kubectl exec",
        "kubectl create",
        "kubectl replace",
        "kubectl patch",
        "kubectl edit",
        "kubectl scale",
        "kubectl set ",
        "kubectl label",
        "kubectl annotate",
        "kubectl drain",
        "kubectl cordon",
        "kubectl uncordon",
        "kubectl rollout restart",
        "kubectl rollout undo",
        "kubectl rollout pause",
        "kubectl rollout resume",
        "kubectl cp ",
        "kubectl config set",
        "kubectl config unset",
        "kubectl config use",
        "helm install",
        "helm upgrade",
        "helm uninstall",
        "helm rollback",
        "helm delete",
        "crontab -e",
        "crontab -r",
        "-delete",
        "-exec rm",
        "-exec mv",
        "truncate -s",
    ];
    /*
     * `docker compose` 的子命令在参数里：`docker compose -f docker-compose.yml up -d`
     * 是运维最常用的写法，但固定串 `"docker compose up"` 会被中间的 `-f …` 绕过，
     * 整条命令落进只读白名单。按"跳过选项 + 看子命令"判。
     */
    if let Some(sub) = compose_subcommand(segment) {
        const COMPOSE_READ: &[&str] = &[
            "ps", "logs", "config", "top", "images", "ls", "list", "version", "help", "port",
            "events", "watch",
        ];
        const COMPOSE_WRITE: &[&str] = &[
            "up", "down", "restart", "rm", "pull", "build", "push", "start", "stop", "create",
            "scale", "exec", "run", "pause", "unpause", "kill", "cp", "wait", "attach",
        ];
        if COMPOSE_WRITE.contains(&sub.as_str()) {
            return SegmentVerdict::known(write_risk);
        }
        if !COMPOSE_READ.contains(&sub.as_str()) {
            // 认不出的子命令：按写兜底，但如实说"判断不了"，不假装知道它在改什么。
            return SegmentVerdict::unknown(ToolRisk::Write);
        }
    }
    // 包管理器把动词放在参数里：`apt-get -y install nginx` 必须按写算。
    if package_manager_writes(&lower) {
        return SegmentVerdict::known(ToolRisk::Write);
    }
    let padded = format!("{lower} ");
    for token in WRITE_PATTERNS {
        if padded.contains(token) {
            return SegmentVerdict::known(write_risk);
        }
    }
    if has_write_redirect(segment) {
        return SegmentVerdict::known(write_risk);
    }

    /*
     * 解释器逃逸：首词是 `awk` 也能执行任意命令（`awk 'BEGIN{system("rm -rf /")}'`、
     * `eval`、`| sh`）。只读名单绝不能把它们放过去。
     *
     * 命令替换（`$(…)` / 反引号 / `<(…)`）单独处理：能证明只读的在归一化阶段
     * 就换掉了；剩下的是"里面有写"或"根本解析不了"，都算不了已经确定的写。
     */
    if has_unknown_escape(&lower) {
        return SegmentVerdict::unknown(ToolRisk::Write);
    }
    if has_execution_escape(&lower) {
        return SegmentVerdict::known(ToolRisk::Write);
    }

    /*
     * 只读工具名的**写用法**：`curl`、`redis-cli`、`mysql` 这些命令只看名字
     * 分不出来 —— 真正决定风险的是参数（`-X POST` / `FLUSHALL` / `delete from`）。
     */
    if first == "curl" && curl_writes(segment) {
        return SegmentVerdict::known(ToolRisk::Write);
    }
    if first == "wget" {
        // 下载本身就是往磁盘写文件，没有"只读的 wget"。
        return SegmentVerdict::known(ToolRisk::Write);
    }
    if first == "redis-cli" && !redis_is_read(segment) {
        return SegmentVerdict::known(ToolRisk::Write);
    }
    if matches!(first, "mysql" | "psql") && sql_writes(&lower) {
        return SegmentVerdict::known(ToolRisk::Write);
    }

    if is_read_command(first, second) {
        SegmentVerdict::read()
    } else {
        /*
         * 不认识的命令：**先按写兜底要确认**，但标记成"不认识" —— 界面说的是
         * 「无法判断这条命令会做什么」，不是「将修改服务器」。用户看到的具体
         * 片段由 [`classify_shell_detail`] 带回去。
         */
        SegmentVerdict::unknown(ToolRisk::Write)
    }
}
