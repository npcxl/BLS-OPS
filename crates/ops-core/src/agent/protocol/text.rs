/// 从 `from` 起找第一个**配平的** JSON 对象（字符串里的花括号不算）。
fn json_object_at(text: &str, from: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let mut index = from;
    while index < bytes.len() && bytes[index] != b'{' {
        index += 1;
    }
    if index >= bytes.len() {
        return None;
    }
    let start = index;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let ch = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            } else if ch == b'"' {
                in_string = false;
            }
        } else if ch == b'"' {
            in_string = true;
        } else if ch == b'{' {
            depth += 1;
        } else if ch == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some((text[start..=index].to_string(), index + 1));
            }
        }
        index += 1;
    }
    None
}

/// 正文里是否**看起来想调用工具**，但一条都没解析出来。
///
/// 用来避免"模型写了一堆调用标记、界面却判断为完成 0 步"这种假成功。
pub fn looks_like_tool_call(text: &str) -> bool {
    text.contains("invoke name=") || text.contains("<|")
}

/// 取 `<tool name="x">` 里的 `name`。
fn attribute(header: &str, key: &str) -> Option<String> {
    let pattern = format!("{key}=\"");
    let start = header.find(&pattern)? + pattern.len();
    let end = header[start..].find('"')? + start;
    Some(header[start..end].trim().to_string())
}

/// 去掉回复里的工具块，只留给人看的正文。
pub fn strip_tool_calls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find("<tool") {
        let start = cursor + offset;
        out.push_str(&text[cursor..start]);
        let Some(close_offset) = text[start..].find("</tool>") else {
            // 未闭合：后面全当工具参数，不再展示。
            return strip_compat(out.trim_end());
        };
        cursor = start + close_offset + "</tool>".len();
    }
    out.push_str(&text[cursor..]);
    strip_compat(out.trim())
}

/// 去掉兼容格式的残留：`<|...|>` 特殊 token 与 `invoke name="..."` + JSON。
fn strip_compat(text: &str) -> String {
    strip_invoke_calls(&strip_special_tokens(text))
        .trim()
        .to_string()
}

fn strip_special_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find("<|") {
        let start = cursor + offset;
        out.push_str(&text[cursor..start]);
        match text[start..].find("|>") {
            Some(close) => cursor = start + close + 2,
            // 未闭合：后面都是调用标记，不展示。
            None => return out,
        }
    }
    out.push_str(&text[cursor..]);
    out
}

fn strip_invoke_calls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find("invoke name=\"") {
        let start = cursor + offset;
        out.push_str(&text[cursor..start]);
        let name_start = start + "invoke name=\"".len();
        let Some(end) = text[name_start..].find('"') else {
            return out;
        };
        let after = name_start + end + 1;
        match json_object_at(text, after) {
            Some((_, next)) => cursor = next,
            None => cursor = after,
        }
    }
    out.push_str(&text[cursor..]);
    out
}

/// 单行脱敏：`KEY=VALUE` / `"key": "value"` / `--password value` / `Bearer x`。
///
/// 只替换命中的**值**，其余空白与列对齐原样保留（`df -h` 之类的表格不能被
/// 重整成一行）。键名按"赋值号左边最后一个标识符"识别，避免 `keyboard` 这种
/// 不含赋值的词被误伤。
fn redact_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut mask_next = false;

    for (start, end) in token_spans(line) {
        if mask_next {
            spans.push((start, end));
            mask_next = false;
            continue;
        }
        let bare = lower[start..end].trim_matches(|ch: char| matches!(ch, '"' | '\'' | ',' | ';'));
        if matches!(bare, "bearer" | "--password" | "--token" | "-p") {
            mask_next = true;
            continue;
        }
        let Some(position) = lower[start..end].find(['=', ':']) else {
            continue;
        };
        let key = lower[start..start + position]
            .trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-');
        if !is_secret_key(key) {
            continue;
        }
        let value_start = start + position + 1;
        if value_start < end {
            spans.push((value_start, end));
        } else {
            // `"api_key": "value"`：值在下一个 token。
            mask_next = true;
        }
    }

    if spans.is_empty() {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut cursor = 0usize;
    for (start, end) in spans {
        if start < cursor {
            continue;
        }
        out.push_str(&line[cursor..start]);
        out.push_str("***");
        cursor = end;
    }
    out.push_str(&line[cursor..]);
    out
}

