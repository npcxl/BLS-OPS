//! Stateless Responses transport. Only complete responses can authorize tool dispatch.
use super::{redact_str, AiError, ChatReply, ChatTurn, OpenAiClient, TokenUsage, ToolCall};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{fmt, sync::Arc};
use tokio_util::sync::CancellationToken;

pub(super) fn root(base: &str) -> &str {
    let base = base.trim_end_matches('/');
    base.strip_suffix("/chat/completions")
        .or_else(|| base.strip_suffix("/responses"))
        .unwrap_or(base)
}

pub(super) fn preferred(base: &str) -> bool {
    base.trim_end_matches('/').ends_with("/responses")
        || root(base).eq_ignore_ascii_case("https://api.openai.com/v1")
}

pub(super) fn tool_conflict(err: &AiError) -> bool {
    let AiError::Http {
        status: 400,
        detail,
    } = err
    else {
        return false;
    };
    let msg = detail.to_ascii_lowercase();
    msg.contains("tool") && msg.contains("reasoning") && msg.contains("responses")
}

// Keep the exact ordered reasoning, messages and function calls with their own round.
// The opaque encrypted state is not printed, persisted or passed to other providers.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Replay {
    base: String,
    model: String,
    items: Arc<[Value]>,
}

impl fmt::Debug for Replay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Replay(..)")
    }
}

impl ChatTurn {
    /// Size of additional encrypted reasoning included in this turn.
    pub fn replay_bytes(&self) -> usize {
        self.replay
            .iter()
            .flat_map(|r| r.items.iter())
            .filter_map(|item| item["encrypted_content"].as_str())
            .map(str::len)
            .sum()
    }
}

fn request(
    base: &str,
    model: &str,
    turns: &[ChatTurn],
    tools: Option<&Value>,
    current_file: Option<usize>,
) -> Result<Value, AiError> {
    let mut input = vec![];
    for (index, turn) in turns.iter().enumerate() {
        if let Some(replay) = turn
            .replay
            .as_ref()
            .filter(|r| r.base == base && r.model == model)
        {
            input.extend(replay.items.iter().cloned());
            continue;
        }
        if turn.role == "tool" {
            let Some(id) = turn.tool_call_id.as_deref().filter(|s| !s.is_empty()) else {
                return Err(AiError::InvalidConfig("工具结果缺少对应的调用编号".into()));
            };
            input.push(json!({"type":"function_call_output","call_id":id,"output":turn.content}));
            continue;
        }
        if !turn.content.is_empty() || !turn.media.is_empty() {
            input.push(json!({"role":turn.role,"content":turn.wire_content(true, current_file == Some(index))}));
        }
        for call in turn.tool_calls.iter().flatten() {
            input.push(json!({"type":"function_call","call_id":call.id,"name":call.name,"arguments":call.arguments}));
        }
    }
    let mut body = json!({"model":model,"input":input,"stream":true,"store":false});
    let mut functions = vec![];
    for tool in tools.and_then(Value::as_array).into_iter().flatten() {
        let mut f = tool["function"].clone();
        if tool["type"] != "function" || f["name"].as_str().is_none() {
            return Err(AiError::InvalidConfig("工具定义缺少函数名".into()));
        }
        f["type"] = json!("function");
        if f.get("strict").is_none() {
            f["strict"] = json!(false);
        }
        functions.push(f);
    }
    if !functions.is_empty() {
        body["tools"] = Value::Array(functions);
        // Stateless tool turns need the encrypted reasoning item to continue.
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    Ok(body)
}

fn invalid(detail: &str) -> AiError {
    AiError::Http {
        status: 200,
        detail: redact_str(&detail.chars().take(600).collect::<String>()),
    }
}

fn rejected(value: &Value) -> AiError {
    invalid(
        value["error"]["message"]
            .as_str()
            .or(value["message"].as_str())
            .unwrap_or("模型未能完成本次请求"),
    )
}

#[derive(Default)]
struct Stream {
    text: String,
    items: std::collections::BTreeMap<usize, Value>,
}

impl Stream {
    fn consume(
        &mut self,
        line: &[u8],
        on_delta: &mut impl FnMut(&str),
    ) -> Result<Option<Value>, AiError> {
        let line = std::str::from_utf8(line)
            .map_err(|_| AiError::IncompleteStream)?
            .trim();
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            return Ok(None);
        };
        if data.is_empty() || data == "[DONE]" {
            return Ok(None);
        }
        let mut event: Value = serde_json::from_str(data).map_err(|_| AiError::IncompleteStream)?;
        match event["type"].as_str() {
            Some("response.reasoning_summary_text.delta") => {
                if let Some(s) = event["delta"].as_str() {
                    crate::run_options::summary(s)
                }
            }
            Some("response.output_text.delta" | "response.refusal.delta") => {
                if let Some(delta) = event["delta"].as_str() {
                    self.text.push_str(delta);
                    on_delta(delta);
                }
            }
            Some("response.output_item.done") => {
                if let Some(i) = event["output_index"].as_u64() {
                    self.items.insert(i as usize, event["item"].take());
                }
            }
            Some("response.completed") => return Ok(Some(event["response"].take())),
            Some("response.incomplete" | "response.cancelled") => {
                return Err(AiError::IncompleteStream)
            }
            Some("response.failed") => return Err(rejected(&event["response"])),
            Some("error") => return Err(rejected(&event)),
            _ => {}
        }
        Ok(None)
    }

    fn finish(
        self,
        mut response: Value,
        base: &str,
        model: &str,
        on_delta: &mut impl FnMut(&str),
    ) -> Result<ChatReply, AiError> {
        if !response["error"].is_null() || response["status"] == "failed" {
            return Err(rejected(&response));
        }
        if response["status"] != "completed" {
            return Err(AiError::IncompleteStream);
        }
        let mut items = match response["output"].take() {
            Value::Array(output) if !output.is_empty() => output,
            _ => self.items.into_values().collect(),
        };
        let mut text = String::new();
        let mut tool_calls = Vec::<ToolCall>::new();
        for item in &items {
            match item["type"].as_str() {
                Some("message") => {
                    for part in item["content"].as_array().into_iter().flatten() {
                        if let Some(chunk) = part["text"].as_str().or(part["refusal"].as_str()) {
                            text.push_str(chunk);
                        }
                    }
                }
                Some("function_call") => {
                    let field = |key: &str| {
                        item[key]
                            .as_str()
                            .filter(|v| !v.trim().is_empty())
                            .ok_or(AiError::IncompleteStream)
                    };
                    let id = field("call_id")?;
                    if item["status"].as_str().is_some_and(|s| s != "completed")
                        || tool_calls.iter().any(|call| call.id == id)
                    {
                        return Err(AiError::IncompleteStream);
                    }
                    let arguments = field("arguments")?;
                    if !serde_json::from_str::<Value>(arguments).is_ok_and(|v| v.is_object()) {
                        return Err(invalid("工具调用参数不完整，未执行操作"));
                    }
                    tool_calls.push(ToolCall {
                        id: id.into(),
                        name: field("name")?.into(),
                        arguments: arguments.into(),
                    });
                }
                _ => {}
            }
        }
        if text.is_empty() {
            text = self.text.clone();
        }
        let suffix = text
            .strip_prefix(&self.text)
            .ok_or(AiError::IncompleteStream)?;
        if !suffix.is_empty() {
            on_delta(suffix);
        }
        if text.trim().is_empty() && tool_calls.is_empty() {
            return Err(AiError::EmptyReply);
        }
        let usage = response["usage"].as_object().map(|u| {
            let count = |key: &str| u.get(key).and_then(Value::as_u64).unwrap_or(0);
            let (prompt_tokens, completion_tokens) =
                (count("input_tokens"), count("output_tokens"));
            TokenUsage {
                cached_tokens: response["usage"]["input_tokens_details"]["cached_tokens"]
                    .as_u64()
                    .filter(|n| *n <= prompt_tokens),
                prompt_tokens,
                completion_tokens,
                total_tokens: count("total_tokens")
                    .max(prompt_tokens.saturating_add(completion_tokens)),
            }
        });
        items.retain(|i| {
            matches!(i["type"].as_str(), Some("message" | "function_call"))
                || (i["type"] == "reasoning" && i["encrypted_content"].is_string())
        });
        let replay = (!tool_calls.is_empty()).then(|| Replay {
            base: base.into(),
            model: model.into(),
            items: items.into(),
        });
        Ok(ChatReply {
            content: text,
            model: response["model"].as_str().unwrap_or(model).into(),
            finish_reason: Some(
                if tool_calls.is_empty() {
                    "stop"
                } else {
                    "tool_calls"
                }
                .into(),
            ),
            tool_calls,
            usage,
            replay,
        })
    }
}

