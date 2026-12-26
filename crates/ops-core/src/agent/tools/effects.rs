/**
 * 包管理器的"写"藏在子命令里，`-y` / `--quiet` / `-o …` 会插在中间。
 *
 * `apt-get -y install nginx` 不能因为首词 `apt-get` 在只读表里就整条放行：
 * 只读白名单只该管查询（`apt list` / `rpm -qa`），装、删、升级一律按写。
 */
fn package_manager_writes(segment: &str) -> bool {
    const MANAGERS: &[&str] = &[
        "apt", "apt-get", "aptitude", "yum", "dnf", "zypper", "apk", "pacman", "pip", "pip3",
        "pipx", "npm", "pnpm", "yarn", "brew", "snap", "flatpak", "gem", "cargo", "winget",
        "choco", "dpkg", "rpm",
    ];
    const WRITE_SUBCOMMANDS: &[&str] = &[
        "install",
        "remove",
        "purge",
        "uninstall",
        "erase",
        "reinstall",
        "upgrade",
        "update",
        "dist-upgrade",
        "full-upgrade",
        "autoremove",
        "autopurge",
        "downgrade",
        "add",
        "del",
        "delete",
        "refresh",
        "sync",
        "apply",
        "localinstall",
        "groupinstall",
        "build-dep",
        "run",
        "ci",
        "tap",
        "untap",
    ];
    const DPKG_FLAGS: &[&str] = &[
        "-i",
        "--install",
        "-r",
        "--remove",
        "-e",
        "--erase",
        "-u",
        "--upgrade",
        "-p",
        "--purge",
        "--unpack",
        "--configure",
    ];

    let words: Vec<&str> = segment.split_whitespace().collect();
    let Some(first) = words.first().copied() else {
        return false;
    };
    let name = first
        .trim_matches(|ch| ch == '"' || ch == '\'')
        .to_ascii_lowercase();
    if !MANAGERS.contains(&name.as_str()) {
        return false;
    }
    // `apt-get -s install …` / `--dry-run` 只是打印计划，不落盘。
    if matches!(name.as_str(), "apt" | "apt-get" | "aptitude")
        && words.iter().any(|word| {
            matches!(
                word.trim_matches(|ch| ch == '"' || ch == '\'')
                    .to_ascii_lowercase()
                    .as_str(),
                "-s" | "--simulate" | "--dry-run"
            )
        })
    {
        return false;
    }
    for word in &words[1..] {
        let token = word
            .trim_matches(|ch| ch == '"' || ch == '\'')
            .to_ascii_lowercase();
        if WRITE_SUBCOMMANDS.contains(&token.as_str()) {
            return true;
        }
        if matches!(name.as_str(), "dpkg" | "rpm") && DPKG_FLAGS.contains(&token.as_str()) {
            return true;
        }
        // pacman 用组合短选项表达同步 / 删除 / 升级：`-Syu`、`-Rns`。
        if name == "pacman"
            && (token.starts_with("-s")
                || token.starts_with("-r")
                || token.starts_with("-u")
                || token == "--sync"
                || token == "--remove"
                || token == "--upgrade")
        {
            return true;
        }
    }
    false
}

/// `docker compose [-f file] [-p name] <子命令>` 里的子命令。
///
/// 选项可以夹在 `compose` 与子命令之间，且多数选项带一个值（`-f docker-compose.yml`），
/// 因此先跳过选项再取第一个裸词。不是 compose 命令时返回 `None`。
fn compose_subcommand(segment: &str) -> Option<String> {
    let words: Vec<&str> = segment.split_whitespace().collect();
    let mut index = 0usize;
    if words.first()?.eq_ignore_ascii_case("docker") {
        index = 1;
    }
    let head = words.get(index)?;
    if !head.eq_ignore_ascii_case("compose") && !head.eq_ignore_ascii_case("docker-compose") {
        return None;
    }
    index += 1;

    const WITH_VALUE: &[&str] = &[
        "-f",
        "--file",
        "-p",
        "--project-name",
        "-c",
        "--context",
        "--env-file",
        "--profile",
        "--project-directory",
        "--ansi",
        "--progress",
        "--parallel",
    ];
    while let Some(word) = words.get(index) {
        if WITH_VALUE.contains(&word.to_ascii_lowercase().as_str()) {
            index += 2;
            continue;
        }
        if word.starts_with('-') {
            index += 1;
            continue;
        }
        return Some(word.to_ascii_lowercase());
    }
    None
}