/// 按空白切出 token 的字节区间。
fn token_spans(line: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (index, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if let Some(from) = start.take() {
                spans.push((from, index));
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        spans.push((from, line.len()));
    }
    spans
}

fn is_secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    matches!(
        key.as_str(),
        "password"
            | "passwd"
            | "pwd"
            | "token"
            | "secret"
            | "key"
            | "apikey"
            | "api_key"
            | "access_key"
            | "private_key"
    ) || [
        "_password",
        "-password",
        "_passwd",
        "_token",
        "-token",
        "_secret",
        "-secret",
        "_key",
        "-key",
        "apikey",
    ]
    .iter()
    .any(|suffix| key.ends_with(suffix))
}

/// 整段脱敏（按行处理；空行保持空行）。
pub fn redact(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                line.to_string()
            } else {
                redact_line(line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 保留尾部截断：`(保留的文本, 是否截断)`。
pub fn tail_truncate(text: &str, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text.to_string(), false);
    }
    let mut cut = text.len() - limit;
    // 不能切在 UTF-8 字符中间。
    while cut < text.len() && !text.is_char_boundary(cut) {
        cut += 1;
    }
    let skipped = cut;
    (
        format!("…（前 {skipped} 字节已省略）\n{}", &text[cut..]),
        true,
    )
}

/// 思考强度对应的**行为约束**。
///
/// 只约束"做事方式"（探测深度、验证力度、失败后的处理），**不碰权限**：
/// 风险分级、审批门槛、sudo 开关、轮数/时长上限都不在这里决定。所以低档
/// 也照样"改前先读原文"，写操作仍按当前权限模式处理。
///
/// 传入的是 [`super::super::deployment::ai::resolve_effort`] 解析后的档位
/// （`max` 已按模型能力收敛到最高档）；`None` / 未知值走默认段。
/// 界面语言：决定追加给模型的协议 / 强度 / 范围用中文还是英文。
///
/// 只决定**提示词本身的写法**，不改风险分级与权限：同一档的行为约束，
/// 两种语言逐条对应。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    /// `en` / `en-US` / `EN` 走英文，其余（`zh-CN`、`None`）走中文。
    pub fn from_locale(locale: Option<&str>) -> Self {
        match locale.map(|value| value.trim().to_ascii_lowercase()) {
            Some(value) if value.starts_with("en") => Lang::En,
            _ => Lang::Zh,
        }
    }
}

pub fn thinking_guidance(effort: Option<&str>, lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => thinking_guidance_zh(effort),
        Lang::En => thinking_guidance_en(effort),
    }
}

fn thinking_guidance_zh(effort: Option<&str>) -> &'static str {
    match effort.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "low" => {
            r#"
【思考强度：低】直接走最短路径：能一条命令解决就不再拆；不列多方案、不主动扩大范围。
失败一次就把原始报错交给用户，不自行连环重试或反复换命令。
改文件前仍然先用 read_file 读原文——这一条不因档位放宽。
"#
        }
        "medium" => {
            r#"
【思考强度：中】先做 1～2 条只读探测，再动手改；一步一验。
失败后先看 stderr 判断原因再换方案；同一处最多换 2 次，仍失败就把证据交给用户。
"#
        }
        "high" => {
            r#"
【思考强度：高】先列出候选方案并说明取舍，再执行；每次写操作前评估影响面（谁在读这个文件 / 这个服务）。
失败要定位根因（日志 / 退出码 / 权限 / 路径），不要靠换命令碰运气。
"#
        }
        "max" => {
            r#"
【思考强度：最高】在「高」的基础上再加两条：
1. 关键变更前后各做一次一致性验证（改前留快照、改后做校验）；
2. 结论里显式写出「已验证 / 未验证」的边界，不要用推断代替证据。
验证也要控制轮数：同一条校验命令不要反复跑，没有新信息就收尾。
"#
        }
        _ => {
            r#"
【思考强度：默认】按工具协议的默认节奏执行：先只读探测、再改；失败先看证据再换方案。
改文件前先用 read_file 读原文。
"#
        }
    }
}

