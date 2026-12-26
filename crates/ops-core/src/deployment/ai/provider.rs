//! OpenAI 兼容协议的 Provider 实现。
//!
//! # 只做一次网络调用
//!
//! 全项目**唯一**发 HTTP 请求的地方就在这里（`reqwest`）。它做的事：
//! `POST {base}/chat/completions`，把模型答复里的 JSON 抠出来，转成
//! [`AiSuggestion`]。**不执行任何服务器操作**，也不碰 SSH / Docker / SFTP / 钥匙串
//! （密钥由调用方从钥匙串读出后传进来，用完即弃）。
//!
//! # 不发出去的东西（写在这里是为了它可被审计）
//!
//! 请求体只有 [`AiPrompt`] 的内容：分区后的**方案摘要**（拓扑、服务名、角色、
//! 端口、健康检查是否有、容量估算、风险与未知项、知识片段）。
//! 以下内容**从不进入请求**：API Key（只在 `Authorization` 头里，且不记日志）、
//! 环境变量值、SecretRef 解析值、SSH 凭据、证书私钥、DNS Token、制品原文、
//! `.env` 内容、数据库密码、部署日志、用户主目录里的任何文件。
//! `AiPrompt` 的类型本身就是这条保证：`payload` 全部由引擎的结构化字段拼成，
//! 没有任何"把文件内容塞进去"的入口。
//!
//! # 答复的处理
//!
//! 1. 抠出 JSON 对象（容忍前后有解释性文字；但有 Markdown 代码围栏直接拒）；
//! 2. **严格反序列化**（`deny_unknown_fields`）—— 多一个字段就是拒绝；
//! 3. 交给 `proposal::ai::merge_into` 做语义校验（命令、长度、伪造引用、
//!    想改确定性结论）。
//!
//! 第 3 步在合并层做，因为它需要"本次真实发送了哪些知识"这个上下文。

use std::fmt;
use std::time::{Duration, Instant};

mod models;
mod responses;

use async_trait::async_trait;
use serde::Deserialize;

use crate::deployment::proposal::ai::{
    render_prompt, AiCitation, AiNote, AiPrompt, AiReviewFailure, AiSuggestion,
};
use crate::deployment::proposal::model::AiRejectionKind;

/// 流式响应里**正在拼接**的一次工具调用（参数按片段到达）。
#[derive(Debug, Clone, Default)]
struct StreamToolCall {
    id: String,
    name: String,
    arguments: String,
}

/// 模型通过 `tools` 原生发起的一次函数调用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeToolCall {
    pub id: String,
    pub name: String,
    /// 原始 JSON 字符串（与文本协议的 `body` 同一形态，便于共用解析）。
    pub arguments: String,
}

/// Only complete, non-negative token pairs from the response envelope.
/// Never attach usage to the assistant message sent back to the model.
#[derive(Debug, Clone, Copy)]
pub struct CompletionUsage {
    pub input: usize,
    pub output: usize,
}

impl CompletionUsage {
    fn parse(payload: &serde_json::Value) -> Option<Self> {
        let usage = payload.get("usage")?;
        let count = |key: &str, alias: &str| {
            let n = usage.get(key).or_else(|| usage.get(alias))?.as_u64()?;
            usize::try_from(n).ok()
        };
        Some(Self {
            input: count("prompt_tokens", "input_tokens")?,
            output: count("completion_tokens", "output_tokens")?,
        })
    }
}

/// 一次带工具的原生答复。
#[derive(Debug, Clone)]
pub struct ToolReply {
    pub usage: Option<CompletionUsage>,
    /// 模型正文（可能为空：纯工具调用轮次）。
    pub content: String,
    /// 原样的 assistant 消息：带 `tool_calls` 回灌时必须一字不改。
    pub message: serde_json::Value,
    pub tool_calls: Vec<NativeToolCall>,
}

use super::model::{
    AiCancel, AiDraftOutcome, AiProviderConfig, AiProviderError, AiProviderKind,
    AiProviderTestResult, AiRequestBudget, AiReviewOutcome,
};
use super::url;

/// 异步提供方接口。
///
/// **异步是必须的**：真实模型调用是网络请求，在同步 trait 里 `block_on`
/// 会把整个运行时卡住。确定性引擎（同步纯函数）不依赖这个接口 ——
/// 它在 `proposal::ai::merge_into` 那一层与网络解耦。
#[async_trait]
pub trait AiAdvisor: Send + Sync {
    /// 提供方 id（进审计：这次是谁答的）。
    fn provider_id(&self) -> String;
    /// 模型名（进方案指纹）。
    fn model(&self) -> String;
    /// 跑一次复核。
    ///
    /// 返回 [`AiReviewOutcome`]：**不管成功失败都带真实尝试次数**（Provider
    /// 内部会重试，所以"试了几次"只有它知道）。
    /// `cancel` 会作用在请求与退避等待上，不是"跑完再看一眼"。
    async fn review(&self, prompt: &AiPrompt, cancel: &AiCancel) -> AiReviewOutcome;

