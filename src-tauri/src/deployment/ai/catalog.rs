//! 已保存连接的模型目录。只缓存已验证的数字和白名单枚举，不存响应体或凭据。
use super::capability::{CapabilityOverride, MIN_INPUT_TOKENS};
use super::model::AiProviderConfig;
use serde_json::Value;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ModelInfo {
    pub window: Option<u32>,
    max_input: Option<u32>,
    pub max_output: Option<u32>,
    pub reasoning: Option<bool>,
    efforts: Option<Vec<String>>,
    #[serde(default)]
    pub image: Option<bool>,
    #[serde(default)]
    pub video: Option<bool>,
}

// Only sanitized IDs and allowlisted capabilities go into SQLite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModelCatalog {
    pub ids: Vec<String>,
    pub fetched_at: i64,
    pub(super) info: HashMap<String, ModelInfo>,
}

fn window(value: &Value) -> Option<u32> {
    let n = value
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .or_else(|| value.as_str()?.parse::<u32>().ok())?;
    (1024..=16_777_216).contains(&n).then_some(n)
}

pub(super) fn metadata(item: &Value) -> Option<ModelInfo> {
    // compatible /models 不保证有这些字段。max_tokens 往往指输出上限，不当上下文用。
    let context_window = [
        "/context_length",
        "/context_window",
        "/max_context_length",
        "/max_model_len",
        "/top_provider/context_length",
        "/capabilities/context_window",
        "/model_info/context_window",
        "/token_limits/context_window",
        "/limit/context",
        "/max_context_size",
    ]
    .iter()
    .filter_map(|path| item.pointer(path).and_then(window))
    .min();
    let max_input = [
        "/max_input_tokens",
        "/inputTokenLimit",
        "/model_info/max_input_tokens",
        "/model_info/reasoning_max_input_tokens",
        "/token_limits/max_input_token_length",
        "/limit/input",
        "/prompt_tokens",
        "/max_input_token_length",
    ]
    .iter()
    .filter_map(|path| item.pointer(path).and_then(window))
    .min();
    let max_output = [
        "/max_output_tokens",
        "/max_completion_tokens",
        "/max_completions_tokens",
        "/outputTokenLimit",
        "/model_info/max_output_tokens",
        "/token_limits/max_output_token_length",
        "/limit/output",
        "/top_provider/max_completion_tokens",
    ]
    .iter()
    .filter_map(|path| item.pointer(path)?.as_u64())
    .filter_map(|n| u32::try_from(n).ok())
    .filter(|n| *n > 0)
    .min();
    let levels = [
        "/reasoning_efforts",
        "/supported_reasoning_efforts",
        "/capabilities/reasoning_efforts",
        "/reasoning_effort/enum",
        "/effort/supported_levels",
        "/effort_options",
        "/supported_effort_levels",
    ]
    .iter()
    .find_map(|path| item.pointer(path)?.as_array());
    let efforts = levels.map(|levels| {
        ["low", "medium", "high", "max"]
            .into_iter()
            .filter(|level| levels.iter().any(|v| v.as_str() == Some(*level)))
            .map(str::to_owned)
            .collect()
    });
    // 支持推理 ≠ 可以指定强度，更不代表支持所有强度枚举。
    let reasoning = item
        .get("capabilities")
        .and_then(Value::as_array)
        .and_then(|caps| {
            caps.iter()
                .any(|v| v.as_str() == Some("Reasoning"))
                .then_some(true)
        })
        .or_else(|| {
            item.pointer("/capabilities/thinking/supported")
                .and_then(Value::as_bool)
        })
        .or_else(|| {
            item.pointer("/capabilities/reasoning")
                .and_then(Value::as_bool)
        })
        .or_else(|| item.get("supports_reasoning").and_then(Value::as_bool))
        .or_else(|| item.get("thinking").and_then(Value::as_bool))
        .or_else(|| levels.and_then(|l| (!l.is_empty()).then_some(true)))
        .or_else(|| {
            item.get("supported_parameters")?
                .as_array()?
                .iter()
                .any(|v| matches!(v.as_str(), Some("reasoning" | "reasoning_effort")))
                .then_some(true)
        });
    let modalities = [
        "/architecture/input_modalities",
        "/input_modalities",
        "/modalities",
    ]
    .iter()
    .find_map(|path| item.pointer(path)?.as_array());
    let has_modality = |target: &str| {
        modalities.map(|list| {
            list.iter().any(|entry| {
                entry
                    .as_str()
                    .is_some_and(|value| value.eq_ignore_ascii_case(target))
            })
        })
    };
    let image = item
        .pointer("/capabilities/vision")
        .and_then(Value::as_bool)
        .or_else(|| item.pointer("/capabilities/image").and_then(Value::as_bool))
        .or_else(|| item.get("supports_vision").and_then(Value::as_bool))
        .or_else(|| item.get("supports_image").and_then(Value::as_bool))
        .or_else(|| has_modality("image"));
    let video = item
        .pointer("/capabilities/video")
        .and_then(Value::as_bool)
        .or_else(|| item.get("supports_video").and_then(Value::as_bool))
        .or_else(|| has_modality("video"));
    if context_window.is_none()
        && max_input.is_none()
        && max_output.is_none()
        && efforts.is_none()
        && reasoning.is_none()
        && image.is_none()
        && video.is_none()
    {
        return None;
    }
    Some(ModelInfo {
        window: context_window,
        max_input,
        max_output,
        efforts,
        reasoning,
        image,
        video,
    })
}

