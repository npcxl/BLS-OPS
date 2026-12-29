use super::*;
use rust_ops_ai::{AiClientConfig, OpenAiClient};
use rust_ops_ui::theme::Language;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn draft(path: &Path, route: Route) -> Files {
    let key = Uuid::new_v4();
    let mut files = Files {
        items: vec![Item {
            key,
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            origin: if route == Route::Server {
                Origin::Upload(path.into())
            } else {
                Origin::Inline(path.into())
            },
            state: FileState::Reading,
            route,
            also: None,
        }],
        ..Default::default()
    };
    files.settle(key, inspect(path, Language::Zh, route == Route::Server));
    files
}

fn picture(path: &Path) {
    image::RgbImage::from_pixel(16, 9, image::Rgb([10, 40, 50]))
        .save(path)
        .unwrap();
}

#[test]
fn explicit_server_route_has_no_content_and_dual_route_waits_for_its_server() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("部署截图.png");
    picture(&path);
    let target = Target(ServerId::new(), "server".into(), 22, "ops".into());
    for route in [Route::Server, Route::Both] {
        let mut files = draft(&path, route);
        assert!(!files.ready());
        assert!(files.compose(Some(target.clone())).is_err());
        assert_eq!(files.has_model_input(), route == Route::Both);
        let item = &mut files.items[0];
        assert!(matches!(item.state, FileState::Local(_)));
        if route == Route::Server {
            assert!(item.switch(Route::Chat).is_none());
        }
        let key = item.key;
        files.settle(
            key,
            FileState::Upload {
                task: TaskId::new(),
                target: target.clone(),
                path: "/srv/screen.png".into(),
            },
        );
        assert!(files.items[0].switch(Route::Chat).is_none());
        assert!(!files.ready());
        files.settle(
            key,
            FileState::Remote {
                path: "/srv/screen.png".into(),
                target: target.clone(),
            },
        );
        assert!(files.ready());
        assert!(files.compose(None).is_err());
        let content = files.compose(Some(target.clone())).unwrap();
        assert!(content.contains("/srv/screen.png"));
        assert_eq!(content.contains("部署截图.png"), route == Route::Both);
        assert_eq!(files.has_model_input(), route == Route::Both);
    }
}

#[test]
fn unsupported_formats_need_explicit_upload_and_stale_results_are_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("logs.zip");
    std::fs::write(&path, b"PK\0").unwrap();
    let mut files = draft(&path, Route::Chat);
    assert!(matches!(files.items[0].state, FileState::Error(_)));
    assert!(!files.ready());
    let old = files.items[0].key;
    let next = files.items[0].switch(Route::Server).unwrap();
    files.settle(old, FileState::Model(Part::Text("stale".into())));
    assert!(files.busy());
    files.settle(next, inspect(&path, Language::Zh, true));
    assert!(matches!(files.items[0].state, FileState::Local(3)));
    assert!(!files.has_model_input());
    assert!(files.items[0].switch(Route::Chat).is_some());
}

#[test]
fn invalid_images_and_plaintext_credentials_never_get_sent() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, data) in [
        ("sample.jpg", "not a jpeg"),
        ("bad.pdf", "not a pdf"),
        ("notes.txt", "-----BEGIN PRIVATE KEY-----"),
        (".env", "abc"),
        ("credentials.txt", "password=never-share-this-value"),
    ] {
        let path = tmp.path().join(name);
        std::fs::write(&path, data).unwrap();
        let files = draft(&path, Route::Chat);
        assert!(
            matches!(files.items[0].state, FileState::Error(_)),
            "{name}"
        );
        assert!(files.compose(None).is_err());
    }
}

#[tokio::test]
async fn current_chat_turn_reaches_both_local_protocols_without_persisting_media() {
    use crate::chat_state::ChatState;
    use rust_ops_storage::Store;
    let tmp = tempfile::tempdir().unwrap();
    let png = tmp.path().join("示例.bmp");
    picture(&png);
    let pdf = tmp.path().join("help.pdf");
    std::fs::write(&pdf, b"%PDF-1.3\n%%EOF").unwrap();
    let mut files = draft(&png, Route::Chat);
    files.items.extend(draft(&pdf, Route::Chat).items);
    assert!(files.chat_only() && files.ready());
    let text = files.compose(None).unwrap();
    assert!(text.contains("示例.bmp") && !text.contains("base64"));
    assert!(!text.contains(&*tmp.path().to_string_lossy()));
    let store = Store::new(tmp.path().join("chat.db"));
    store.init().unwrap();
    let workspace = store.default_workspace().unwrap();
    let mut chat = ChatState::load(&store, workspace.id);
    let record = chat.stage_user_message(&text).unwrap();
    store
        .append_request(record.id, record.session_id, &record.content, None)
        .unwrap();
    chat.begin_assistant_message("local".into()).unwrap();
    let mut turns = chat.prompt_turns();
    files.attach_to(&mut turns);
    rust_ops_agent::prepare_input(&mut turns, None);
    assert!(!serde_json::to_string(&turns).unwrap().contains("base64"));
    let reloaded = ChatState::prompt_turns_for(&store, record.session_id);
    assert_eq!(reloaded.last().unwrap().content, text);
    assert_ne!(turns.last(), reloaded.last());
    for responses in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            let body = loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                req.extend_from_slice(&buf[..n]);
                if let Some(offset) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&req[offset + 4..]) {
                        break v;
                    }
                }
            };
            let response = if responses {
                r#"{"status":"completed","output":[{"type":"message","content":[{"text":"ok"}]}]}"#
            } else {
                r#"{"choices":[{"message":{"content":"ok"}}]}"#
            };
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
            body
        });
        let base_url = format!(
            "http://{addr}/v1{}",
            if responses { "/responses" } else { "" }
        );
        let client = OpenAiClient::new(AiClientConfig {
            base_url,
            model: "local".into(),
            api_key: "local-test".into(),
            allow_insecure_http: true,
            timeout_seconds: 5,
        })
        .unwrap();
        let reply = client
            .chat_stream(
                turns.clone(),
                &tokio_util::sync::CancellationToken::new(),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(reply.content, "ok");
        let body = server.await.unwrap();
        let parts = &body[if responses { "input" } else { "messages" }][1]["content"];
        assert_eq!(parts[0]["text"], text);
        let (url, file) = if responses {
            (&parts[1]["image_url"], &parts[2])
        } else {
            (&parts[1]["image_url"]["url"], &parts[2]["file"])
        };
        assert!(url
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,iVBOR"));
        assert_eq!(file["filename"], "help.pdf");
        assert!(file["file_data"]
            .as_str()
            .unwrap()
            .starts_with("data:application/pdf;base64,"));
    }
}
