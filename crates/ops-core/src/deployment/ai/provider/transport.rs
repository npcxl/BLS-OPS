impl OpenAiCompatibleAdvisor {
    /// 一次带**标准 function calling** 的对话（Agent 用）。
    ///
    /// 与 [`Self::chat_limited`] 的区别只有两点：
    /// * 请求里带 `tools` + `tool_choice: auto`；
    /// * 返回完整的 assistant 消息（含 `tool_calls`，必须原样回灌，否则后面的
    ///   `role: tool` 消息对不上，接口会直接 400）。
    ///
    /// 为什么不再只靠提示词约定 `<tool>` 文本：模型有自己的工具调用标记
    /// （`<|DSL| … invoke name="run_shell">` 之类），它不按我们的格式写，整段就
    /// 变成"普通回答"，循环里 0 次工具调用 —— 界面看起来就是"完成了 0 步"。
    pub async fn chat_with_tools(
        &self,
        messages: Vec<serde_json::Value>,
        tools: serde_json::Value,
        cancel: &AiCancel,
        max_output_tokens: Option<u32>,
    ) -> Result<ToolReply, AiProviderError> {
        if self.is_openai_api() {
            return self
                .responses_tools(messages, tools, cancel, max_output_tokens, None, |_, _| {})
                .await;
        }
        let fallback = messages.clone();
        let body = serde_json::json!({ "messages": messages });
        let extra = serde_json::json!({ "tools": tools, "tool_choice": "auto" });
        let attempts = std::sync::atomic::AtomicU32::new(0);
        let max_tokens = self.requested_limit(max_output_tokens);
        let (status, bytes, _) = match self
            .post_chat(&body, max_tokens, false, Some(&extra), cancel, &attempts)
            .await
        {
            Ok(result) => result,
            // 兼容网关可能不认识工具。官方接口保留原始拒绝原因，避免无工具重发。
            Err(AiProviderError::Http {
                status: 400 | 422, ..
            }) => {
                let (content, usage) = self
                    .text_completion(
                        text_tool_fallback(fallback, &tools),
                        cancel,
                        max_output_tokens,
                        None,
                    )
                    .await?;
                return Ok(ToolReply {
                    usage,
                    message: serde_json::json!({ "role": "assistant", "content": content }),
                    content,
                    tool_calls: Vec::new(),
                });
            }
            Err(error) => return Err(error),
        };
        if !(200..300).contains(&status) {
            return Err(self.status_error(status, &bytes, None));
        }
        let payload: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| AiProviderError::Http {
                status,
                detail: format!("响应不是合法 JSON：{error}"),
            })?;
        Self::parse_tool_completion(&payload, status)
    }

    fn parse_tool_completion(
        payload: &serde_json::Value,
        status: u16,
    ) -> Result<ToolReply, AiProviderError> {
        let message = payload["choices"][0]["message"].clone();
        if payload["choices"][0]["finish_reason"] == "length" {
            return Err(AiProviderError::OutputLimit {
                usage: CompletionUsage::parse(payload).map(|u| (u.input, u.output)),
            });
        }
        if !message.is_object() {
            return Err(AiProviderError::Http {
                status,
                detail: "响应里没有 message".to_string(),
            });
        }
        let content = message["content"].as_str().unwrap_or("").trim().to_string();
        let mut tool_calls = Vec::new();
        if let Some(list) = message["tool_calls"].as_array() {
            for (index, call) in list.iter().enumerate() {
                let name = call["function"]["name"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                // 有的网关把 arguments 给成对象而不是字符串，两种都收。
                let arguments = match &call["function"]["arguments"] {
                    serde_json::Value::String(text) => text.clone(),
                    value if value.is_object() => value.to_string(),
                    _ => "{}".to_string(),
                };
                let id = call["id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("call-{index}"));
                tool_calls.push(NativeToolCall {
                    id,
                    name,
                    arguments,
                });
            }
        }
        Ok(ToolReply {
            usage: CompletionUsage::parse(payload),
            content,
            message,
            tool_calls,
        })
    }

    /// **流式**的工具对话：正文边生成边回调，工具调用在结束时汇总。
    ///
    /// 与 [`Self::chat_with_tools`] 的区别只在读取方式。Agent 的答复要一边生成
    /// 一边上屏 —— 非流式时界面是"转圈半天、然后整段文字突然涌出来"。
    pub async fn chat_with_tools_stream<F>(
        &self,
        messages: Vec<serde_json::Value>,
        tools: serde_json::Value,
        cancel: &AiCancel,
        max_output_tokens: Option<u32>,
        // 已经按模型能力解析过的档位（`low` / `high` / `max`…）；`None` = 供应商默认。
        reasoning_effort: Option<&str>,
        mut on_delta: F,
    ) -> Result<ToolReply, AiProviderError>
    where
        F: FnMut(&str, Option<&str>),
    {
        use futures_util::StreamExt as _;

        if self.is_openai_api() {
            return self
                .responses_tools(
                    messages,
                    tools,
                    cancel,
                    max_output_tokens,
                    reasoning_effort,
                    on_delta,
                )
                .await;
        }
        let fallback = messages.clone();
        let max_tokens = self.requested_limit(max_output_tokens);
        let mut body = serde_json::json!({
            "model": self.config.model,
            "messages": messages,
            "tools": tools,
            "tool_choice": "auto",
            "stream": true,
            "stream_options": { "include_usage": true },
            "temperature": 0.2,
        });
        if let Some(limit) = max_tokens {
            body["max_tokens"] = serde_json::json!(limit);
        }
        // 显式推理档位不带 temperature。官方接口默认档由 prepare_chat_request 处理。
        let body = match reasoning_effort.filter(|effort| !effort.trim().is_empty()) {
            Some(effort) => {
                let mut body = body;
                body["reasoning_effort"] = serde_json::json!(effort);
                if let Some(fields) = body.as_object_mut() {
                    fields.remove("temperature");
                }
                body
            }
            None => body,
        };
        // Retry the whole streaming turn on transient stream drops / 429 / 5xx before any delta/tool call arrived.
        let mut transient_stream_attempt = 0u32;
        loop {
            let response = match self.stream_response(body.clone(), cancel).await {
                Ok(response) => response,
                Err(AiProviderError::Http {
                    status: 400 | 422, ..
                }) => {
                    let fallback = text_tool_fallback(fallback.clone(), &tools);
                    let mut emitted = false;
                    let (content, usage) = match self
                        .text_stream(fallback.clone(), cancel, None, true, |delta| {
                            emitted = true;
                            on_delta(delta, None);
                        })
                        .await
                    {
                        Ok(streamed) => streamed,
                        Err(AiProviderError::Cancelled) => return Err(AiProviderError::Cancelled),
                        Err(error) if emitted => return Err(error),
                        Err(_) => {
                            let (plain, counts) = self
                                .text_completion(fallback, cancel, max_output_tokens, None)
                                .await?;
                            if !plain.is_empty() {
                                on_delta(&plain, None);
                            }
                            (plain, counts)
                        }
                    };
                    return Ok(ToolReply {
                        usage,
                        message: serde_json::json!({ "role": "assistant", "content": content }),
                        content,
                        tool_calls: Vec::new(),
                    });
                }
                Err(error) => return Err(error),
            };
            let status = response.status().as_u16();
            let mut usage = None;
            let mut truncated = false;
            let mut stream = response.bytes_stream();
            let mut pending: Vec<u8> = Vec::new();
            let mut full = String::new();
            /*
             * **思考内容必须留着**：DeepSeek 带工具的下一轮要求 assistant 消息里
             * 原样带回 `reasoning_content`，否则会回 400。它不上屏（用户看正文），
             * 只随 `ToolReply.message` 一起回灌。
             */
            let mut reasoning = String::new();
            let mut final_text = String::new();
            let mut current_phase = None;
            let mut json_body = false;
            let mut emitted_any = false;
            let mut calls: std::collections::BTreeMap<usize, StreamToolCall> =
                std::collections::BTreeMap::new();
            let mut stream_err: Option<AiProviderError> = None;
            loop {
                let chunk = tokio::select! {
                    _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                    next = stream.next() => next,
                };
                let Some(chunk) = chunk else { break };
                let bytes = match chunk {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        stream_err = Some(map_reqwest(error));
                        break;
                    }
                };
                pending.extend_from_slice(&bytes);
                // Some gateways reply with a JSON completion despite stream=true.
                if json_body || pending.trim_ascii_start().first() == Some(&b'{') {
                    json_body = true;
                    if pending.len() > self.budget.max_response_bytes {
                        stream_err = Some(AiProviderError::ResponseTooLarge);
                        break;
                    }
                    continue;
                }
                while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = pending.drain(..=position).collect();
                    match Self::parse_stream_event(
                        &line,
                        status,
                        &mut full,
                        &mut reasoning,
                        &mut calls,
                        &mut current_phase,
                        &mut usage,
                        &mut truncated,
                    ) {
                        Ok(Some((delta, phase))) => {
                            emitted_any = true;
                            if phase.as_deref() == Some("final") {
                                final_text.push_str(&delta);
                            }
                            on_delta(&delta, phase.as_deref());
                        }
                        Ok(None) => {}
                        Err(error) => {
                            stream_err = Some(error);
                            break;
                        }
                    }
                }
                if stream_err.is_some() {
                    break;
                }
            }
            if stream_err.is_none() && json_body {
                let value = serde_json::from_slice(&pending)
                    .map_err(|_| self.status_error(status, &pending, None))?;
                let reply = Self::parse_tool_completion(&value, status)?;
                if !(reply.content.is_empty() && reply.tool_calls.is_empty()) {
                    if !reply.content.is_empty() {
                        on_delta(&reply.content, None);
                    }
                    return Ok(reply);
                }
                stream_err = Some(AiProviderError::Http {
                    status,
                    detail: "模型返回了空回复（没有正文内容）".into(),
                });
            }
            if stream_err.is_none() && !pending.is_empty() {
                match Self::parse_stream_event(
                    &pending,
                    status,
                    &mut full,
                    &mut reasoning,
                    &mut calls,
                    &mut current_phase,
                    &mut usage,
                    &mut truncated,
                ) {
                    Ok(Some((delta, phase))) => {
                        emitted_any = true;
                        if phase.as_deref() == Some("final") {
                            final_text.push_str(&delta);
                        }
                        on_delta(&delta, phase.as_deref());
                    }
                    Ok(None) => {}
                    Err(error) => stream_err = Some(error),
                }
            }

            let nothing_received = !emitted_any
                && full.trim().is_empty()
                && reasoning.trim().is_empty()
                && calls.is_empty();
            if let Some(err) = stream_err {
                let can_retry = nothing_received
                    && transient_stream_attempt + 1 < self.budget.max_attempts
                    && ((err.is_retryable() && !matches!(err, AiProviderError::Timeout))
                        || matches!(err, AiProviderError::Http { status: 200, .. }));
                if can_retry {
                    transient_stream_attempt += 1;
                    self.sleep_before_retry(transient_stream_attempt, None, cancel)
                        .await?;
                    continue;
                }
                return Err(err);
            }

            // Usage often arrives in a separate event after finish_reason.
            if truncated {
                return Err(AiProviderError::OutputLimit {
                    usage: usage.map(|u| (u.input, u.output)),
                });
            }
            let mut native = Vec::new();
            let mut tool_calls = Vec::new();
            for (index, call) in calls {
                if call.name.trim().is_empty() {
                    continue;
                }
                let id = if call.id.trim().is_empty() {
                    format!("call-{index}")
                } else {
                    call.id
                };
                let arguments = if call.arguments.trim().is_empty() {
                    "{}".to_string()
                } else {
                    call.arguments
                };
                native.push(serde_json::json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": call.name, "arguments": arguments },
                }));
                tool_calls.push(NativeToolCall {
                    id,
                    name: call.name,
                    arguments,
                });
            }

            /*
             * **空回复当失败**：供应商返回 200 但既没有正文也没有工具调用时，以前
             * 会 `Ok("")`，界面表现为"转了半天什么都没出现"。若什么都没收到，重试一次。
             */
            if full.trim().is_empty() && tool_calls.is_empty() {
                if nothing_received && transient_stream_attempt + 1 < self.budget.max_attempts {
                    transient_stream_attempt += 1;
                    self.sleep_before_retry(transient_stream_attempt, None, cancel)
                        .await?;
                    continue;
                }
                return Err(AiProviderError::Http {
                    status,
                    detail: "模型返回了空回复（没有正文内容）".to_string(),
                });
            }

            let has_tools = !native.is_empty();
            let mut message = if has_tools {
                serde_json::json!({ "role": "assistant", "content": full, "tool_calls": native })
            } else {
                serde_json::json!({ "role": "assistant", "content": full })
            };
            /*
             * 只有**带工具调用**的轮次才需要把思考内容回灌：纯正文轮已经结束，
             * 再传反而可能被供应商判成"非法字段"。
             */
            if has_tools && !reasoning.trim().is_empty() {
                message["reasoning_content"] = serde_json::json!(reasoning);
            }
            let content = if tool_calls.is_empty() && !final_text.trim().is_empty() {
                final_text.trim().to_string()
            } else {
                full.trim().to_string()
            };
            return Ok(ToolReply {
                usage,
                message,
                content,
                tool_calls,
            });
        }
    }

    /// 解一行**流式工具对话**的 SSE：返回本次新增正文，同时累积 `tool_calls`
    /// 与思考内容（`reasoning_content`）。
    fn parse_stream_event(
        line: &[u8],
        status: u16,
        full: &mut String,
        reasoning: &mut String,
        calls: &mut std::collections::BTreeMap<usize, StreamToolCall>,
        current_phase: &mut Option<String>,
        usage: &mut Option<CompletionUsage>,
        truncated: &mut bool,
    ) -> Result<Option<(String, Option<String>)>, AiProviderError> {
        let text = String::from_utf8_lossy(line);
        let text = text.trim();
        let Some(data) = text.strip_prefix("data:") else {
            return Ok(None);
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(None);
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
            // 心跳 / 非 JSON 行：跳过，别把整轮请求判死。
            return Ok(None);
        };
        if value.get("error").is_some() {
            return Err(AiProviderError::Http {
                status,
                detail: format!("模型流式响应报错：{}", value["error"]),
            });
        }
        if let Some(counts) = CompletionUsage::parse(&value) {
            // The final usage-only chunk may have no choices. Replace cumulative snapshots.
            *usage = Some(counts);
        }
        let choice = &value["choices"][0];
        *truncated |= choice["finish_reason"] == "length";
        let delta = &choice["delta"];
        if let Some(phase) = delta["phase"].as_str().or_else(|| choice["phase"].as_str()) {
            *current_phase = Some(phase.to_owned());
        }
        // 思考内容不回调给界面（那里只显示正文），但必须完整留在 message 里。
        if let Some(thought) = delta["reasoning_content"].as_str() {
            reasoning.push_str(thought);
        }
        if let Some(items) = delta["tool_calls"].as_array() {
            for item in items {
                let index = item["index"].as_u64().unwrap_or(0) as usize;
                let entry = calls.entry(index).or_default();
                if let Some(id) = item["id"].as_str().filter(|id| !id.is_empty()) {
                    entry.id = id.to_string();
                }
                if let Some(name) = item["function"]["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                {
                    entry.name.push_str(name);
                }
                if let Some(args) = item["function"]["arguments"].as_str() {
                    entry.arguments.push_str(args);
                }
            }
        }
        if let Some(content) = delta["content"].as_str() {
            if !content.is_empty() {
                if matches!(current_phase.as_deref(), Some("analysis" | "reasoning")) {
                    reasoning.push_str(content);
                } else {
                    full.push_str(content);
                    return Ok(Some((content.to_string(), current_phase.clone())));
                }
            }
        }
        Ok(None)
    }

    /// 连接测试：一次**最小的**真实请求。
    ///
    /// 优先 `GET /models`（最轻、不消耗生成额度）；服务端不支持时退化为
    /// 一次只要求极少输出的 `chat/completions`。
    /// 连接测试。**尝试次数与 AI 复核同一套统计**（都来自 Provider 的重试循环）。
    pub async fn test_connection(&self) -> AiProviderTestResult {
        let started = Instant::now();
        let model = self.config.model.clone();
        let cancel = AiCancel::new();
        let attempts = std::sync::atomic::AtomicU32::new(0);
        let mut used = 0u32;
        match self.probe_models(&cancel, &attempts).await {
            Ok(_) => {
                used = attempts.load(std::sync::atomic::Ordering::Relaxed).max(1);
                AiProviderTestResult {
                    ok: true,
                    latency_ms: elapsed_ms(started),
                    model,
                    message: "连接成功（GET /models）".to_string(),
                    error_code: None,
                    attempts: used,
                }
            }
            Err(first) => {
                used = attempts.load(std::sync::atomic::Ordering::Relaxed).max(1);
                // 404/405 = 这个网关没实现 /models，换成最小生成请求再试一次。
                if matches!(
                    first,
                    AiProviderError::Http {
                        status: 404 | 405,
                        ..
                    }
                ) {
                    match self.probe_chat(&cancel, &attempts).await {
                        Ok(()) => AiProviderTestResult {
                            ok: true,
                            latency_ms: elapsed_ms(started),
                            model,
                            message: "连接成功（最小生成请求）".to_string(),
                            error_code: None,
                            attempts: attempts.load(std::sync::atomic::Ordering::Relaxed).max(1),
                        },
                        Err(error) => self.failure(started, model, error, used),
                    }
                } else {
                    self.failure(started, model, first, used)
                }
            }
        }
    }

    fn failure(
        &self,
        started: Instant,
        model: String,
        error: AiProviderError,
        attempts: u32,
    ) -> AiProviderTestResult {
        AiProviderTestResult {
            ok: false,
            latency_ms: elapsed_ms(started),
            model,
            message: error.user_message(),
            error_code: Some(error.code().to_string()),
            attempts,
        }
    }

    async fn probe_models(
        &self,
        cancel: &AiCancel,
        attempts: &std::sync::atomic::AtomicU32,
    ) -> Result<Vec<u8>, AiProviderError> {
        let target = url::models_url(&self.config.base_url);
        let mut attempt = 0u32;
        loop {
            if cancel.is_cancelled() {
                return Err(AiProviderError::Cancelled);
            }
            attempt += 1;
            attempts.store(attempt, std::sync::atomic::Ordering::Relaxed);
            let request = self
                .client
                .get(&target)
                .bearer_auth(&self.api_key)
                .header("accept", "application/json");
            let response = tokio::select! {
                outcome = request.send() => outcome.map_err(map_reqwest)?,
                _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
            };
            let status = response.status().as_u16();
            let retry_after = retry_after_seconds(&response);
            // 多模型网关附带定价和架构信息，目录可能远大于普通对话响应。
            if (200..300).contains(&status) {
                return Self::read_capped(response, 8 * 1024 * 1024).await;
            }
            let body = self.read_limited(response).await?;
            let error = self.status_error(status, &body, retry_after);
            if !error.is_retryable() || attempt >= self.budget.max_attempts {
                return Err(error);
            }
            self.sleep_before_retry(attempt, retry_after, cancel)
                .await?;
        }
    }

    async fn probe_chat(
        &self,
        cancel: &AiCancel,
        attempts: &std::sync::atomic::AtomicU32,
    ) -> Result<(), AiProviderError> {
        let body = serde_json::json!({
            "model": self.config.model,
            "messages": [{"role": "user", "content": "ping"}],
            "stream": false,
        });
        let (status, bytes, _) = self
            .post_chat(&body, Some(4), false, None, cancel, attempts)
            .await?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(self.status_error(status, &bytes, None))
        }
    }

    /// 一次带有限重试的 `chat/completions` 调用。
    ///
    /// 取消点是**真的**：
    /// * 每轮开始前检查（取消后不会再发请求）；
    /// * `send()` 与 `select!` 竞争（请求还在飞也能立刻放弃）；
    /// * 退避等待与 `select!` 竞争（不会干等 8 秒）。
    async fn post_chat(
        &self,
        body: &serde_json::Value,
        max_tokens: Option<u32>,
        strict_json: bool,
        extra: Option<&serde_json::Value>,
        cancel: &AiCancel,
        attempts: &std::sync::atomic::AtomicU32,
    ) -> Result<(u16, Vec<u8>, u32), AiProviderError> {
        let target = url::completions_url(&self.config.base_url);
        let mut attempt = 0u32;
        let mut last_error: Option<AiProviderError> = None;

        while attempt < self.budget.max_attempts {
            if cancel.is_cancelled() {
                return Err(AiProviderError::Cancelled);
            }
            attempt += 1;
            attempts.store(attempt, std::sync::atomic::Ordering::Relaxed);
            let response = self
                .send_once(&target, max_tokens, body, strict_json, extra, cancel)
                .await?;
            let status = response.status().as_u16();
            let retry_after = retry_after_seconds(&response);
            let bytes = self.read_limited(response).await?;
            if (200..300).contains(&status) {
                return Ok((status, bytes, attempt));
            }
            // 明确说"不认识 response_format"时，去掉它再试一次。
            if strict_json && status == 400 && mentions_response_format(&bytes) {
                let retry = self
                    .send_once(&target, max_tokens, body, false, extra, cancel)
                    .await?;
                let retry_status = retry.status().as_u16();
                let retry_bytes = self.read_limited(retry).await?;
                if (200..300).contains(&retry_status) {
                    return Ok((retry_status, retry_bytes, attempt));
                }
                let error = self.status_error(retry_status, &retry_bytes, None);
                last_error = Some(error.clone());
                if !error.is_retryable() || attempt >= self.budget.max_attempts {
                    return Err(error);
                }
                continue;
            }
            let error = self.status_error(status, &bytes, retry_after);
            let retryable = error.is_retryable();
            last_error = Some(error.clone());
            if !retryable || attempt >= self.budget.max_attempts {
                return Err(error);
            }
            self.sleep_before_retry(attempt, retry_after, cancel)
                .await?;
        }
        Err(last_error.unwrap_or(AiProviderError::Timeout))
    }

    /// 发一次请求（**与取消信号竞争**，因此取消不会被"卡在网络里"耽误）。
    async fn send_once(
        &self,
        target: &str,
        max_tokens: Option<u32>,
        body: &serde_json::Value,
        strict_json: bool,
        extra: Option<&serde_json::Value>,
        cancel: &AiCancel,
    ) -> Result<reqwest::Response, AiProviderError> {
        let mut payload = serde_json::json!({
            "model": self.config.model,
            "temperature": 0.2,
            "stream": false,
            "messages": body["messages"].clone(),
        });
        if let Some(limit) = max_tokens {
            payload["max_tokens"] = serde_json::json!(limit);
        }
        if let Some(effort) = body
            .get("reasoning_effort")
            .filter(|_| self.is_openai_api())
        {
            payload["reasoning_effort"] = effort.clone();
        }
        if strict_json {
            // 要求结构化输出；不支持它的网关会被识别并去掉它重试一次。
            payload["response_format"] = serde_json::json!({"type": "json_object"});
        }
        // 额外字段（目前只有 Agent 的 `tools` / `tool_choice`）。
        if let Some(extra) = extra {
            if let Some(fields) = extra.as_object() {
                for (key, value) in fields {
                    payload[key] = value.clone();
                }
            }
        }
        self.prepare_chat_request(&mut payload);
        let request = self
            .client
            .post(target)
            .bearer_auth(&self.api_key)
            .header("accept", "application/json")
            .json(&payload);
        tokio::select! {
            outcome = request.send() => outcome.map_err(map_reqwest),
            _ = cancel.cancelled() => Err(AiProviderError::Cancelled),
        }
    }

    /// 退避等待。**取消能打断等待**，不会让"取消"变成等 8 秒之后的迟到通知。
    async fn sleep_before_retry(
        &self,
        attempt: u32,
        retry_after: Option<u64>,
        cancel: &AiCancel,
    ) -> Result<(), AiProviderError> {
        let capped = retry_after
            .map(|seconds| seconds.min(self.budget.max_backoff_seconds))
            .unwrap_or_else(|| {
                self.budget
                    .base_backoff_seconds
                    .saturating_mul(1 << attempt.min(4))
                    .min(self.budget.max_backoff_seconds)
            });
        if capped == 0 {
            return Ok(());
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(capped)) => Ok(()),
            _ = cancel.cancelled() => Err(AiProviderError::Cancelled),
        }
    }

    /// 读响应体，**带硬上限**（超了立刻放弃，不试图读完）。
    async fn read_limited(&self, response: reqwest::Response) -> Result<Vec<u8>, AiProviderError> {
        Self::read_capped(response, self.budget.max_response_bytes).await
    }

    async fn read_capped(
        mut response: reqwest::Response,
        limit: usize,
    ) -> Result<Vec<u8>, AiProviderError> {
        if let Some(length) = response.content_length() {
            if length as usize > limit {
                return Err(AiProviderError::ResponseTooLarge);
            }
        }
        let mut collected: Vec<u8> = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(map_reqwest)? {
            if collected.len() + chunk.len() > limit {
                return Err(AiProviderError::ResponseTooLarge);
            }
            collected.extend_from_slice(&chunk);
        }
        Ok(collected)
    }

    /// 把非 2xx 状态映射成**脱敏**的错误。
    fn status_error(&self, status: u16, body: &[u8], retry_after: Option<u64>) -> AiProviderError {
        let detail = sanitize_server_message(&String::from_utf8_lossy(body), &self.api_key);
        // Some gateways report an exhausted balance as 429. Do not retry it as throttling.
        if matches!(status, 400..=499) && explicit_balance_error(&detail) {
            return AiProviderError::Http {
                status,
                detail: "余额不足".to_string(),
            };
        }
        // Read structured codes before the generic 429 retry and before truncation
        // can hide the code at the end of a long provider diagnostic.
        let detail = if matches!(status, 400..=499) {
            provider_error_code(body).unwrap_or(detail)
        } else {
            detail
        };
        match status {
            401 | 403 => AiProviderError::Auth(format!("HTTP {status}：{detail}")),
            429 if matches!(
                detail.as_str(),
                "insufficient_quota" | "billing_hard_limit_reached"
            ) =>
            {
                AiProviderError::Http { status, detail }
            }
            429 => AiProviderError::RateLimited {
                retry_after_seconds: retry_after,
            },
            _ => AiProviderError::Http { status, detail },
        }
    }
}
