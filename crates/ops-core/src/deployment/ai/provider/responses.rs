//! OpenAI Work turns use the Responses wire format. The runner keeps its own
//! tool/result representation so authorization and compaction stay provider-neutral.
use super::{
    map_reqwest, AiCancel, AiProviderError, CompletionUsage, NativeToolCall,
    OpenAiCompatibleAdvisor, ToolReply,
};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn responses_content(content: &Value) -> Value {
    let Some(parts) = content.as_array() else {
        return content.clone();
    };
    let mut out = Vec::new();
    for part in parts {
        match part["type"].as_str() {
            Some("text") => out.push(json!({ "type": "input_text", "text": part["text"] })),
            Some("image_url") => {
                if let Some(url) = part.pointer("/image_url/url").and_then(Value::as_str) {
                    out.push(json!({ "type": "input_image", "image_url": url }));
                }
            }
            Some("video_url") => {
                let label = part["label"].as_str().unwrap_or("video attachment");
                out.push(json!({ "type": "input_text", "text": format!("[{label}: native video omitted on /responses endpoint]") }));
            }
            _ => out.push(part.clone()),
        }
    }
    Value::Array(out)
}

fn has_nonempty_content(content: &Value) -> bool {
    content.as_str().is_some_and(|s| !s.is_empty())
        || content.as_array().is_some_and(|items| !items.is_empty())
}

fn strip_media_from_responses_input(body: &mut Value) -> bool {
    let Some(items) = body.get_mut("input").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut changed = false;
    for item in items {
        let Some(parts) = item.get("content").and_then(Value::as_array) else {
            continue;
        };
        let mut texts = Vec::new();
        let mut removed = 0usize;
        for part in parts {
            match part["type"].as_str() {
                Some("input_text" | "text") => {
                    if let Some(text) = part["text"].as_str().filter(|s| !s.is_empty()) {
                        texts.push(text.to_string());
                    }
                }
                Some("input_image" | "image_url" | "video_url") => {
                    removed += 1;
                }
                _ => {}
            }
        }
        if removed > 0 {
            changed = true;
            texts.push(format!(
                "[注：当前模型接口拒绝了 {removed} 个图片/媒体内容片段，已降级为文本元信息继续处理]"
            ));
            item["content"] = Value::String(texts.join("\n"));
        }
    }
    changed
}

fn request_input(messages: Vec<Value>) -> Vec<Value> {
    let mut input = Vec::new();
    for mut message in messages {
        // A native turn can include encrypted reasoning and message phase metadata.
        // Replay its items in order, never send the parallel runner representation.
        if let Some(Value::Array(items)) = message.get_mut("_response_items") {
            input.append(items);
            continue;
        }
        if message["role"] == "tool" {
            input.push(json!({
                "type":"function_call_output",
                "call_id":message["tool_call_id"],
                "output":message["content"]
            }));
            continue;
        }
        // Plain conversation history, including turns from a different provider.
        let calls = message.get("tool_calls").and_then(Value::as_array);
        if calls.is_none() || has_nonempty_content(&message["content"]) {
            input.push(
                json!({"role":message["role"],"content":responses_content(&message["content"])}),
            );
        }
        for call in calls.into_iter().flatten() {
            input.push(json!({
                "type":"function_call", "call_id":call["id"],
                "name":call["function"]["name"], "arguments":call["function"]["arguments"]
            }));
        }
    }
    input
}

fn functions(tools: Value) -> Result<Vec<Value>, AiProviderError> {
    let mut result = Vec::new();
    if let Value::Array(tools) = tools {
        for mut tool in tools {
            let Some(Value::Object(mut function)) =
                tool.as_object_mut().and_then(|o| o.remove("function"))
            else {
                return Err(invalid("invalid_tool_definition"));
            };
            function.insert("type".into(), json!("function"));
            // The existing tool contract has optional fields, including plan steps.
            function.entry("strict").or_insert(Value::Bool(false));
            result.push(Value::Object(function));
        }
    }
    Ok(result)
}

