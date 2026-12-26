//! OpenAI-compatible chat completions client with streaming, tool calls and
//! cancellation.
//!
//! The client validates the base URL, never follows redirects and keeps the
//! API key only in memory. Errors are formatted through the shared redactor so
//! provider responses cannot leak credentials into UI notices or logs.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use rust_ops_common::redact::redact_str;

/// Default request timeout when the caller does not specify one.
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 120;
/// Maximum characters of an error response body that are parsed for messages.
const ERROR_BODY_LIMIT: usize = 8 * 1024;

/// Connection settings for one provider invocation.
#[derive(Clone)]
pub struct AiClientConfig {
    /// OpenAI-compatible base URL, e.g. `https://api.openai.com/v1`.
    pub base_url: String,
    /// Model identifier.
    pub model: String,
    /// API key, kept only in memory.
    pub api_key: String,
    /// Whether plain HTTP endpoints are allowed.
    pub allow_insecure_http: bool,
    /// Total request timeout in seconds.
    pub timeout_seconds: u64,
}

impl fmt::Debug for AiClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiClientConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// One function call requested by the model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCall {
    /// Provider-assigned call identifier.
    pub id: String,
    /// Function name.
    pub name: String,
    /// Raw JSON arguments string exactly as produced by the model.
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireToolCall {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: WireFunction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireFunction {
    name: String,
    arguments: String,
}

/// One turn sent to the chat completions endpoint.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatTurn {
    /// `system`, `user`, `assistant` or `tool`.
    pub role: String,
    /// Message text.
    pub content: String,
    /// Native assistant tool calls, replayed verbatim in later turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    /// Tool call id this `tool` turn answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatTurn {
    /// Builds a turn from role/content strings.
    pub fn new(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    /// Builds an assistant turn that requested native tool calls.
    pub fn assistant_tool_calls(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: "assistant".to_owned(),
            content: content.into(),
            tool_calls: Some(tool_calls),
            tool_call_id: None,
        }
    }

    /// Builds a `tool` turn carrying one real execution result.
    pub fn tool_result(call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_owned(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: Some(call_id.into()),
        }
    }

    fn to_wire(&self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "role": self.role,
            "content": self.content,
        });
        if let Some(tool_calls) = &self.tool_calls {
            value["tool_calls"] = serde_json::json!(tool_calls
                .iter()
                .map(|call| WireToolCall {
                    id: call.id.clone(),
                    kind: "function".to_owned(),
                    function: WireFunction {
                        name: call.name.clone(),
                        arguments: call.arguments.clone(),
                    },
                })
                .collect::<Vec<_>>());
        }
        if let Some(call_id) = &self.tool_call_id {
            value["tool_call_id"] = serde_json::json!(call_id);
        }
        value
    }
}

/// Token accounting reported by the provider when available.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Prompt tokens.
    pub prompt_tokens: u64,
    /// Completion tokens.
    pub completion_tokens: u64,
    /// Total tokens.
    pub total_tokens: u64,
}

/// Successful chat reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatReply {
    /// Accumulated assistant content.
    pub content: String,
    /// Model that produced the reply.
    pub model: String,
    /// Native tool calls requested by the model, if any.
    pub tool_calls: Vec<ToolCall>,
    /// Provider finish reason (`stop`, `tool_calls`, `length`, …).
    pub finish_reason: Option<String>,
    /// Token usage when the provider reported it.
    pub usage: Option<TokenUsage>,
}

/// Client errors with sanitized user-facing messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    /// Configuration is missing or invalid.
    #[error("{0}")]
    InvalidConfig(String),
    /// Transport-level failure.
    #[error("网络请求失败：{0}")]
    Network(String),
    /// Request exceeded its timeout.
    #[error("请求超时，请稍后重试")]
    Timeout,
    /// Caller cancelled the request.
    #[error("请求已取消")]
    Cancelled,
    /// Provider returned a non-success status or error event.
    #[error("模型服务返回错误（HTTP {status}）：{detail}")]
    Http {
        /// HTTP status code.
        status: u16,
        /// Sanitized detail message.
        detail: String,
    },
    /// Provider returned an empty completion.
    #[error("模型返回了空回复（没有正文内容）")]
    EmptyReply,
    /// The stream ended before a terminator (`[DONE]` or `finish_reason`) was
    /// observed; partial output must not be treated as a complete reply.
    #[error("模型响应在完成前中断，已接收的内容不能视为完整回复")]
    IncompleteStream,
}