pub(super) fn discovered(config: &AiProviderConfig) -> Option<ModelInfo> {
    config.catalog.as_ref()?.info.get(&config.model).cloned()
}

/// 百炼的兼容目录可能只有 ID。原生目录返回 model_info，始终复用同一 HTTPS 主机。
/// https://help.aliyun.com/zh/model-studio/list-models
pub(super) fn bailian_url(base: &str) -> Option<String> {
    let origin = base
        .trim_end_matches('/')
        .strip_suffix("/compatible-mode/v1")?;
    let host = origin.strip_prefix("https://")?;
    if !host
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
    {
        return None;
    }
    let known = matches!(
        host,
        "dashscope.aliyuncs.com" | "dashscope-intl.aliyuncs.com" | "dashscope-us.aliyuncs.com"
    ) || host.ends_with(".maas.aliyuncs.com");
    known.then(|| format!("{origin}/api/v1/models"))
}

// 输入档位是本地裁剪策略，与模型的总窗口分开，给输出和工具调用预留空间。
fn budgets(window: u32) -> Vec<u32> {
    let usable = window.saturating_sub(8_192);
    let steps: &[u32] = match window {
        0..=65_536 => &[16, 32, 48],
        65_537..=262_144 => &[32, 64, 96, 128, 192],
        _ => &[128, 300, 600, 900, 1536, 3072],
    };
    steps
        .iter()
        .map(|n| n * 1024)
        .filter(|n| *n >= MIN_INPUT_TOKENS && *n <= usable)
        .collect()
}

/// 在任务开始时取一次快照。配置变更、后台刷新不会改变正在执行的任务。
pub(super) fn limits(config: &AiProviderConfig, remote: ModelInfo) -> Option<CapabilityOverride> {
    let mut result = config.capability_override().unwrap_or_default();
    let usable = remote.window.into_iter().chain(remote.max_input).min();
    result.context_window = result.context_window.or(usable);
    if let Some(n) = result.context_window {
        result
            .budgets
            .get_or_insert_with(|| budgets(n))
            .retain(|b| *b <= n);
    }
    result.efforts = result
        .efforts
        .or(remote.efforts)
        .or_else(|| (remote.reasoning == Some(false)).then(Vec::new));
    result.supports_image = result.supports_image.or(remote.image);
    result.supports_video = result.supports_video.or(remote.video);
    (!result.is_empty()).then_some(result)
}