/// `curl` 的**写**用法：改方法、带请求体、上传文件、把响应写进文件。
fn curl_writes(segment: &str) -> bool {
    let mut tokens = segment.split_whitespace();
    tokens.next();
    while let Some(token) = tokens.next() {
        let lower = token.to_ascii_lowercase();
        // 方法：-X POST / --request=PUT
        let method = if lower == "-x" || lower == "--request" {
            tokens.next().map(|value| value.to_ascii_uppercase())
        } else if let Some(rest) = lower.strip_prefix("-x") {
            Some(rest.to_ascii_uppercase())
        } else {
            lower
                .strip_prefix("--request=")
                .map(|value| value.to_ascii_uppercase())
        };
        if let Some(method) = method {
            let method = method.trim_matches('"').trim_matches('\'').to_string();
            if !matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS") {
                return true;
            }
            continue;
        }
        // 响应写文件：`-o out` / `--output out` / `-oout`；写 `/dev/null` 不算。
        if lower == "-o" || lower == "--output" || (lower.starts_with("-o") && token.len() > 2) {
            let target = if token.len() > 2 {
                token[2..].to_string()
            } else {
                tokens.next().unwrap_or("").to_string()
            };
            let target = target.trim_matches('"').trim_matches('\'');
            if matches!(target, "-" | "/dev/null" | "/dev/stdout" | "/dev/stderr") {
                continue;
            }
            return true;
        }
        /*
         * 响应头：`-D -` / `-D /dev/null` 只是打到 stdout，是**读**操作。
         * 排查站点时 `curl -s -o /dev/null -D -` 很常见，不能当成写文件。
         */
        if token == "-D" || lower == "--dump-header" {
            let target = tokens
                .next()
                .unwrap_or("")
                .trim_matches('"')
                .trim_matches('\'');
            if matches!(target, "-" | "/dev/null") {
                continue;
            }
            return true;
        }
        if let Some(target) = lower.strip_prefix("--dump-header=") {
            if matches!(target, "-" | "/dev/null") {
                continue;
            }
            return true;
        }
        // 请求体 / 表单 / 上传 / cookie 罐 / 头文件。
        if matches!(token, "-d" | "-F" | "-T" | "-c" | "-O")
            || matches!(
                lower.as_str(),
                "--data"
                    | "--data-raw"
                    | "--data-binary"
                    | "--data-urlencode"
                    | "--form"
                    | "--upload-file"
                    | "--cookie-jar"
                    | "--dump-header"
                    | "--json"
            )
            || lower.starts_with("--data=")
            || lower.starts_with("--form=")
            || (token.len() > 2
                && (token.starts_with("-d") || token.starts_with("-F") || token.starts_with("-T")))
        {
            return true;
        }
    }
    false
}

