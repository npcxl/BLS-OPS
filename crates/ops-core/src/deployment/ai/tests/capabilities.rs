use super::*;

#[test]
pub(super) fn context_budget_stays_inside_the_model_window() {
    let auto = auto_input_tokens("deepseek-chat");
    assert_eq!(
        auto,
        DEEPSEEK_CONTEXT_WINDOW as usize - DEEPSEEK_CONTEXT_WINDOW as usize / 5
    );
    assert_eq!(context_budget_tokens("deepseek-chat", None), auto);
    // 声明过的档位原样生效：菜单写 1M，请求就带 1M。
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(300 * 1024)),
        300 * 1024
    );
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(600 * 1024)),
        600 * 1024
    );
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(1024 * 1024)),
        1024 * 1024
    );
    // 不在档位表里的值收敛到**窗口**以内（不是收敛到 80% 的 auto：
    // 否则"选了 900K、实际只有 816K"这类缩水看不出原因）。
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(2_000_000)),
        DEEPSEEK_CONTEXT_WINDOW as usize
    );
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(64 * 1024)),
        64 * 1024
    );
    // 未知模型按保守预算，绝不按用户选择放大。
    assert_eq!(
        context_budget_tokens("qwen-max", Some(200_000)),
        FALLBACK_INPUT_TOKENS
    );
}

#[test]
pub(super) fn declared_capability_overrides_the_builtin_table() {
    // 内置表不认识的模型（MiMo 这类）：用户在设置里声明之后，菜单与请求都能用上。
    let overrides = CapabilityOverride {
        context_window: Some(256 * 1024),
        budgets: Some(vec![128 * 1024, 256 * 1024]),
        efforts: Some(vec!["low".to_string(), "high".to_string()]),
        ..CapabilityOverride::default()
    };
    let capability = resolve_capability("mimo-2.6-pro", Some(&overrides));
    assert!(capability.known, "声明过就必须算已知，界面不能再报未登记");
    assert!(capability.overridden);
    assert_eq!(capability.context_window, 256 * 1024);
    assert_eq!(
        resolve_effort_with("mimo-2.6-pro", Some(&overrides), Some("high")),
        Some("high".to_string())
    );
    // 没声明的档位仍然不发：不替用户猜。
    assert_eq!(
        resolve_effort_with("mimo-2.6-pro", Some(&overrides), Some("medium")),
        None
    );
    assert_eq!(
        context_budget_tokens_with("mimo-2.6-pro", Some(&overrides), Some(128 * 1024)),
        128 * 1024
    );
    // 没有声明时保持"未知"：界面据此提示用户去补，而不是装作支持。
    let unknown = resolve_capability("mimo-2.6-pro", None);
    assert!(!unknown.known);
    assert!(unknown.efforts.is_empty());
    assert_eq!(unknown.auto_input_tokens(), FALLBACK_INPUT_TOKENS);
}

#[test]
pub(super) fn partial_declaration_falls_back_to_the_builtin_row() {
    // 只声明窗口：档位仍走内置表（deepseek 的三档）。
    let overrides = CapabilityOverride {
        context_window: Some(512 * 1024),
        ..CapabilityOverride::default()
    };
    let capability = resolve_capability("deepseek-chat", Some(&overrides));
    assert_eq!(capability.context_window, 512 * 1024);
    assert_eq!(capability.efforts, vec!["low", "high", "max"]);
    assert_eq!(
        capability.budgets,
        vec![300 * 1024, 600 * 1024, 1024 * 1024]
    );
}

// -- 思考强度与工具对话 ------------------------------------------------------

