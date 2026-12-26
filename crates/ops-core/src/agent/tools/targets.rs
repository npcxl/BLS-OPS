pub fn shell_write_targets(command: &str, base_cwd: &str) -> Vec<String> {
    /// 相对路径按**当前段之前的 `cd`** 解析成绝对路径；解析不出就跳过。
    fn absolute(raw: &str, cwd: Option<&str>) -> Option<String> {
        let raw = raw.trim().trim_matches('"').trim_matches('\'');
        if raw.is_empty() || raw.contains(['$', '*', '?', '{', '}', '`', '~']) {
            return None;
        }
        let joined = if raw.starts_with('/') {
            raw.to_string()
        } else {
            format!("{}/{}", cwd?, raw)
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in joined.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                other => parts.push(other),
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(format!("/{}", parts.join("/")))
    }

    /// 这个参数是不是备份目标（`.bak` / `.bls-bak` / `~` 结尾）。
    fn is_backup(raw: &str) -> bool {
        let raw = raw.trim_matches('"').trim_matches('\'');
        let base = raw.rsplit('/').next().unwrap_or(raw);
        base.contains(".bak") || base.contains(".bls-bak") || base.ends_with('~')
    }

    fn push_target(
        out: &mut Vec<String>,
        raw: &str,
        cwd: Option<&str>,
        base: &str,
        vars: &std::collections::HashMap<String, String>,
    ) {
        let raw = expand(raw, vars);
        let Some(path) = absolute(&raw, cwd.or(Some(base))) else {
            return;
        };
        if path.starts_with("/dev/") || path.starts_with("/proc/") || path.starts_with("/sys/") {
            return;
        }
        // `cp -a x x.bak-*` / `x.bls-bak-1` / `sed -i ... x~` 是备份副本，不是用户要看的改动。
        let base = path.rsplit('/').next().unwrap_or(&path);
        if base.contains(".bak") || base.contains(".bls-bak") || base.ends_with('~') {
            return;
        }
        if out.iter().any(|item| item == &path) || out.len() >= MAX_SHELL_TARGETS {
            return;
        }
        out.push(path);
    }

    let mut out: Vec<String> = Vec::new();
    let base = base_cwd.trim_end_matches('/');
    let segments = split_command_segments(command);
    // `F=/etc/nginx/x.conf; sed -i … "$F"`：先收变量，后面按值解析目标。
    let vars = collect_vars(&segments);
    /*
     * 裸相对路径按任务 cwd 解析：命令本身就在这个目录里执行（`wrap_with_cwd`
     * 先 `cd`），不解析会让备份和变更面板漏掉最常见的 `sed -i … config`。
     * 显式 `cd` 过的目录优先用于该段之后的相对路径。
     */
    let mut cwd: Option<String> = None;

    for segment in segments {
        let words: Vec<&str> = segment.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let first = words[0].trim_matches(|c| c == '\'' || c == '"');
        /*
         * `cd /opt/app && sed -i ... index.html`：后面的相对路径都属于
         * `/opt/app`。不跟踪这个 `cd`，真实写目标会被当成相对路径丢掉，
         * 面板就只能显示"未采集差异"。
         */
        if first == "cd" {
            if let Some(dir) = words.get(1) {
                let dir = dir.trim_matches(|c| c == '\'' || c == '"');
                cwd = if dir.starts_with('/') {
                    absolute(dir, None)
                } else if base.starts_with('/') {
                    // `cd app` 相对任务 cwd 解析；`cd /opt/app` 走上一分支。
                    absolute(dir, Some(base))
                } else {
                    None
                };
            }
            continue;
        }
        // 重定向：`> /path`、`>>/path`、`2> /path`；`2>&1` 的 `&1` 不是路径。
        for (index, word) in words.iter().enumerate() {
            let trimmed = word.trim_start_matches(|c: char| c.is_ascii_digit());
            if let Some(rest) = trimmed
                .strip_prefix(">>")
                .or_else(|| trimmed.strip_prefix('>'))
            {
                if !rest.is_empty() {
                    push_target(&mut out, rest, cwd.as_deref(), base, &vars);
                } else if let Some(next) = words.get(index + 1) {
                    push_target(&mut out, next, cwd.as_deref(), base, &vars);
                }
            }
        }
        match first {
            "tee" => {
                for word in words.iter().skip(1) {
                    if !word.starts_with('-') {
                        push_target(&mut out, word, cwd.as_deref(), base, &vars);
                    }
                }
            }
            "sed" | "perl" if words.iter().any(|word| word.starts_with("-i")) => {
                if let Some(last) = words.last() {
                    push_target(&mut out, last, cwd.as_deref(), base, &vars);
                }
            }
            /*
             * `cp -a site.conf site.conf.bak-1 && ./patch.sh`：备份目标不是改动，
             * 真正的目标是 **cp 的源文件**。只看最后一个参数会把唯一线索丢掉，
             * 面板又变成"未采集"。
             */
            "cp" if words.len() >= 3 => {
                let args: Vec<&str> = words
                    .iter()
                    .skip(1)
                    .filter(|word| !word.starts_with('-'))
                    .copied()
                    .collect();
                if args.len() >= 2 {
                    let dest = args[args.len() - 1];
                    if is_backup(dest) {
                        for src in &args[..args.len() - 1] {
                            push_target(&mut out, src, cwd.as_deref(), base, &vars);
                        }
                    } else {
                        push_target(&mut out, dest, cwd.as_deref(), base, &vars);
                    }
                } else if let Some(last) = words.last() {
                    push_target(&mut out, last, cwd.as_deref(), base, &vars);
                }
            }
            /*
             * `mv a b` 同时改两端：源文件在移动后就不在原处了，必须也备份源，
             * 否则"删除前备份"对移动失效。
             */
            "mv" => {
                for word in words.iter().skip(1) {
                    if *word == "--" || word.starts_with('-') {
                        continue;
                    }
                    push_target(&mut out, word, cwd.as_deref(), base, &vars);
                }
            }
            "cp" | "install" | "truncate" | "rsync" | "scp" => {
                if let Some(last) = words.last() {
                    push_target(&mut out, last, cwd.as_deref(), base, &vars);
                }
            }
            /*
             * `mkdir -p a b c`：**空目录也要在变更里出现**（"新增目录"）。
             * 只看非选项参数；`-m 755` 里的值不当目标。
             */
            "mkdir" => {
                for word in words.iter().skip(1) {
                    if !word.starts_with('-') {
                        push_target(&mut out, word, cwd.as_deref(), base, &vars);
                    }
                }
            }
            /*
             * 删除也要能被看见：变更面板要显示"删了哪个文件"，备份策略也要
             * 知道删除目标才能先 cp 再 rm。
             */
            "rm" | "rmdir" | "shred" => {
                for word in words.iter().skip(1) {
                    if *word == "--" || word.starts_with('-') {
                        continue;
                    }
                    push_target(&mut out, word, cwd.as_deref(), base, &vars);
                }
            }
            _ => {}
        }
    }
    out
}

/// 这条命令**有没有可能改文件**（决定要不要进「文件变更」）。
///
/// 与风险定级分开：`echo "$(stat …)"` 因为有命令替换而要确认，但它什么都没写，
/// 不该在变更面板里留一条"未采集"。反过来，`rm` / `sed -i` / `cp` 这类哪怕
/// 目标解析不出来，也要留一条占位。
pub fn shell_may_write(command: &str) -> bool {
    let Some(parts) = split_segments(command) else {
        // 引号都没闭合：看不懂，按会写处理。
        return true;
    };
    const WRITE_VERBS: &[&str] = &[
        "cp", "mv", "rm", "tee", "install", "truncate", "dd", "rsync", "scp", "ln", "touch",
        "mkdir", "rmdir", "chmod", "chown", "unzip", "tar",
    ];
    const WRITE_NEEDLES: &[&str] = &["sed -i", "sed --in-place", "perl -i", "docker cp"];
    parts.iter().any(|segment| {
        if has_write_redirect(segment) {
            return true;
        }
        if WRITE_VERBS.contains(&first_word(segment)) {
            return true;
        }
        WRITE_NEEDLES.iter().any(|needle| segment.contains(needle))
    })
}

/// 一句话操作摘要（确认卡第一行）。
///
/// 只从**实际要执行的操作**推出来：写哪个文件、重载哪个服务、删什么。推不出
/// 具体对象时退回命令本身的动词，不编「更新系统」这种看不出目标的空话。
pub fn describe_operation(command: &str, risk: ToolRisk, path: Option<&str>) -> Option<String> {
    describe_operation_lang(command, risk, path, Lang::Zh)
}

pub fn describe_operation_lang(
    command: &str,
    risk: ToolRisk,
    path: Option<&str>,
    lang: Lang,
) -> Option<String> {
    if risk == ToolRisk::Read {
        return None;
    }
    let lower = command.to_ascii_lowercase();

    // 写文件：按文件用途说人话（Nginx / 日志轮转 / Compose / 定时任务）。
    if let Some(path) = path {
        let file = path.rsplit('/').next().unwrap_or(path);
        let file_lower = file.to_ascii_lowercase();
        if lower.contains("nginx") || path.contains("/nginx/") || file_lower.contains("nginx") {
            return Some(tr(
                lang,
                format!("更新 Nginx 配置 {file}"),
                format!("Update Nginx config {file}"),
            ));
        }
        if file_lower.contains("logrotate") {
            return Some(tr(
                lang,
                format!("更新日志轮转配置 {file}"),
                format!("Update logrotate config {file}"),
            ));
        }
        if file_lower.contains("compose") {
            return Some(tr(
                lang,
                format!("更新 Compose 配置 {file}"),
                format!("Update Compose config {file}"),
            ));
        }
        if file_lower.contains("cron") {
            return Some(tr(
                lang,
                format!("更新定时任务 {file}"),
                format!("Update cron job {file}"),
            ));
        }
        return Some(tr(
            lang,
            format!("更新文件 {file}"),
            format!("Update file {file}"),
        ));
    }

    // 命令：先认出"动了谁"，再给动词。
    if lower.contains("nginx -s reload")
        || (lower.contains("systemctl") && lower.contains("nginx") && lower.contains("reload"))
    {
        return Some(tr(lang, "重载 Nginx", "Reload Nginx"));
    }
    if lower.contains("docker compose") || lower.contains("docker-compose") {
        let (zh, en) = if lower.contains(" down") {
            ("停止 Compose 项目", "Stop Compose project")
        } else if lower.contains("restart") {
            ("重启 Compose 项目", "Restart Compose project")
        } else {
            ("更新 Compose 项目", "Update Compose project")
        };
        return Some(tr(lang, zh, en));
    }
    if let Some((verb, service)) = service_change(&lower, lang) {
        return Some(format!("{verb} {service}"));
    }
    if lower.contains("rm ") || lower.contains("rm -") {
        return Some(tr(lang, "删除文件", "Delete files"));
    }
    if lower.contains("chmod") || lower.contains("chown") {
        return Some(tr(lang, "修改文件权限", "Change file permissions"));
    }
    /*
     * 归档命令按**真实动作**命名，不能一律叫「解压归档」：
     * `unzip -l` 是看清单、`-t` 是校验、`-p` 是读内容；只有真正落盘的才叫解压。
     * 发布后的复合检查（curl 站点 + `unzip -p` 读线上文件）按主要目的显示
     * 「验证发布结果」。
     */
    /*
     * 归档命令按**真实动作**命名。
     *
     * 只有真正的命令段（段首词）是 unzip / tar / zipinfo 才进这一支：
     * 文件名、备注、grep 的匹配串里出现 "unzip" 不代表这条命令在动归档。
     */
    let archive_tool = split_command_segments(command).iter().any(|segment| {
        let mut words = segment.split_whitespace();
        let Some(first) = words.next().map(base_command) else {
            return false;
        };
        matches!(first, "unzip" | "tar" | "zipinfo")
    });
    if archive_tool {
        let network_check = lower.contains("curl ") || lower.contains("wget ");
        // 复合命令解析不了（多段 / 管道），先按"线上验证"这个主要目的命名。
        if network_check && lower.contains("unzip -p") {
            return Some(tr(lang, "验证发布结果", "Verify the published result"));
        }
        if let Some(op) = parse_archive_operation(command, "/") {
            // 有写重定向时不能叫"读取归档内容"：它确实往磁盘写了文件。
            if has_write_redirect(command) {
                return Some(tr(
                    lang,
                    "读取归档内容并写入文件",
                    "Read from archive and write a file",
                ));
            }
            return Some(op.summary_lang(lang));
        }
        if has_write_redirect(command) {
            return Some(tr(
                lang,
                "读取归档内容并写入文件",
                "Read from archive and write a file",
            ));
        }
        let segments = split_command_segments(command);
        let mut label: Option<(&'static str, &'static str)> = None;
        for segment in &segments {
            let segment = segment.trim_start();
            let segment = segment.strip_prefix("if ").unwrap_or(segment);
            let mut words = segment.split_whitespace();
            let Some(tool) = words.next().map(base_command) else {
                continue;
            };
            let options = words.take_while(|word| word.starts_with('-'));
            let flags = options.collect::<Vec<_>>().join("");
            match tool {
                "zipinfo" => {
                    label.get_or_insert(("查看归档清单", "List archive contents"));
                }
                "unzip" if flags.contains('l') || flags.contains('Z') => {
                    label.get_or_insert(("查看归档清单", "List archive contents"));
                }
                "unzip" if flags.contains('t') => {
                    label = Some(("校验归档", "Validate archive"));
                }
                "unzip" if flags.contains('p') => {
                    label = Some(("读取归档内容", "Read archive contents"));
                }
                "tar" if flags.contains('t') || flags.contains("--list") => {
                    label.get_or_insert(("查看归档清单", "List archive contents"));
                }
                "unzip" if !flags.contains('c') && !flags.contains('z') => {
                    return Some(tr(lang, "解压归档", "Extract archive"));
                }
                "tar" if flags.contains('x') => {
                    return Some(tr(lang, "解压归档", "Extract archive"));
                }
                _ => {}
            }
        }
        let (zh, en) = label.unwrap_or(("处理归档", "Inspect archive operation"));
        return Some(tr(lang, zh, en));
    }
    if lower.contains("mkdir") {
        return Some(tr(lang, "创建目录", "Create directory"));
    }
    if lower.contains("cp ") || lower.contains("mv ") {
        return Some(tr(lang, "复制或移动文件", "Copy or move files"));
    }

    let first = first_word(command);
    if first.is_empty() {
        return None;
    }
    Some(tr(lang, format!("执行 {first}"), format!("Run {first}")))
}

/// 归档命令的失败特征（缺包 / 坏包）。
///
/// 管道把退出码吞掉、或 shell 不支持 `pipefail` 时，只有 stderr 还留着真相：
/// `unzip` 打不开包时退出码未必可靠，但一定会说"找不到 / 不是 zip / 结构坏了"。
pub fn archive_error_hint(command: &str, stderr: &str) -> Option<&'static str> {
    archive_error_hint_lang(command, stderr, Lang::Zh)
}