/// `redis-cli` 只认**只读子命令**白名单：`FLUSHALL`、`SET`、`DEL` 一律要确认。
fn redis_is_read(segment: &str) -> bool {
    const READ: &[&str] = &[
        "get",
        "mget",
        "keys",
        "type",
        "ttl",
        "pttl",
        "exists",
        "info",
        "dbsize",
        "scan",
        "sscan",
        "hget",
        "hgetall",
        "hmget",
        "hlen",
        "hkeys",
        "hvals",
        "lrange",
        "llen",
        "lindex",
        "smembers",
        "scard",
        "sismember",
        "zrange",
        "zcard",
        "zscore",
        "ping",
        "echo",
        "time",
        "lastsave",
        "dump",
    ];
    /// 这些命令要再看一级子命令才判断得出是不是只读。
    const NESTED: &[(&str, &[&str])] = &[
        ("config", &["get", "help"]),
        ("client", &["list", "info", "getname", "id"]),
        ("memory", &["usage", "stats", "doctor"]),
        ("slowlog", &["get", "len"]),
        ("command", &["info", "count", "docs"]),
        ("object", &["encoding", "refcount", "idletime", "freq"]),
    ];

    let mut tokens = segment.split_whitespace();
    tokens.next(); // `redis-cli`
    let mut words: Vec<String> = Vec::new();
    while let Some(token) = tokens.next() {
        let lower = token.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "-a" | "-u"
                | "-h"
                | "-p"
                | "-s"
                | "-n"
                | "--user"
                | "--pass"
                | "--tls"
                | "--cacert"
                | "--cert"
                | "--key"
        ) {
            // 这些带值：跳过它的值。
            tokens.next();
            continue;
        }
        if lower.starts_with('-') {
            continue;
        }
        words.push(lower);
        if words.len() >= 2 {
            break;
        }
    }
    let Some(command) = words.first().map(String::as_str) else {
        // 直接 `redis-cli` 是交互式会话：谁也不知道下一步敲什么。
        return false;
    };
    if READ.contains(&command) {
        return true;
    }
    if let Some((_, subs)) = NESTED.iter().find(|(name, _)| *name == command) {
        return words
            .get(1)
            .map(|sub| subs.contains(&sub.as_str()))
            .unwrap_or(false);
    }
    false
}

/// SQL 里出现写语句就按写处理（`mysql -e 'delete from t'` 不是查询）。
fn sql_writes(lower: &str) -> bool {
    const WRITE: &[&str] = &[
        "insert ",
        "update ",
        "delete ",
        "drop ",
        "alter ",
        "create ",
        "truncate ",
        "replace into",
        "grant ",
        "revoke ",
        "flush ",
        "rename ",
        "load data",
        "lock tables",
    ];
    WRITE.iter().any(|needle| lower.contains(needle))
}

/// 命令里是否出现"在只读命令内部执行任意命令"的写法。
///
/// 会命中 `awk 'BEGIN{system(...)}'`、`| sh`、`find . -exec ... \;` —— 这些
/// **明确是在执行一条新命令**，按"确定要执行"处理（要确认，但不是"看不懂"）。
///
/// 命令替换（`$(...)` / 反引号）不在这里：它既可能是纯只读（`$(sha256sum x)`），
/// 也可能藏写操作，由 [`has_unknown_escape`] 单独判成"无法判断"。
fn has_execution_escape(lower: &str) -> bool {
    const NEEDLES: &[&str] = &[
        "system(",
        "system (",
        "eval ",
        "| sh",
        "|sh",
        "| bash",
        "|bash",
        "sh -c",
        "bash -c",
        "/bin/sh",
        "/bin/bash",
        "-exec",
        "-execdir",
        "-ok ",
    ];
    NEEDLES.iter().any(|needle| lower.contains(needle))
}

/// 有没有**没能证明只读**的命令替换 / 进程替换。
///
/// 归一化（[`normalize_read_substitutions`]）会把可证明只读的替换换成占位符；
/// 走到这里还没被换掉的，说明里面有写操作或者根本解析不出来 —— 两种情况都
/// 不能当成"只读"，但也不该说成"已经确定要修改"，交给上层显示「无法判断」。
fn has_unknown_escape(lower: &str) -> bool {
    lower.contains("$(") || lower.contains('`') || lower.contains("<(")
}

/// 两种逃逸都算：只用来决定"不能放行"，不区分确定 / 不确定。
fn has_any_escape(lower: &str) -> bool {
    has_unknown_escape(lower) || has_execution_escape(lower)
}

