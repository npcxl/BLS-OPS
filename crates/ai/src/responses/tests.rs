use super::*;
use crate::AiClientConfig;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[test]
fn chooses_endpoint_from_configuration_not_model_spelling() {
    assert!(preferred("https://api.openai.com/v1/"));
    assert!(preferred("https://api.openai.com/v1/chat/completions"));
    assert!(preferred("https://proxy.example/v1/responses"));
    assert!(!preferred("https://api.openai.com.example/v1"));
    assert!(!preferred("https://api.example/v1"));
    assert_eq!(
        crate::models_url("https://proxy.example/v1/responses"),
        "https://proxy.example/v1/models"
    );
    for status in [401, 403, 429, 500] {
        assert!(!tool_conflict(&AiError::Http {
            status,
            detail: "reasoning tools /responses".into()
        }));
    }
    assert!(!tool_conflict(&AiError::Http {
        status: 400,
        detail: "invalid API key".into()
    }));
}

#[test]
fn never_dispatches_partial_failed_or_repeated_calls() {
    let call =
        json!({"type":"function_call","call_id":"one","name":"server_info","arguments":"{}"});
    for value in [
        json!({"status":"incomplete","output":[call]}),
        json!({"status":"failed","output":[call]}),
        json!({"status":"completed","output":[call,call]}),
        json!({"status":"completed","output":[{"type":"function_call","id":"wrong-id","name":"server_info","arguments":"{}"}]}),
        json!({"status":"completed","output":[{"type":"function_call","call_id":"one","name":"server_info","arguments":"{"}]}),
    ] {
        assert!(Stream::default()
            .finish(value, "", "", &mut |_| {})
            .is_err());
    }
    let mut s = Stream::default();
    let mut noop = |_: &str| {};
    assert!(s.consume(b"data: [DONE]", &mut noop).unwrap().is_none());
    assert!(s
        .consume(br#"data: {"type":"response.incomplete"}"#, &mut noop)
        .is_err());
}

#[tokio::test]
async fn conflicting_gateway_then_stateless_tool_result_and_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let gateway = tokio::spawn(async move {
        let mut requests = vec![];
        for turn in 0..3 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![];
            let mut buf = [0; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buf[..n]);
                let Some(start) = request.windows(4).position(|v| v == b"\r\n\r\n") else {
                    continue;
                };
                let Ok(body) = serde_json::from_slice::<Value>(&request[start + 4..]) else {
                    continue;
                };
                let path = String::from_utf8_lossy(&request[..start])
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string();
                requests.push((path, body));
                break;
            }
            let reply=match turn {
                0=>r#"{"error":{"message":"function tools conflict with the default reasoning_effort in Chat Completions. Check /v1/responses"}}"#.to_owned(),
                1=>json!({"status":"completed","output":[
                    {"type":"reasoning","id":"rs_1","encrypted_content":"opaque","summary":[]},
                    {"type":"function_call","id":"fc_1","call_id":"call_1","name":"server_info","arguments":"{\"view\":\"services\"}"}
                ]}).to_string(),
                _=>format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                    json!({"type":"response.output_text.delta","delta":"已核验"}),
                    json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"已核验。"}]}],"usage":{"input_tokens":50,"output_tokens":3,"total_tokens":53}}})),
            };
            let status = if turn == 0 {
                "400 Bad Request"
            } else {
                "200 OK"
            };
            let kind = if turn == 2 {
                "text/event-stream"
            } else {
                "application/json"
            };
            let raw = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n{reply}"
            );
            socket.write_all(raw.as_bytes()).await.unwrap();
        }
        requests
    });
    let client = OpenAiClient::new(AiClientConfig {
        base_url: url,
        model: "any-name".into(),
        api_key: "test".into(),
        allow_insecure_http: true,
        timeout_seconds: 5,
    })
    .unwrap();
    let mut turns = vec![ChatTurn::new("user", "检查")];
    let schema = json!([{"type":"function","function":{"name":"server_info","parameters":{"type":"object"}}}]);
    let cancel = CancellationToken::new();
    let first = client
        .chat_stream_with_tools(turns.clone(), Some(schema.clone()), &cancel, |_| panic!())
        .await
        .unwrap();
    assert_eq!(first.tool_calls[0].id, "call_1");
    turns.push(first.assistant_turn());
    assert!(!format!("{first:?}").contains("opaque"));
    assert!(!serde_json::to_string(&turns).unwrap().contains("opaque"));
    turns.push(ChatTurn::tool_result("call_1", "observed"));
    let mut text = String::new();
    let reply = client
        .chat_stream_with_tools(turns, Some(schema), &cancel, |s| text.push_str(s))
        .await
        .unwrap();
    assert_eq!(reply.content, "已核验。");
    assert_eq!(text, reply.content);
    assert_eq!(reply.usage.unwrap().total_tokens, 53);
    let requests = gateway.await.unwrap();
    assert_eq!(requests[0].0, "/v1/chat/completions");
    for (path, body) in &requests[1..] {
        assert_eq!(path, "/v1/responses");
        assert_eq!(body["store"], false);
        assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
        assert_eq!(body["tools"][0]["name"], "server_info");
        assert!(body.get("messages").is_none() && body.get("reasoning_effort").is_none());
    }
    assert_eq!(requests[2].1["input"][1]["encrypted_content"], "opaque");
    assert_eq!(
        requests[2].1["input"][3],
        json!({"type":"function_call_output","call_id":"call_1","output":"observed"})
    );
}