pub fn archive_error_hint_lang(command: &str, stderr: &str, lang: Lang) -> Option<&'static str> {
    let lower = command.to_ascii_lowercase();
    if !lower.contains("unzip") && !lower.contains("tar ") && !lower.trim_start().starts_with("tar")
    {
        return None;
    }
    let error = stderr.to_ascii_lowercase();
    for (needle, zh, en) in [
        (
            "cannot find or open",
            "归档文件不存在或无法打开",
            "archive not found or cannot be opened",
        ),
        (
            "end-of-central-directory",
            "ZIP 结构损坏（找不到中央目录）",
            "corrupt ZIP structure (central directory not found)",
        ),
        (
            "not a zipfile",
            "不是有效的 ZIP 文件",
            "not a valid ZIP file",
        ),
        (
            "bad zipfile",
            "ZIP 文件损坏（bad zipfile）",
            "corrupt ZIP file (bad zipfile)",
        ),
        (
            "unexpected end of file",
            "归档内容被截断",
            "archive content is truncated",
        ),
        (
            "cannot open",
            "归档文件无法打开",
            "archive cannot be opened",
        ),
    ] {
        if error.contains(needle) {
            return Some(match lang {
                Lang::Zh => zh,
                Lang::En => en,
            });
        }
    }
    None
}

