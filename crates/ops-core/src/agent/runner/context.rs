use super::*;

pub(super) fn estimate_text_tokens(text: &str) -> usize {
    let mut ascii = 0usize;
    let mut other = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    ascii / 4 + other
}

/// 估算一条消息的 token 数（正文、`tool_calls` 参数一起算）。
pub(crate) fn estimate_tokens(value: &Value) -> usize {
    // On Responses turns the native items replace the compatibility fields on the wire.
    if let Some(items) = value
        .get("_response_items")
        .filter(|items| items.is_array())
    {
        return estimate_tokens(items);
    }
    match value {
        Value::String(text) => estimate_text_tokens(text),
        Value::Array(items) => items.iter().map(estimate_tokens).sum(),
        Value::Object(fields) => {
            if let Some(kind) = fields.get("type").and_then(Value::as_str) {
                match kind {
                    "image_url" | "input_image" => return 800,
                    "video_url" => return 2_400,
                    _ => {}
                }
            }
            fields
                .iter()
                .map(|(key, item)| estimate_text_tokens(key) + estimate_tokens(item))
                .sum()
        }
        Value::Number(_) | Value::Bool(_) => 1,
        Value::Null => 0,
    }
}

pub(super) fn has_tool_calls(message: &Value) -> bool {
    message
        .get("tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|list| !list.is_empty())
}

/// 消息的**不可拆分单元**。
///
/// `assistant(tool_calls)` 与它后面连续的 `role: tool` 必须同进同出：只留一半
/// 会让接口判成「找不到 tool_call_id」，直接 400。其余每条消息各成一组。
pub(super) fn conversation_units(messages: &[Value]) -> Vec<std::ops::Range<usize>> {
    let mut units = Vec::new();
    let mut index = 0usize;
    while index < messages.len() {
        if has_tool_calls(&messages[index]) {
            let mut end = index + 1;
            while end < messages.len()
                && messages[end].get("role").and_then(Value::as_str) == Some("tool")
            {
                end += 1;
            }
            units.push(index..end);
            index = end;
        } else {
            units.push(index..index + 1);
            index += 1;
        }
    }
    units
}

/// 单条消息超过预算时保留尾部（报错与结论通常在最后），并标出省略。
pub(super) fn clamp_unit(
    messages: &mut [Value],
    range: std::ops::Range<usize>,
    budget_tokens: usize,
) {
    // 估算上 1 token 约对应 2~4 字节（中文 ~3 字节 / ASCII ~4 字节），按 2x 折算字节上限
    // 既避免中文消息被腰斩到预算的 1/3，又保证裁剪后不会明显越过 token 预算。
    let limit = budget_tokens.saturating_mul(2).max(1024);
    for message in &mut messages[range] {
        match message.get_mut("content") {
            Some(Value::String(content)) => {
                if content.len() > limit {
                    let (clipped, cut) = tail_truncate(content, limit);
                    *content = if cut {
                        format!("…（内容过长，以下为尾部）\n{clipped}")
                    } else {
                        clipped
                    };
                }
            }
            Some(Value::Array(parts)) => {
                let mut remaining = limit;
                for part in parts.iter_mut() {
                    if !matches!(part["type"].as_str(), Some("text" | "input_text")) {
                        continue;
                    }
                    if let Some(text) = part["text"].as_str() {
                        if text.len() > remaining {
                            let (clipped, cut) = tail_truncate(text, remaining.max(256));
                            part["text"] = Value::String(if cut {
                                format!("…（内容过长，以下为尾部）\n{clipped}")
                            } else {
                                clipped
                            });
                            remaining = 0;
                        } else {
                            remaining = remaining.saturating_sub(text.len());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// 一次裁剪的结果：从多少 token 压到多少、用了哪几级手段。
///
/// 前端凭它显示"已用 / 预算"，排查"模型怎么忘了前面"时也能看到折了多少。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneReport {
    pub before_tokens: usize,
    pub after_tokens: usize,
    /// L1 瘦身掉的旧工具结果条数。
    pub slimmed: usize,
    /// L2 折叠进 system 摘要的早期单元数。
    pub folded: usize,
    /// L3 丢弃的单元数。
    pub dropped_units: usize,
}

/// 最近几个单元不参与 L1 瘦身与 L3 丢弃（L2 仍可折叠，否则预算极小时永远降不下来）。
pub(super) const KEEP_RECENT_UNITS: usize = 4;
/// L1：旧工具结果保留的首尾行数。
pub(super) const SLIM_HEAD_LINES: usize = 10;
pub(super) const SLIM_TAIL_LINES: usize = 10;
/// 早期摘要的固定前缀：既拼进 system，也用来判断"已经折过了"。
pub(super) const SUMMARY_PREFIX: &str = "【早期摘要】";

pub(super) fn conversation_tokens(messages: &[Value]) -> usize {
    messages.iter().map(estimate_tokens).sum()
}

pub(super) fn role_of(message: &Value) -> &str {
    message.get("role").and_then(Value::as_str).unwrap_or("")
}

/// 第一行（摘要只需要"大概在做什么"），按字符截断，避免切在 UTF-8 中间。
pub(super) fn first_line(text: &str, max: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    line.chars().take(max).collect()
}

/// 最后一行（结论通常在最后）。
pub(super) fn last_line(text: &str, max: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .next_back()
        .unwrap_or("");
    line.chars().take(max).collect()
}

/// L1：旧工具结果（含文本协议 `<tool_result>` 与历史 `操作记录`）只留首尾各 10 行。
///
/// 头行带 `exit` / `cwd`，尾部依次是 stderr 与结论，两段都原样保留；
/// 中间只写 `…（省略 N 行）…`。最近 [`KEEP_RECENT_UNITS`] 个单元不动。
pub(super) fn slim_old_tool_results(messages: &mut [Value]) -> usize {
    let units = conversation_units(messages);
    let keep_from = units.len().saturating_sub(KEEP_RECENT_UNITS);
    let mut slimmed = 0;
    for unit in units.iter().take(keep_from) {
        for message in &mut messages[unit.clone()] {
            let role = role_of(message);
            let Some(content) = message.get("content").and_then(Value::as_str) else {
                continue;
            };
            let is_slimmable = role == "tool"
                || (role == "user" && content.trim_start().starts_with("<tool_result"))
                || (role == "assistant" && content.contains("操作记录（"));
            if !is_slimmable {
                continue;
            }
            if let Some(next) = slim_tool_content(content) {
                message["content"] = Value::String(next);
                slimmed += 1;
            }
        }
    }
    slimmed
}

pub(super) fn slim_tool_content(content: &str) -> Option<String> {
    let lines: Vec<&str> = content.lines().collect();
    if lines.len() <= SLIM_HEAD_LINES + SLIM_TAIL_LINES + 1 {
        return None;
    }
    let omitted = lines.len() - SLIM_HEAD_LINES - SLIM_TAIL_LINES;
    let mut kept: Vec<String> = Vec::with_capacity(SLIM_HEAD_LINES + SLIM_TAIL_LINES + 1);
    kept.extend(
        lines[..SLIM_HEAD_LINES]
            .iter()
            .map(|line| (*line).to_string()),
    );
    kept.push(format!("…（省略 {omitted} 行）…"));
    kept.extend(
        lines[lines.len() - SLIM_TAIL_LINES..]
            .iter()
            .map(|line| (*line).to_string()),
    );
    Some(kept.join("\n"))
}

/// 从工具结果头行读 `exit="N"`（摘要里要给退出码）。
pub(super) fn exit_code_of(content: &str) -> Option<String> {
    let start = content.find("exit=\"")? + "exit=\"".len();
    let rest = &content[start..];
    let end = rest.find('"')?;
    let code = rest[..end].trim();
    if code.is_empty() {
        None
    } else {
        Some(code.to_string())
    }
}

/// 把一个单元压成一行摘要：`轮次范围 · 工具与命令首行 · 退出码 · 结论行`。
///
/// 用**抽取式**而不是再发一次模型请求：离线可测、零延迟、零费用，也不会
/// 让摘要本身变成新的幻觉来源。
pub(super) fn summary_line(messages: &[Value], start_no: usize, end_no: usize) -> String {
    let mut tools: Vec<String> = Vec::new();
    let mut exits: Vec<String> = Vec::new();
    let mut conclusion = String::new();
    for message in messages {
        let extracted;
        let content = if let Some(text) = message.get("content").and_then(Value::as_str) {
            text
        } else if let Some(parts) = message.get("content").and_then(Value::as_array) {
            let mut text_buf = Vec::new();
            let mut has_media = false;
            for part in parts {
                match part["type"].as_str() {
                    Some("text" | "input_text") => {
                        if let Some(text) = part["text"].as_str() {
                            text_buf.push(text);
                        }
                    }
                    Some("image_url" | "input_image" | "video_url") => {
                        has_media = true;
                    }
                    _ => {}
                }
            }
            extracted = if has_media {
                format!("{} [媒体附件]", text_buf.join(" "))
                    .trim()
                    .to_string()
            } else {
                text_buf.join(" ")
            };
            extracted.as_str()
        } else {
            ""
        };
        match role_of(message) {
            "assistant" => {
                if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let name = call["function"]["name"].as_str().unwrap_or("tool");
                        let args = call["function"]["arguments"].as_str().unwrap_or("");
                        let head = first_line(args, 80);
                        tools.push(if head.is_empty() {
                            name.to_string()
                        } else {
                            format!("{name} {head}")
                        });
                    }
                }
                if !content.trim().is_empty() {
                    conclusion = last_line(content, 120);
                }
            }
            "tool" => {
                if let Some(code) = exit_code_of(content) {
                    exits.push(code);
                }
                if conclusion.is_empty() {
                    conclusion = last_line(content, 120);
                }
            }
            "user" => {
                if conclusion.is_empty() {
                    conclusion = first_line(content, 120);
                }
            }
            _ => {}
        }
    }

    let mut line = format!("第{start_no}-{end_no}段");
    if !tools.is_empty() {
        line.push_str(" · ");
        line.push_str(&tools.join("；"));
    }
    if !exits.is_empty() {
        line.push_str(&format!(" · exit {}", exits.join("/")));
    }
    if !conclusion.is_empty() {
        line.push_str(" · ");
        line.push_str(&conclusion);
    }
    line
}

/// 把摘要行并进**第 0 条 system**（不新增消息）。
///
/// 新增一条 `role: system` 也能表达摘要，但会在 system 与 user 之间插一条
/// 不同角色的消息，且旧的角色序列回归会全部对不上。并进去既不破坏交替，
/// 也让"system 永远保留"这条规则自然覆盖摘要。
pub(super) fn append_summary(conversation: &mut [Value], line: &str) {
    if role_of(&conversation[0]) != "system" {
        return;
    }
    let mut content = conversation[0]["content"]
        .as_str()
        .unwrap_or("")
        .to_string();
    if !content.contains(SUMMARY_PREFIX) {
        content.push_str("\n\n");
        content.push_str(SUMMARY_PREFIX);
    }
    content.push('\n');
    content.push_str(line);
    conversation[0]["content"] = Value::String(content);
}

/// L2：从最旧的完整单元开始折进摘要，直到预算装得下或没有可折的。
///
/// 只保护两处：**最新单元**（这一轮要发的东西）与**最后一条 user**（用户
/// 当前的问题）。被折的单元整组进摘要，不会留下孤立的 `role: tool`。
pub(super) fn fold_old_units(messages: &mut Vec<Value>, budget_tokens: usize) -> usize {
    let mut folded = 0;
    // 摘要段上限：避免折很多短轮次时把 system 自己撑爆，最多占预算的 1/4（下限 2K tokens）。
    let max_summary_tokens = (budget_tokens / 4).max(2048);
    let mut summary_tokens = 0usize;
    loop {
        if conversation_tokens(messages) <= budget_tokens {
            break;
        }
        let Some(last_user) = messages
            .iter()
            .rposition(|message| role_of(message) == "user")
        else {
            break;
        };
        let units = conversation_units(messages);
        let candidate = units
            .iter()
            .enumerate()
            .find(|(index, unit)| {
                *index > 0
                    && unit.end < messages.len()
                    && !(unit.start..unit.end).contains(&last_user)
            })
            .map(|(index, unit)| (index, unit.clone()));
        let Some((_index, unit)) = candidate else {
            break;
        };
        let unit_no = folded + 1;
        let unit_tokens: usize = messages[unit.clone()].iter().map(estimate_tokens).sum();
        let line = summary_line(&messages[unit.clone()], unit_no, unit_no);
        let line_tokens = estimate_text_tokens(&line) + 1;
        // 只有摘要确实比原单元更省且未超出摘要预算时才写入 system，防止越折越胖。
        if line_tokens < unit_tokens && summary_tokens + line_tokens <= max_summary_tokens {
            append_summary(messages, &line);
            summary_tokens += line_tokens;
        }
        messages.drain(unit);
        folded += 1;
    }
    folded
}

/// L3：最后手段，从最旧的单元丢。
///
/// 永久保留：system（第 0 条，摘要也在里面）、最近 [`KEEP_RECENT_UNITS`]
/// 个单元、最后一条 `role: user`。
pub(super) fn drop_old_units(messages: &mut Vec<Value>, budget_tokens: usize) -> usize {
    let mut dropped = 0;
    loop {
        if conversation_tokens(messages) <= budget_tokens {
            break;
        }
        let Some(last_user) = messages
            .iter()
            .rposition(|message| role_of(message) == "user")
        else {
            break;
        };
        let units = conversation_units(messages);
        let keep_from = units.len().saturating_sub(KEEP_RECENT_UNITS);
        let victim = units
            .iter()
            .take(keep_from)
            .find(|unit| unit.start > 0 && !(unit.start..unit.end).contains(&last_user))
            .cloned();
        let Some(unit) = victim else {
            break;
        };
        messages.drain(unit);
        dropped += 1;
    }
    dropped
}

/// 连"最近几单元"都放不下时，只截断最新单元的正文（配对仍然完整）。
pub(super) fn clamp_last_unit(messages: &mut [Value], budget_tokens: usize) {
    let units = conversation_units(messages);
    let Some(last) = units.last().cloned() else {
        return;
    };
    let last_cost: usize = messages[last.clone()].iter().map(estimate_tokens).sum();
    let others = conversation_tokens(messages).saturating_sub(last_cost);
    let remaining = budget_tokens.saturating_sub(others);
    clamp_unit(messages, last, remaining);
}

/// 按 token 预算做**四级降级**：L0 原样 → L1 瘦身 → L2 折叠 → L3 丢弃。
///
/// 顺序固定：L1 最省 token 且不丢语义，L2 只损失细节，L3 才是丢历史。
/// 全程本地纯函数，不为压缩再发一次模型请求（延迟 / 费用 / 不可离线测试）。
pub(crate) fn prune_conversation(
    conversation: &mut Vec<Value>,
    budget_tokens: usize,
) -> PruneReport {
    let before_tokens = conversation_tokens(conversation);
    let mut report = PruneReport {
        before_tokens,
        after_tokens: before_tokens,
        ..Default::default()
    };
    if conversation.len() <= 1 || before_tokens <= budget_tokens {
        return report;
    }

    report.slimmed = slim_old_tool_results(conversation);
    if conversation_tokens(conversation) <= budget_tokens {
        report.after_tokens = conversation_tokens(conversation);
        return report;
    }

    report.folded = fold_old_units(conversation, budget_tokens);
    if conversation_tokens(conversation) <= budget_tokens {
        report.after_tokens = conversation_tokens(conversation);
        return report;
    }

    report.dropped_units = drop_old_units(conversation, budget_tokens);
    clamp_last_unit(conversation, budget_tokens);
    report.after_tokens = conversation_tokens(conversation);
    report
}

/// 明确的"只读"限定词：只约束它所在的这一句。
pub(super) const QUERY_SCOPE_WORDS: &[&str] = &[
    "只查",
    "只看",
    "只列",
    "只要看",
    "只读",
    "不要改",
    "别改",
    "不要动",
    "别动",
    "不要修改",
    "别修改",
    "无需修改",
    "不用改",
];

/// 明确要求改动的动词（中文 + 常见英文）。
pub(super) const MODIFY_WORDS: &[&str] = &[
    "重启",
    "启动",
    "停止",
    "关闭",
    "删除",
    "删掉",
    "移除",
    "修改",
    "改成",
    "改一下",
    "改下",
    "调整",
    "修复",
    "修一下",
    "修好",
    "处理",
    "写入",
    "写到",
    "创建",
    "新建",
    "部署",
    "更新",
    "升级",
    "回滚",
    "清空",
    "清理",
    "清掉",
    "停掉",
    "关掉",
    "杀掉",
    "改掉",
    "换成",
    "覆盖",
    "替换",
    "迁移",
    "扩容",
    "上传",
    "安装",
    "卸载",
    "授权",
    "restart",
    "start",
    "stop",
    "reload",
    "install",
    "uninstall",
    "remove",
    "delete",
    "write",
    "create",
    "deploy",
    "update",
    "upgrade",
    "rollback",
    "chmod",
    "chown",
    "kill",
    "flush",
    "rm ",
];

/// 查询动词 / 查询对象。
pub(super) const QUERY_WORDS: &[&str] = &[
    "查",
    "看",
    "列出",
    "列一下",
    "哪些",
    "状态",
    "日志",
    "有没有",
    "是否",
    "检查",
    "分析",
    "诊断",
    "排查",
    "统计",
    "怎么样",
    "情况",
    "正常",
    "多少",
    "show",
    "list",
    "status",
    "log",
    "check",
    "inspect",
    "docker ps",
    "systemctl status",
    "ps ",
    "top",
    "df ",
    "du ",
    "grep",
    "cat ",
    "find",
];

/// 分句连接词：出现在改动动词前面时，说明它是一条**新的动作**。
pub(super) const ACTION_CONNECTORS: &[&str] = &[
    "然后",
    "接着",
    "之后",
    "最后",
    "顺便",
    "同时",
    "并且",
    "并",
    "再",
    "另外",
    "then ",
    "and then",
    "after that",
];

/// 否定词：紧跟在它后面的动词不是指令。
pub(super) const NEGATIONS: &[&str] = &[
    "不要",
    "别",
    "不用",
    "无需",
    "不需要",
    "禁止",
    "勿",
    "不必",
    "don't",
    "dont",
    "no ",
];

/// 本次任务是否"只查询"（执行器的硬边界：查询范围里写 / 改 / 删会被直接拦下）。
///
/// 判据是**最后一条真人 user 消息**（跳过 `【执行结果】` 这类平台回执）。
pub(crate) fn is_query_only(messages: &[AgentTurn]) -> bool {
    let Some(text) = last_human_text(messages) else {
        return false;
    };
    query_only_request(text)
}

/// 允许用户在对话中动态覆盖本次运行的备份策略（不再写死权限页默认值）。
///
/// 按时间顺序扫描用户消息，最后一条明确指令生效：
/// - 「删除不用备份 / 删除后不要备份 / 关闭删除备份 / 跳过删除备份」→ `before_delete = false`
/// - 「修改不用备份 / 写入不要备份 / 关闭写入前备份」→ `before_write = false`
/// - 「不用备份 / 不要备份 / 跳过备份 / 无需备份 / no backup / skip backup」→ 同时关闭两项
/// - 「先备份再删 / 开启删除备份 / 恢复备份 / 要备份」→ 重新开启对应项
pub(crate) fn resolve_backup_policy(
    mut policy: crate::agent::tools::BackupPolicy,
    messages: &[AgentTurn],
) -> crate::agent::tools::BackupPolicy {
    for turn in messages {
        if turn.role != "user" {
            continue;
        }
        let text = turn.content.trim();
        if text.is_empty() || text.starts_with("【执行结果】") {
            continue;
        }
        let lower = text.to_lowercase();
        for clause in lower.split(['，', '。', '；', ';', '、', '！', '!', '？', '?', '\n', ','])
        {
            let c = clause.trim();
            if c.is_empty() || (!c.contains("备份") && !c.contains("backup")) {
                continue;
            }
            let mentions_delete = c.contains("删除")
                || c.contains("删文件")
                || c.contains("删目录")
                || c.contains("直接删")
                || c.contains("delete");
            let mentions_write = c.contains("修改")
                || c.contains("覆盖")
                || c.contains("写入")
                || c.contains("写文件")
                || c.contains("write");
            let disable = [
                "不用备份",
                "不要备份",
                "无需备份",
                "不需要备份",
                "跳过备份",
                "不备份",
                "不再备份",
                "取消备份",
                "关闭备份",
                "不用先备份",
                "不要先备份",
                "关闭删除前备份",
                "关闭删除备份",
                "关闭删除后备份",
                "删除前不用备份",
                "删除后不用备份",
                "删除后不要备份",
                "删除前不要备份",
                "删除不备份",
                "关闭写入前备份",
                "关闭修改前备份",
                "no backup",
                "skip backup",
                "without backup",
                "disable backup",
                "no delete backup",
            ]
            .iter()
            .any(|needle| c.contains(needle));
            let enable = !disable
                && [
                    "开启删除前备份",
                    "开启删除备份",
                    "打开删除前备份",
                    "打开删除备份",
                    "先备份再删",
                    "删除前要备份",
                    "删除要备份",
                    "开启写入前备份",
                    "开启修改前备份",
                    "先备份再改",
                    "先备份再写",
                    "恢复备份",
                    "开启备份",
                    "打开备份",
                    "还是要备份",
                    "enable backup",
                ]
                .iter()
                .any(|needle| c.contains(needle));

            if disable {
                if mentions_delete && !mentions_write {
                    policy.before_delete = false;
                } else if mentions_write && !mentions_delete {
                    policy.before_write = false;
                } else {
                    policy.before_write = false;
                    policy.before_delete = false;
                }
            } else if enable {
                if mentions_delete && !mentions_write {
                    policy.before_delete = true;
                } else if mentions_write && !mentions_delete {
                    policy.before_write = true;
                } else {
                    policy.before_write = true;
                    policy.before_delete = true;
                }
            }
        }
    }
    policy
}

/// 按**分句**判断这次请求是不是"只查询"。
///
/// 单个关键词的硬判断会把两类真实请求判错：
/// * `只查 A，然后修改 B`：一个"只查"就把整条消息锁成只读，B 永远改不了；
/// * `查一下最近的重启记录`：一个"重启"就把一次纯查询当成改动。
///
/// 所以逐句看：范围词只约束自己那一句；改动动词只有落在"动作位置"（句首、
/// 连接词之后，或前面根本没有查询词）才算指令；被否定的动词不算。任何一句
/// 真的要改，整体就不是只查询 —— 写操作照常走权限与审批，由用户决定。
///
/// 反之，纯查询请求里一句写指令都没有才返回 `true`，执行器据此硬拦写操作，
/// 不让模型"顺手"改；完全没有线索时按修改处理（范围不放大）。
pub(super) fn query_only_request(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut saw_query = false;
    let mut saw_write = false;
    for clause in lower.split(['，', '。', '；', ';', '、', '！', '!', '？', '?', '\n', ','])
    {
        let clause = clause.trim();
        if clause.is_empty() {
            continue;
        }
        // 这一句自己说了"只查 / 只看 / 只读"：里面的动词当宾语，不当指令。
        let scoped = QUERY_SCOPE_WORDS.iter().any(|word| clause.contains(word));
        if QUERY_WORDS.iter().any(|word| clause.contains(word)) {
            saw_query = true;
        }
        if !scoped && write_intent(clause) {
            saw_write = true;
        }
    }
    if saw_write {
        return false;
    }
    if saw_query {
        return true;
    }
    // 没有查询动词，但明确说了"不要动 / 只读"：仍然按只读范围处理。
    [
        "不要动",
        "别动",
        "不要改",
        "别改",
        "只读",
        "不要修改",
        "别修改",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// 这一句里有没有"要改东西"的指令。
pub(super) fn write_intent(clause: &str) -> bool {
    MODIFY_WORDS.iter().any(|verb| {
        clause.match_indices(verb).any(|(at, _)| {
            if negated_at(clause, at) {
                return false;
            }
            // 句首、连接词之后，或前面根本没有查询词：都是在说动作。
            at == 0 || introduced_at(clause, at) || !query_before(clause, at)
        })
    })
}

pub(super) fn query_before(clause: &str, at: usize) -> bool {
    let head = &clause[..at];
    QUERY_WORDS.iter().any(|word| head.contains(word))
}

pub(super) fn introduced_at(clause: &str, at: usize) -> bool {
    let head = clause[..at].trim_end();
    ACTION_CONNECTORS.iter().any(|word| {
        // 连接词后面可能还跟着宾语（`然后把旧日志清掉`），中文按"出现过"判断；
        // 英文（`then `）仍要求紧贴动词，避免 `command ` 里的 `and ` 误伤。
        if word.is_ascii() {
            head.ends_with(word)
        } else {
            head.contains(word)
        }
    })
}

pub(super) fn negated_at(clause: &str, at: usize) -> bool {
    let head = clause[..at].trim_end();
    // `不要再重启` / `别再重启`：中间的"再"不影响否定。
    let head = head.strip_suffix('再').unwrap_or(head);
    NEGATIONS.iter().any(|word| head.ends_with(word))
}

/// 最后一条**真人**用户消息（跳过 `【执行结果】` 这类平台回执）。
pub(super) fn last_human_text(messages: &[AgentTurn]) -> Option<&str> {
    messages
        .iter()
        .rev()
        .find(|turn| {
            turn.role == "user"
                && !turn.content.trim_start().starts_with("【执行结果】")
                && !turn
                    .content
                    .trim_start()
                    .starts_with("【Execution result】")
        })
        .map(|turn| turn.content.as_str())
}

/// 任务目标：最后一条真人用户消息的首行（用量面板显示，截 120 字）。
pub(super) fn task_goal(messages: &[AgentTurn]) -> String {
    let Some(text) = last_human_text(messages) else {
        return String::new();
    };
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    line.chars().take(120).collect()
}

/// 本次请求的构成：系统 / 历史 / 工具各占多少 token。
pub(super) fn context_breakdown(messages: &[Value]) -> ContextBreakdown {
    let mut out = ContextBreakdown::default();
    for message in messages {
        let cost = estimate_tokens(message);
        match role_of(message) {
            "system" => out.system += cost,
            "tool" => out.tools += cost,
            "assistant" if has_tool_calls(message) => out.tools += cost,
            "user"
                if message["content"].as_str().is_some_and(|s| {
                    s.starts_with("<tool_result ") && s.ends_with("</tool_result>")
                }) =>
            {
                out.tools += cost
            }
            _ => out.history += cost,
        }
    }
    out
}

/**
 * 资源级串行：同一台服务器、同一个服务 / 目录 / 文件上的**写操作**排队。
 *
 * 只读查询不参与；不同资源（不同服务、不同路径）仍可并行。锁是进程内的，
 * 覆盖同一条 SSH 连接上的多条对话 —— 这正是"同一服务上两个任务不能同时改"
 * 需要拦住的场景。
 */
// Limit child agents across conversations sharing the same server identity.
pub(super) static CHILD_SLOTS: OnceLock<AsyncMutex<HashMap<String, Arc<tokio::sync::Semaphore>>>> =
    OnceLock::new();
pub(crate) async fn child_slot(session: &str) -> Option<tokio::sync::OwnedSemaphorePermit> {
    let map = CHILD_SLOTS.get_or_init(|| AsyncMutex::new(HashMap::new()));
    let semaphore = {
        let mut guard = map.lock().await;
        guard
            .entry(session.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(3)))
            .clone()
    };
    semaphore.acquire_owned().await.ok()
}

pub(super) static RESOURCE_LOCKS: OnceLock<AsyncMutex<HashMap<String, Arc<AsyncMutex<()>>>>> =
    OnceLock::new();

pub(super) async fn acquire_resource(key: String) -> OwnedMutexGuard<()> {
    let map = RESOURCE_LOCKS.get_or_init(|| AsyncMutex::new(HashMap::new()));
    let lock = {
        let mut guard = map.lock().await;
        guard
            .entry(key)
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    };
    lock.lock_owned().await
}

/// 这次写操作落在哪个资源上：文件路径 > systemd 服务 > docker > 服务器 shell。
///
/// 粗粒度是有意的：拿不准具体资源时宁可多串行一条同服务器的写命令，也不让
/// 两个任务同时改同一处配置。
pub(super) fn resource_key(input: &AgentInput, planned: &PlannedTool) -> String {
    let server = if input.server.is_empty() {
        input.session_id.as_str()
    } else {
        input.server.as_str()
    };
    let resource = planned.path.as_deref().map_or_else(
        || {
            let text = planned.display.to_lowercase();
            if let Some(rest) = text.strip_prefix("systemctl ") {
                let mut parts = rest.split_whitespace();
                let _ = parts.next();
                if let Some(unit) = parts.next() {
                    return format!("service:{unit}");
                }
            }
            if text.starts_with("docker ") {
                return "docker".to_string();
            }
            "shell".to_string()
        },
        // 同一目录下的写操作算同一资源（部署目录、配置目录）。
        |path| match path.rfind('/') {
            Some(0) => "/".to_string(),
            Some(index) => path[..index].to_string(),
            None => path.to_string(),
        },
    );
    format!("{server}\u{1}{resource}")
}

/// 同一次运行的"操作"标识：同一操作只问一次，换个写法也不再问。
///
/// 不直接拿原始命令：`rm /opt/a`、`rm -f /opt/a`、`sudo rm /opt/a` 是同一件事。
/// 先把 `cd … &&` 前缀、`sudo` 与 `-x` 这类参数去掉，再拼命令名与目标。
/// 审批身份。
///
/// * 能可靠解析的归档操作：归档路径、目标目录、覆盖策略（大小写敏感）；
/// * 其他操作：**精确的用户可读命令**，不再去掉参数 / 小写化。Linux 路径与
///   覆盖策略不能靠模糊文本混为一谈。
pub(super) fn operation_signature(planned: &PlannedTool, cwd: &str) -> String {
    // MCP 工具的"同一次操作"必须带上参数：同一个工具查 A 和删 B 不是一件事。
    if let Some(binding) = &planned.mcp {
        return format!(
            "mcp\u{1}{}\u{1}{}\u{1}{}",
            binding.server_id,
            binding.tool,
            serde_json::to_string(&planned.call.args).unwrap_or_default()
        );
    }
    if let Some(archive) = parse_archive_operation(&planned.display, cwd) {
        return archive.signature();
    }
    format!("{}\u{1}{}", planned.call.name, planned.display.trim())
}