fn thinking_guidance_en(effort: Option<&str>) -> &'static str {
    match effort.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "low" => {
            r#"
[Thinking level: low] Take the shortest path: if one command settles it, do not split it up; no alternatives, no scope creep.
On the first failure, hand the raw error to the user instead of chaining retries or swapping commands.
Still read the original file with read_file before editing — this rule is never relaxed by level.
"#
        }
        "medium" => {
            r#"
[Thinking level: medium] Run 1–2 read-only probes first, then act; verify after each step.
On failure, read stderr to decide the cause before changing approach; at most 2 variations in the same spot, then hand the evidence to the user.
"#
        }
        "high" => {
            r#"
[Thinking level: high] List the candidate approaches and their trade-offs before acting; assess the blast radius of every write (who reads this file / this service).
Diagnose failures to the root cause (logs / exit code / permissions / path) instead of swapping commands at random.
"#
        }
        "max" => {
            r#"
[Thinking level: max] Build on "high", plus two more rules:
1. Verify consistency before and after every critical change (snapshot before, checks after);
2. State explicitly in the conclusion what is verified and what is not — never pass inference off as evidence.
Keep verification bounded too: do not re-run the same check without new information.
"#
        }
        _ => {
            r#"
[Thinking level: default] Follow the tool protocol's default rhythm: read-only probes first, then act; on failure read the evidence before changing approach.
Read the original file with read_file before editing.
"#
        }
    }
}

/// 操作范围约束：先判断"只查询"还是"要改动"，再决定用什么工具。
///
/// 权限模式只决定"写操作要不要问"，不决定"该不该写"：用户只问状态时，
/// 即使开了完全权限也只做只读查询。命令用途不明确时宁可换工具，也不要
/// 拿一条看不懂的命令去试探。
pub fn intent_guidance(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => intent_guidance_zh(),
        Lang::En => intent_guidance_en(),
    }
}

fn intent_guidance_zh() -> &'static str {
    r#"
【操作范围】先判断用户这句话是"只查询"还是"要改动"，再选工具：
1. 只查询（看看 / 查一下 / 状态 / 日志 / 哪些…）：只用只读工具与只读命令（list_dir、read_file、ps、systemctl status、docker ps、df…），拿到结果就汇报；**即使已开启完全权限，也不要顺手改任何东西**。
2. 要改动：只做用户明确要求的那一步，不扩大范围、不顺手优化；改文件前先读原文。普通权限下写操作确认一次；完全权限下直接执行。只查询的任务里写操作会被执行器拦下。
3. 命令用途不明确（自定义脚本、看不出参数含义的二进制）：先换成已知只读、目标明确的工具；换不到就说明具体原因，不要猜着执行。
4. 查询失败或权限不足：按实际错误（stderr / 退出码 / 权限）汇报，不要换一条命令碰运气，也不要反复重试同一条。
5. 查看归档清单 / 校验 / 读取归档内容都是只读的（unzip -l / -t / -p、zipinfo、tar -tf）；只有真正解压落盘才算写。为了检查而解压时先说明，并使用受控的暂存目录；查看失败不要自动升级成解压到线上目录。
"#
}

fn intent_guidance_en() -> &'static str {
    r#"
[Scope] Decide first whether this request is "query only" or "needs a change", then pick tools:
1. Query only (show / check / status / logs / which...): read-only tools and read-only commands only (list_dir, read_file, ps, systemctl status, docker ps, df...), then report. **Even with full permissions, do not change anything along the way.**
2. Needs a change: do exactly the step the user asked for — no widening the scope, no opportunistic cleanups; read the original file before editing. With normal permissions each write is confirmed once; with full permissions it runs directly. In a query-only task any write is blocked by the executor.
3. Unclear command purpose (custom scripts, binaries whose flags you cannot read): switch to a known read-only tool with a clear target; if none fits, explain the specific reason instead of guessing.
4. Query failed or permission denied: report the actual error (stderr / exit code / permissions); do not try another command in the hope it works, and do not repeat the same one.
5. Listing, validating and reading archive contents are read-only (unzip -l / -t / -p, zipinfo, tar -tf); only writing files to disk counts as extraction. If you must extract to inspect, say so and use a controlled staging directory; never escalate a failed archive read into extracting into a live directory.
"#
}

