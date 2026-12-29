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
    let line = b"data: {\"choices\":[{\"delta\":{\"content\":\"\xe4\xbd\xa0\xe5\xa5\xbd\"}}]}\n";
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
    let error = parse_sse_line(error, 200, &mut error_state, &mut |_| {}).expect_err("error event");
    assert!(!error.user_message().contains("sk-abcdefghijklmnop"));
    assert!(error.user_message().contains("[REDACTED]"));

    let mut usage_state = line_state();
    let usage = b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5,\"total_tokens\":15}}";
    parse_sse_line(usage, 200, &mut usage_state, &mut |_| {}).expect("usage");
    assert_eq!(
        usage_state.usage,
        Some(TokenUsage {
            prompt_tokens: 10,
            cached_tokens: None,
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
    .expect("client")
    .with_reconnect(|_, _| panic!("must not replay partial text"));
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

#[test]
fn cache_hits_are_a_subset_of_input() {
    let usage = parse_usage(
        &serde_json::json!({"prompt_tokens":48,"prompt_tokens_details":{"cached_tokens":32}}),
    )
    .unwrap();
    assert_eq!((usage.prompt_tokens, usage.cached_tokens), (48, Some(32)));
    assert_eq!(
        parse_usage(&serde_json::json!({"prompt_tokens":12,"prompt_cache_hit_tokens":40}))
            .unwrap()
            .cached_tokens,
        None
    );
}

#[tokio::test]
async fn stop_interrupts_reconnect_before_the_next_request() {
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let notify = move |n, max| {
        assert_eq!((n, max), (1, 5));
        stop.cancel();
    };
    let mut retry = Retry {
        notify: Some(&notify),
        used: 0,
    };
    assert_eq!(retry.wait(&cancel, None).await, Err(AiError::Cancelled));
    assert_eq!(retry.used, 1);
}

#[tokio::test]
async fn retry_limit_and_long_retry_after_end_the_request() {
    let notify = |_, _| panic!("unexpected retry");
    let mut retry = Retry {
        notify: Some(&notify),
        used: 0,
    };
    let cancel = CancellationToken::new();
    assert_eq!(retry.wait(&cancel, Some(60)).await, Ok(false));
    retry.used = 5;
    assert_eq!(retry.wait(&cancel, None).await, Ok(false));
}

#[test]
fn opskey_protects_history_and_tool_results_before_either_transport() {
    let mut turns = vec![
        ChatTurn::new("system", "Work"),
        ChatTurn::new("user", "旧的密码是TestOnly42，⟦OPSKey⟧"),
        ChatTurn::tool_result("id", "access_token=TestOnly43\nother TestKey44"),
    ];
    protect_turns(&mut turns, "TestKey44");
    let text = serde_json::to_string(&turns).unwrap();
    for raw in ["TestOnly42", "TestOnly43", "TestKey44"] {
        assert!(!text.contains(raw));
    }
    assert!(turns[0].content.contains("OPSKey"));
    assert_eq!(turns[2].tool_call_id.as_deref(), Some("id"));
}