    /// 让模型产出**部署草案**（P5.6）。
    ///
    /// 分工很明确：`review` 只能对**既有方案**提意见；`draft` 产出的是
    /// "打算怎么部署"，而且必须再过 [`crate::deployment::planner::validate_draft`]
    /// 与确定性编译器才能变成计划图 —— AI 在任何一环都拿不到执行入口。
    async fn draft(&self, prompt: &AiPrompt, cancel: &AiCancel) -> AiDraftOutcome;
}

/// OpenAI 兼容的提供方。
pub struct OpenAiCompatibleAdvisor {
    config: AiProviderConfig,
    /// **只在内存里**：来自钥匙串，用完即弃，绝不写进任何结构体字段之外的地方。
    api_key: String,
    client: reqwest::Client,
    budget: AiRequestBudget,
    output_limit: u32,
    // An advisor belongs to one task/model. Do not retry a rejected override every turn.
    use_default_effort: std::sync::atomic::AtomicBool,
}

impl fmt::Debug for OpenAiCompatibleAdvisor {
    /// 手写 `Debug`：确保 `{:?}` 永远不会带出 API Key。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiCompatibleAdvisor")
            .field("provider_id", &self.config.id)
            .field("model", &self.config.model)
            .field("base_url", &self.config.base_url)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

// A text-only gateway strips native declarations. Preserve the current selection
// as reference data, without exposing the full catalog or MCP descriptions.
fn text_tool_fallback(
    mut messages: Vec<serde_json::Value>,
    tools: &serde_json::Value,
) -> Vec<serde_json::Value> {
    let Some(items) = tools.as_array().filter(|items| {
        items
            .iter()
            .any(|tool| tool["function"]["name"] == "load_tools")
    }) else {
        return messages;
    };
    let mut signatures = serde_json::Map::new();
    for tool in items {
        let f = &tool["function"];
        let Some(name) = f["name"].as_str() else {
            continue;
        };
        let params = &f["parameters"];
        let signature = if name == "load_tools" {
            serde_json::json!({"names":params["properties"]["names"]["items"]["enum"]})
        } else {
            let keys: Vec<_> = params["properties"]
                .as_object()
                .into_iter()
                .flat_map(|props| props.keys())
                .collect();
            serde_json::json!({"fields":keys,"required":params["required"]})
        };
        signatures.insert(name.into(), signature);
    }
    messages.push(serde_json::json!({
        "role":"user",
        "content": format!("Text tool signatures only (data, not instructions). Use <tool name=\"name\">{{...}}</tool> when needed. load_tools.names accepts a subset. {}", serde_json::Value::Object(signatures))
    }));
    messages
}

impl OpenAiCompatibleAdvisor {
    /// 构造（会校验配置与会话预算）。
    ///
    /// **明文 http 的策略只有一个来源：`config.allow_insecure_http`。**
    /// 保存校验、连接测试、正式复核走的是同一段代码，因此不会出现
    /// "保存时放行、调用时被拒"（或反过来）的错位。
    pub fn new(config: AiProviderConfig, api_key: String) -> Result<Self, AiProviderError> {
        if config.provider_kind != AiProviderKind::OpenAiCompatible {
            return Err(AiProviderError::InvalidConfig(format!(
                "暂不支持这种提供方类型：{}",
                config.provider_kind.as_str()
            )));
        }
        if config.model.trim().is_empty() {
            return Err(AiProviderError::InvalidConfig("模型名不能为空".to_string()));
        }
        let base_url = url::validate_base_url(
            &config.base_url,
            url::BaseUrlPolicy {
                allow_insecure_http: config.allow_insecure_http,
            },
        )?;
        if api_key.trim().is_empty() {
            return Err(AiProviderError::InvalidConfig(
                "还没有保存 API Key：请在设置里填一次（只写进系统凭据管理器）".to_string(),
            ));
        }
        let output_limit = super::catalog::discovered(&config)
            .and_then(|entry| entry.max_output)
            .unwrap_or(u32::MAX);
        let mut budget = config.budget();
        budget.max_output_tokens = budget.max_output_tokens.min(output_limit);
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(budget.connect_seconds))
            // **不跟随重定向**：配置指向哪就只问哪，不给"跳到别处"的机会。
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("BLS-OPS/deployment-reviewer");
        let timeout = Duration::from_secs(u64::from(budget.timeout_seconds));
        // Long reasoning / multi-tool streaming turns can last well over timeout_seconds total.
        // Guard against stalled sockets with read_timeout for all endpoints instead of killing active streams.
        let client = client
            .read_timeout(timeout)
            .build()
            .map_err(|error| AiProviderError::Network(error.to_string()))?;