/// 回复语言的**最后一道约束**。
///
/// 放在整段系统提示词的最末尾：前面的平台说明、工具输出、错误原文都可能带
/// 中英混杂（命令、路径、代码本来也不该翻译），模型很容易跟着最显眼的语言走。
/// 这一条明确区分"可以保留原文的东西"和"必须用界面语言写的东西"。
pub fn reply_language_rule(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => {
            r#"
【回复语言：只用简体中文】
无论工具输出、报错原文、文档或代码注释是什么语言，所有解释、结论与下一步建议**必须全部用简体中文**。
命令、路径、代码、配置键名与原始报错可以保留原文；**不要中英混写**，也不要把整段回答换成英文。
`submit_plan` 的内容会直接显示在界面上：understanding / summary / prerequisites / 步骤 title / action / verify 也必须写简体中文。
"#
        }
        Lang::En => {
            r#"
[Reply language: English only]
Every explanation, conclusion and next step **must be written in English only**, regardless of the language of tool output, raw errors, documentation or code comments.
Commands, paths, code, config keys and raw error text may stay as-is; **do not mix Chinese into the reply**, and do not switch the whole answer to another language.
`submit_plan` text is shown directly in the UI: its understanding / summary / prerequisites / step title / action / verify fields must also be written in English, even when the user writes in another language.
"#
        }
    }
}

/// 给模型的工具说明（由后端追加，**工具集只有这一份事实**）。
pub fn tool_prompt(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => tool_prompt_zh(),
        Lang::En => tool_prompt_en(),
    }
}

fn tool_prompt_zh() -> &'static str {
    r#"
【工具协议】你可以实际执行服务器命令。**优先直接调用随请求提供的工具**：run_shell / read_file / list_dir / write_file。

只有当前接口不支持工具调用时，才在正文里写文本块（一次可以写多个，按出现顺序逐条执行）：
<tool name="run_shell">{"command":"uname -a"}</tool>
<tool name="read_file">{"path":"/var/www/app/index.html","offset":1,"limit":200}</tool>
<tool name="list_dir">{"path":"/var/www"}</tool>
<tool name="write_file">{"path":"/var/www/app/index.html","content":"完整的新文件内容"}</tool>
<tool name="ask_user">{"question":"要查询生产还是测试环境？","kind":"single","options":[{"id":"prod","label":"生产"},{"id":"test","label":"测试"}],"allowCustom":false}</tool>

**不要自创工具调用标记**（例如 `<|DSL|…`、`invoke name="…"`）。那不是本协议的写法，会被当成普通回答，等于什么都没执行。

