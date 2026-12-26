/// 正在等用户确认的那一条操作。
///
/// 它跟着快照走，所以**刷新 / 收起再进来 / 关掉 WebView 重开**之后，界面仍能
/// 把确认条原样画出来，并把 `call_id` 交回 `agent_approve`。没有它，重进时只
/// 会看到一步卡在 `waiting`，却没有任何按钮能推进 —— 只能等 5 分钟超时。
/// AI 向用户提问时给出的一个选项。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
}

/// 模型发出的 `ask_user` 参数。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskUserDraft {
    pub question: String,
    pub kind: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default, alias = "allow_custom")]
    pub allow_custom: bool,
}

/// 用户提交的回答：选项 ID + 可选自定义文字。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    #[serde(default)]
    pub selected: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

/// 正在等用户回答的问题。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingQuestion {
    pub question_id: String,
    pub task_id: String,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub server_id: Option<String>,
    pub question: String,
    /// `single` / `multi`
    pub kind: String,
    pub options: Vec<QuestionOption>,
    pub allow_custom: bool,
    /// 等待截止时刻（毫秒时间戳）；界面可据此显示剩余时间。
    pub deadline: i64,
}

impl PendingQuestion {
    /// 校验并规范化一次回答。空自定义、重复选项、单单选多选等都在这里拦。
    pub fn validate_answer(
        &self,
        selected: &[String],
        custom: Option<&str>,
    ) -> Result<QuestionAnswer, String> {
        let custom = custom
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if custom.is_some() && !self.allow_custom {
            return Err("这个问题不允许自定义回答".to_string());
        }
        let mut ids: Vec<String> = Vec::new();
        for id in selected {
            let id = id.trim();
            if id.is_empty() {
                continue;
            }
            if !self.options.iter().any(|option| option.id == id) {
                return Err(format!("选项 {id} 不属于这个问题"));
            }
            if !ids.iter().any(|known| known == id) {
                ids.push(id.to_string());
            }
        }
        match self.kind.as_str() {
            "single" => {
                if let Some(custom) = &custom {
                    if !ids.is_empty() {
                        return Err("单选只能选择一个预设选项，或填写自定义内容".to_string());
                    }
                    return Ok(QuestionAnswer {
                        selected: Vec::new(),
                        custom: Some(custom.clone()),
                    });
                }
                if ids.len() != 1 {
                    return Err("请选择一个选项，或填写自定义内容".to_string());
                }
            }
            "multi" => {
                if ids.is_empty() && custom.is_none() {
                    return Err("请至少选择一个选项，或填写自定义内容".to_string());
                }
            }
            _ => return Err("问题的选择类型不合法".to_string()),
        }
        Ok(QuestionAnswer {
            selected: ids,
            custom,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApproval {
    pub call_id: String,
    pub step_index: u32,
    /// 归属：审批只能对这个对话 / 服务器 / 本次运行 / 这一条操作生效。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub run_id: String,
    pub step_id: String,
    /// 规范化后的操作目标（工具名 + 目标）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// 本次调用的规范化参数（JSON 文本）；参数变化时旧审批不能复用。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub params: String,
    pub tool: String,
    pub path: Option<String>,
    pub risk: String,
    /// 用户可读的命令（确认卡"命令"一栏）。
    pub command: String,
    /// 实际执行脚本（含 `cd` 包装与内部标记，只在详情里展开）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// 一句话操作摘要（确认卡首屏第一行）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub impact: Option<String>,
    /// 写文件时的备份路径与回滚命令：确认前就能看到改坏了怎么退。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback: Option<String>,
    /// 待确认预览的变更记录标识：确认卡据此打开「查看变更」。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_id: Option<String>,
    pub cwd: String,
    /// 等待确认的截止时刻（毫秒时间戳，= 挂起时刻 + APPROVAL_SECONDS）。
    /// 界面倒计时以它为准：重进恢复的确认卡可能只剩几秒，不能重新起算。
    pub deadline: i64,
}

/// 模型输出里的一条原始工具块。参数还没解析：JSON 不合法时要回一句
/// "参数不是合法 JSON"给模型，而不是丢掉整条调用。
#[derive(Debug, Clone, PartialEq)]
pub struct RawToolCall {
    pub name: String,
    pub body: String,
}

/// 从模型输出里解出**全部**工具块（一条回复可以要求执行多条命令）。
pub fn parse_tool_calls(text: &str) -> Vec<RawToolCall> {
    let mut calls = Vec::new();
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find("<tool") {
        let start = cursor + offset;
        let Some(header_end_offset) = text[start..].find('>') else {
            break;
        };
        let header_end = start + header_end_offset;
        let header = &text[start..header_end];
        let Some(name) = attribute(header, "name") else {
            cursor = header_end + 1;
            continue;
        };
        let Some(body_end_offset) = text[header_end..].find("</tool>") else {
            // 没有收尾标签：把剩余内容当成本次调用的参数，交给 JSON 解析报错。
            let body = text[header_end + 1..].trim().to_string();
            if !name.is_empty() {
                calls.push(RawToolCall { name, body });
            }
            break;
        };
        let body = text[header_end + 1..header_end + body_end_offset]
            .trim()
            .to_string();
        if !name.is_empty() {
            calls.push(RawToolCall { name, body });
        }
        cursor = header_end + body_end_offset + "</tool>".len();
    }
    if !calls.is_empty() {
        return calls;
    }
    // 兼容模型自己的工具调用标记（见 `parse_invoke_calls`）。
    parse_invoke_calls(text)
}

/// 第二种（兼容）格式：`invoke name="工具名"` + 紧随其后的 JSON 对象。
///
/// 典型形态（部分 deepseek 系模型）：
/// `<|DSL|calls><|DSL|invoke name="run_shell">{"command":"pwd"}`。
/// 这里不去猜某个厂商的特殊 token，只认 `invoke name="..."` 这个锚点：它几乎
/// 不会出现在正常回答里，却稳定出现在这类调用标记中。
fn parse_invoke_calls(text: &str) -> Vec<RawToolCall> {
    let mut calls = Vec::new();
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find("invoke name=\"") {
        let name_start = cursor + offset + "invoke name=\"".len();
        let Some(end) = text[name_start..].find('"') else {
            break;
        };
        let name = text[name_start..name_start + end].trim().to_string();
        let after = name_start + end + 1;
        match json_object_at(text, after) {
            Some((body, next)) => {
                if !name.is_empty() {
                    calls.push(RawToolCall { name, body });
                }
                cursor = next;
            }
            None => cursor = after,
        }
    }
    calls
}
