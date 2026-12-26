//! 查询模型目录时只发送 GET，不发送试聊消息或会话内容。
use super::{AiCancel, AiProviderError, OpenAiCompatibleAdvisor};
use crate::deployment::ai::catalog::{self, ModelInfo};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU32;
use std::time::Duration;
use tokio::time::timeout;

// 只为目录路径或鉴权与兼容接口不同的服务商分流。其余连接沿用本身的 /models。
#[derive(Clone, Copy)]
enum Native {
    Bailian,
    Gemini,
    Claude,
    MiMo,
    OpenCode,
    DeepSeek,
}

fn native(base: &str) -> Option<(Native, String)> {
    let base = base.trim_end_matches('/');
    if let Some(url) = catalog::bailian_url(base) {
        return Some((Native::Bailian, url));
    }
    let (kind, url) = match base {
        "https://generativelanguage.googleapis.com/v1beta/openai" => (
            Native::Gemini,
            "https://generativelanguage.googleapis.com/v1beta/models",
        ),
        "https://api.anthropic.com/v1" => (Native::Claude, "https://api.anthropic.com/v1/models"),
        "https://api.xiaomimimo.com/v1" => (Native::MiMo, "https://api.xiaomimimo.com/v1/models"),
        "https://opencode.ai/inference/openai/v1" => {
            (Native::OpenCode, "https://opencode.ai/inference/v1/models")
        }
        "https://api.deepseek.com/v1" => (Native::DeepSeek, "https://api.deepseek.com/models"),
        _ => return None,
    };
    Some((kind, url.to_owned()))
}

#[derive(Default)]
struct Directory {
    ids: Vec<String>,
    seen: HashSet<String>,
    info: HashMap<String, ModelInfo>,
}

impl Directory {
    fn append(&mut self, entries: &[Value], field: &str, secret: &str) {
        for entry in entries {
            let Some(id) = entry.get(field).and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            let id = if field == "name" {
                if entry
                    .get("supportedGenerationMethods")
                    .and_then(Value::as_array)
                    .is_some_and(|methods| {
                        !methods
                            .iter()
                            .any(|m| m.as_str() == Some("generateContent"))
                    })
                {
                    continue;
                }
                id.strip_prefix("models/").unwrap_or(id)
            } else {
                id
            };
            if id.is_empty()
                || id.len() > 512
                || id.contains(secret)
                || id.chars().any(char::is_control)
                || !self.seen.insert(id.to_owned())
            {
                continue;
            }
            if let Some(info) = catalog::metadata(entry) {
                self.info.insert(id.to_owned(), info);
            }
            self.ids.push(id.to_owned());
        }
    }
}

impl OpenAiCompatibleAdvisor {
    pub async fn list_models(&self) -> Result<Vec<String>, AiProviderError> {
        Ok(self.directory().await?.ids)
    }

    pub(crate) async fn list_saved_models(&self) -> Result<catalog::ModelCatalog, AiProviderError> {
        let directory = self.directory().await?;
        Ok(catalog::ModelCatalog {
            ids: directory.ids,
            info: directory.info,
            fetched_at: crate::db::AppDb::now(),
        })
    }

    async fn directory(&self) -> Result<Directory, AiProviderError> {
        let cancel = AiCancel::new();
        let attempts = AtomicU32::new(0);
        let invalid = || AiProviderError::InvalidConfig("未获取到有效模型列表".into());
        timeout(Duration::from_secs(12), async {
            if let Some((kind, url)) = native(&self.config.base_url) {
                // 部分旧地址或密钥只开放 OpenAI 兼容目录。原生查询不完整时不发布半份列表。
                if let Ok(Some(directory)) =
                    timeout(Duration::from_secs(8), self.native_directory(kind, &url)).await
                {
                    return Ok(directory);
                }
            }
            let body = self.probe_models(&cancel, &attempts).await?;
            let value: Value = serde_json::from_slice(&body).map_err(|_| invalid())?;
            let entries = value
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut directory = Directory::default();
            directory.append(entries, "id", &self.api_key);
            if directory.ids.is_empty() {
                return Err(invalid());
            }
            Ok(directory)
        })
        .await
        .map_err(|_| AiProviderError::Timeout)?
    }

    async fn native_directory(&self, kind: Native, url: &str) -> Option<Directory> {
        let mut directory = Directory::default();
        let mut received = 0;
        let mut remaining = 8 * 1024 * 1024;
        let mut cursor = String::new();
        for page in 1..=20 {
            let mut target = reqwest::Url::parse(url).ok()?;
            match kind {
                Native::Bailian => {
                    target
                        .query_pairs_mut()
                        .append_pair("page_size", "100")
                        .append_pair("page_no", &page.to_string())
                        .append_pair("capabilities", "TG");
                }
                Native::Claude => {
                    target.query_pairs_mut().append_pair("limit", "100");
                    if !cursor.is_empty() {
                        target.query_pairs_mut().append_pair("after_id", &cursor);
                    }
                }
                Native::Gemini => {
                    target.query_pairs_mut().append_pair("pageSize", "100");
                    if !cursor.is_empty() {
                        target.query_pairs_mut().append_pair("pageToken", &cursor);
                    }
                }
                _ => {}
            }
            let request = self.client.get(target);
            let request = match kind {
                Native::Gemini => request.header("x-goog-api-key", &self.api_key),
                Native::Claude => request
                    .header("x-api-key", &self.api_key)
                    .header("anthropic-version", "2023-06-01"),
                Native::MiMo => request.header("api-key", &self.api_key),
                _ => request.bearer_auth(&self.api_key),
            };
            let response = request
                .header("accept", "application/json")
                .send()
                .await
                .ok()?;
            if !response.status().is_success() {
                return None;
            }
            let bytes = Self::read_capped(response, remaining).await.ok()?;
            remaining = remaining.checked_sub(bytes.len())?;
            let value: Value = serde_json::from_slice(&bytes).ok()?;
            let (path, field) = match kind {
                Native::Bailian => ("/output/models", "model"),
                Native::Gemini => ("/models", "name"),
                _ => ("/data", "id"),
            };
            let entries = value.pointer(path)?.as_array()?;
            let before = directory.ids.len();
            directory.append(entries, field, &self.api_key);
            received += entries.len();
            let next = match kind {
                Native::Bailian
                    if (received as u64) < value.pointer("/output/total")?.as_u64()? =>
                {
                    if before == directory.ids.len() {
                        return None;
                    }
                    continue;
                }
                Native::Gemini => value.get("nextPageToken").and_then(Value::as_str),
                Native::Claude if value.get("has_more")?.as_bool()? => {
                    Some(value.get("last_id")?.as_str()?)
                }
                _ => None,
            };
            match next {
                Some(token) if token.len() > 4096 || token == cursor => return None,
                Some(token) if !token.is_empty() => cursor = token.to_owned(),
                _ => return (!directory.ids.is_empty()).then_some(directory),
            }
        }
        None
    }
}