规则：
1. 工具调用之间不要互相依赖；需要上一条的输出时，先只发这一条，看到结果再发下一条。
2. 命令在任务的**当前目录**下执行（每条结果都会告诉你执行后的目录）；要换目录用 `cd <目录> && ...`。
3. 先只读探测、再改；改之前先用 read_file 读原文。写操作按权限模式执行：只读模式直接拦截；按需确认逐条请用户确认（被拒绝就说明原因并换方案，不要重复请求同一条命令）；完全访问下日常改动直接执行，但大范围删除、磁盘写入、SSH / 防火墙改动、关机重启仍会二次确认。
4. 备份策略默认取自权限页设置（修改/覆盖前、删除前、保留期限），并允许用户在对话中随时修改或跳过（例如用户说「删除不用备份」「跳过备份」时不再强制备份）；启用时由后端执行并验证。不要用 `cp` 假装备份，也不要为了"保险"重复备份。
5. sudo 需要同时满足「允许提权」且当前不是只读模式；按需确认下仍会请用户确认。当前不允许又确实需要 root 时，把命令和原因写给用户，由用户决定。
6. 不要执行破坏性命令（`rm -rf /`、`mkfs`、改防火墙、格式化）。只读模式会拦截；完全访问下严重操作仍会要求确认，不要试图绕开。
7. 无法判断一条命令会改哪些文件、路径或服务时，先用只读工具确认有效目标和范围；仍然不明确就说明具体缺哪项信息，不要猜着执行。
8. 结论必须来自工具输出；没有输出就直说"没查到"，不要猜。
9. **命令失败先诊断，再换命令**：读 `stderr` 判断属于哪一类 —— 权限不足（需要 root / 目录只读）、路径或文件不存在、服务名或单元名不对、文件已存在、端口被占用、命令不存在。据此给出**不同的**命令（加覆盖参数、换路径、换成诊断命令），不要原样重试。对用户说明到什么程度按【用户表达规则】执行：能自行恢复的简短处理，影响结果或需要用户决定的必须说清。
10. 解压必须在**非交互**方式下进行：用 `unzip -o`（或 `unzip -oq`）解到明确目录；不要运行会等待 `replace? [y/n]` 的裸 `unzip`。查看归档用 `unzip -l` / `tar -tf`，这是只读操作。
11. 同一次操作在一次运行里**不会盲目重跑**：执行器按归档、目标目录和覆盖策略识别等价命令；成功后再次提交会直接返回上次结果，只应做只读验证，不要重新解压；失败最多再试一次，之后必须汇报真实错误。
12. 连续两次失败就停下来汇报：说明已经排除了什么、还缺哪条信息、建议用户做什么（例如确认路径、提供权限）。不要无限尝试。
13. 需要用户拍板（选环境、选方案、确认关键前提）时调用 `ask_user`，不要在正文里假装提问；调用后任务会暂停，拿到用户的真实选择再继续，不要自己编造答案。
14. 收尾时用一小段话给：结论 + 关键证据；确实还有需要用户做的下一步时才写建议，不要每轮都附加。
15. 服务探索与结构化展示遵循「AI 自主探索 + 通用工具执行 + 结构化展示」原则：
   - 先理解用户目标并选定调查范围；常见管理器（Docker / Compose / Podman / Swarm / systemd / OpenRC / K8s/k3s / Helm / Nginx / Caddy / Apache / HAProxy / Traefik / Supervisor / PM2 / Cron）可先用只读工具 `discover_services`（不确定类型用 `kind="all"` 并可传 `filter`）快速获取后端核验过的 `serviceId`。
   - **遇到未预置或运行方式不明的服务**（如自研二进制、MinIO、Vault、Gitea、Frp、自定义脚本等），直接组合通用工具（`run_shell` / `read_file` / `list_dir`）按「进程 → 监听端口 → 启动参数 → 服务管理器/容器 → 实际加载的配置与日志」逐步排查，根据现场输出自主调整下一步，不依赖固定适配模板。
   - **区分已验证、推测与未确认信息**：采用渐进式汇报，只查到进程还没确认管理方式时如实标明「待确认 / 检测到进程」，不要把猜测写成事实。
   - 展示服务结果时调用 `show_service_list`（`{"type":"service-list.v1","title":"...","serviceIds":[...],"services":[...]}`）：可传 `discover_services` 返回的 `serviceIds`，也可在 `services` 中提交通用工具实测确认的条目（`name`/`kind`/`status`/`summary`/`target`/`configPaths`/`ports`/`evidence`），后端会二次核验目标与配置路径存在性；绝不编造命令、URL、审批状态或权限。卡片展示成功后正文不要再用 Markdown 表格重复列同一批服务，只补充判断、风险或未确认项；普通对比/检测表格照常用 Markdown 表格。
"#
}

fn tool_prompt_en() -> &'static str {
    r#"
[Tool protocol] You can actually run commands on the server. **Prefer calling the tools sent with the request directly**: run_shell / read_file / list_dir / write_file.

Only when the current API does not support tool calls, write text blocks in the reply body (several per message, executed in order):
<tool name="run_shell">{"command":"uname -a"}</tool>
<tool name="read_file">{"path":"/var/www/app/index.html","offset":1,"limit":200}</tool>
<tool name="list_dir">{"path":"/var/www"}</tool>
<tool name="write_file">{"path":"/var/www/app/index.html","content":"the complete new file content"}</tool>
<tool name="ask_user">{"question":"Which environment should I query?","kind":"single","options":[{"id":"prod","label":"Production"},{"id":"test","label":"Test"}],"allowCustom":false}</tool>

**Do not invent tool-call markers** (e.g. `<|DSL|...`, `invoke name="..."`). They are not part of this protocol, will be treated as a plain answer, and nothing gets executed.