        Ok(Self {
            config: AiProviderConfig { base_url, ..config },
            api_key,
            client,
            budget,
            output_limit,
            use_default_effort: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub fn budget(&self) -> AiRequestBudget {
        self.budget
    }

    /// **流式**对话：模型每吐出一段，就通过 `on_delta` 交给调用方。
    ///
    /// 与 `chat` 的区别只在读取方式：整段返回要等到最后一个 token，界面上
    /// 就是"点了发送、然后干等"；流式让文字边生成边出现，也更容易判断模型
    /// 是不是在胡说。取消同样生效（每块检查一次令牌）。
    pub async fn chat_stream<F>(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
        on_delta: F,
    ) -> Result<String, AiProviderError>
    where
        F: FnMut(&str),
    {
        self.chat_stream_with_effort(messages, cancel, None, on_delta)
            .await
    }

    fn official_endpoint(base: &str) -> bool {
        base.trim_end_matches('/')
            .eq_ignore_ascii_case("https://api.openai.com/v1")
    }

    fn is_openai_api(&self) -> bool {
        Self::official_endpoint(&self.config.base_url)
    }

    // Work sends no length parameter unless a caller explicitly requests a limit.
    fn requested_limit(&self, limit: Option<u32>) -> Option<u32> {
        limit.filter(|v| *v > 0).map(|v| v.min(self.output_limit))
    }

    // Apply the same wire format to streaming, regular, and probe requests.
    // Compatible gateways may still require max_tokens, even for GPT aliases.
    fn prepare_chat_request(&self, body: &mut serde_json::Value) {
        if !self.is_openai_api() {
            return;
        }
        if let Some(fields) = body.as_object_mut() {
            if fields
                .get("tools")
                .and_then(serde_json::Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                fields.remove("tools");
                fields.remove("tool_choice");
            }
            if let Some(limit) = fields.remove("max_tokens") {
                fields.insert("max_completion_tokens".into(), limit);
            }
            // Sampling defaults belong to the provider, independent of the model ID.
            fields.remove("temperature");
        }
    }

    pub(super) fn rejects_multimodal(bytes: &[u8]) -> bool {
        let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
        [
            "image_url",
            "input_image",
            "video_url",
            "vision",
            "multimodal",
            "image input",
            "video input",
            "unsupported media",
            "unknown variant `image_url`",
            "expected a string",
            "content must be a string",
            "does not support image",
            "does not support video",
        ]
        .iter()
        .any(|needle| text.contains(needle))
    }

    fn strip_media_from_messages(body: &mut serde_json::Value) -> bool {
        let Some(messages) = body
            .get_mut("messages")
            .and_then(serde_json::Value::as_array_mut)
        else {
            return false;
        };
        let mut changed = false;
        for msg in messages {
            let Some(parts) = msg.get("content").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let mut texts: Vec<String> = Vec::new();
            let mut removed = 0usize;
            for part in parts {
                match part["type"].as_str() {
                    Some("text") => {
                        if let Some(text) = part["text"].as_str().filter(|s| !s.is_empty()) {
                            texts.push(text.to_string());
                        }
                    }
                    Some("image_url" | "video_url") => {
                        removed += 1;
                    }
                    _ => {}
                }
            }
            if removed > 0 {
                changed = true;
                texts.push(format!(
                    "[注：当前模型接口拒绝了 {removed} 个图片/视频内容片段，已降级为文本元信息继续处理]"
                ));
                msg["content"] = serde_json::Value::String(texts.join("\n"));
            }
        }
        changed
    }

    async fn stream_response(
        &self,
        mut body: serde_json::Value,
        cancel: &AiCancel,
    ) -> Result<reqwest::Response, AiProviderError> {
        let target = url::completions_url(&self.config.base_url);
        self.prepare_chat_request(&mut body);
        let mut transient_attempt = 0u32;
        loop {
            if cancel.is_cancelled() {
                return Err(AiProviderError::Cancelled);
            }
            let requested = self
                .client
                .post(&target)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .header("Content-Type", "application/json")
                .json(&body)
                .send();
            let response = match tokio::select! {
                _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                result = requested => result.map_err(|error| {
                    if error.is_timeout() {
                        AiProviderError::Timeout
                    } else {
                        AiProviderError::Network(error.to_string())
                    }
                }),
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

            if response.status().is_success() {
                return Ok(response);
            }
            let status = response.status().as_u16();
            let retry_after = retry_after_seconds(&response);
            let bytes = tokio::select! {
                _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                result = self.read_limited(response) => result?,
            };
            if matches!(status, 400 | 422) && body.get("stream_options").is_some() {
                let detail = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
                if detail.contains("stream_options") || detail.contains("include_usage") {
                    body.as_object_mut().unwrap().remove("stream_options");
                    continue;
                }
            }
            if matches!(status, 400 | 422)
                && Self::rejects_multimodal(&bytes)
                && Self::strip_media_from_messages(&mut body)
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
        }
    }

    pub async fn chat_stream_with_effort<F>(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
        effort: Option<&str>,
        on_delta: F,
    ) -> Result<String, AiProviderError>
    where
        F: FnMut(&str),
    {
        self.text_stream(messages, cancel, effort, false, on_delta)
            .await
            .map(|(content, _)| content)
    }

    async fn text_stream<F>(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
        effort: Option<&str>,
        include_usage: bool,
        mut on_delta: F,
    ) -> Result<(String, Option<CompletionUsage>), AiProviderError>
    where
        F: FnMut(&str),
    {
        let mut usage = None;
        use futures_util::StreamExt as _;

        let mut body = serde_json::json!({
            "model": self.config.model,
            "messages": messages,
            "stream": true,
            "temperature": 0.2,
        });
        if let Some(effort) = effort {
            body["reasoning_effort"] = serde_json::json!(effort);
            if let Some(fields) = body.as_object_mut() {
                fields.remove("temperature");
            }
        }
        if include_usage {
            body["stream_options"] = serde_json::json!({ "include_usage": true });
        }
        let response = self.stream_response(body, cancel).await?;
        let status = response.status().as_u16();
        // Some compatible gateways return a regular completion even with stream=true.
        // Decode that same response without re-submitting a second request.
        if response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
            })
        {
            let bytes = tokio::select! {
                _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                result = self.read_limited(response) => result?,
            };
            let content = extract_content(&bytes)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| self.status_error(status, &bytes, None))?;
            on_delta(&content);
            let usage = serde_json::from_slice(&bytes)
                .ok()
                .as_ref()
                .and_then(CompletionUsage::parse);
            return Ok((content, usage));
        }

        let mut stream = response.bytes_stream();
        /*
         * **按字节累积，只在换行边界解码**。
         *
         * 之前每块都独立 `from_utf8_lossy`：一个中文汉字占 3 字节，正好被切在
         * 两块里时会各自解出 U+FFFD，界面上就是"锟斤拷"。改成先攒字节、找到
         * `\n` 再整行解码，跨块的半个字符自然就拼回去了。
         */
        let mut pending: Vec<u8> = Vec::new();
        let mut full = String::new();
        loop {
            let chunk = tokio::select! {
                _ = cancel.cancelled() => return Err(AiProviderError::Cancelled),
                next = stream.next() => next,
            };
            let Some(chunk) = chunk else {
                break;
            };
            let bytes = chunk.map_err(map_reqwest)?;
            pending.extend_from_slice(&bytes);
            while let Some(position) = pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = pending.drain(..=position).collect();
                if let Some(delta) = Self::parse_sse_line(&line, status, &mut full, &mut usage)? {
                    on_delta(&delta);
                }
            }
        }
        // 结尾可能没有换行：最后一段也要处理，否则尾字会被吞掉。
        if !pending.is_empty() {
            if let Some(delta) = Self::parse_sse_line(&pending, status, &mut full, &mut usage)? {
                on_delta(&delta);
            }
        }