impl OpenAiCompatibleAdvisor {
    pub(super) async fn responses_tools<F>(
        &self,
        messages: Vec<Value>,
        tools: Value,
        cancel: &AiCancel,
        limit: Option<u32>,
        effort: Option<&str>,
        mut on_delta: F,
    ) -> Result<ToolReply, AiProviderError>
    where
        F: FnMut(&str, Option<&str>),
    {
        let target = format!("{}/responses", self.config.base_url.trim_end_matches('/'));
        let mut body = json!({
            "model": self.config.model,
            "input": request_input(messages),
            "store": false,
            "stream": true
        });
        let functions = functions(tools)?;
        if !functions.is_empty() {
            body["tools"] = Value::Array(functions);
        }
        if let Some(value) = effort
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
            .filter(|_| !self.use_default_effort.load(Ordering::Relaxed))
        {
            body["reasoning"] = json!({"effort":value});
        }
        if let Some(max_output) = self.requested_limit(limit) {
            body["max_output_tokens"] = json!(max_output);
        }

        let mut transient_attempt = 0u32;
        loop {
            let mut response = loop {
                if cancel.is_cancelled() {
                    return Err(AiProviderError::Cancelled);
                }
                let request = self
                    .client
                    .post(&target)
                    .bearer_auth(&self.api_key)
                    .json(&body);
                let response = match tokio::select! {
                    _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                    result = request.send() => result.map_err(map_reqwest),
                } {
                    Ok(response) => response,
                    Err(error)
                        if !matches!(error, AiProviderError::Timeout)
                            && error.is_retryable()
                            && transient_attempt + 1 < self.budget.max_attempts =>
                    {
                        transient_attempt += 1;
                        self.sleep_before_retry(transient_attempt, None, cancel)
                            .await?;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let status = response.status().as_u16();
                if response.status().is_success() {
                    break response;
                }
                let retry_after = super::retry_after_seconds(&response);
                let bytes = tokio::select! {
                    _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                    result = self.read_limited(response) => result?,
                };
                // A field-specific rejection before streaming is safe to retry once.
                // Never retry an accepted request, a timeout, or an interrupted stream.
                if matches!(status, 400 | 422)
                    && body.get("reasoning").is_some()
                    && rejects_effort(&bytes)
                {
                    if let Some(fields) = body.as_object_mut() {
                        self.use_default_effort.store(true, Ordering::Relaxed);
                        fields.remove("reasoning");
                        continue;
                    }
                }
                if matches!(status, 400 | 422)
                    && OpenAiCompatibleAdvisor::rejects_multimodal(&bytes)
                    && strip_media_from_responses_input(&mut body)
                {
                    continue;
                }
                let error = self.status_error(status, &bytes, retry_after);
                if error.is_retryable() && transient_attempt + 1 < self.budget.max_attempts {
                    transient_attempt += 1;
                    self.sleep_before_retry(transient_attempt, retry_after, cancel)
                        .await?;
                    continue;
                }
                return Err(error);
            };
            let mut events = Events::default();
            let mut pending = Vec::new();
            let cap = self.budget.max_response_bytes;
            if response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("application/json"))
            {
                let bytes = tokio::select! {
                    _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                    result = self.read_limited(response) => result?,
                };
                let value =
                    serde_json::from_slice(&bytes).map_err(|_| invalid("invalid_response"))?;
                return completed(value);
            }
            let mut emitted_any = false;
            let mut track_delta = |delta: &str, phase: Option<&str>| {
                if !delta.is_empty() {
                    emitted_any = true;
                }
                on_delta(delta, phase);
            };
            let mut stream_err: Option<AiProviderError> = None;
            loop {
                let chunk = tokio::select! {
                    _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                    result = response.chunk() => result.map_err(map_reqwest),
                };
                let chunk = match chunk {
                    Ok(Some(chunk)) => chunk,
                    Ok(None) => break,
                    Err(error) => {
                        stream_err = Some(error);
                        break;
                    }
                };
                for part in chunk.split_inclusive(|&b| b == b'\n') {
                    if pending.len().saturating_add(part.len()) > cap {
                        return Err(AiProviderError::ResponseTooLarge);
                    }
                    pending.extend_from_slice(part);
                    if part.ends_with(b"\n") {
                        match events.line(&pending, &mut track_delta, cap) {
                            Ok(Some(reply)) => return Ok(reply),
                            Ok(None) => pending.clear(),
                            Err(error) => {
                                stream_err = Some(error);
                                break;
                            }
                        }
                    }
                }
                if stream_err.is_some() {
                    break;
                }
            }
            if stream_err.is_none() && !pending.is_empty() {
                match events.line(&pending, &mut track_delta, cap) {
                    Ok(Some(reply)) => return Ok(reply),
                    Ok(None) => {}
                    Err(error) => stream_err = Some(error),
                }
            }
            let err = stream_err.unwrap_or_else(|| invalid("response_stream_interrupted"));
            if !emitted_any
                && transient_attempt + 1 < self.budget.max_attempts
                && ((err.is_retryable() && !matches!(err, AiProviderError::Timeout))
                    || matches!(err, AiProviderError::Http { status: 200, .. }))
            {
                transient_attempt += 1;
                self.sleep_before_retry(transient_attempt, None, cancel)
                    .await?;
                continue;
            }
            return Err(err);
        }
    }
}

fn rejects_effort(bytes: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let error = &value["error"];
    matches!(
        error["param"].as_str(),
        Some("reasoning" | "reasoning.effort" | "reasoning_effort")
    ) && matches!(
        error["code"].as_str(),
        Some("unsupported_parameter" | "unsupported_value" | "invalid_value")
    )
}

fn invalid(reason: &str) -> AiProviderError {
    AiProviderError::Http {
        status: 200,
        detail: reason.to_owned(),
    }
}

fn failed(value: &Value) -> AiProviderError {
    match value["code"].as_str() {
        Some("context_length_exceeded") => invalid("context_length_exceeded"),
        Some("insufficient_quota") => invalid("insufficient_quota"),
        Some("rate_limit_exceeded") => AiProviderError::rate_limited(),
        _ => invalid("response_failed"),
    }
}

#[derive(Default)]
struct Events {
    phase: Option<String>,
    text_bytes: usize,
}

impl Events {
    fn line(
        &mut self,
        line: &[u8],
        on_delta: &mut impl FnMut(&str, Option<&str>),
        cap: usize,
    ) -> Result<Option<ToolReply>, AiProviderError> {
        let Some(data) = line.strip_prefix(b"data:") else {
            return Ok(None);
        };
        let data = std::str::from_utf8(data)
            .map_err(|_| invalid("invalid_response"))?
            .trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(None);
        }
        let mut event: Value =
            serde_json::from_str(data).map_err(|_| invalid("invalid_response"))?;
        match event["type"].as_str() {
            Some("response.output_item.added") => {
                self.phase = match event["item"]["phase"].as_str() {
                    Some("commentary") => Some("commentary".into()),
                    Some("final_answer") => Some("final".into()),
                    _ => None,
                };
            }
            Some("response.output_text.delta" | "response.refusal.delta") => {
                if let Some(delta) = event["delta"].as_str() {
                    self.text_bytes = self.text_bytes.saturating_add(delta.len());
                    if self.text_bytes > cap {
                        return Err(AiProviderError::ResponseTooLarge);
                    }
                    on_delta(delta, self.phase.as_deref());
                }
            }
            // Only the authoritative completed envelope may dispatch tool calls.
            Some("response.completed" | "response.incomplete" | "response.failed") => {
                return completed(event["response"].take()).map(Some);
            }
            Some("error") => return Err(failed(&event)),
            _ => {}
        }
        Ok(None)
    }
}

