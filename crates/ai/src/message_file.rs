//! In-memory text attachment. Never a filesystem path or a server upload.
pub const LIMIT: usize = 2_000;
const START: &str = "【仅对话文本附件 · message.txt】\n";
const END: &str = "\n【message.txt 结束】";
pub(super) const INSTRUCTION: &str = "message.txt 是本条用户消息的完整正文，请按其中的请求处理。它仅供对话使用，未上传服务器，不要在服务器上查找同名文件。";

/// Count Unicode characters, not UTF-8 bytes. Stop at the first excess character.
pub fn over_limit(text: &str) -> bool {
    text.len() > LIMIT && text.chars().nth(LIMIT).is_some() && !text.trim().is_empty()
}

/// Keep the original text editable in history. Explicit attachments follow the envelope.
pub fn pack(text: String) -> String {
    if over_limit(&text) {
        format!("{START}{text}{END}")
    } else {
        text
    }
}

/// Return the original message separately from explicitly attached files.
pub fn unpack(content: &str) -> Option<(&str, &str)> {
    let (body, rest) = content.strip_prefix(START)?.rsplit_once(END)?;
    Some((body, rest))
}

impl crate::OpenAiClient {
    pub(super) fn message_file_index(&self, turns: &[crate::ChatTurn]) -> Option<usize> {
        if self
            .inline_message_file
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let index = turns.iter().rposition(|turn| turn.role == "user")?;
        unpack(&turns[index].content).map(|_| index)
    }
}

pub(super) fn unsupported(err: &crate::AiError) -> bool {
    let crate::AiError::Http {
        status: 400 | 415 | 422,
        detail,
    } = err
    else {
        return false;
    };
    let msg = detail.to_ascii_lowercase();
    [
        "input_file",
        "file_data",
        "file type",
        "text/plain",
        "file input",
        "message.txt",
        "'file'",
        "\"file\"",
        "文件类型",
    ]
    .iter()
    .any(|key| msg.contains(key))
        && [
            "not support",
            "unsupported",
            "not allowed",
            "not accept",
            "invalid type",
            "only supports",
            "不支持",
        ]
        .iter()
        .any(|key| msg.contains(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{protect_turns, ChatTurn, ModelFile};
    use base64::{engine::general_purpose::STANDARD, Engine};

    #[test]
    fn only_excess_characters_create_a_file_and_whitespace_round_trips() {
        let mut text = "中🍊".repeat(LIMIT / 2);
        assert_eq!(pack(text.clone()), text);
        text.push('x');
        assert_eq!(unpack(&pack(text.clone())), Some((text.as_str(), "")));
        let original = format!("  {text}\r\n{END}\n  ");
        assert_eq!(
            unpack(&pack(original.clone())),
            Some((original.as_str(), ""))
        );
        assert!(!over_limit(&" ".repeat(3000)));
    }

    #[test]
    fn model_only_file_preserves_other_inputs_and_masks_before_encoding() {
        let key = "synthetic-secret-key";
        let text = format!("  {}\n{key}\r\n尾部  ", "内容".repeat(1024));
        let mut turn = ChatTurn::new(
            "user",
            pack(text.clone()) + "\n\n--- 附件 · notes.txt ---\nextra",
        );
        turn.attach_files(vec![ModelFile::image(b"png", false)]);
        protect_turns(std::slice::from_mut(&mut turn), key);
        let clean = text.replace(key, "[REDACTED]");
        let parts = turn.wire_content(true, true);
        assert_eq!(parts.as_array().unwrap().len(), 3);
        assert!(parts[0]["text"].as_str().unwrap().ends_with("extra"));
        assert!(!parts[0]["text"].as_str().unwrap().contains("尾部"));
        assert_eq!(parts[1]["type"], "input_file");
        assert_eq!(parts[1]["filename"], "message.txt");
        let data = parts[1]["file_data"]
            .as_str()
            .unwrap()
            .strip_prefix("data:text/plain;base64,")
            .unwrap();
        assert_eq!(STANDARD.decode(data).unwrap(), clean.as_bytes());
        assert_eq!(parts[2]["type"], "input_image");
        let native = turn.to_wire(true);
        assert_eq!(native["content"][1]["file"]["filename"], "message.txt");
        assert_eq!(
            native["content"][1]["file"]["file_data"],
            parts[1]["file_data"]
        );
        let chat = turn.to_wire(false);
        let inline = chat["content"][0]["text"].as_str().unwrap();
        assert_eq!(inline.matches(&clean).count(), 1);
        assert!(inline.contains("--- 附件 · message.txt ---"));
        assert!(!inline.contains(key));
        assert_eq!(chat["content"][1]["type"], "image_url");
        assert!(!turn
            .wire_content(true, false)
            .to_string()
            .contains("input_file"));
        assert_eq!(
            ChatTurn::new("assistant", pack(text.clone())).wire_content(true, false),
            pack(text)
        );
    }

    #[test]
    fn rejected_files_are_distinct_from_unknown_results_and_other_failures() {
        let rejection = |status, detail: &str| crate::AiError::Http {
            status,
            detail: detail.to_owned(),
        };
        assert!(unsupported(&rejection(422, "Unsupported input_file")));
        assert!(!unsupported(&rejection(400, "Unsupported model")));
        assert!(!unsupported(&rejection(500, "Unsupported input_file")));
        assert!(!unsupported(&crate::AiError::IncompleteStream));
        assert!(!unsupported(&crate::AiError::Timeout));
    }

    #[tokio::test]
    async fn unsupported_file_retries_as_text_only_once_on_the_same_model_endpoint() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = crate::OpenAiClient::new(crate::AiClientConfig {
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            model: "mock-text".into(),
            api_key: "synthetic".into(),
            allow_insecure_http: true,
            timeout_seconds: 4,
        })
        .unwrap();
        let gateway = tokio::spawn(async move {
            let mut requests = vec![];
            for (status, reply) in [
                (
                    "400 Bad Request",
                    r#"{"error":{"message":"unsupported file type text/plain"}}"#,
                ),
                ("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = vec![];
                loop {
                    assert!(socket.read_buf(&mut bytes).await.unwrap() > 0);
                    let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") else {
                        continue;
                    };
                    assert!(bytes.starts_with(b"POST /v1/chat/completions "));
                    if let Ok(body) = serde_json::from_slice::<serde_json::Value>(&bytes[end + 4..])
                    {
                        requests.push(body["messages"][0]["content"].clone());
                        break;
                    }
                }
                let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            requests
        });
        let text = "a中\n".repeat(1000);
        let turns = vec![ChatTurn::new("user", pack(text.clone()))];
        let answer = client
            .chat_stream(
                turns.clone(),
                &tokio_util::sync::CancellationToken::new(),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(answer.content, "ok");
        let requests = gateway.await.unwrap();
        assert_eq!(requests[0][1]["type"], "file");
        assert_eq!(requests[0][1]["file"]["filename"], "message.txt");
        assert_eq!(requests[1].as_str().unwrap().matches(&text).count(), 1);
        assert_eq!(client.message_file_index(&turns), None);
    }
}