impl AiError {
    /// Returns a redaction-safe message for display.
    pub fn user_message(&self) -> String {
        redact_str(&self.to_string())
    }
}

/// Validated OpenAI-compatible HTTP client.
pub struct OpenAiClient {
    config: AiClientConfig,
    base_url: String,
    http: reqwest::Client,
}

impl fmt::Debug for OpenAiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiClient")
            .field("base_url", &self.base_url)
            .field("model", &self.config.model)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl OpenAiClient {
    /// Validates configuration and builds the HTTP client.
    pub fn new(config: AiClientConfig) -> Result<Self, AiError> {
        if config.model.trim().is_empty() {
            return Err(AiError::InvalidConfig("模型名不能为空".to_owned()));
        }
        if config.api_key.trim().is_empty() {
            return Err(AiError::InvalidConfig(
                "还没有保存可用的 API Key，请在设置中填写".to_owned(),
            ));
        }
        let base_url = validate_base_url(&config.base_url, config.allow_insecure_http)?;
        let timeout = if config.timeout_seconds == 0 {
            DEFAULT_TIMEOUT_SECONDS
        } else {
            config.timeout_seconds
        };
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(timeout))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Rust-OPS/native")
            .build()
            .map_err(|error| AiError::Network(error.to_string()))?;
        Ok(Self {
            base_url,
            config,
            http,
        })
    }

    /// Model identifier configured for this client.
    pub fn model(&self) -> &str {
        &self.config.model
    }

    /// Lists model identifiers exposed by the provider's `/models` endpoint.
    pub async fn list_models(&self, cancel: &CancellationToken) -> Result<Vec<String>, AiError> {
        let target = models_url(&self.base_url);
        let request = self
            .http
            .get(target)
            .bearer_auth(&self.config.api_key)
            .header("Accept", "application/json")
            .send();
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(AiError::Cancelled),
            result = request => result.map_err(map_transport_error)?,
        };
        let status = response.status().as_u16();
        let bytes = tokio::select! {
            _ = cancel.cancelled() => return Err(AiError::Cancelled),
            result = response.bytes() => result.map_err(map_transport_error)?,
        };
        if !(200..300).contains(&status) {
            return Err(status_error(status, &bytes));
        }
        let payload: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| AiError::Http {
                status,
                detail: format!("响应不是合法 JSON：{error}"),
            })?;
        let models = payload["data"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item["id"].as_str().map(str::to_owned))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(models)
    }

    /// Streams a plain chat completion, invoking `on_delta` for each text chunk.
    pub async fn chat_stream<F>(
        &self,
        messages: Vec<ChatTurn>,
        cancel: &CancellationToken,
        on_delta: F,
    ) -> Result<ChatReply, AiError>
    where
        F: FnMut(&str),
    {
        self.chat_stream_with_tools(messages, None, cancel, on_delta)
            .await
    }

    /// Streams a chat completion with optional native function definitions.
    ///
    /// Text deltas are forwarded through `on_delta`; tool call arguments are
    /// accumulated across chunks and returned only once the stream completes.
    /// A stream that ends without `[DONE]` or a `finish_reason` is rejected so
    /// a dropped connection can never masquerade as a complete reply.
    pub async fn chat_stream_with_tools<F>(
        &self,
        messages: Vec<ChatTurn>,
        tools: Option<serde_json::Value>,
        cancel: &CancellationToken,
        mut on_delta: F,
    ) -> Result<ChatReply, AiError>
    where
        F: FnMut(&str),
    {
        let mut body = serde_json::json!({
            "model": self.config.model,
            "messages": messages.iter().map(ChatTurn::to_wire).collect::<Vec<_>>(),
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        if let Some(tools) = tools {
            body["tools"] = tools;
            body["tool_choice"] = serde_json::json!("auto");
        }
        let target = completions_url(&self.base_url);
        let request = self
            .http
            .post(target)
            .bearer_auth(&self.config.api_key)
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream")
            .json(&body)
            .send();
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(AiError::Cancelled),
            result = request => result.map_err(map_transport_error)?,
        };

        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let bytes = response.bytes().await.unwrap_or_default();
            return Err(status_error(status, &bytes));
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if content_type.contains("application/json") {
            let bytes = tokio::select! {
                _ = cancel.cancelled() => return Err(AiError::Cancelled),
                result = response.bytes() => result.map_err(map_transport_error)?,
            };
            let payload: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| AiError::Http {
                    status,
                    detail: format!("响应不是合法 JSON：{error}"),
                })?;
            return parse_json_reply(status, &payload, &self.config.model, &mut on_delta);
        }

        let mut stream = response.bytes_stream();
        let mut pending: Vec<u8> = Vec::new();
        let mut state = StreamState::default();
        loop {
            let chunk = tokio::select! {
                _ = cancel.cancelled() => return Err(AiError::Cancelled),
                next = stream.next() => next,
            };
            let Some(chunk) = chunk else { break };
            let bytes = chunk.map_err(map_transport_error)?;
            pending.extend_from_slice(&bytes);
            while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = pending.drain(..=position).collect();
                parse_sse_line(&line, status, &mut state, &mut on_delta)?;
            }
        }
        if !pending.is_empty() {
            parse_sse_line(&pending, status, &mut state, &mut on_delta)?;
        }
        state.finish(status, &self.config.model)
    }
}

