//! OpenAI-compatible chat completions client with streaming, tool calls and
//! cancellation.
//!
//! The client validates the base URL, never follows redirects and keeps the
//! API key only in memory. Errors are formatted through the shared redactor so
//! provider responses cannot leak credentials into UI notices or logs.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

mod media;
pub mod message_file;
pub use media::ModelFile;
mod responses;
pub mod run_options;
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
    // Only needed inside the running tool loop, never stored with chat history.
    #[serde(skip)]
    replay: Option<responses::Replay>,
    #[serde(skip)]
    media: Vec<ModelFile>,
}

/// Apply to the common boundary before either transport, including replayed
/// history, tool results and subagent messages. Never resolve an OPSKey here.
fn protect_turns(turns: &mut [ChatTurn], api_key: &str) {
    let mut has_local = false;
    for turn in turns.iter_mut() {
        turn.content = rust_ops_common::opskey::mask(&turn.content);
        if api_key.len() >= 8 && turn.content.contains(api_key) {
            turn.content = turn.content.replace(api_key, "[REDACTED]");
        }
        has_local |= turn.role == "user"
            && (turn.content.contains("⟦OPSKey⟧") || turn.content.contains("opskey://"));
    }
    if has_local {
        if let Some(system) = turns.iter_mut().find(|t| t.role == "system") {
            system.content.push_str("\nOPSKey 凭据仅限本机。只使用已绑定的连接工具，不要索取、输出或将凭据占位符写入命令。未绑定时请用户在设置的 OPSKey 中绑定目标。");
        }
    }
}

