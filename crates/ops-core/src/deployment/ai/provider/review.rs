fn provider_error_code(body: &[u8]) -> Option<String> {
    const KNOWN: &[&str] = &[
        "insufficient_quota",
        "billing_hard_limit_reached",
        "context_length_exceeded",
        "model_not_found",
        "unsupported_country_region_territory",
    ];
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let error = &value["error"];
    let known = ["code", "type"]
        .into_iter()
        .filter_map(|key| error[key].as_str())
        .find(|code| KNOWN.contains(code));
    if let Some(code) = known {
        return Some(code.to_owned());
    }
    // Do not pass through arbitrary parameter paths or echoed user input.
    let param = error["param"].as_str().unwrap_or_default();
    let field = param.split(['[', '.']).next()?;
    let code = error["code"].as_str().unwrap_or_default();
    match (field, code) {
        ("reasoning", _) => Some("invalid_param_reasoning_effort".into()),
        ("input", _) => Some("invalid_param_messages".into()),
        ("max_output_tokens", _) => Some("invalid_param_max_completion_tokens".into()),
        ("tools", "array_above_max_length") => Some("too_many_tools".into()),
        ("tools" | "tool_choice", _) | (_, "invalid_function_parameters") => {
            Some("invalid_tool_definition".into())
        }
        (
            "reasoning_effort"
            | "temperature"
            | "max_tokens"
            | "max_completion_tokens"
            | "messages"
            | "model",
            _,
        ) => Some(format!("invalid_param_{field}")),
        _ => None,
    }
}