impl OpenAiClient {
    pub(super) async fn respond(
        &self,
        turns: &[ChatTurn],
        tools: Option<&Value>,
        cancel: &CancellationToken,
        retry: &mut super::Retry<'_>,
        on_delta: &mut impl FnMut(&str),
    ) -> Result<ChatReply, AiError> {
        let base = root(&self.base_url);
        let model = self.model();
        let body = request(base, model, turns, tools, self.message_file_index(turns))?;
        let response = self
            .post_configured(format!("{base}/responses"), &body, cancel, retry, true)
            .await?;
        let mut state = Stream::default();
        if response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.to_ascii_lowercase().contains("application/json"))
        {
            let data = tokio::select! {
                _=cancel.cancelled()=>return Err(AiError::Cancelled),
                bytes=response.bytes()=>bytes.map_err(super::map_transport_error)?,
            };
            let payload =
                serde_json::from_slice(&data).map_err(|_| invalid("模型响应不是有效的 JSON"))?;
            return state.finish(payload, base, model, on_delta);
        }
        let mut stream = response.bytes_stream();
        let mut pending = Vec::new();
        loop {
            let chunk = tokio::select! {
                _=cancel.cancelled()=>return Err(AiError::Cancelled),
                value=stream.next()=>value,
            };
            let Some(chunk) = chunk else {
                break;
            };
            let bytes = chunk.map_err(super::map_transport_error)?;
            for piece in bytes.split_inclusive(|b| *b == b'\n') {
                pending.extend_from_slice(piece);
                if piece.last() == Some(&b'\n') {
                    if let Some(response) = state.consume(&pending, on_delta)? {
                        return state.finish(response, base, model, on_delta);
                    }
                    pending.clear();
                }
            }
        }
        if let Some(response) = state.consume(&pending, on_delta)? {
            return state.finish(response, base, model, on_delta);
        }
        Err(AiError::IncompleteStream)
    }
}

#[cfg(test)]
mod tests;
