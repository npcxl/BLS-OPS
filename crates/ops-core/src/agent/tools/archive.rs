/* 归档操作：结构化身份
 * 审批去重不能靠"去掉参数再小写"的文本：Linux 路径区分大小写，`unzip` 的
 * `-o` / `-n` 是不同覆盖策略，`cd a && unzip x` 与绝对路径是同一件事。
 * 这里只解析**能确定含义**的简单命令；变量、通配符、复合命令一律返回 None，
 * 由调用方退回"不猜等价"的保守路径。
 * ------------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveOverwrite {
    /// 没写 `-o` / `-n`：unzip 遇到同名文件会询问，非交互环境可能失败。
    Interactive,
    /// `unzip -o` / tar 默认：覆盖同名文件。
    Always,
    /// `unzip -n` / tar -k：不覆盖。
    Never,
}

impl ArchiveOverwrite {
    fn as_str(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::Always => "always",
            Self::Never => "never",
        }
    }

    pub fn label(self) -> &'static str {
        self.label_lang(Lang::Zh)
    }

    pub fn label_lang(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::Interactive, Lang::Zh) => "未指定（遇到同名文件会询问）",
            (Self::Always, Lang::Zh) => "覆盖同名文件",
            (Self::Never, Lang::Zh) => "不覆盖已有文件",
            (Self::Interactive, Lang::En) => "not specified (asks on name collisions)",
            (Self::Always, Lang::En) => "overwrites files with the same name",
            (Self::Never, Lang::En) => "keeps existing files",
        }
    }
}

/// 归档命令到底在做什么：看清单 / 校验 / 读内容 / 解压。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    /// `unzip -l` / `tar -t`：列清单。
    List,
    /// `unzip -t`：校验完整性。
    Verify,
    /// `unzip -p` / `tar -xO`：只把某个文件的内容打到 stdout。
    Read,
    /// 真正落盘。
    Extract,
}

impl ArchiveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Verify => "verify",
            Self::Read => "read",
            Self::Extract => "extract",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveOperation {
    /// 规范化后的归档绝对路径（词法规范化，不访问服务器）。
    pub archive: String,
    /// 解压目标；查看归档时为 None。
    pub target: Option<String>,
    pub overwrite: ArchiveOverwrite,
    /// `unzip -l/-t/-p`、`tar -t`：只读。
    pub listing: bool,
    /// 进一步区分"看清单 / 校验 / 读内容 / 解压"。
    pub kind: ArchiveKind,
}

impl ArchiveOperation {
    pub fn summary(&self) -> String {
        self.summary_lang(Lang::Zh)
    }

    pub fn summary_lang(&self, lang: Lang) -> String {
        match self.kind {
            ArchiveKind::List => tr(
                lang,
                format!("查看归档清单 {}", self.archive),
                format!("List archive {}", self.archive),
            ),
            ArchiveKind::Verify => tr(
                lang,
                format!("校验归档 {}", self.archive),
                format!("Verify archive {}", self.archive),
            ),
            ArchiveKind::Read => tr(
                lang,
                format!("读取归档内容 {}", self.archive),
                format!("Read archive contents {}", self.archive),
            ),
            ArchiveKind::Extract => match &self.target {
                Some(target) => tr(
                    lang,
                    format!("将 {} 解压到 {}", self.archive, target),
                    format!("Extract {} to {}", self.archive, target),
                ),
                None => tr(
                    lang,
                    format!("将 {} 解压到当前目录", self.archive),
                    format!("Extract {} into the current directory", self.archive),
                ),
            },
        }
    }

    pub fn impact(&self) -> String {
        self.impact_lang(Lang::Zh)
    }

    pub fn impact_lang(&self, lang: Lang) -> String {
        if self.listing {
            return tr(
                lang,
                "只读取归档目录，不会写入服务器",
                "Reads the archive listing only; nothing is written to the server",
            );
        }
        let overwrite = match self.overwrite {
            ArchiveOverwrite::Always => tr(
                lang,
                "会覆盖目标目录中的同名文件",
                "Overwrites files with the same name in the target directory",
            ),
            ArchiveOverwrite::Never => tr(
                lang,
                "不会覆盖已有文件",
                "Existing files are not overwritten",
            ),
            ArchiveOverwrite::Interactive => tr(
                lang,
                "未指定 -o / -n：遇到同名文件时 unzip 会等待输入，非交互环境可能失败",
                "No -o / -n given: unzip waits for input on name collisions, which can fail without a terminal",
            ),
        };
        match &self.target {
            Some(target) => tr(
                lang,
                format!("{overwrite}；写入范围：{target}"),
                format!("{overwrite}; write scope: {target}"),
            ),
            None => overwrite,
        }
    }

    /// 审批身份：路径保持大小写，覆盖策略单独参与比较。
    pub fn signature(&self) -> String {
        if self.listing {
            return format!("archive-list\u{1}{}", self.archive);
        }
        format!(
            "archive-extract\u{1}{}\u{1}{}\u{1}{}",
            self.archive,
            self.target.as_deref().unwrap_or(""),
            self.overwrite.as_str()
        )
    }
}

/// 只接受可确定含义的 shell 词：变量、命令替换、通配符一律拒绝。
fn shell_words(text: &str) -> Option<Vec<String>> {
    parse_words(text, false)
}

// Only for inspecting a potential hazard. Literal tokens containing shell
// expansions must never establish a read-only classification or task identity.
fn parse_words(text: &str, allow_patterns: bool) -> Option<Vec<String>> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if let Some(active) = quote {
            if active == '"' && ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '\\' => escaped = true,
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            '$' | '`' | '*' | '?' | '[' | ']' | '~' | '<' | '>' | ';' | '|' | '&'
                if !allow_patterns =>
            {
                return None;
            }
            _ => current.push(ch),
        }
    }
    if quote.is_some() || escaped {
        return None;
    }
    if !current.is_empty() {
        words.push(current);
    }
    Some(words)
}

fn normalize_abs(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

fn resolve_archive_path(value: &str, cwd: &str) -> Option<String> {
    // `~` / 变量 / 命令替换：归档到底指哪个文件无法确定，不猜。
    if value.is_empty() || value.starts_with('~') {
        return None;
    }
    let joined = if value.starts_with('/') {
        value.to_string()
    } else {
        format!("{}/{}", cwd.trim_end_matches('/'), value)
    };
    normalize_abs(&joined)
}

fn base_command(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// `LC_ALL=C` / `FOO=bar` 这类局部环境变量：只影响这条命令，不改变它在做什么。
fn is_env_assignment(word: &str) -> bool {
    let Some((name, value)) = word.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && !value.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// 管道 / 条件连接里，能与归档只读命令安全组合的段。
///
/// 只认**确定只读**的过滤器与校验命令：能改写文件（`tee` / 重定向 / `sort -o`）
/// 或能执行其他命令（`awk` / `sed` 的 `e`、`xargs`）的一律不放进来。
fn is_safe_read_segment(words: &[String]) -> bool {
    let Some(first) = words.first() else {
        return true;
    };
    let tool = base_command(first);
    let safe = matches!(
        tool,
        "head"
            | "tail"
            | "grep"
            | "egrep"
            | "fgrep"
            | "wc"
            | "sort"
            | "uniq"
            | "cut"
            | "tr"
            | "cat"
            | "nl"
            | "column"
            | "sha1sum"
            | "sha256sum"
            | "md5sum"
            | "stat"
            | "file"
            | "jq"
            | "xxd"
            | "od"
            | "base64"
            | "iconv"
            | "printenv"
            | "echo"
            | "printf"
            | "true"
            | "false"
            | ":"
    );
    if !safe {
        return false;
    }
    // `sort -o out` 是写文件；`grep -o` 只是"只输出匹配部分"，不能一概拒绝。
    if tool == "sort"
        && words
            .iter()
            .any(|word| word == "-o" || word == "--output" || word.starts_with("--output="))
    {
        return false;
    }
    true
}

/// 解析 `unzip` / `tar` / `zipinfo` 的简单归档操作；无法确定时返回 None。
///
/// 支持 `cd /dir && unzip …`、局部环境变量前缀，以及"归档只读命令 + 只读过滤器"
/// 的常见管道 / 条件连接（`unzip -l x.zip | head`）。变量、通配符、写重定向、
/// 多个归档、认不出作用的额外段一律返回 None —— 由调用方按未知命令保守处理。
pub fn parse_archive_operation(command: &str, cwd: &str) -> Option<ArchiveOperation> {
    let segments = split_segments(command)?;
    if segments.is_empty() {
        return None;
    }
    let mut base_cwd = cwd.to_string();
    let mut archive_words: Option<Vec<String>> = None;
    for segment in &segments {
        let words = shell_words(segment)?;
        let mut start = 0usize;
        while start < words.len() && is_env_assignment(&words[start]) {
            start += 1;
        }
        // 整段只是变量赋值：给后面的命令准备环境，不改变服务器。
        if start >= words.len() {
            continue;
        }
        let tool = base_command(&words[start]);
        if tool == "cd" {
            // 只允许在归档命令之前切一次目录（`cd x && unzip …`）。
            if archive_words.is_some() {
                return None;
            }
            let path = match &words[start + 1..] {
                [path] => path,
                [flag, path] if flag == "--" => path,
                _ => return None,
            };
            base_cwd = resolve_archive_path(path, &base_cwd)?;
            continue;
        }
        if tool == "unzip" || tool == "tar" || tool == "zipinfo" {
            // 同一条命令里出现两个归档操作：不能当成"同一件事"去重。
            if archive_words.is_some() {
                return None;
            }
            archive_words = Some(words[start..].to_vec());
            continue;
        }
        if !is_safe_read_segment(&words[start..]) {
            return None;
        }
    }
    let words = archive_words?;
    /*
     * 引号里的 `$ARCHIVE` / 反引号不会被 `shell_words` 拦下：归档到底指哪个
     * 文件并不确定，不能当成"同一件事"去重，也不能假设它是只读清单。
     */
    if words
        .iter()
        .any(|word| word.contains('$') || word.contains('`'))
    {
        return None;
    }
    let tool = base_command(&words[0]);
    /*
     * **只解析归档工具**。
     *
     * 少了这道门，`docker ps` 会被当成"archive = /srv/app/ps"的归档操作：
     * 第二个词只要不是选项就会被当路径，于是只读查询的摘要会显示成
     * 「解压归档」、影响里还带上覆盖策略。归档判定必须有明确的工具名。
     */
    if tool != "unzip" && tool != "tar" && tool != "zipinfo" {
        return None;
    }
    let mut archive: Option<String> = None;
    let mut target: Option<String> = None;
    let mut overwrite = ArchiveOverwrite::Interactive;
    let mut listing = false;
    let mut kind = ArchiveKind::Extract;
    // `unzip -Z` 等价于 zipinfo：后面的选项按 zipinfo 解释，全部只读。
    let mut zipinfo_mode = tool == "zipinfo";

    let mut index = 1usize;
    while index < words.len() {
        let word = &words[index];
        if word == "--" {
            index += 1;
            continue;
        }
        if word.starts_with('-') && word.len() > 1 {
            if zipinfo_mode {
                if word == "-x" {
                    // `-x <模式>`：排除成员，仍是只读；模式本身不参与签名。
                    index += 2;
                    continue;
                }
                for flag in word.trim_start_matches('-').chars() {
                    match flag {
                        'Z' | '1' | '2' | 'h' | 'l' | 'v' | 'z' | 'T' | 't' | 'm' | 's' | 'M' => {}
                        _ => return None,
                    }
                }
                listing = true;
                if kind == ArchiveKind::Extract {
                    kind = ArchiveKind::List;
                }
                index += 1;
                continue;
            }
            if tool == "unzip" {
                let flags = word.trim_start_matches('-');
                if flags.contains('Z') {
                    // `unzip -Z…`：zipinfo 模式，剩余字符必须都是只读选项。
                    for flag in flags.chars() {
                        match flag {
                            'Z' | '1' | '2' | 'h' | 'l' | 'v' | 'z' | 'T' | 't' | 'm' | 's'
                            | 'M' => {}
                            _ => return None,
                        }
                    }
                    zipinfo_mode = true;
                    listing = true;
                    if kind == ArchiveKind::Extract {
                        kind = ArchiveKind::List;
                    }
                    index += 1;
                    continue;
                }
                if flags == "d" {
                    index += 1;
                    target = Some(words.get(index)?.clone());
                    index += 1;
                    continue;
                }
                for flag in flags.chars() {
                    match flag {
                        'l' => {
                            listing = true;
                            if kind == ArchiveKind::Extract {
                                kind = ArchiveKind::List;
                            }
                        }
                        't' => {
                            listing = true;
                            if kind == ArchiveKind::Extract {
                                kind = ArchiveKind::Verify;
                            }
                        }
                        'p' => {
                            listing = true;
                            kind = ArchiveKind::Read;
                        }
                        'o' => overwrite = ArchiveOverwrite::Always,
                        'n' => overwrite = ArchiveOverwrite::Never,
                        // 静默 / 保留目录 / 编码等不改变"删改什么"。
                        'q' | 'j' | 'a' | 'C' | 'L' | 'X' | 'K' | 'U' => {}
                        _ => return None,
                    }
                }
                index += 1;
                continue;
            }
            if tool == "tar" {
                let flags = word.trim_start_matches('-');
                if flags == "C" || word == "--directory" {
                    index += 1;
                    target = Some(words.get(index)?.clone());
                    index += 1;
                    continue;
                }
                if word == "--list" {
                    listing = true;
                    if kind == ArchiveKind::Extract {
                        kind = ArchiveKind::List;
                    }
                    index += 1;
                    continue;
                }
                if word == "--extract" || word == "--get" {
                    index += 1;
                    continue;
                }
                if word == "--keep-old-files" {
                    overwrite = ArchiveOverwrite::Never;
                    index += 1;
                    continue;
                }
                if word == "--overwrite" {
                    overwrite = ArchiveOverwrite::Always;
                    index += 1;
                    continue;
                }
                let mut saw_file = false;
                let mut extract = false;
                let mut to_stdout = false;
                for flag in flags.chars() {
                    match flag {
                        't' => {
                            listing = true;
                            if kind == ArchiveKind::Extract {
                                kind = ArchiveKind::List;
                            }
                        }
                        'x' => extract = true,
                        // `tar -xOf` / `-xO`：解出来打到 stdout，不落盘。
                        'O' => to_stdout = true,
                        'f' => saw_file = true,
                        'z' | 'j' | 'J' | 'v' | 'p' | 'P' | 'o' => {}
                        'k' => overwrite = ArchiveOverwrite::Never,
                        _ => return None,
                    }
                }
                if extract && to_stdout {
                    listing = true;
                    kind = ArchiveKind::Read;
                }
                index += 1;
                if saw_file {
                    archive = Some(words.get(index)?.clone());
                    index += 1;
                }
                continue;
            }
            return None;
        }
        if archive.is_none() {
            archive = Some(word.clone());
            index += 1;
            continue;
        }
        /*
         * 归档后面还有额外参数（成员名 / 排除模式）：
         * 只读的 `unzip -l/-t/-p`、`tar -t` 允许指定成员；写操作不做等价推断。
         */
        if listing {
            index += 1;
            continue;
        }
        return None;
    }

    let archive = resolve_archive_path(archive.as_deref()?, &base_cwd)?;
    if listing {
        return Some(ArchiveOperation {
            archive,
            target: None,
            overwrite,
            listing: true,
            kind,
        });
    }
    let target = match target {
        Some(value) => resolve_archive_path(&value, &base_cwd)?,
        None => base_cwd,
    };
    // tar 默认覆盖；unzip 只有显式 -o 才是确定覆盖。
    if tool == "tar" && overwrite == ArchiveOverwrite::Interactive {
        overwrite = ArchiveOverwrite::Always;
    }
    Some(ArchiveOperation {
        archive,
        target: Some(target),
        overwrite,
        listing: false,
        kind,
    })
}

/// 只读的归档查看命令（`unzip -l/-t`、`tar -t`）。
pub fn archive_list_only(command: &str) -> bool {
    parse_archive_operation(command, "/")
        .map(|op| op.listing)
        .unwrap_or(false)
}