/// 是否把输出写进了**真实文件**。
///
/// 不算写：
/// * 引号里的 `>`（`echo "a > b"` 只是打印文本）；
/// * `2>&1` / `>&2` 这类**文件描述符复制**；
/// * `/dev/null`、`/dev/stdout`、`/dev/stderr`、`/dev/tty`。
///
/// 算写：`>`、`>>`、`>|` 后面跟真实路径，以及 bash 的 `&>file` / `>&file`。
fn has_write_redirect(segment: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = segment.char_indices().peekable();

    while let Some((index, ch)) = chars.next() {
        if let Some(active) = quote {
            if active == '"' && ch == '\\' {
                chars.next();
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '\\' => {
                chars.next();
            }
            '>' => {
                // 吞掉 `>>` / `>|`，剩下的就是目标。
                while let Some((_, next)) = chars.peek().copied() {
                    if next == '>' || next == '|' {
                        chars.next();
                    } else {
                        break;
                    }
                }
                let rest = segment[index + ch.len_utf8()..].trim_start();

                // `2>&1` / `>&2`：`&` 后面只有数字（可带 `-`）才是 fd 复制。
                if let Some(after) = rest.strip_prefix('&') {
                    let mut digits = 0usize;
                    let mut only_fd = true;
                    for next in after.chars() {
                        if next.is_ascii_digit() {
                            digits += 1;
                        } else if next == '-' || next == '&' {
                            // `2>&-` 关闭 fd；`&>&` 这类畸形写法则按写文件处理。
                            if next == '&' {
                                only_fd = false;
                                break;
                            }
                        } else {
                            only_fd = false;
                            break;
                        }
                    }
                    if digits > 0 && only_fd {
                        continue;
                    }
                    return true;
                }

                let target: String = rest
                    .chars()
                    .take_while(|next| !next.is_whitespace() && !matches!(next, ';' | '|' | '&'))
                    .collect();
                if target.is_empty() {
                    // `cmd >` 这种收尾多半是残缺命令：不猜，按需要确认处理。
                    return true;
                }
                if matches!(
                    target.as_str(),
                    "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty"
                ) {
                    continue;
                }
                return true;
            }
            _ => {}
        }
    }
    false
}

/// 一条 shell 命令的判定结果（风险 + 看不懂的片段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellRisk {
    pub risk: ToolRisk,
    /// 无法可靠解析的片段（原文，已截断成一句）。
    ///
    /// `Some` 表示"我们没看懂这段到底会不会改服务器"：仍然要确认，但界面必须
    /// 说「无法判断」，不能描述成"已经确定要修改"。
    pub unknown: Option<String>,
}

/// 整条命令的风险：所有命令段里最危险的那一档。
///
/// 拆分不确定（引号没闭合等）时按写入处理：宁可多问一次，也不能把一条看不懂
/// 的命令当成只读自动执行 —— 但结论会带 `unknown`，界面据此说「无法判断」。
pub fn classify_shell_detail(command: &str) -> ShellRisk {
    /*
     * 命令替换 / 进程替换先归一化：能证明只读的换掉，剩下的说明里面可能有写
     * 或者解析不出来 —— 整条命令按"写 + 无法判断"处理。
     */
    let Some(normalized) = normalize_read_substitutions(command, 0) else {
        return ShellRisk {
            risk: ToolRisk::Write,
            unknown: Some(clip_fragment(command)),
        };
    };
    let Some(parts) = split_segments(&normalized) else {
        return ShellRisk {
            risk: ToolRisk::Write,
            unknown: Some(clip_fragment(command)),
        };
    };
    let mut risk = ToolRisk::Read;
    let mut unknown: Option<String> = None;
    for segment in &parts {
        let verdict = classify_segment(segment);
        risk = risk.max(verdict.risk);
        if !verdict.known && unknown.is_none() {
            // 归一化之后命令替换已经是占位符，这里的原文就是用户真正写的那段。
            unknown = Some(clip_fragment(segment));
        }
    }
    ShellRisk { risk, unknown }
}

