//! One offline streaming model turn, returning the request seen on the wire.
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub(crate) async fn model_turn(server: &TcpListener, delta: Value) -> Value {
    let (mut stream, _) = server.accept().await.unwrap();
    let mut data = Vec::new();
    let mut bytes = [0; 4096];
    let body = loop {
        let n = stream.read(&mut bytes).await.unwrap();
        assert!(n > 0);
        data.extend_from_slice(&bytes[..n]);
        if let Some(i) = data.windows(4).position(|s| s == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&data[..i]).to_lowercase();
            let len: usize = headers
                .lines()
                .find_map(|s| s.strip_prefix("content-length:"))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            if data.len() >= i + 4 + len {
                break serde_json::from_slice(&data[i + 4..i + 4 + len]).unwrap();
            }
        }
    };
    let response = if delta["type"] == "response.completed" {
        delta
    } else {
        let reason = if delta.get("tool_calls").is_some() {
            "tool_calls"
        } else {
            "stop"
        };
        json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}]})
    };
    let wire=format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\n\r\ndata: {response}\n\ndata: [DONE]\n\n");
    stream.write_all(wire.as_bytes()).await.unwrap();
    body
}