Rules:
1. Tool calls must not depend on each other; when you need the previous output, send only that one call first and wait for the result.
2. Commands run in the task's **current directory** (each result reports the directory afterwards); to change directory use `cd <dir> && ...`.
3. Probe read-only first, then change; read the original file with read_file before editing. Writes follow the permission mode: read-only blocks them; ask-for-approval requests confirmation per operation (if rejected, explain why and propose another approach — do not re-request the same command); full access runs routine changes directly, while broad deletes, disk writes, SSH/firewall changes and reboots still require confirmation.
4. Backups follow the policy on the Permissions page (before modify/overwrite, before delete, retention). The backend creates and verifies them before execution; a failed backup cancels the operation. Do not fake a backup with `cp`, and do not duplicate backups "just in case".
5. sudo requires both "Allow elevation" and a non-read-only mode; under ask-for-approval it still asks. If root is truly needed and not allowed, give the user the command and reason and let them decide.
6. Never run destructive commands (`rm -rf /`, `mkfs`, firewall changes, formatting). Read-only blocks them; under full access severe operations still require confirmation — do not try to bypass it.
7. When you cannot determine which files, paths or services a command will change, first use read-only tools to confirm the effective target and scope; if it is still unclear, state exactly what information is missing instead of guessing.
8. Conclusions must come from tool output; if there is no output, say "not found" — never guess.
9. **Diagnose before switching commands**: read `stderr` and classify it — missing permission (needs root / read-only directory), path or file does not exist, wrong service or unit name, file already exists, port already in use, command not found. Then issue a **different** command (add override flags, change the path, use a diagnostic command) — never retry the same one unchanged. How much to tell the user follows the [User-facing expression] rules: keep recoverable attempts short, and state the facts when the result is affected or the user must decide.
10. Extract archives **non-interactively**: use `unzip -o` (or `unzip -oq`) into an explicit directory; never run bare `unzip` that waits for `replace? [y/n]`. To inspect an archive use `unzip -l` / `tar -tf` — those are read-only.
11. The same operation is not blindly re-run: the executor identifies equivalent commands by archive, target directory and overwrite policy. A duplicate after success returns the previous result — do read-only verification, do not extract again. A failed operation may be retried once; after that, report the real error.
12. After two consecutive failures, stop and report: what has been ruled out, what information is still missing, what the user should do (e.g. confirm the path, grant permissions). Do not keep trying.
13. When the user must decide (environment, approach, a critical prerequisite), call `ask_user` instead of pretending to ask in prose. The task pauses until the real answer arrives; never invent the answer.
14. Wrap up with one short paragraph: conclusion + key evidence; add a next step only when the user actually has one to take.
15. Service discovery and management follow **AI autonomous exploration + general tools + structured presentation**:
   - Understand the user's goal and pick the investigation scope first. For common managers (Docker, Compose, Podman, Swarm, systemd, OpenRC, K8s/k3s, Helm, Nginx, Caddy, Apache, HAProxy, Traefik, Supervisor, PM2, Cron), `discover_services` (use `kind="all"` with optional `filter` when unsure) provides fast backend-verified `serviceIds`.
   - **For unfamiliar or unadapted services** (custom binaries, daemons, unknown port listeners, etc.), investigate progressively with general tools (`run_shell`, `read_file`, `list_dir`) along: process → listening ports → startup args/cmdline → service manager or container → actual loaded config & logs, adapting each next step to actual output.
   - **Separate verified facts, inferences, and unverified items**: report progressively — if only a process is confirmed and the manager is unknown, state `unknown` / `detected process` honestly instead of guessing.
   - Present discovered services via `show_service_list` (`{"type":"service-list.v1","title":"...","serviceIds":[...],"services":[...]}`): pass verified `serviceIds` from `discover_services` and/or generic `services` verified via general tools (`name`, `kind`, `status`, `summary`, `target`, `configPaths`, `ports`, `evidence`); the backend verifies targets and config file existence. Never invent commands, URLs, approval states, or permissions. Once cards succeed, do not repeat the same services as a Markdown table — only add analysis, risks, or unverified caveats; use Markdown tables normally for general comparisons.
"#
}
