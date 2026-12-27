//! Exercise the real function-call loop against two loopback fixtures, without credentials.
use super::*;
use crate::scheduler::TaskScheduler;
use rust_ops_ai::AiClientConfig;
use rust_ops_common::events::EventBus;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn model_turn(server: &TcpListener, delta: Value) -> Value {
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
    let reason = if delta.get("tool_calls").is_some() {
        "tool_calls"
    } else {
        "stop"
    };
    let response = json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
    let wire=format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\n\r\ndata: {response}\n\ndata: [DONE]\n\n");
    stream.write_all(wire.as_bytes()).await.unwrap();
    body
}
#[tokio::test]
async fn database_chat_only_dispatches_to_the_bound_redis_profile() {
    let redis = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let profile:Profile=serde_json::from_value(json!({
        "id":Uuid::new_v4(),"engine":"Redis","host":"127.0.0.1","port":redis.local_addr().unwrap().port(),
        "user":"","database":"0","path":null,"protected":false,"work_name":"fixture-private-title"
    })).unwrap();
    let client = OpenAiClient::new(AiClientConfig {
        base_url: format!("http://{}/v1", model.local_addr().unwrap()),
        model: "stub".into(),
        allow_insecure_http: true,
        api_key: "fixture".into(),
        timeout_seconds: 4,
    })
    .unwrap();
    let mock = tokio::spawn(async move {
        let (mut socket, _) = redis.accept().await.unwrap();
        let mut packet = [0; 4096];
        let mut raw = Vec::new();
        loop {
            let n = socket.read(&mut packet).await.unwrap();
            assert!(n > 0);
            raw.extend_from_slice(&packet[..n]);
            while let Some(i) = raw.iter().position(|c| *c == b'*') {
                let text = String::from_utf8_lossy(&raw[i..]);
                let Some((header, _)) = text.split_once("\r\n") else {
                    break;
                };
                let args: usize = header[1..].parse().unwrap();
                let Some(end) = text
                    .match_indices("\r\n")
                    .nth(args * 2)
                    .map(|(end, _)| i + end + 2)
                else {
                    break;
                };
                let cmd = String::from_utf8_lossy(&raw[i..end]).to_ascii_uppercase();
                if cmd.contains("DBSIZE") {
                    socket.write_all(b":73\r\n").await.unwrap();
                    return;
                }
                assert!(cmd.contains("CLIENT") || cmd.contains("SELECT"));
                socket.write_all(b"+OK\r\n").await.unwrap();
                raw.drain(..end);
            }
        }
    });
    let scheduler = TaskScheduler::new(tokio::runtime::Handle::current(), EventBus::new());
    let (tx, rx) = tokio::sync::oneshot::channel();
    scheduler
        .spawn("database chat", move |ctx| async move {
            let mut steps = Vec::new();
            let mut trace = Trace {
                ctx: &ctx,
                session_id: SessionId::new(),
                message_id: MessageId::new(),
                steps: &mut steps,
            };
            let reply = Access::On(profile)
                .reply(
                    &client,
                    vec![ChatTurn::new("user", "查看键数量")],
                    &mut trace,
                    |_| {},
                )
                .await;
            tx.send((reply, steps)).unwrap();
            Ok(())
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(8),async{
        let first=model_turn(&model,json!({"tool_calls":[{"id":"count","index":0,"type":"function","function":{"name":"inspect_database","arguments":"{\"action\":\"size\"}"}}]})).await;
        assert_eq!(first["tools"].as_array().unwrap().len(),1);
        let second=model_turn(&model,json!({"content":"73 keys"})).await;
        let last=second["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(last["tool_call_id"],"count");
        assert!(last["content"].as_str().unwrap().contains("73"));
        assert!(!second.to_string().contains("fixture-private-title"));
        let (reply,steps)=rx.await.unwrap();
        assert_eq!(reply.unwrap().content,"73 keys");
        assert_eq!(steps.len(),1);
        assert_eq!(steps[0].status,AgentToolStatus::Succeeded);
        mock.await.unwrap();
    }).await.expect("mock request timed out");
}

#[tokio::test]
async fn sqlite_chat_only_returns_column_metadata() {
    let path = std::env::temp_dir().join(format!("work-{}.sqlite", Uuid::new_v4()));
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE orders(id INTEGER PRIMARY KEY, title TEXT DEFAULT 'private-default'); INSERT INTO orders VALUES(1,'private-row');").unwrap();
    drop(conn);
    let model = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let profile: Profile = serde_json::from_value(json!({
        "id":Uuid::new_v4(),"engine":"SQLite","host":"","port":0,"user":"",
        "database":"","path":path,"protected":false,"work_name":"fixture-private-title"
    }))
    .unwrap();
    let client = OpenAiClient::new(AiClientConfig {
        base_url: format!("http://{}/v1", model.local_addr().unwrap()),
        model: "stub".into(),
        allow_insecure_http: true,
        api_key: "fixture".into(),
        timeout_seconds: 4,
    })
    .unwrap();
    let scheduler = TaskScheduler::new(tokio::runtime::Handle::current(), EventBus::new());
    let (tx, rx) = tokio::sync::oneshot::channel();
    scheduler
        .spawn("database chat", move |ctx| async move {
            let mut steps = Vec::new();
            let mut trace = Trace {
                ctx: &ctx,
                session_id: SessionId::new(),
                message_id: MessageId::new(),
                steps: &mut steps,
            };
            let reply = Access::On(profile)
                .reply(
                    &client,
                    vec![ChatTurn::new("user", "查看 orders 字段")],
                    &mut trace,
                    |_| {},
                )
                .await;
            tx.send((reply, steps)).unwrap();
            Ok(())
        })
        .unwrap();

    tokio::time::timeout(Duration::from_secs(8),async{
        let first=model_turn(&model,json!({"tool_calls":[{"id":"columns","index":0,"type":"function","function":{"name":"inspect_database","arguments":"{\"action\":\"columns\",\"object\":\"orders\"}"}}]})).await;
        assert_eq!(first["tools"].as_array().unwrap().len(),1);
        let second=model_turn(&model,json!({"content":"confirmed"})).await;
        let last=second["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(last["tool_call_id"],"columns");
        let data=last["content"].as_str().unwrap();
        assert!(data.contains("title")&&data.contains("TEXT"));
        assert!(!second.to_string().contains("private-"));
        assert!(!second.to_string().contains(path.file_name().unwrap().to_str().unwrap()));
        let (reply,steps)=rx.await.unwrap();
        assert_eq!(reply.unwrap().content,"confirmed");
        assert_eq!(steps.len(),1);
        assert_eq!(steps[0].status,AgentToolStatus::Succeeded);
    }).await.expect("mock request timed out");
    std::fs::remove_file(path).unwrap();
}