fn completed(mut response: Value) -> Result<ToolReply, AiProviderError> {
    match response["status"].as_str() {
        Some("completed") => {}
        Some("incomplete") => {
            if response["incomplete_details"]["reason"] == "max_output_tokens" {
                return Err(AiProviderError::OutputLimit {
                    usage: CompletionUsage::parse(&response).map(|u| (u.input, u.output)),
                });
            }
            return Err(invalid(
                match response["incomplete_details"]["reason"].as_str() {
                    Some("content_filter") => "response_content_filter",
                    _ => "response_stream_interrupted",
                },
            ));
        }
        _ => return Err(failed(&response["error"])),
    }
    let usage = CompletionUsage::parse(&response);
    let Value::Array(items) = response["output"].take() else {
        return Err(invalid("invalid_response"));
    };
    let mut text = String::new();
    let mut final_text = String::new();
    let mut tool_calls = Vec::new();
    let mut native = Vec::new();
    for item in &items {
        match item["type"].as_str() {
            Some("message") => {
                for part in item["content"].as_array().into_iter().flatten() {
                    if let Some(value) = part["text"].as_str().or_else(|| part["refusal"].as_str())
                    {
                        text.push_str(value);
                        if item["phase"] == "final_answer" {
                            final_text.push_str(value);
                        }
                    }
                }
            }
            Some("function_call") => {
                let required = |key: &str| {
                    item[key]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| invalid("invalid_tool_call"))
                };
                let id = required("call_id")?;
                let name = required("name")?;
                let arguments = required("arguments")?;
                if item["status"].as_str().is_some_and(|s| s != "completed")
                    || native.iter().any(|call: &Value| call["id"] == id)
                    || !serde_json::from_str::<Value>(&arguments).is_ok_and(|v| v.is_object())
                {
                    return Err(invalid("invalid_tool_call"));
                }
                native.push(json!({"type":"function","id":id,"function":{"name":name,"arguments":arguments}}));
                tool_calls.push(NativeToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            _ => {}
        }
    }
    if tool_calls.is_empty() {
        if !final_text.is_empty() {
            text = final_text;
        }
        if text.trim().is_empty() {
            return Err(invalid("模型返回了空回复（没有正文内容）"));
        }
    }
    let mut message = json!({"role":"assistant","content":text});
    if !native.is_empty() {
        message["tool_calls"] = Value::Array(native);
        message["_response_items"] = Value::Array(items);
    }
    Ok(ToolReply {
        usage,
        content: text,
        message,
        tool_calls,
    })
}
