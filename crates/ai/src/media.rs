//! Request-scoped model inputs. Never serialize their bytes into history or debug logs.
use super::{AiError, ChatTurn};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{fmt, sync::Arc};

/// A local snapshot shared by all tool rounds in the same request.
#[derive(Clone, PartialEq, Eq)]
pub struct ModelFile {
    filename: Option<String>,
    data: Arc<str>,
    size: usize,
}

impl fmt::Debug for ModelFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelFile")
            .field("bytes", &self.size)
            .finish_non_exhaustive()
    }
}

impl ModelFile {
    /// Input must be a decoded and validated PNG or JPEG.
    pub fn image(bytes: &[u8], jpeg: bool) -> Self {
        Self::encode(if jpeg { "image/jpeg" } else { "image/png" }, bytes, None)
    }

    /// The filename should be a basename only, without the user's local directory.
    pub fn pdf(name: &str, bytes: &[u8]) -> Self {
        Self::encode("application/pdf", bytes, Some(name.to_owned()))
    }

    fn encode(mime: &str, bytes: &[u8], filename: Option<String>) -> Self {
        let mut url = format!("data:{mime};base64,");
        STANDARD.encode_string(bytes, &mut url);
        Self {
            filename,
            data: url.into(),
            size: bytes.len(),
        }
    }

    /// Size of the validated input before transport encoding.
    pub fn size(&self) -> usize {
        self.size
    }

    fn part(&self, responses: bool) -> Value {
        let data = self.data.as_ref();
        match (&self.filename, responses) {
            (None, false) => json!({"type":"image_url","image_url":{"url":data}}),
            (None, true) => json!({"type":"input_image","image_url":data}),
            (Some(name), false) => json!({"type":"file","file":{"filename":name,"file_data":data}}),
            (Some(name), true) => json!({"type":"input_file","filename":name,"file_data":data}),
        }
    }
}

impl ChatTurn {
    /// Only the user's current turn may carry local media.
    pub fn attach_files(&mut self, media: Vec<ModelFile>) {
        if self.role == "user" {
            self.media = media;
        }
    }

    pub(super) fn wire_content(&self, responses: bool, message_file: bool) -> Value {
        if self.role != "user" {
            return Value::String(self.content.clone());
        }
        // Encode only after protect_turns has masked credentials. History and
        // text-only gateways use the same UTF-8 block as a manual .txt attachment.
        let file = super::message_file::unpack(&self.content);
        let native = message_file && file.is_some();
        let text = match file {
            Some((_, rest)) if native => format!("{}{rest}", super::message_file::INSTRUCTION),
            Some((body, rest)) => format!(
                "{}\n\n--- 附件 · message.txt ---\n{body}{rest}",
                super::message_file::INSTRUCTION
            ),
            None => self.content.clone(),
        };
        if self.media.is_empty() && !native {
            return Value::String(text);
        }
        let mut parts = Vec::with_capacity(self.media.len() + 2);
        if !text.is_empty() {
            let kind = if responses { "input_text" } else { "text" };
            parts.push(json!({"type":kind,"text":text}));
        }
        if let Some((body, _)) = file.filter(|_| native) {
            let txt = ModelFile::encode("text/plain", body.as_bytes(), Some("message.txt".into()));
            parts.push(txt.part(responses));
        }
        parts.extend(self.media.iter().map(|file| file.part(responses)));
        Value::Array(parts)
    }
}

// Even a 5xx response or an error event in a 200 stream may echo arbitrary
// parts of the request. Keep the status, but never reflect file data in logs.
pub(super) fn protect_error(messages: &[ChatTurn], error: AiError) -> AiError {
    let AiError::Http { status, .. } = &error else {
        return error;
    };
    if !messages.iter().any(|turn| {
        !turn.media.is_empty()
            || (turn.role == "user" && super::message_file::unpack(&turn.content).is_some())
    }) {
        return error;
    }
    let detail = match *status {
        400 | 415 | 422 => "模型服务拒绝了含附件的请求，请确认模型支持所选文件类型。",
        401 | 403 => "请求未获授权，请检查模型服务的密钥和访问权限。",
        413 => "模型服务拒绝了附件大小，请缩小后重新添加。",
        429 => "模型服务已限流或额度不足，请检查用量后重试。",
        _ => "本次含附件的请求未成功，已隐藏服务返回的错误详情以保护附件内容。",
    };
    AiError::Http {
        status: *status,
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_errors_hide_payload_even_on_stream_or_server_errors() {
        let mut turn = ChatTurn::new("user", "read");
        let echoed = |status| AiError::Http {
            status,
            detail: "private.png".into(),
        };
        assert!(protect_error(&[turn.clone()], echoed(400))
            .user_message()
            .contains("private.png"));
        turn.attach_files(vec![ModelFile::image(b"abc", false)]);
        for code in [200, 400, 401, 403, 413, 415, 422, 429, 503] {
            let err = protect_error(std::slice::from_ref(&turn), echoed(code));
            assert!(!err.user_message().contains("private.png"));
            assert!(matches!(err, AiError::Http { status, .. } if status == code));
        }
    }

    #[test]
    fn attachments_are_transient_and_protocol_specific() {
        let mut turn = ChatTurn::new("user", "read");
        let plain = turn.to_wire(false);
        turn.attach_files(vec![
            ModelFile::image(b"abc", false),
            ModelFile::pdf("doc.pdf", b"def"),
        ]);
        let chat = turn.to_wire(false);
        assert_eq!(chat["content"][0], json!({"type":"text","text":"read"}));
        assert_eq!(
            chat["content"][1]["image_url"]["url"],
            "data:image/png;base64,YWJj"
        );
        assert_eq!(chat["content"][2]["file"]["filename"], "doc.pdf");
        let responses = turn.wire_content(true, false);
        assert_eq!(responses[0]["type"], "input_text");
        assert_eq!(
            responses[1]["image_url"],
            chat["content"][1]["image_url"]["url"]
        );
        assert_eq!(responses[2]["type"], "input_file");
        assert_eq!(
            responses[2]["file_data"],
            "data:application/pdf;base64,ZGVm"
        );
        assert_eq!(serde_json::to_value(&turn).unwrap(), plain);
        assert!(!format!("{turn:?}").contains("YWJj"));
        let mut tool = ChatTurn::tool_result("1", "result");
        tool.attach_files(turn.media);
        assert_eq!(tool.to_wire(false)["content"], "result");
    }
}