/// [`classify_shell_detail`] 的简化版：只要风险档位。
pub fn classify_shell(command: &str) -> ToolRisk {
    classify_shell_detail(command).risk
}

/// 嵌套一层（`sh -c` / `docker exec`）时的判定：只要"这是不是已知行为"。
fn classify_shell_verdict(command: &str) -> SegmentVerdict {
    let detail = classify_shell_detail(command);
    SegmentVerdict {
        risk: detail.risk,
        known: detail.unknown.is_none(),
    }
}

/// 文本片段裁剪：确认卡上只显示一句，不把整条脚本塞进去。
fn clip_fragment(text: &str) -> String {
    const LIMIT: usize = 160;
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= LIMIT {
        return collapsed;
    }
    let head: String = collapsed.chars().take(LIMIT).collect();
    format!("{head}…")
}

/// Expand only substitutions whose entire contents can be proven read-only.
/// Unknown syntax stays subject to approval.
fn normalize_read_substitutions(command: &str, depth: usize) -> Option<String> {
    if depth > 8 {
        return None;
    }
    let chars: Vec<char> = command.chars().collect();
    let mut output = String::new();
    let mut quote = None;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && quote != Some('\'') {
            output.push(ch);
            i += 1;
            output.push(*chars.get(i)?);
            i += 1;
            continue;
        }
        if ch == '\'' && quote != Some('"') {
            quote = if quote == Some('\'') {
                None
            } else {
                Some('\'')
            };
            output.push(ch);
            i += 1;
            continue;
        }
        if ch == '"' && quote != Some('\'') {
            quote = if quote == Some('"') { None } else { Some('"') };
            output.push(ch);
            i += 1;
            continue;
        }
        /*
         * 命令替换与进程替换：`$(…)`、`<(…)`、反引号。
         *
         * 只有**整段都能证明只读**时才换成占位符；任何一处可能有写就返回 None，
         * 由上层标成「无法判断」。单引号里的不算替换。
         */
        let substitution: Option<(usize, usize, usize)> = if quote == Some('\'') {
            None
        } else if ch == '`' {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() {
                if chars[j] == '\\' {
                    j += 2;
                    continue;
                }
                if chars[j] == '`' {
                    break;
                }
                j += 1;
            }
            if j >= chars.len() {
                return None;
            }
            Some((start, j, j))
        } else if (ch == '$' || (ch == '<' && quote.is_none())) && chars.get(i + 1) == Some(&'(') {
            let start = i + 2;
            let mut j = start;
            let mut level = 1;
            let mut inner_quote = None;
            while j < chars.len() {
                let c = chars[j];
                if c == '\\' && inner_quote != Some('\'') {
                    j += 2;
                    continue;
                }
                if c == '\'' && inner_quote != Some('"') {
                    inner_quote = if inner_quote == Some('\'') {
                        None
                    } else {
                        Some('\'')
                    };
                } else if c == '"' && inner_quote != Some('\'') {
                    inner_quote = if inner_quote == Some('"') {
                        None
                    } else {
                        Some('"')
                    };
                } else if inner_quote.is_none() && c == '(' {
                    level += 1;
                } else if inner_quote.is_none() && c == ')' {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                }
                j += 1;
            }
            if level != 0 {
                return None;
            }
            Some((start, j, j))
        } else {
            None
        };
        if let Some((start, end, last)) = substitution {
            let inner: String = chars[start..end].iter().collect();
            let clean = normalize_read_substitutions(&inner, depth + 1)?;
            // xargs can launch arbitrary programs; accept only simple checksum consumers.
            for segment in split_segments(&clean)? {
                let body = strip_syntax(&segment).unwrap_or("");
                if first_word(body) == "xargs" {
                    let words = shell_words(body)?;
                    if words.len() != 2
                        || !matches!(words[1].as_str(), "sha256sum" | "sha1sum" | "md5sum")
                    {
                        return None;
                    }
                }
            }
            if classify_shell(&clean) != ToolRisk::Read {
                return None;
            }
            output.push_str("__bls_read_value");
            i = last + 1;
            continue;
        }
        output.push(ch);
        i += 1;
    }
    if quote.is_some() {
        return None;
    }
    // Plain variable assignment after a checked substitution has no command to run.
    let parts = split_segments(&output)?;
    let normalized = parts
        .into_iter()
        .map(|part| {
            let value = part.trim();
            if let Some((name, "__bls_read_value")) = value.split_once('=') {
                if !name.is_empty()
                    && name.chars().enumerate().all(|(i, c)| {
                        c == '_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit())
                    })
                {
                    return ":".to_string();
                }
            }
            part
        })
        .collect::<Vec<_>>()
        .join("; ");
    Some(normalized)
}

