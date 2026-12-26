//! 服务器文件变更：**用真实内容**生成 Diff，而不是相信模型的说法。
//!
//! 一条变更记录的生命周期：
//! 1. `write_file` 准备执行前，先回读服务器上的原文（`before`）并算指纹；
//!    `proposedAfter` 是这次工具调用**明确提交**的内容。
//! 2. 用户确认后、真正发起写入前再回读一次：指纹变了就作废旧预览、生成新预览，
//!    旧确认不能用于新版本。
//! 3. 写入成功后重新回读（`actualAfter`），Diff 用 `before` 与它生成 ——
//!    服务器上实际发生了什么，只有回读能证明。
//!
//! 这里只做纯逻辑（快照解析 / 指纹 / 行级 Diff / 记录存储），不碰 Tauri、不碰 SSH；
//! 命令构造在 [`super::tools`]，执行与事件在 [`super::runner`]。

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 单个文件快照的上限：更大的文件不抓正文，只留元信息与限制说明。
pub const MAX_SNAPSHOT_BYTES: u64 = 256 * 1024;

/// Diff 的行数上限：再大就不在界面里逐行渲染（避免一次生成几万个节点）。
const MAX_DIFF_LINES: usize = 20_000;

/// LCS 动态规划的最大格子数：超过后退化成"整段替换"，仍然如实标注。
const MAX_LCS_CELLS: usize = 4_000_000;

/// 内存里最多保留多少条变更记录（超出后丢最旧的）。
const RETAIN_RECORDS: usize = 400;

/// 净变化记录的 id 前缀：`net:<taskId>:<path>`。
pub const NET_PREFIX: &str = "net:";

/// 回读脚本的标记行（与 [`snapshot_command`] 一一对应）。
pub const SNAP_MISSING: &str = "__BLS_SNAP_MISSING__";
pub const SNAP_DIR: &str = "__BLS_SNAP_DIR__";
pub const SNAP_SIZE: &str = "__BLS_SNAP_SIZE__";
pub const SNAP_PATH: &str = "__BLS_SNAP_PATH__";
pub const SNAP_TOO_LARGE: &str = "__BLS_SNAP_TOO_LARGE__";
pub const SNAP_B64: &str = "__BLS_SNAP_B64__";
pub const SNAP_ERROR: &str = "__BLS_SNAP_ERROR__";
/// 软链接：值是被解析后的真实路径（正文仍按目标文件读取）。
pub const SNAP_LINK: &str = "__BLS_SNAP_LINK__";

/// 只读回读一段内容的命令。
///
/// 输出协议（每段一段标记行，正文在 `SNAP_B64` 之后）：
/// * 不存在 → `SNAP_MISSING`（新建文件是合法的，不是错误）；
/// * 目录 / 过大 / 读失败 → 各自的标记，调用方据此显示**限制说明**而不是假 Diff；
/// * 存在 → `SNAP_SIZE` / `SNAP_PATH` / `SNAP_B64` + base64 正文。
pub fn snapshot_command(path: &str) -> String {
    let quoted = crate::safe::shell_quote(path);
    format!(
        "__bls_snap={quoted}\n\
         if [ -L \"$__bls_snap\" ]; then printf '\\n{LINK}%s\\n' \"$(readlink -f \"$__bls_snap\" 2>/dev/null)\"; fi\n\
         if [ -d \"$__bls_snap\" ]; then printf '\\n{DIR}\\n'; exit 0; fi\n\
         if [ ! -e \"$__bls_snap\" ]; then printf '\\n{MISSING}\\n'; exit 0; fi\n\
         if [ ! -r \"$__bls_snap\" ]; then printf '\\n{ERROR}\\n'; exit 0; fi\n\
         __bls_size=$(wc -c < \"$__bls_snap\" 2>/dev/null)\n\
         if [ -z \"$__bls_size\" ]; then printf '\\n{ERROR}\\n'; exit 0; fi\n\
         printf '\\n{SIZE}%s\\n' \"$__bls_size\"\n\
         __bls_real=$(readlink -f \"$__bls_snap\" 2>/dev/null || printf %s \"$__bls_snap\")\n\
         printf '\\n{PATH}%s\\n' \"$__bls_real\"\n\
         if [ \"$__bls_size\" -gt {limit} ] 2>/dev/null; then printf '\\n{LARGE}%s\\n' \"$__bls_size\"; exit 0; fi\n\
         printf '\\n{B64}\\n'\n\
         base64 \"$__bls_snap\" 2>/dev/null || printf '\\n{ERROR}\\n'",
        LINK = SNAP_LINK,
        DIR = SNAP_DIR,
        MISSING = SNAP_MISSING,
        SIZE = SNAP_SIZE,
        PATH = SNAP_PATH,
        LARGE = SNAP_TOO_LARGE,
        ERROR = SNAP_ERROR,
        B64 = SNAP_B64,
        limit = MAX_SNAPSHOT_BYTES,
    )
}