#[derive(Debug, Clone, Default)]
struct StreamToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Default)]
struct StreamState {
    content: String,
    tool_calls: BTreeMap<usize, StreamToolCall>,
    finish_reason: Option<String>,
    usage: Option<TokenUsage>,
    saw_done: bool,
}

impl StreamState {
    fn finish(mut self, status: u16, model: &str) -> Result<ChatReply, AiError> {
        if !self.saw_done && self.finish_reason.is_none() {
            return Err(AiError::IncompleteStream);
        }
        let _ = status;
        let mut tool_calls = Vec::new();
        for (index, call) in &self.tool_calls {
            if call.name.trim().is_empty() {
                continue;
            }
            let id = if call.id.trim().is_empty() {
                format!("call-{index}")
            } else {
                call.id.clone()
            };
            let arguments = if call.arguments.trim().is_empty() {
                "{}".to_owned()
            } else {
                call.arguments.clone()
            };
            tool_calls.push(ToolCall {
                id,
                name: call.name.clone(),
                arguments,
            });
        }
        if self.content.trim().is_empty() && tool_calls.is_empty() {
            return Err(AiError::EmptyReply);
        }
        Ok(ChatReply {
            content: std::mem::take(&mut self.content),
            model: model.to_owned(),
            tool_calls,
            finish_reason: self.finish_reason.take(),
            usage: self.usage.take(),
        })
    }
}

fn parse_json_reply<F>(
    status: u16,
    payload: &serde_json::Value,
    model: &str,
    on_delta: &mut F,
) -> Result<ChatReply, AiError>
where
    F: FnMut(&str),
{
    if let Some(message) = payload["choices"][0]["error"]["message"].as_str() {
        return Err(AiError::Http {
            status,
            detail: redact_str(message),
        });
    }
    if let Some(error) = payload.get("error") {
        let detail = error
            .get("message")
            .and_then(|message| message.as_str())
            .unwrap_or("模型返回了错误");
        return Err(AiError::Http {
            status,
            detail: redact_str(detail),
        });
    }
    let message = &payload["choices"][0]["message"];
    let content = message["content"].as_str().unwrap_or("").to_owned();
    let mut tool_calls = Vec::new();
    if let Some(items) = message["tool_calls"].as_array() {
        for (index, item) in items.iter().enumerate() {
            let name = item["function"]["name"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_owned();
            if name.is_empty() {
                continue;
            }
            let arguments = match &item["function"]["arguments"] {
                serde_json::Value::String(text) => text.clone(),
                value if value.is_object() => value.to_string(),
                _ => "{}".to_owned(),
            };
            let id = item["id"]
                .as_str()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("call-{index}"));
            tool_calls.push(ToolCall {
                id,
                name,
                arguments,
            });
        }
    }
    if content.is_empty() && tool_calls.is_empty() {
        return Err(AiError::EmptyReply);
    }
    if !content.is_empty() {
        on_delta(&content);
    }
    Ok(ChatReply {
        content,
        model: model.to_owned(),
        tool_calls,
        finish_reason: payload["choices"][0]["finish_reason"]
            .as_str()
            .map(str::to_owned),
        usage: parse_usage(&payload["usage"]),
    })
}