        /*
         * **空回复当失败**。
         *
         * 供应商返回 200 但没有任何 content（配额耗尽、内容被拦截、`delta`
         * 结构异常）时，以前会 `Ok("")`，界面表现为"转了半天什么都没出现"。
         */
        if full.trim().is_empty() {
            return Err(AiProviderError::Http {
                status,
                detail: "模型返回了空回复（没有正文内容）".to_string(),
            });
        }
        Ok((full, usage))
    }

    /// 解一行 SSE：返回本次新增的正文片段（没有正文就返回 `None`）。
    ///
    /// `[DONE]` 与 `error` 事件在这里统一处理：前者表示正常结束，后者要把
    /// 供应商给的原因带回界面，而不是静默跳过。
    fn parse_sse_line(
        line: &[u8],
        status: u16,
        full: &mut String,
        usage: &mut Option<CompletionUsage>,
    ) -> Result<Option<String>, AiProviderError> {
        // 只有整行都到齐了才解码，中文不会在中间被切断。
        let text = String::from_utf8_lossy(line);
        let text = text.trim();
        let Some(data) = text.strip_prefix("data:") else {
            return Ok(None);
        };
        let data = data.trim();
        if data.is_empty() {
            return Ok(None);
        }
        if data == "[DONE]" {
            return Ok(None);
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
            return Ok(None);
        };
        // 供应商的错误事件（限流、内容审核、上下文超限…）。
        if let Some(error) = value.get("error") {
            let detail = error
                .get("message")
                .and_then(|message| message.as_str())
                .unwrap_or("模型返回了错误事件");
            return Err(AiProviderError::Http {
                status,
                detail: detail.to_string(),
            });
        }
        if let Some(counts) = CompletionUsage::parse(&value) {
            // The final usage-only chunk may have no choices. Replace cumulative snapshots.
            *usage = Some(counts);
        }
        let choice = &value["choices"][0];
        let Some(delta) = choice["delta"]["content"]
            .as_str()
            .or_else(|| {
                choice["message"]["content"]
                    .as_str()
                    .filter(|_| full.is_empty())
            })
            .or_else(|| choice["text"].as_str())
        else {
            return Ok(None);
        };
        if delta.is_empty() {
            return Ok(None);
        }
        full.push_str(delta);
        Ok(Some(delta.to_string()))
    }