/// 一份文件快照。`content` **已脱敏**后才入库与展示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSnapshot {
    /// 读取那一刻文件是否存在（新建文件为 `false`）。
    pub exists: bool,
    /// 规范路径（`readlink -f` 的结果；读不到时用请求的路径）。
    pub path: String,
    /// 内容指纹（sha256 十六进制）；不存在时为空串。
    pub sha: String,
    pub size: u64,
    pub binary: bool,
    pub too_large: bool,
    /// 目标是目录（不是文件）：不能逐行比较。
    pub is_dir: bool,
    /// 抓到的正文里出现过被替换的敏感值（密码 / 令牌 / 私钥…）。
    pub redacted: bool,
    /// 已脱敏的文本；二进制 / 过大 / 未读到内容时为空串。
    pub content: String,
    /// 不能逐行比较的原因（二进制、过大、目录…）。
    pub note: Option<String>,
}

impl FileSnapshot {
    pub fn absent(path: &str) -> Self {
        Self {
            exists: false,
            path: path.to_string(),
            sha: String::new(),
            size: 0,
            binary: false,
            too_large: false,
            is_dir: false,
            redacted: false,
            content: String::new(),
            note: None,
        }
    }

    /// 从**已知正文**构造快照。
    ///
    /// 计划里的上传步骤由前端知道目标与内容，不必再回读；走与服务器回读相同的
    /// 脱敏入口，Diff 里同样不会出现明文密码 / 私钥。
    pub fn from_text(path: &str, text: &str) -> Self {
        let (content, redacted) = sanitize(text);
        Self {
            exists: true,
            path: path.to_string(),
            sha: sha_of(content.as_bytes()),
            size: text.len() as u64,
            binary: false,
            too_large: false,
            is_dir: false,
            redacted,
            content,
            note: None,
        }
    }

    /// 能否拿它做逐行比较。
    pub fn comparable(&self) -> bool {
        !self.binary && !self.too_large && !self.is_dir
    }
}

/// 把私钥块（PEM）的正文整段换成 `***`。
///
/// 逐行脱敏只认 `key=value` 形态，`-----BEGIN PRIVATE KEY-----` 那种多行块
/// 的 base64 正文不会被认出来 —— 但它恰恰是最不该进 Diff 的内容。
pub(crate) fn mask_private_keys(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut masked = false;
    let mut inside = false;
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let upper = line.to_ascii_uppercase();
        let is_begin = upper.contains("-----BEGIN") && upper.contains("PRIVATE KEY");
        let is_end = upper.contains("-----END") && upper.contains("PRIVATE KEY");
        if is_begin {
            inside = true;
            masked = true;
            out.push_str(line);
            continue;
        }
        if inside {
            if is_end {
                inside = false;
                out.push_str(line);
            } else {
                out.push_str("***");
            }
            continue;
        }
        out.push_str(line);
    }
    (out, masked)
}

/// 快照 / 提交内容入库前的**唯一脱敏入口**：逐行 keys + 私钥块。
pub fn sanitize(text: &str) -> (String, bool) {
    let line_redacted = super::protocol::redact(text);
    let touched_lines = line_redacted != text;
    let (masked, touched_keys) = mask_private_keys(&line_redacted);
    (masked, touched_lines || touched_keys)
}

/// 实时流（`tool_output`）的逐行脱敏。
///
/// 命令输出是边跑边发的：不能等整段结束再脱敏，也不能因为 `KEY=value` 被
/// 拆成两块就漏掉。这里按行缓冲（`\n` / `\r` 都算行结束，兼容进度条），
/// 只吐出完整的行；私钥正文跨行时只保留 BEGIN / END。
#[derive(Debug, Default)]
pub struct StreamSanitizer {
    pending: String,
    in_private_key: bool,
}