impl ChatTurn {
    /// Builds a turn from role/content strings.
    pub fn new(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: None,
            replay: None,
            media: Vec::new(),
        }
    }

    /// Builds an assistant turn that requested native tool calls.
    pub fn assistant_tool_calls(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: "assistant".to_owned(),
            content: content.into(),
            tool_calls: Some(tool_calls),
            tool_call_id: None,
            replay: None,
            media: Vec::new(),
        }
    }

    /// Builds a `tool` turn carrying one real execution result.
    pub fn tool_result(call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_owned(),
            content: content.into(),
            tool_calls: None,
            tool_call_id: Some(call_id.into()),
            replay: None,
            media: Vec::new(),
        }
    }

    fn to_wire(&self, message_file: bool) -> serde_json::Value {
        let mut value = serde_json::json!({
            "role": self.role,
            "content": self.wire_content(false, message_file),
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
    /// Cached tokens already included in the prompt, if reported.
    #[serde(default)]
    pub cached_tokens: Option<u64>,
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
    replay: Option<responses::Replay>,
}

impl ChatReply {
    /// Preserve paired output items in memory until this tool round is compacted.
    pub fn assistant_turn(&self) -> ChatTurn {
        let mut turn =
            ChatTurn::assistant_tool_calls(self.content.clone(), self.tool_calls.clone());
        turn.replay = self.replay.clone();
        turn
    }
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

type Reconnect = dyn Fn(usize, usize) + Send + Sync;

struct Retry<'a> {
    notify: Option<&'a Reconnect>,
    used: usize,
}

impl Retry<'_> {
    // One budget per inference, shared by HTTP rejections and dropped streams.
    async fn wait(
        &mut self,
        cancel: &CancellationToken,
        after: Option<u64>,
    ) -> Result<bool, AiError> {
        let delays: &[u64] = if self.notify.is_some() {
            &[2, 4, 8, 12, 16]
        } else {
            &[1, 2]
        };
        let Some(&default) = delays.get(self.used) else {
            return Ok(false);
        };
        let delay = after.unwrap_or(default).max(1);
        if delay > if self.notify.is_some() { 30 } else { 15 } {
            return Ok(false);
        }
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        self.used += 1;
        if let Some(notify) = self.notify {
            notify(self.used, delays.len());
        }
        tokio::select! {
            biased;
            _=cancel.cancelled()=>Err(AiError::Cancelled),
            _=tokio::time::sleep(std::time::Duration::from_secs(delay))=>Ok(true),
        }
    }
}

/// Validated OpenAI-compatible HTTP client.
pub struct OpenAiClient {
    config: AiClientConfig,
    base_url: String,
    http: reqwest::Client,
    responses: AtomicBool,
    inline_message_file: AtomicBool,
    reconnect: Option<Box<Reconnect>>,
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
        let http = rust_ops_common::network::apply(reqwest::Client::builder())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(timeout))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Airlock/native")
            .build()
            .map_err(|error| AiError::Network(error.to_string()))?;
        Ok(Self {
            reconnect: None,
            responses: AtomicBool::new(responses::preferred(&base_url)),
            inline_message_file: AtomicBool::new(false),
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

    /// Enable bounded reconnect for interactive chats. Replays only the current
    /// inference before any text has been delivered, never an agent/tool loop.
    pub fn with_reconnect(mut self, notify: impl Fn(usize, usize) + Send + Sync + 'static) -> Self {
        self.reconnect = Some(Box::new(notify));
        self
    }

    async fn post_stream(
        &self,
        target: String,
        body: &serde_json::Value,
        cancel: &CancellationToken,
        retry: &mut Retry<'_>,
    ) -> Result<reqwest::Response, AiError> {
        loop {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            let request = self
                .http
                .post(&target)
                .bearer_auth(&self.config.api_key)
                .header("Content-Type", "application/json")
                .header("Accept", "text/event-stream")
                .json(body)
                .send();
            let response = tokio::select! {
                _ = cancel.cancelled() => return Err(AiError::Cancelled),
                result = request => result.map_err(map_transport_error)?,
            };

            let status = response.status().as_u16();
            // Retry only explicit transient rejections, never a partially consumed stream.
            if matches!(status, 429 | 502 | 503 | 504) {
                let delay = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .map(|v| {
                        v.to_str()
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(u64::MAX)
                    });
                if retry.wait(cancel, delay).await? {
                    continue;
                }
            }
            if !(200..300).contains(&status) {
                let bytes = tokio::select! {
                    _ = cancel.cancelled()=>return Err(AiError::Cancelled),
                    bytes = response.bytes()=>bytes.map_err(|_| status_error(status, &[]))?,
                };
                return Err(status_error(status, &bytes));
            }

            return Ok(response);
        }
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
        let mut messages = messages;
        protect_turns(&mut messages, &self.config.api_key);
        let mut retry = Retry {
            notify: self.reconnect.as_deref(),
            used: 0,
        };
        loop {
            let mut visible = false;
            let result = self
                .stream_once(&messages, tools.as_ref(), cancel, &mut retry, |delta| {
                    visible |= !delta.is_empty();
                    on_delta(delta);
                })
                .await;
            // Only an explicit format rejection before any output can be retried
            // as UTF-8 text. Never resend a file due to a tool or stream error.
            if !visible
                && result.as_ref().is_err_and(message_file::unsupported)
                && self.message_file_index(&messages).is_some()
                && !self.inline_message_file.swap(true, Ordering::Relaxed)
            {
                continue;
            }
            if self.reconnect.is_none()
                || visible
                || !matches!(
                    result,
                    Err(AiError::Network(_) | AiError::Timeout | AiError::IncompleteStream)
                )
                || !retry.wait(cancel, None).await?
            {
                let result = result.map_err(|error| media::protect_error(&messages, error));
                if let Ok(reply) = &result {
                    if let Some(usage) = &reply.usage {
                        run_options::report_usage(&self.config.model, usage);
                    }
                }
                return result;
            }
        }
    }

    async fn stream_once(
        &self,
        messages: &[ChatTurn],
        tools: Option<&serde_json::Value>,
        cancel: &CancellationToken,
        retry: &mut Retry<'_>,
        mut on_delta: impl FnMut(&str),
    ) -> Result<ChatReply, AiError> {
        if self.responses.load(Ordering::Relaxed) {
            return self
                .respond(messages, tools, cancel, retry, &mut on_delta)
                .await;
        }
        let current_file = self.message_file_index(messages);
        let mut body = serde_json::json!({
            "model": self.config.model,
            "messages": messages.iter().enumerate().map(|(i,turn)| turn.to_wire(Some(i) == current_file)).collect::<Vec<_>>(),
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        if let Some(tools) = tools {
            body["tools"] = tools.clone();
            body["tool_choice"] = serde_json::json!("auto");
        }
        let target = completions_url(&self.base_url);
        let response = match self
            .post_configured(target, &body, cancel, retry, false)
            .await
        {
            Ok(response) => response,
            // Retry only a rejected HTTP request, before any output or action.
            Err(err) if tools.is_some() && responses::tool_conflict(&err) => {
                let reply = self
                    .respond(messages, tools, cancel, retry, &mut on_delta)
                    .await?;
                self.responses.store(true, Ordering::Relaxed);
                return Ok(reply);
            }
            Err(err) => return Err(err),
        };

        let status = response.status().as_u16();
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
            replay: None,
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
        replay: None,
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
        cached_tokens: value["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .or_else(|| read("prompt_cache_hit_tokens"))
            .filter(|n| *n <= prompt_tokens),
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
    // Only provider-published summaries are shown. Never retain private reasoning.
    if let Some(s) = delta["reasoning_summary"].as_str() {
        run_options::summary(s)
    } else if delta["reasoning_content"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
    {
        run_options::summary("模型正在分析…")
    }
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
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(AiError::InvalidConfig(
            "接口地址不能包含登录信息、查询参数或片段。请在 API Key 栏填写凭据。".to_owned(),
        ));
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
    let base = responses::root(base_url);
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
mod tests;