fn explicit_balance_error(detail: &str) -> bool {
    let text = detail.to_ascii_lowercase().replace(['_', '-'], " ");
    [
        "余额不足",
        "余额已用完",
        "insufficient balance",
        "insufficient credit",
        "insufficient funds",
        "credit balance is too low",
        "not enough credits",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

#[async_trait]
impl AiAdvisor for OpenAiCompatibleAdvisor {
    fn provider_id(&self) -> String {
        self.config.id.clone()
    }

    fn model(&self) -> String {
        self.config.model.clone()
    }

    async fn review(&self, prompt: &AiPrompt, cancel: &AiCancel) -> AiReviewOutcome {
        let attempts = std::sync::atomic::AtomicU32::new(0);
        let result = self.review_inner(prompt, cancel, &attempts).await;
        AiReviewOutcome {
            result,
            attempts: attempts.load(std::sync::atomic::Ordering::Relaxed).max(1),
        }
    }

    async fn draft(&self, prompt: &AiPrompt, cancel: &AiCancel) -> AiDraftOutcome {
        let attempts = std::sync::atomic::AtomicU32::new(0);
        let draft = self.draft_inner(prompt, cancel, &attempts).await;
        AiDraftOutcome {
            draft,
            attempts: attempts.load(std::sync::atomic::Ordering::Relaxed).max(1),
        }
    }
}

impl OpenAiCompatibleAdvisor {
    async fn review_inner(
        &self,
        prompt: &AiPrompt,
        cancel: &AiCancel,
        attempts: &std::sync::atomic::AtomicU32,
    ) -> Result<AiSuggestion, AiProviderError> {
        // 调用模型**之前**也检查一次：任务可能在准备阶段就被取消了。
        if cancel.is_cancelled() {
            return Err(AiProviderError::Cancelled);
        }
        let body = serde_json::json!({
            "messages": [
                {"role": "system", "content": prompt.system},
                {"role": "user", "content": render_prompt(prompt)},
            ],
        });
        let (_, bytes, _) = self
            .post_chat(
                &body,
                Some(self.budget.max_output_tokens),
                true,
                None,
                cancel,
                attempts,
            )
            .await?;

        // 答复到手、还没解析时也可能被取消 —— 此时不该再往下走。
        if cancel.is_cancelled() {
            return Err(AiProviderError::Cancelled);
        }

        let content = extract_content(&bytes).ok_or_else(|| AiProviderError::RejectedContent {
            reason: "模型响应里没有可用的文本内容".to_string(),
            kind: AiRejectionKind::Other,
        })?;

        parse_suggestion(&content).map_err(|failure| AiProviderError::RejectedContent {
            reason: failure.reason.clone(),
            kind: failure.kind,
        })
    }

    /// 让模型产出部署草案（`draft` 的实现体）。
    ///
    /// 与 [`Self::review_inner`] 的关键区别：**不共用宽松解析器**。
    /// 草案必须是严格 Schema 的 JSON —— 未知字段、缺字段、包裹在 markdown 代码块里
    /// 都判为 `RejectedContent`，绝不"尽力修复"。理由：部署草案会直接变成计划图，
    /// 这里放过一个字段歧义，后面就没有第二道确定性校验能兜住。
    async fn draft_inner(
        &self,
        prompt: &AiPrompt,
        cancel: &AiCancel,
        attempts: &std::sync::atomic::AtomicU32,
    ) -> Result<crate::deployment::planner::AiDeploymentDraft, AiProviderError> {
        // 调用模型之前先看一次：任务可能在准备阶段就被取消。
        if cancel.is_cancelled() {
            return Err(AiProviderError::Cancelled);
        }
        let body = serde_json::json!({
            "messages": [
                {"role": "system", "content": prompt.system},
                {"role": "user", "content": render_prompt(prompt)},
            ],
        });
        let (_, bytes, _) = self
            .post_chat(
                &body,
                Some(self.budget.max_output_tokens),
                true,
                None,
                cancel,
                attempts,
            )
            .await?;
        // 答复到手、还没解析时也可能被取消。
        if cancel.is_cancelled() {
            return Err(AiProviderError::Cancelled);
        }
        let content = extract_content(&bytes).ok_or_else(|| AiProviderError::RejectedContent {
            reason: "模型响应里没有可用的文本内容".to_string(),
            kind: AiRejectionKind::Other,
        })?;
        serde_json::from_str::<crate::deployment::planner::AiDeploymentDraft>(&content).map_err(
            |error| AiProviderError::RejectedContent {
                reason: format!("部署草案不符合严格 Schema：{error}"),
                kind: AiRejectionKind::InvalidJson,
            },
        )
    }
}

// -- 响应解析（纯函数，全部有单测）-------------------------------------------

/// 从 OpenAI 兼容响应里取出模型文本。
pub fn extract_content(bytes: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Response {
        #[serde(default)]
        choices: Vec<Choice>,
    }
    #[derive(Deserialize)]
    struct Choice {
        #[serde(default)]
        message: Option<Message>,
        #[serde(default)]
        text: Option<String>,
    }
    #[derive(Deserialize)]
    struct Message {
        #[serde(default)]
        content: Option<String>,
    }

    let parsed: Response = serde_json::from_slice(bytes).ok()?;
    let choice = parsed.choices.into_iter().next()?;
    choice
        .message
        .and_then(|message| message.content)
        .or(choice.text)
}

/// 把模型答复解析成 [`AiSuggestion`]，失败时给出**分类**。
pub fn parse_suggestion(content: &str) -> Result<AiSuggestion, AiReviewFailure> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(failure("模型返回了空内容", AiRejectionKind::Empty));
    }
    if trimmed.contains("```") {
        return Err(failure(
            "模型返回了 Markdown 代码块：只接受纯 JSON",
            AiRejectionKind::Markdown,
        ));
    }
    let json = extract_json_object(trimmed).ok_or_else(|| {
        failure(
            "模型返回的内容里找不到 JSON 对象（只接受 JSON）",
            AiRejectionKind::InvalidJson,
        )
    })?;

    let raw: RawSuggestion = serde_json::from_str(json).map_err(|error| {
        let text = error.to_string();
        if text.contains("unknown field") {
            failure(
                &format!("模型返回了未知字段：{text}"),
                AiRejectionKind::UnknownField,
            )
        } else {
            failure(
                &format!("模型返回的 JSON 结构不符合约定：{text}"),
                AiRejectionKind::InvalidJson,
            )
        }
    })?;

    Ok(raw.into_suggestion())
}