impl StreamSanitizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入一段完整 UTF-8 文本，返回此刻可以安全发给界面的片段。
    pub fn push(&mut self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        self.pending.push_str(text);
        let Some(end) = last_line_end(&self.pending) else {
            return String::new();
        };
        let complete: String = self.pending.drain(..end).collect();
        self.scrub(&complete)
    }

    /// 流结束：把没有行结束符的尾行也处理掉。
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let tail = std::mem::take(&mut self.pending);
        self.scrub(&tail)
    }

    fn scrub(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.strip_suffix('\n').unwrap_or(line);
            let upper = body.to_ascii_uppercase();
            let is_begin = upper.contains("-----BEGIN") && upper.contains("PRIVATE KEY");
            let is_end = upper.contains("-----END") && upper.contains("PRIVATE KEY");
            if is_begin {
                self.in_private_key = true;
                out.push_str(line);
            } else if self.in_private_key {
                if is_end {
                    self.in_private_key = false;
                    out.push_str(line);
                } else {
                    out.push_str("***");
                    if line.ends_with('\n') {
                        out.push('\n');
                    }
                }
            } else {
                let (clean, _) = sanitize(line);
                out.push_str(&clean);
            }
        }
        out
    }
}

/// 最后一行结束符的位置（`\r\n` 按一个结束符处理）。
fn last_line_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut end = None;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            end = Some(index + 1);
        } else if *byte == b'\r' {
            let next = if bytes.get(index + 1) == Some(&b'\n') {
                index + 2
            } else {
                index + 1
            };
            end = Some(next);
        }
    }
    end
}

fn sha_of(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn looks_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8192)];
    head.contains(&0u8)
}

/// 把回读脚本的输出解析成快照。
///
/// 没有任何已知标记时返回错误：**拿不到内容就不生成 Diff**，而不是把它当成空文件。
pub fn parse_snapshot(stdout: &str, requested: &str) -> Result<FileSnapshot, String> {
    let mut snapshot = FileSnapshot::absent(requested);
    let mut size: Option<u64> = None;
    let mut note: Option<String> = None;
    let mut payload: Vec<String> = Vec::new();
    let mut in_payload = false;
    // 已经看到正文标记 = 协议完整走到了"读正文"这一步。
    let mut body_started = false;
    let mut failed: Option<String> = None;

    for line in stdout.split('\n') {
        let line = line.trim_end_matches('\r');
        if in_payload {
            let value = line.trim();
            if value.is_empty() {
                continue;
            }
            // 读到一半失败（无权限 / base64 不存在）：不能把 ERROR 当正文。
            if value == SNAP_ERROR {
                failed = Some("服务器拒绝读取这个文件（可能无权限）".to_string());
                in_payload = false;
                continue;
            }
            payload.push(value.to_string());
            continue;
        }
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix(SNAP_SIZE) {
            size = value.trim().parse::<u64>().ok();
            continue;
        }
        if let Some(value) = trimmed.strip_prefix(SNAP_LINK) {
            let value = value.trim();
            if !value.is_empty() {
                note = Some(format!("符号链接 → {value}"));
            }
            continue;
        }
        if let Some(value) = trimmed.strip_prefix(SNAP_PATH) {
            let value = value.trim();
            if !value.is_empty() {
                snapshot.path = value.to_string();
            }
            continue;
        }
        if let Some(value) = trimmed.strip_prefix(SNAP_TOO_LARGE) {
            snapshot.too_large = true;
            size = value.trim().parse::<u64>().ok().or(size);
            note = Some("文件超过 256 KB，未抓取正文".to_string());
            continue;
        }
        if trimmed == SNAP_MISSING {
            return Ok(FileSnapshot::absent(requested));
        }
        if trimmed == SNAP_DIR {
            snapshot.is_dir = true;
            note = Some("目标是目录，不是文件".to_string());
            continue;
        }
        if trimmed == SNAP_ERROR {
            failed = Some("服务器拒绝读取这个文件（可能无权限或不是普通文件）".to_string());
            continue;
        }
        if trimmed == SNAP_B64 {
            in_payload = true;
            body_started = true;
            continue;
        }
    }

    if let Some(reason) = failed {
        return Err(reason);
    }
    if snapshot.is_dir {
        snapshot.note = note;
        return Ok(snapshot);
    }
    snapshot.size = size.unwrap_or(0);
    if snapshot.too_large {
        snapshot.note = note;
        return Ok(snapshot);
    }
    if payload.is_empty() {
        /*
         * **只有完整走完协议且大小为 0** 才算空文件（`base64` 对空文件没有输出）。
         *
         * 只看到 SIZE 就判空，会把"读到一半断开 / 没权限"错当成"空文件"，
         * 于是 A → B 的改动被当成"写入前就是空的"，Diff 全变成新增行。
         */
        if body_started && snapshot.size == 0 {
            snapshot.exists = true;
            snapshot.sha = sha_of(b"");
            snapshot.content = String::new();
            return Ok(snapshot);
        }
        return Err("回读结果不完整：没有拿到文件正文".to_string());
    }

    use base64::Engine as _;
    let joined = payload.join("");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(joined.as_bytes())
        .map_err(|error| format!("回读内容不是合法 base64：{error}"))?;
    snapshot.exists = true;
    let declared = snapshot.size;
    let actual = bytes.len() as u64;
    /*
     * 声明的字节数必须和真正解出来的长度一致。
     *
     * 不一致说明 `wc -c` 与 `base64` 之间文件被改过（日志在增长、别人在写），
     * 这份正文不能当成"那一刻的完整内容"去做 Diff。
     */
    if declared != 0 && declared != actual {
        return Err(format!(
            "回读字节数与声明大小不一致（声明 {declared}，实际 {actual}），文件可能在读取期间被改动"
        ));
    }
    snapshot.size = actual;
    snapshot.sha = sha_of(&bytes);
    if looks_binary(&bytes) || std::str::from_utf8(&bytes).is_err() {
        snapshot.binary = true;
        snapshot.content = String::new();
        snapshot.note = Some("二进制文件，只记录指纹与大小".to_string());
        return Ok(snapshot);
    }
    let text = String::from_utf8_lossy(&bytes).to_string();
    let (sanitized, redacted) = sanitize(&text);
    snapshot.redacted = redacted;
    if snapshot.redacted {
        snapshot.note = Some("已对密码 / 令牌 / 私钥等敏感内容脱敏".to_string());
    }
    snapshot.content = sanitized;
    // 软链接之类只在头部给出的说明要保留下来（脱敏说明优先）。
    if snapshot.note.is_none() {
        snapshot.note = note;
    }
    Ok(snapshot)
}