/// 一段 SSE：每个事件以 `data:` 开头，最后是 `[DONE]`。
pub(super) fn sse(events: &[&str]) -> String {
    let mut body = String::new();
    for event in events {
        body.push_str("data: ");
        body.push_str(event);
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

pub(super) fn tool_round_reply(body: String) -> Reply {
    Reply::Raw {
        status: 200,
        headers: Vec::new(),
        body,
    }
}

#[test]
pub(super) fn usage_only_chunks_replace_snapshots_and_never_enter_history() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"content":"OK"}}],"usage":null}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":3}}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":8,"total_tokens":108}}"#,
    ]))]);
    let mut text = String::new();
    let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
        vec![],
        serde_json::json!([]),
        &AiCancel::new(),
        None,
        None,
        |part, _| text.push_str(part),
    ))
    .unwrap();
    assert_eq!(text, "OK");
    assert!(reply.message.get("usage").is_none());
    let usage = reply.usage.unwrap();
    assert_eq!((usage.input, usage.output), (100, 8));
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains(r#""include_usage":true"#));
}

#[test]
pub(super) fn usage_json_completion_and_tool_fallback_preserve_counts() {
    for fallback in [false, true] {
        let mut replies = Vec::new();
        if fallback {
            replies.push(Reply::Json(
                400,
                r#"{"error":{"message":"unsupported tools"}}"#.into(),
            ));
        }
        replies.push(Reply::Json(200, chat_body("done")));
        let server = MockServer::spawn(replies);
        let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
            vec![],
            serde_json::json!([]),
            &AiCancel::new(),
            None,
            None,
            |_, _| {},
        ))
        .unwrap();
        assert_eq!(reply.content, "done");
        let usage = reply.usage.unwrap();
        assert_eq!((usage.input, usage.output), (10, 20));
        assert_eq!(server.requests().len(), if fallback { 2 } else { 1 });
    }
}

#[test]
pub(super) fn usage_option_rejection_keeps_tools_and_partial_usage_is_not_zero() {
    let server = MockServer::spawn(vec![
        Reply::Json(
            422,
            r#"{"error":{"message":"unsupported stream_options"}}"#.into(),
        ),
        tool_round_reply(sse(&[
            r#"{"choices":[{"delta":{"content":"OK"}}],"usage":{"prompt_tokens":15}}"#,
        ])),
    ]);
    let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
        vec![],
        serde_json::json!([]),
        &AiCancel::new(),
        None,
        None,
        |_, _| {},
    ))
    .unwrap();
    assert!(reply.usage.is_none());
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].contains("stream_options"));
    assert!(!requests[1].contains("stream_options"));
    assert!(requests[1].contains("tool_choice"));
}

#[test]
pub(super) fn tool_round_sends_reasoning_effort_and_returns_reasoning_content() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"reasoning_content":"先看一下"}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"run_shell","arguments":"{\"command\":\"uname -a\"}"}}]}}]}"#,
    ]))]);
    let advisor = advisor(&server, "test-key");
    let messages = vec![serde_json::json!({"role": "user", "content": "看看机器"})];
    let tools = serde_json::json!([{"type": "function", "function": {"name": "run_shell"}}]);
    let reply = block_on(advisor.chat_with_tools_stream(
        messages,
        tools,
        &AiCancel::new(),
        Some(512),
        Some("high"),
        |_, _| {},
    ))
    .expect("tool reply");

    assert_eq!(reply.tool_calls.len(), 1);
    // DeepSeek 带工具的下一轮必须把思考内容原样带回。
    assert_eq!(reply.message["reasoning_content"], "先看一下");

    let requests = server.requests();
    let (_, body) = requests[0].split_once("\r\n\r\n").expect("request body");
    let body: serde_json::Value = serde_json::from_str(body).expect("JSON body");
    assert_eq!(body["reasoning_effort"], "high");
    assert!(
        body.get("temperature").is_none(),
        "思考模式不能同时发 temperature"
    );
}

#[test]
pub(super) fn tool_stream_preserves_provider_phases_and_excludes_internal_text() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"phase":"analysis","content":"private"}}]}"#,
        r#"{"choices":[{"delta":{"phase":"commentary","content":"Checking."}}]}"#,
        r#"{"choices":[{"delta":{"phase":"final"}}]}"#,
        r#"{"choices":[{"delta":{"content":"Ready."}}]}"#,
    ]))]);
    let mut visible = Vec::new();
    let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
        vec![],
        serde_json::json!([]),
        &AiCancel::new(),
        Some(512),
        Some("high"),
        |text, phase| visible.push((text.to_owned(), phase.map(str::to_owned))),
    ))
    .expect("reply");
    assert_eq!(
        visible,
        vec![
            ("Checking.".into(), Some("commentary".into())),
            ("Ready.".into(), Some("final".into())),
        ]
    );
    assert_eq!(reply.content, "Ready.");
    // Without a subsequent tool round, private reasoning is not replayed to the provider.
    assert!(reply.message.get("reasoning_content").is_none());
    assert_eq!(reply.message["content"], "Checking.Ready.");
}