fn failure(reason: &str, kind: AiRejectionKind) -> AiReviewFailure {
    AiReviewFailure {
        reason: reason.to_string(),
        kind,
    }
}

/// 严格结构：**多一个字段就是错误**（模型不许自创字段）。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
struct RawSuggestion {
    #[serde(default)]
    notes: Vec<RawNote>,
    #[serde(default)]
    alternatives: Vec<String>,
    #[serde(default)]
    open_questions: Vec<String>,
    #[serde(default)]
    knowledge_citations: Vec<RawCitation>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
struct RawNote {
    text: String,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    evidence_ids: Vec<String>,
    /// 数字或字符串都接受（模型经常把 85 写成 "85"），取值会被夹到 0-100。
    #[serde(default)]
    confidence: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
struct RawCitation {
    knowledge_id: String,
    /// 数字或字符串（系统知识是 `kb-2026.09.1`）。
    version: serde_json::Value,
    #[serde(default)]
    note: Option<String>,
}

impl RawSuggestion {
    fn into_suggestion(self) -> AiSuggestion {
        AiSuggestion {
            notes: self
                .notes
                .into_iter()
                .map(|note| AiNote {
                    text: note.text,
                    target: note.target,
                    evidence_ids: note.evidence_ids,
                    confidence: note.confidence.as_ref().and_then(parse_confidence),
                })
                .collect(),
            alternatives: self.alternatives,
            open_questions: self.open_questions,
            knowledge_citations: self
                .knowledge_citations
                .into_iter()
                .map(|citation| AiCitation {
                    knowledge_id: citation.knowledge_id,
                    version: value_to_text(&citation.version),
                    note: citation.note,
                })
                .collect(),
        }
    }
}

fn parse_confidence(value: &serde_json::Value) -> Option<u8> {
    let number = match value {
        serde_json::Value::Number(number) => number.as_f64()?,
        serde_json::Value::String(text) => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if !number.is_finite() {
        return None;
    }
    Some(number.clamp(0.0, 100.0).round() as u8)
}

fn value_to_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.trim().to_string(),
        serde_json::Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

/// 从（可能夹着解释性文字的）文本里抠出第一个**完整的** JSON 对象。
///
/// 用花括号配对而不是"找第一个 { 与最后一个 }"：后者在模型多说一句话时
/// 会把无关内容并进 JSON，反而制造出一个更奇怪的解析错误。
pub fn extract_json_object(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let start = text.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, byte) in bytes[start..].iter().enumerate() {
        let ch = *byte as char;
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let end = start + offset + 1;
                    return text.get(start..end);
                }
            }
            _ => {}
        }
    }
    None
}

/// 服务端错误信息脱敏：抹掉 API Key、常见的密钥样式，压平空白并截断。
pub fn sanitize_server_message(raw: &str, api_key: &str) -> String {
    let mut text = raw.to_string();
    if !api_key.is_empty() {
        text = text.replace(api_key, "<redacted>");
    }
    text = redact_key_like(&text);
    let flattened: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let collapsed = flattened.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(200).collect();
    if truncated.is_empty() {
        "（服务端没有给出可读信息）".to_string()
    } else {
        truncated
    }
}