// ---------------------------------------------------------------------------
// 行级 Diff
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind {
    Context,
    Add,
    Del,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    /// 旧文件行号（新增行为 `None`）。
    pub old_no: Option<u32>,
    /// 新文件行号（删除行为 `None`）。
    pub new_no: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub hunks: Vec<DiffHunk>,
    pub additions: u32,
    pub deletions: u32,
    /// 未修改行总数（界面据此显示「N unmodified lines」）。
    pub unchanged: u32,
    /// 内容太大 / 太散，没有逐行比较。
    pub too_large: bool,
    pub note: Option<String>,
}

/// 按行切分：末尾换行不算额外一行，空行保留。
fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Add,
    Del,
}

/// 最长公共子序列 → 编辑序列；规模过大时退化成"整段替换"。
fn edit_script(a: &[&str], b: &[&str]) -> Vec<(Op, usize, usize)> {
    // 先剥掉公共前后缀：配置文件的改动通常只占几行，剥完规模会小一个量级。
    let mut start = 0usize;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end = 0usize;
    while end < a.len() - start
        && end < b.len() - start
        && a[a.len() - 1 - end] == b[b.len() - 1 - end]
    {
        end += 1;
    }
    let mut ops: Vec<(Op, usize, usize)> = Vec::with_capacity(a.len() + b.len());
    for index in 0..start {
        ops.push((Op::Equal, index, index));
    }
    let mid_a = &a[start..a.len() - end];
    let mid_b = &b[start..b.len() - end];
    if !mid_a.is_empty() && !mid_b.is_empty() {
        let cells = mid_a.len().saturating_mul(mid_b.len());
        if cells <= MAX_LCS_CELLS {
            let width = mid_b.len() + 1;
            let mut table = vec![0u32; (mid_a.len() + 1) * width];
            for i in (0..mid_a.len()).rev() {
                for j in (0..mid_b.len()).rev() {
                    table[i * width + j] = if mid_a[i] == mid_b[j] {
                        table[(i + 1) * width + j + 1] + 1
                    } else {
                        table[(i + 1) * width + j].max(table[i * width + j + 1])
                    };
                }
            }
            let (mut i, mut j) = (0usize, 0usize);
            while i < mid_a.len() && j < mid_b.len() {
                if mid_a[i] == mid_b[j] {
                    ops.push((Op::Equal, start + i, start + j));
                    i += 1;
                    j += 1;
                } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
                    ops.push((Op::Del, start + i, start + j));
                    i += 1;
                } else {
                    ops.push((Op::Add, start + i, start + j));
                    j += 1;
                }
            }
            while i < mid_a.len() {
                ops.push((Op::Del, start + i, start + j));
                i += 1;
            }
            while j < mid_b.len() {
                ops.push((Op::Add, start + i, start + j));
                j += 1;
            }
        } else {
            for index in 0..mid_a.len() {
                ops.push((Op::Del, start + index, start));
            }
            for index in 0..mid_b.len() {
                ops.push((Op::Add, start + mid_a.len(), start + index));
            }
        }
    } else {
        for index in 0..mid_a.len() {
            ops.push((Op::Del, start + index, start));
        }
        for index in 0..mid_b.len() {
            ops.push((Op::Add, start, start + index));
        }
    }
    for index in 0..end {
        ops.push((Op::Equal, a.len() - end + index, b.len() - end + index));
    }
    ops
}