#[test]
pub(super) fn default_effort_keeps_temperature_and_omits_reasoning_effort() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"content":"机器正常。"}}]}"#,
    ]))]);
    let advisor = advisor(&server, "test-key");
    let messages = vec![serde_json::json!({"role": "user", "content": "还好吗"})];
    let tools = serde_json::json!([]);
    let _ = block_on(advisor.chat_with_tools_stream(
        messages,
        tools,
        &AiCancel::new(),
        Some(512),
        None,
        |_, _| {},
    ))
    .expect("reply");

    let requests = server.requests();
    let (_, body) = requests[0].split_once("\r\n\r\n").expect("request body");
    let body: serde_json::Value = serde_json::from_str(body).expect("JSON body");
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(body["temperature"], 0.2);
}

#[test]
pub(super) fn a_cancelled_review_stops_before_sending_anything() {
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body("{}"))]);
    let advisor = advisor(&server, "sk-x");
    let cancel = AiCancel::new();
    cancel.cancel();
    let outcome = review_outcome(&advisor, &cancel);
    assert_eq!(outcome.result.expect_err("已取消").code(), "cancelled");
    assert_eq!(server.requests().len(), 0, "取消后一个请求都不该发出");
}

#[test]
pub(super) fn a_cancelled_retry_wait_returns_without_sending_again() {
    // 第一次 429（可重试），退避等待中取消 → 不应再发第二次请求。
    let server = MockServer::spawn(vec![Reply::Raw {
        status: 429,
        // 给取消线程留足窗口，避免慢 runner 上退避已结束才取消。
        headers: vec![("retry-after", "5".to_string())],
        body: "{\"error\":\"slow down\"}".to_string(),
    }]);
    let advisor = advisor(&server, "sk-x");
    let cancel = AiCancel::new();
    let cancel_for_thread = cancel.clone();
    let seen = server.requests.clone();
    std::thread::spawn(move || {
        /*
         * 不要从测试开始就固定睡 150ms：慢 runner 上第一个请求可能还没到，
         * 取消会发生在发送前，断言就变成 0 次请求。等到第一次请求真的被
         * mock server 收到，再留 50ms 进入退避，然后取消。
         */
        for _ in 0..200 {
            let received = seen.lock().map(|items| !items.is_empty()).unwrap_or(false);
            if received {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        cancel_for_thread.cancel();
    });
    let outcome = review_outcome(&advisor, &cancel);
    assert_eq!(outcome.result.expect_err("应当取消").code(), "cancelled");
    assert_eq!(server.requests().len(), 1, "退避期间取消，第二次没有发出");
    assert!(outcome.attempts >= 1);
}

#[test]
pub(super) fn multimodal_capabilities_and_overrides_resolve_correctly() {
    let gemini = resolve_capability("gemini-2.5-pro", None);
    assert_eq!(gemini.supports_image, Some(true));
    assert_eq!(gemini.supports_video, Some(true));

    let gpt = resolve_capability("gpt-4o", None);
    assert_eq!(gpt.supports_image, Some(true));
    assert_eq!(gpt.supports_video, Some(false));

    let deepseek = resolve_capability("deepseek-chat", None);
    assert_eq!(deepseek.supports_image, Some(false));
    assert_eq!(deepseek.supports_video, Some(false));

    let overridden = resolve_capability(
        "deepseek-chat",
        Some(&CapabilityOverride {
            supports_image: Some(true),
            supports_video: Some(false),
            ..CapabilityOverride::default()
        }),
    );
    assert_eq!(overridden.supports_image, Some(true));
    assert_eq!(overridden.supports_video, Some(false));
}
