//! Per-task settings. A field left on automatic adds no optional wire parameters.
use super::*;
use std::sync::Arc;
#[derive(Default, Clone)]
pub struct Options {
    pub effort: u8,
    pub history_bytes: usize,
    pub inspector: String,
    pub on_thinking: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub on_usage: Option<Arc<dyn Fn(&str, &TokenUsage) + Send + Sync>>,
}
tokio::task_local! { pub static CURRENT: Options; }
pub fn budget(default: usize) -> usize {
    CURRENT
        .try_with(|x| x.history_bytes)
        .ok()
        .filter(|&n| n > 0)
        .map_or(default, |n| n.clamp(8192, 1024 * 1024))
}
pub fn report_usage(model: &str, usage: &TokenUsage) {
    let _ = CURRENT.try_with(|x| {
        if let Some(report) = &x.on_usage {
            report(model, usage)
        }
    });
}
pub fn summary(text: &str) {
    if !text.is_empty() {
        let _ = CURRENT.try_with(|x| {
            if let Some(report) = &x.on_thinking {
                report(text)
            }
        });
    }
}
impl OpenAiClient {
    pub fn inspector(&self) -> Option<Self> {
        let model = CURRENT.try_with(|x| x.inspector.clone()).ok()?;
        if model.is_empty() || model == self.model() {
            return None;
        }
        let mut config = self.config.clone();
        config.model = model;
        Self::new(config).ok()
    }
    pub(super) async fn post_configured(
        &self,
        target: String,
        body: &serde_json::Value,
        cancel: &CancellationToken,
        retry: &mut Retry<'_>,
        responses: bool,
    ) -> Result<reqwest::Response, AiError> {
        let effort = CURRENT.try_with(|x| x.effort).unwrap_or_default();
        if let Some(level) = ["low", "medium", "high", "xhigh"].get(effort.wrapping_sub(1) as usize)
        {
            let mut configured = body.clone();
            if responses {
                configured["reasoning"] = serde_json::json!({"effort":level,"summary":"auto"})
            } else {
                configured["reasoning_effort"] = serde_json::json!(level)
            }
            match self
                .post_stream(target.clone(), &configured, cancel, retry)
                .await
            {
                Err(AiError::Http {
                    status: 400 | 422,
                    detail,
                }) if ["reasoning", "effort", "summary"]
                    .iter()
                    .any(|s| detail.to_lowercase().contains(s)) =>
                {
                    summary("当前模型不接受所选推理参数，已按默认档位重试。");
                }
                other => return other,
            }
        }
        self.post_stream(target, body, cancel, retry).await
    }
}
#[test]
fn automatic_has_no_override() {
    assert_eq!(budget(49152), 49152)
}