/// 生成统一 Diff：每段带 3 行上下文，靠近的改动合并成一段。
pub fn diff_lines(before: &str, after: &str) -> FileDiff {
    let a = split_lines(before);
    let b = split_lines(after);
    if a.len() + b.len() > MAX_DIFF_LINES {
        return FileDiff {
            hunks: Vec::new(),
            additions: b.len() as u32,
            deletions: a.len() as u32,
            unchanged: 0,
            too_large: true,
            note: Some(format!("文件超过 {MAX_DIFF_LINES} 行，未逐行比较")),
        };
    }

    let script = edit_script(&a, &b);
    let mut additions = 0u32;
    let mut deletions = 0u32;
    let mut unchanged = 0u32;
    let mut numbered: Vec<(Op, String, Option<u32>, Option<u32>)> =
        Vec::with_capacity(script.len());
    for (op, old_index, new_index) in script {
        match op {
            Op::Equal => {
                unchanged += 1;
                numbered.push((
                    Op::Equal,
                    a[old_index].to_string(),
                    Some(old_index as u32 + 1),
                    Some(new_index as u32 + 1),
                ));
            }
            Op::Del => {
                deletions += 1;
                numbered.push((
                    Op::Del,
                    a[old_index].to_string(),
                    Some(old_index as u32 + 1),
                    None,
                ));
            }
            Op::Add => {
                additions += 1;
                numbered.push((
                    Op::Add,
                    b[new_index].to_string(),
                    None,
                    Some(new_index as u32 + 1),
                ));
            }
        }
    }

    // 需要展示的下标：有改动的行 + 前后 3 行上下文，重叠区间合并。
    const CONTEXT: usize = 3;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (index, (op, ..)) in numbered.iter().enumerate() {
        if *op == Op::Equal {
            continue;
        }
        let from = index.saturating_sub(CONTEXT);
        let to = (index + CONTEXT).min(numbered.len().saturating_sub(1));
        match ranges.last_mut() {
            Some((_, last_to)) if from <= *last_to + 1 => *last_to = (*last_to).max(to),
            _ => ranges.push((from, to)),
        }
    }

    let mut hunks = Vec::new();
    for (from, to) in ranges {
        let slice = &numbered[from..=to];
        let old_start = slice
            .iter()
            .find_map(|(op, _, old, _)| (*op != Op::Add).then_some(*old).flatten())
            .unwrap_or(0);
        let new_start = slice
            .iter()
            .find_map(|(op, _, _, new)| (*op != Op::Del).then_some(*new).flatten())
            .unwrap_or(0);
        let old_lines = slice.iter().filter(|(op, ..)| *op != Op::Add).count() as u32;
        let new_lines = slice.iter().filter(|(op, ..)| *op != Op::Del).count() as u32;
        let lines = slice
            .iter()
            .map(|(op, text, old, new)| DiffLine {
                kind: match op {
                    Op::Equal => DiffKind::Context,
                    Op::Add => DiffKind::Add,
                    Op::Del => DiffKind::Del,
                },
                text: text.clone(),
                old_no: *old,
                new_no: *new,
            })
            .collect();
        hunks.push(DiffHunk {
            old_start,
            old_lines,
            new_start,
            new_lines,
            lines,
        });
    }

    FileDiff {
        hunks,
        additions,
        deletions,
        unchanged,
        too_large: false,
        note: None,
    }
}

include!("changes/records.rs");

#[cfg(test)]
mod tests;