/// 从一条 shell 命令里提取**可确定的绝对写目标**。
///
/// 只认能落到具体路径的几种形态：重定向（`>` / `>>`）、`tee`、`sed -i` /
/// `perl -i`、`cp` / `mv` / `install` / `truncate`。变量、通配符、相对路径与
/// `/dev` `/proc` `/sys` 一律跳过 —— 解析不准宁可不记录，也不能编一个假目标。
///
/// 返回顺序即命令里出现的顺序，最多 3 个：每次目标都要多两次 SSH 回读，
/// 不能让一条 `for f in /etc/nginx/conf.d/*.conf` 把整条链路拖慢。
/// 按 `;` / `|` / `&` / 换行切段，**引号里的不切**。
///
/// `sed -i 's/listen 80;/listen 8080;/' /etc/x.conf` 里的 `;` 属于表达式，
/// 按字符直接切会把目标和命令都切碎，什么都解析不出来。
fn split_command_segments(command: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(item) = chars.next() {
        match quote {
            Some(q) => {
                current.push(item);
                if item == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else if item == q {
                    quote = None;
                }
            }
            None => {
                if item == '\'' || item == '"' {
                    quote = Some(item);
                    current.push(item);
                } else if matches!(item, ';' | '|' | '&' | '\n') {
                    out.push(std::mem::take(&mut current));
                } else {
                    current.push(item);
                }
            }
        }
    }
    out.push(current);
    out
}

/// 展开 `$F` / `${F}`：模型常写 `F=/etc/nginx/x.conf; … > "$F"`。
fn expand(raw: &str, vars: &std::collections::HashMap<String, String>) -> String {
    if !raw.contains('$') {
        return raw.to_string();
    }
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '$' {
            out.push(ch);
            continue;
        }
        let braced = chars.peek() == Some(&'{');
        if braced {
            chars.next();
        }
        let mut name = String::new();
        while let Some(next) = chars.peek().copied() {
            if next.is_ascii_alphanumeric() || next == '_' {
                name.push(next);
                chars.next();
            } else {
                break;
            }
        }
        if braced && chars.peek() == Some(&'}') {
            chars.next();
        }
        match vars.get(&name) {
            Some(value) if out.len() + value.len() <= 64 * 1024 => out.push_str(value),
            _ => {
                out.push('$');
                if braced {
                    out.push('{');
                }
                out.push_str(&name);
                if braced {
                    out.push('}');
                }
            }
        }
    }
    out
}

/// 收集 `NAME=/abs/path`：只认**绝对路径**的赋值，别的（命令替换、变量套变量）不猜。
fn collect_vars(segments: &[String]) -> std::collections::HashMap<String, String> {
    let mut vars: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for segment in segments {
        for token in segment.split_whitespace() {
            let Some((name, value)) = token.split_once('=') else {
                continue;
            };
            if name.is_empty()
                || !name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            let value = expand(value, &vars);
            let value = value.trim_matches('"').trim_matches('\'');
            if value.starts_with('/') && !value.contains(['$', '*', '?', '{', '}', '`', '~']) {
                vars.insert(name.to_string(), value.to_string());
            }
        }
    }
    vars
}