/// 把像密钥的片段打掉：`sk-xxxx`、`Bearer xxxx`、长十六进制串。
fn redact_key_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // `Bearer`/`authorization:` 后面的**下一个**词也要抹掉 ——
    // 按空格切分后它们是独立的一个 token，只判断前缀会漏掉那个真正的密钥。
    let mut redact_next = false;
    for token in text.split_inclusive(char::is_whitespace) {
        let body = token.trim_end();
        let suffix = &token[body.len()..];
        let lower = body.to_ascii_lowercase();
        let looks_like_key = body.starts_with("sk-")
            || lower.starts_with("api-key")
            || (body.len() >= 32 && body.chars().all(|ch| ch.is_ascii_hexdigit()));
        let is_bearer_marker = lower.trim_end_matches(':') == "bearer"
            || lower == "authorization:"
            || lower == "api-key:";
        if looks_like_key || redact_next || is_bearer_marker {
            out.push_str("<redacted>");
            redact_next = is_bearer_marker;
        } else {
            out.push_str(body);
        }
        out.push_str(suffix);
    }
    out
}

fn mentions_response_format(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .to_ascii_lowercase()
        .contains("response_format")
}

fn retry_after_seconds(response: &reqwest::Response) -> Option<u64> {
    response
        .headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

fn map_reqwest(error: reqwest::Error) -> AiProviderError {
    if error.is_timeout() {
        return AiProviderError::Timeout;
    }
    if error.is_connect() {
        return AiProviderError::Network(format!("连接失败：{}", short(&error.to_string())));
    }
    AiProviderError::Network(short(&error.to_string()))
}

fn short(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(160).collect()
}

fn elapsed_ms(started: Instant) -> i64 {
    i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)
}

/// 供测试复用：把"像密钥的东西"打掉的行为直接可测。
pub fn redact_for_tests(text: &str) -> String {
    redact_key_like(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_requires_an_explicit_provider_message() {
        assert!(explicit_balance_error("账户余额不足"));
        assert!(explicit_balance_error("Insufficient_Balance"));
        assert!(!explicit_balance_error("insufficient_quota"));
        assert!(!explicit_balance_error("HTTP 429 too many requests"));
    }

    /// 整行中文解码：SSE 累积到换行后才解，汉字不会被切成两半。
    #[test]
    fn sse_line_decodes_whole_chinese_text() {
        let mut full = String::new();
        let line = "data: {\"choices\":[{\"delta\":{\"content\":\"你好，世界\"}}]}\n".as_bytes();
        let delta = OpenAiCompatibleAdvisor::parse_sse_line(line, 200, &mut full, &mut None)
            .expect("可解析");
        assert_eq!(delta.as_deref(), Some("你好，世界"));
        assert_eq!(full, "你好，世界");
    }

    /// 供应商的错误事件要带回原因，不能静默当成"没有正文"。
    #[test]
    fn sse_line_reports_provider_errors() {
        let mut full = String::new();
        let line = "data: {\"error\":{\"message\":\"context length exceeded\"}}".as_bytes();
        let error = OpenAiCompatibleAdvisor::parse_sse_line(line, 200, &mut full, &mut None)
            .expect_err("错误事件应当失败");
        assert!(error.user_message().contains("context length exceeded"));
    }

    /// `[DONE]`、注释行、非 `data:` 行都不产生正文。
    #[test]
    fn chat_sse_accepts_compatibility_message_once() {
        let mut full = String::new();
        let line = br#"data: {"choices":[{"message":{"content":"reply"}}]}"#;
        for _ in 0..2 {
            OpenAiCompatibleAdvisor::parse_sse_line(line, 200, &mut full, &mut None).unwrap();
        }
        assert_eq!(full, "reply");
    }

    #[test]
    fn sse_line_ignores_done_and_noise() {
        let mut full = String::new();
        for line in [
            &b"data: [DONE]"[..],
            &b": keep-alive"[..],
            &b"event: message"[..],
            &b"data: "[..],
        ] {
            let delta = OpenAiCompatibleAdvisor::parse_sse_line(line, 200, &mut full, &mut None)
                .expect("可解析");
            assert!(
                delta.is_none(),
                "不应产生正文: {}",
                String::from_utf8_lossy(line)
            );
        }
        assert!(full.is_empty());
    }
}