/// 只读读取归档内容却**什么都没读到**：不能算成功。
///
/// `unzip -p` 在某些路径下会以 0 退出（例如管道把上游失败吞掉、或镜像里是
/// 空文件）；一句"成功"会让计划步骤凭假证据完成。这里只在**没有管道**时
/// 判定（有管道时输出经过 grep / head 过滤，空输出是正常的）。
pub fn archive_read_is_empty(command: &str, stdout: &str) -> bool {
    if command.contains('|') || !stdout.trim().is_empty() {
        return false;
    }
    matches!(
        parse_archive_operation(command, "/").map(|op| op.kind),
        Some(ArchiveKind::Read)
    )
}

/// `systemctl restart nginx` → `("重启", "nginx")`。
fn service_change(lower: &str, lang: Lang) -> Option<(String, String)> {
    if !lower.contains("systemctl") && !lower.contains("service ") {
        return None;
    }
    for (needle, zh, en) in [
        ("restart", "重启服务", "Restart service"),
        ("reload", "重载服务", "Reload service"),
        ("start", "启动服务", "Start service"),
        ("stop", "停止服务", "Stop service"),
        ("enable", "设置开机启动", "Enable service at boot"),
        ("disable", "取消开机启动", "Disable service at boot"),
    ] {
        let mut words = lower.split_whitespace();
        while let Some(word) = words.next() {
            if word == needle {
                if let Some(service) = words.next() {
                    return Some((
                        tr(lang, zh, en),
                        service.trim_end_matches(".service").to_string(),
                    ));
                }
            }
        }
    }
    None
}