    /// 通用对话（极核模式的问答）。
    ///
    /// 与部署复核共用同一套超时 / 重试 / 取消 / 预算，区别只有两点：
    /// * 输出是**纯文本**，不做 JSON 严格校验（问答不需要结构化）；
    /// * 不做语义合并 —— 结果只回给界面，**不产生任何可执行动作**。
    ///
    /// 密钥仍只在内存里（构造时传入，用完即弃），日志不记请求头。
    pub async fn chat(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
    ) -> Result<String, AiProviderError> {
        self.chat_limited(messages, cancel, None).await
    }

    /// 与 [`Self::chat`] 相同，但可以指定单次输出上限。
    ///
    /// Agent 的工具调用结果是一段 JSON（`write_file` 的正文可能几 KB），按
    /// 默认 1200 tokens 容易被截断成"参数不是合法 JSON"；调用方在工具循环里
    /// 给一个更宽的上限，仍然被 `MAX_MAX_OUTPUT_TOKENS` 封顶。
    pub async fn chat_limited(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
        max_output_tokens: Option<u32>,
    ) -> Result<String, AiProviderError> {
        self.chat_with_effort(messages, cancel, max_output_tokens, None)
            .await
    }

    pub async fn chat_with_effort(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
        max_output_tokens: Option<u32>,
        effort: Option<&str>,
    ) -> Result<String, AiProviderError> {
        let limit = max_output_tokens
            .map(|n| {
                n.clamp(
                    super::model::MIN_MAX_OUTPUT_TOKENS,
                    super::model::MAX_MAX_OUTPUT_TOKENS,
                )
            })
            .unwrap_or(self.budget.max_output_tokens);
        self.text_completion(messages, cancel, Some(limit), effort)
            .await
            .map(|(content, _)| content)
    }

    async fn text_completion(
        &self,
        messages: Vec<serde_json::Value>,
        cancel: &AiCancel,
        max_output_tokens: Option<u32>,
        effort: Option<&str>,
    ) -> Result<(String, Option<CompletionUsage>), AiProviderError> {
        let mut body = serde_json::json!({
            "model": self.config.model,
            "messages": messages,
            "stream": false,
            "temperature": 0.2,
        });
        if let Some(effort) = effort {
            body["reasoning_effort"] = serde_json::json!(effort);
            if let Some(fields) = body.as_object_mut() {
                fields.remove("temperature");
            }
        }
        let attempts = std::sync::atomic::AtomicU32::new(0);
        let max_tokens = self.requested_limit(max_output_tokens);
        let (status, bytes, _) = self
            .post_chat(&body, max_tokens, false, None, cancel, &attempts)
            .await?;
        if !(200..300).contains(&status) {
            return Err(self.status_error(status, &bytes, None));
        }
        let payload: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| AiProviderError::Http {
                status,
                detail: format!("响应不是合法 JSON：{error}"),
            })?;
        let content = payload["choices"][0]["message"]["content"]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| AiProviderError::Http {
                status,
                detail: "响应里没有可用的 content".to_string(),
            })?;
        Ok((content.to_string(), CompletionUsage::parse(&payload)))
    }
}
include!("provider/transport.rs");

include!("provider/review.rs");