fn parse_usage(value: &serde_json::Value) -> Option<TokenUsage> {
    let object = value.as_object()?;
    let read = |key: &str| object.get(key).and_then(|item| item.as_u64());
    let prompt = read("prompt_tokens");
    let completion = read("completion_tokens");
    let total = read("total_tokens");
    if prompt.is_none() && completion.is_none() && total.is_none() {
        return None;
    }
    let prompt_tokens = prompt.unwrap_or(0);
    let completion_tokens = completion.unwrap_or(0);
    Some(TokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens: total.unwrap_or(prompt_tokens + completion_tokens),
    })
}

fn parse_sse_line<F>(
    line: &[u8],
    status: u16,
    state: &mut StreamState,
    on_delta: &mut F,
) -> Result<(), AiError>
where
    F: FnMut(&str),
{
    let text = String::from_utf8_lossy(line);
    let text = text.trim();
    let Some(data) = text.strip_prefix("data:") else {
        return Ok(());
    };
    let data = data.trim();
    if data.is_empty() {
        return Ok(());
    }
    if data == "[DONE]" {
        state.saw_done = true;
        return Ok(());
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
        // Gateways occasionally send non-JSON keep-alive payloads; ignoring
        // them keeps the stream alive, while the terminator check still
        // rejects genuinely truncated streams.
        return Ok(());
    };
    if let Some(error) = value.get("error") {
        let detail = error
            .get("message")
            .and_then(|message| message.as_str())
            .unwrap_or("模型返回了错误事件");
        return Err(AiError::Http {
            status,
            detail: redact_str(detail),
        });
    }
    if let Some(usage) = parse_usage(&value["usage"]) {
        state.usage = Some(usage);
    }
    let Some(choice) = value["choices"].get(0) else {
        return Ok(());
    };
    if let Some(message) = choice["error"]["message"].as_str() {
        return Err(AiError::Http {
            status,
            detail: redact_str(message),
        });
    }
    if let Some(reason) = choice["finish_reason"].as_str() {
        state.finish_reason = Some(reason.to_owned());
    }
    let delta = &choice["delta"];
    if let Some(items) = delta["tool_calls"].as_array() {
        for (position, item) in items.iter().enumerate() {
            let index = item["index"].as_u64().unwrap_or(position as u64) as usize;
            let entry = state.tool_calls.entry(index).or_default();
            if let Some(id) = item["id"].as_str().filter(|id| !id.is_empty()) {
                entry.id = id.to_owned();
            }
            if let Some(name) = item["function"]["name"]
                .as_str()
                .filter(|name| !name.is_empty())
            {
                entry.name.push_str(name);
            }
            if let Some(arguments) = item["function"]["arguments"].as_str() {
                entry.arguments.push_str(arguments);
            }
        }
    }
    if let Some(content) = delta["content"].as_str() {
        if !content.is_empty() {
            state.content.push_str(content);
            on_delta(content);
        }
    }
    Ok(())
}

/// Validates and normalizes a provider base URL.
pub fn validate_base_url(raw: &str, allow_insecure_http: bool) -> Result<String, AiError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(AiError::InvalidConfig("接口地址不能为空".to_owned()));
    }
    let parsed = url::Url::parse(raw)
        .map_err(|error| AiError::InvalidConfig(format!("接口地址不是合法 URL：{error}")))?;
    match parsed.scheme() {
        "https" => {}
        "http" => {
            if !allow_insecure_http {
                return Err(AiError::InvalidConfig(
                    "接口地址使用明文 HTTP，需要在设置中明确允许不安全 HTTP".to_owned(),
                ));
            }
        }
        other => {
            return Err(AiError::InvalidConfig(format!(
                "不支持的接口协议：{other}（仅支持 http/https）"
            )));
        }
    }
    if parsed.host_str().is_none() {
        return Err(AiError::InvalidConfig("接口地址缺少主机名".to_owned()));
    }
    let mut normalized = parsed.to_string();
    while normalized.ends_with('/') {
        normalized.pop();
    }
    Ok(normalized)
}

/// Resolves the chat completions endpoint from a base URL.
pub fn completions_url(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_owned()
    } else {
        format!("{base}/chat/completions")
    }
}

/// Resolves the models endpoint from a base URL.
pub fn models_url(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/models") {
        base.to_owned()
    } else {
        format!("{base}/models")
    }
}