/// 命令是否**真的会写** `/etc` 下的文件。
///
/// 只看"出现了 `/etc/`"会把 `grep -r foo /etc/nginx` 说成"修改系统配置" ——
/// 影响说明必须对得上实际后果，否则用户只能一条条点开自己看。
fn writes_etc(command: &str) -> bool {
    let Some(segments) = split_segments(command) else {
        // 拆不开（引号没闭合）：命令本身已经要确认，但**不能因为出现 `/etc/`
        // 就说"修改系统配置"** —— `docker exec nginx sh -c 'grep … /etc/nginx'`
        // 这类只读查询会因此背上一句与事实相反的说明。只认明确的写特征。
        let lower = command.to_ascii_lowercase();
        return [
            "sed -i",
            "sed --in-place",
            "perl -i",
            "tee /etc/",
            "tee -a /etc/",
            " > /etc/",
            " >> /etc/",
            ">/etc/",
            ">>/etc/",
        ]
        .iter()
        .any(|needle| lower.contains(needle));
    };
    segments.iter().any(|segment| {
        let lower = segment.to_ascii_lowercase();
        if !lower.contains("/etc/") {
            return false;
        }
        // 纯读的那一段（grep / cat / head…）不算。
        if classify_segment(segment).risk == ToolRisk::Read {
            return false;
        }
        let first = first_word(segment);
        // 这些动词后面出现的路径就是"被写的那个"。
        const ANY_PATH: &[&str] = &[
            "rm", "tee", "touch", "mkdir", "rmdir", "chmod", "chown", "chgrp", "truncate",
            "setfacl", "chattr", "patch",
        ];
        if ANY_PATH.contains(&first) {
            return true;
        }
        // `cp 源 目标` / `mv 源 目标`：只有最后那个参数会被写。
        const LAST_PATH: &[&str] = &["cp", "mv", "ln", "install", "rsync", "dd"];
        if LAST_PATH.contains(&first) {
            return segment
                .split_whitespace()
                .last()
                .map(|last| last.contains("/etc/"))
                .unwrap_or(false);
        }
        // `sed -i` / `perl -i`：就地改文件。
        if lower.contains("sed -i") || lower.contains("sed --in-place") {
            return true;
        }
        // 重定向目标落在 /etc（同段里出现 `> /etc/…` 或 `>>/etc/…`）。
        [
            " > /etc/",
            " >> /etc/",
            ">/etc/",
            ">>/etc/",
            "> \"/etc/",
            ">'/etc/",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
    })
}

/// 危险操作的影响说明（确认框里展示，必须具体）。
///
/// **不复制命令**：命令在详情的"命令"一栏，影响这一行只说后果。认不出后果时
/// 直接说未知 —— 把命令截一段贴上来会被当成"已经解释过了"。
pub fn describe_impact(command: &str, risk: ToolRisk) -> Option<String> {
    describe_impact_lang(command, risk, Lang::Zh)
}

pub fn describe_impact_lang(command: &str, risk: ToolRisk, lang: Lang) -> Option<String> {
    if risk == ToolRisk::Read {
        return None;
    }
    let lower = command.to_ascii_lowercase();
    let reasons: Vec<String> = [
        (
            lower.contains("sudo"),
            "以 root 权限执行",
            "Runs with root privileges",
        ),
        (
            lower.contains("rm -rf /") || lower.contains("rm -fr /"),
            "删除根目录下的内容，系统可能无法启动",
            "Deletes content under the filesystem root; the system may no longer boot",
        ),
        (
            lower.contains("mkfs") || lower.contains("mkswap"),
            "格式化文件系统，数据不可恢复",
            "Formats a filesystem; data cannot be recovered",
        ),
        (
            lower.contains("iptables")
                || lower.contains("ip6tables")
                || lower.contains("nft")
                || lower.contains("ufw"),
            "修改防火墙规则，可能切断当前连接",
            "Changes firewall rules and may cut the current connection",
        ),
        (
            writes_etc(command),
            "修改系统配置（/etc 下的文件）",
            "Changes system configuration under /etc",
        ),
        (
            lower.contains("reboot") || lower.contains("shutdown") || lower.contains("poweroff"),
            "重启或关闭服务器",
            "Reboots or powers off the server",
        ),
        (
            lower.contains("> /dev/sd") || lower.contains("dd "),
            "直接写块设备，数据不可恢复",
            "Writes directly to a block device; data cannot be recovered",
        ),
        (
            lower.contains("docker compose down"),
            "停止并删除 compose 项目的容器",
            "Stops and removes the Compose project's containers",
        ),
        (
            lower.contains("systemctl stop"),
            "停止系统服务",
            "Stops a system service",
        ),
        (
            lower.contains("passwd") || lower.contains("userdel"),
            "修改系统账号",
            "Changes a system account",
        ),
    ]
    .into_iter()
    .filter(|(hit, _, _)| *hit)
    .map(|(_, zh, en)| tr(lang, zh, en))
    .collect();

    if !reasons.is_empty() {
        return Some(reasons.join(clause_sep(lang)));
    }
    if lower.contains("nginx -s reload") || lower.contains("reload nginx") {
        return Some(tr(
            lang,
            "重载 Nginx 配置：不中断现有连接，新请求会短暂排队",
            "Reloads the Nginx configuration without dropping connections; new requests may queue briefly",
        ));
    }
    if lower.contains("rm ") || lower.contains("rm -") {
        return Some(tr(
            lang,
            "删除服务器上的文件，删掉后不会进回收站",
            "Deletes files on the server; they do not go to a recycle bin",
        ));
    }
    if lower.contains("chmod") || lower.contains("chown") {
        return Some(tr(
            lang,
            "修改文件权限或属主，可能影响服务读取",
            "Changes file permissions or ownership, which may affect service access",
        ));
    }
    if lower.contains("cp ") || lower.contains("mv ") {
        return Some(tr(
            lang,
            "覆盖或移动服务器上的文件",
            "Overwrites or moves files on the server",
        ));
    }
    if lower.contains("mkdir") {
        return Some(tr(
            lang,
            "在服务器上创建目录",
            "Creates a directory on the server",
        ));
    }
    if lower.contains("tar ") || lower.contains("unzip") {
        return Some(tr(
            lang,
            "解压归档，同名文件会被覆盖",
            "Extracts an archive; files with the same name are overwritten",
        ));
    }
    if lower.contains("systemctl") || lower.contains("service ") {
        return Some(tr(
            lang,
            "改变系统服务的运行状态，可能短暂中断访问",
            "Changes a system service's state; access may be briefly interrupted",
        ));
    }
    if lower.contains("docker") {
        return Some(tr(
            lang,
            "改变容器或 Compose 项目的运行状态",
            "Changes the state of containers or the Compose project",
        ));
    }
    Some(tr(
        lang,
        "影响未知：无法判断这条命令会改什么，请展开详情核对后再确认",
        "Unknown impact: this command's effect cannot be determined; review the details before confirming",
    ))
}