fn map_transport_error(error: reqwest::Error) -> AiError {
    if error.is_timeout() {
        AiError::Timeout
    } else {
        AiError::Network(error.to_string())
    }
}

fn status_error(status: u16, bytes: &[u8]) -> AiError {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(ERROR_BODY_LIMIT)]);
    let detail = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| {
            value["error"]["message"]
                .as_str()
                .or_else(|| value["message"].as_str())
                .map(str::to_owned)
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                "服务端未返回错误详情".to_owned()
            } else {
                trimmed.chars().take(300).collect()
            }
        });
    AiError::Http {
        status,
        detail: redact_str(&detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_state() -> StreamState {
        StreamState::default()
    }

    #[test]
    fn base_url_validation_enforces_scheme_policy() {
        assert_eq!(
            validate_base_url("https://api.example.com/v1/", false).expect("https"),
            "https://api.example.com/v1"
        );
        assert!(validate_base_url("http://localhost:11434/v1", false).is_err());
        assert_eq!(
            validate_base_url("http://localhost:11434/v1/", true).expect("http allowed"),
            "http://localhost:11434/v1"
        );
        assert!(validate_base_url("ftp://example.com", true).is_err());
        assert!(validate_base_url("", true).is_err());
    }

    #[test]
    fn endpoint_resolution_appends_paths_once() {
        assert_eq!(
            completions_url("https://api.example.com/v1/"),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(
            completions_url("https://api.example.com/v1/chat/completions"),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(
            models_url("https://api.example.com/v1"),
            "https://api.example.com/v1/models"
        );
    }

    #[test]
    fn client_rejects_missing_api_key_without_leaking_it() {
        let config = AiClientConfig {
            base_url: "https://api.example.com/v1".to_owned(),
            model: "m".to_owned(),
            api_key: String::new(),
            allow_insecure_http: false,
            timeout_seconds: 30,
        };
        assert!(OpenAiClient::new(config).is_err());
        let ok = AiClientConfig {
            base_url: "https://api.example.com/v1".to_owned(),
            model: "m".to_owned(),
            api_key: "super-secret-key".to_owned(),
            allow_insecure_http: false,
            timeout_seconds: 30,
        };
        let debug = format!("{:?}", OpenAiClient::new(ok).expect("client"));
        assert!(!debug.contains("super-secret-key"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn sse_lines_decode_utf8_chunks_errors_and_usage() {
        let mut state = line_state();
        let mut deltas = Vec::new();
        let line =
            b"data: {\"choices\":[{\"delta\":{\"content\":\"\xe4\xbd\xa0\xe5\xa5\xbd\"}}]}\n";
        parse_sse_line(line, 200, &mut state, &mut |delta| {
            deltas.push(delta.to_owned())
        })
        .expect("parse");
        assert_eq!(deltas, vec!["你好"]);

        let done = b"data: [DONE]\n";
        parse_sse_line(done, 200, &mut state, &mut |_| {}).expect("done");
        assert!(state.saw_done);

        let comment = b": keep-alive\n";
        parse_sse_line(comment, 200, &mut state, &mut |_| {}).expect("comment");

        let mut error_state = line_state();
        let error = b"data: {\"error\":{\"message\":\"bad key sk-abcdefghijklmnop\"}}";
        let error =
            parse_sse_line(error, 200, &mut error_state, &mut |_| {}).expect_err("error event");
        assert!(!error.user_message().contains("sk-abcdefghijklmnop"));
        assert!(error.user_message().contains("[REDACTED]"));

        let mut usage_state = line_state();
        let usage = b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5,\"total_tokens\":15}}";
        parse_sse_line(usage, 200, &mut usage_state, &mut |_| {}).expect("usage");
        assert_eq!(
            usage_state.usage,
            Some(TokenUsage {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
            })
        );
    }

    #[test]
    fn incremental_tool_calls_are_accumulated_and_finish_reason_parsed() {
        let mut state = line_state();
        let chunks: &[&[u8]] = &[
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"pa\"}}]}}]}\n",
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"th\\\":\\\"/etc/hosts\\\"}\"}}]}}]}\n",
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n",
            b"data: [DONE]\n",
        ];
        let mut deltas = Vec::new();
        for line in chunks {
            parse_sse_line(line, 200, &mut state, &mut |delta| {
                deltas.push(delta.to_owned())
            })
            .expect("parse tool line");
        }
        assert!(deltas.is_empty());
        let reply = state.finish(200, "stub-model").expect("reply");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].id, "call_1");
        assert_eq!(reply.tool_calls[0].name, "read_file");
        assert_eq!(reply.tool_calls[0].arguments, "{\"path\":\"/etc/hosts\"}");
        assert_eq!(reply.finish_reason.as_deref(), Some("tool_calls"));
    }

    #[test]
    fn truncated_stream_is_rejected_without_done_or_finish_reason() {
        let mut state = line_state();
        parse_sse_line(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n",
            200,
            &mut state,
            &mut |_| {},
        )
        .expect("partial line");
        assert_eq!(
            state.finish(200, "m").err(),
            Some(AiError::IncompleteStream)
        );
    }

    #[test]
    fn finish_reason_without_done_is_accepted() {
        let mut state = line_state();
        parse_sse_line(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n",
            200,
            &mut state,
            &mut |_| {},
        )
        .expect("line");
        let reply = state.finish(200, "m").expect("reply");
        assert_eq!(reply.content, "done");
        assert_eq!(reply.finish_reason.as_deref(), Some("stop"));
    }

    #[tokio::test]
    async fn chat_stream_reads_sse_and_supports_json_reply() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        async fn spawn_stub(response: Vec<u8>) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await;
                let _ = socket.write_all(&response).await;
                let _ = socket.shutdown().await;
            });
            format!("http://{addr}/v1")
        }

        let sse_body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{sse_body}"
        );
        let base_url = spawn_stub(response.into_bytes()).await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".to_owned(),
            api_key: "test-key".to_owned(),
            allow_insecure_http: true,
            timeout_seconds: 10,
        })
        .expect("client");
        let mut deltas = Vec::new();
        let reply = client
            .chat_stream(
                vec![ChatTurn::new("user", "hi")],
                &CancellationToken::new(),
                |delta| deltas.push(delta.to_owned()),
            )
            .await
            .expect("reply");
        assert_eq!(deltas, vec!["你".to_owned(), "好".to_owned()]);
        assert_eq!(reply.content, "你好");
        assert_eq!(reply.model, "stub-model");
        assert_eq!(reply.finish_reason.as_deref(), Some("stop"));

        let json_body = r#"{"choices":[{"message":{"content":"完整回复"}}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
            json_body.len()
        );
        let base_url = spawn_stub(response.into_bytes()).await;
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "stub-model".to_owned(),
            api_key: "test-key".to_owned(),
            allow_insecure_http: true,
            timeout_seconds: 10,
        })
        .expect("client");
        let reply = client
            .chat_stream(
                vec![ChatTurn::new("user", "hi")],
                &CancellationToken::new(),
                |_| {},
            )
            .await
            .expect("json reply");
        assert_eq!(reply.content, "完整回复");
    }

    #[tokio::test]
    async fn truncated_sse_response_is_reported_as_error() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0u8; 2048];
            let _ = socket.read(&mut buffer).await;
            let body = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"half\"}}]}\n\n";
            let _ = socket.write_all(body.as_bytes()).await;
            let _ = socket.shutdown().await;
        });
        let client = OpenAiClient::new(AiClientConfig {
            base_url: format!("http://{addr}/v1"),
            model: "m".to_owned(),
            api_key: "k".to_owned(),
            allow_insecure_http: true,
            timeout_seconds: 10,
        })
        .expect("client");
        let result = client
            .chat_stream(
                vec![ChatTurn::new("user", "hi")],
                &CancellationToken::new(),
                |_| {},
            )
            .await;
        assert_eq!(result.err(), Some(AiError::IncompleteStream));
    }

    #[tokio::test]
    async fn cancelled_chat_returns_cancelled_error() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let client = OpenAiClient::new(AiClientConfig {
            base_url: "http://127.0.0.1:9/v1".to_owned(),
            model: "m".to_owned(),
            api_key: "k".to_owned(),
            allow_insecure_http: true,
            timeout_seconds: 5,
        })
        .expect("client");
        let result = client
            .chat_stream(vec![ChatTurn::new("user", "hi")], &cancel, |_| {})
            .await;
        assert_eq!(result, Err(AiError::Cancelled));
    }
}
