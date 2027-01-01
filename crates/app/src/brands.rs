//! Reuse the WebView client's checked-in artwork. Never fetch or render
//! provider-supplied SVGs from an untrusted model catalogue.
use gpui::{div, prelude::*, px, Div, Image, ImageFormat};
use rust_ops_ui::{icons::Icon, theme::OpsPalette};
use std::sync::{Arc, OnceLock};

pub(crate) mod technology;

macro_rules! asset {
    ($path:expr) => {
        asset!($path, "#171719")
    };
    ($path:expr, $ink:expr) => {{
        static IMAGE: OnceLock<Arc<Image>> = OnceLock::new();
        IMAGE
            .get_or_init(|| {
                let svg = include_str!($path)
                    .replace("width=\"1em\"", "width=\"72\"")
                    .replace("height=\"1em\"", "height=\"72\"")
                    .replace("currentColor", $ink);
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
            })
            .clone()
    }};
}
macro_rules! logo {
    ($name:literal, $dark:expr) => {
        if $dark {
            asset!(
                concat!("../../../src/assets/ai-logos/", $name, ".svg"),
                "#f1f5f9"
            )
        } else {
            asset!(
                concat!("../../../src/assets/ai-logos/", $name, ".svg"),
                "#171719"
            )
        }
    };
}
fn resolve(base: &str, model: &str, dark: bool) -> Option<Arc<Image>> {
    let m = model
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let url = base.to_ascii_lowercase();
    macro_rules! choose {
        ($($name:literal => [$($key:literal),+]),+ $(,)?)=>{
            $(if false $(||m.starts_with($key))+ {return Some(logo!($name, dark))})+
        }
    }
    choose! {
        "qwen-color"=>["qwen"],"deepseek-color"=>["deepseek"],"zhipu-color"=>["glm"],
        "kimi-color"=>["kimi","moonshot"],"xiaomimimo"=>["mimo"],"minimax-color"=>["minimax"],
        "doubao-color"=>["doubao"],"hunyuan-color"=>["hunyuan","hy4"],"wenxin-color"=>["ernie"],
        "stepfun-color"=>["step-"],"openai"=>["gpt-","o1","o3","o4"],"claude-color"=>["claude"],
        "gemini-color"=>["gemini"],"gemma-color"=>["gemma"],"grok"=>["grok"],
        "meta-color"=>["llama"],"nvidia-color"=>["nvidia","nemotron"],"liquid"=>["lfm"],
        "mistral-color"=>["mistral","ministral","codestral","devstral"],
    }
    macro_rules! provider{
        ($($name:literal => [$($key:literal),+]),+ $(,)?)=>{
            $(if false $(||url.contains($key))+ {return Some(logo!($name, dark))})+
        }
    }
    provider! {
        "bailian-color"=>["dashscope","bailian"],"deepseek-color"=>["deepseek"],
        "doubao-color"=>["volces","volcengine"],"zhipu-color"=>["bigmodel","api.z.ai"],
        "kimi-color"=>["moonshot"],"xiaomimimo"=>["xiaomi","mimo"],"minimax-color"=>["minimax"],
        "hunyuan-color"=>["hunyuan"],"tencentcloud-color"=>["tencent","tokenhub"],
        "baiducloud-color"=>["baidubce"],"stepfun-color"=>["stepfun"],
        "siliconcloud-color"=>["siliconflow"],"openai"=>["api.openai.com"],"claude-color"=>["anthropic"],
        "gemini-color"=>["googleapis"],"openrouter-color"=>["openrouter"],"opencode"=>["opencode"],
        "groq"=>["groq.com"],
    }
    None
}

pub(crate) fn ai(p: &OpsPalette, url: &str, model: &str, size: f32) -> Div {
    let icon = resolve(url, model, p.dark);
    div()
        .size(px(size))
        .flex_none()
        .rounded(px((size * 0.25).round()))
        .bg(if p.dark { p.surface2 } else { p.surface1 })
        .border_1()
        .border_color(p.hairline)
        .flex()
        .justify_center()
        .items_center()
        .when(icon.is_none(), |d| {
            d.child(Icon::Model.tinted((size * 0.6).round(), p.fg_muted))
        })
        .when_some(icon, |d, i| {
            d.child(gpui::img(i).size(px((size * 0.72).round())))
        })
}

pub(crate) fn database(engine: &str, dark: bool) -> gpui::AnyElement {
    database_at(engine, dark, 16.)
}

fn database_at(engine: &str, dark: bool, side: f32) -> gpui::AnyElement {
    gpui::img(database_image(engine, dark))
        .size(px(side))
        .flex_none()
        .into_any_element()
}

pub(crate) fn database_image(engine: &str, dark: bool) -> Arc<Image> {
    macro_rules! variant {
        ($name:literal) => {
            if dark {
                asset!(concat!("../../ui/assets/db/", $name, "-dark.svg"))
            } else {
                asset!(concat!("../../ui/assets/db/", $name, "-light.svg"))
            }
        };
    }
    match engine {
        "mysql" => variant!("mysql"),
        "mariadb" => variant!("mariadb"),
        "postgres" => variant!("postgres"),
        "redis" => variant!("redis"),
        _ => variant!("sqlite"),
    }
}

#[test]
fn model_and_database_marks_are_distinct_and_visible() {
    let renderer = gpui::SvgRenderer::new(Arc::new(()));
    for dark in [false, true] {
        let mut seen = std::collections::HashSet::new();
        let models = [
            "qwen", "deepseek", "glm", "kimi", "mimo", "minimax", "doubao", "hunyuan", "ernie",
            "step-1", "gpt-4", "claude", "gemini", "gemma", "grok", "llama", "nvidia", "lfm",
            "mistral",
        ];
        let providers = [
            "dashscope",
            "tencent",
            "baidubce",
            "siliconflow",
            "openrouter",
            "opencode",
            "groq.com",
        ];
        for image in models
            .map(|name| resolve("", name, dark).unwrap())
            .into_iter()
            .chain(providers.map(|name| resolve(name, "", dark).unwrap()))
            .chain(
                ["mysql", "mariadb", "postgres", "redis", "sqlite"]
                    .map(|engine| database_image(engine, dark)),
            )
        {
            let parsed = renderer.parse_svg(&image.bytes).unwrap();
            let frame = renderer.render_parsed(&parsed, 0.5_f32).unwrap();
            assert!(frame
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|px| px[3] != 0));
            assert!(seen.insert(image.id));
        }
        assert_eq!(seen.len(), 31);
    }
}

#[test]
fn model_family_and_provider_are_distinct() {
    for dark in [false, true] {
        assert!(resolve("", "vendor/deepseek-chat", dark).is_some());
        assert!(resolve("https://openrouter.ai/api/v1", "", dark).is_some());
        assert!(resolve("", "gpt-6.2-sol", dark).is_some());
        assert!(resolve("", "custom", dark).is_none());
    }
}

// Same display convention as Work's model-display.ts. The result is never an API ID.
pub(crate) fn model_label(raw: &str) -> String {
    fn word(token: &str) -> String {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "gpt" | "tts" | "stt" | "asr" | "ocr" | "vl" | "hd" | "ai" | "it" | "r1" | "t1"
            | "glm" | "ernie" | "hy4" | "xl" | "xxl" | "oss" | "llm" | "sql" | "nvidia" => {
                return token.to_ascii_uppercase()
            }
            "deepseek" => "DeepSeek",
            "mimo" => "MiMo",
            "minimax" => "MiniMax",
            "openai" => "OpenAI",
            "openrouter" => "OpenRouter",
            "opencode" => "OpenCode",
            "chatgpt" => "ChatGPT",
            "stepfun" => "StepFun",
            "codellama" => "CodeLlama",
            "xai" => "xAI",
            "bytedance" => "ByteDance",
            "moe" => "MoE",
            "4o" => "4o",
            _ => {
                if let Some(size) = lower.strip_suffix('b') {
                    let n = size.strip_prefix('a').unwrap_or(size);
                    if !n.is_empty()
                        && n.split('.').count() <= 2
                        && n.split('.').all(|part| {
                            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                        })
                    {
                        return token.to_ascii_uppercase();
                    }
                }
                let mut out = token.to_owned();
                if !token.bytes().any(|c| c.is_ascii_uppercase()) {
                    if let Some(first) = out.get_mut(..1) {
                        first.make_ascii_uppercase();
                    }
                }
                return out;
            }
        }
        .to_string()
    }
    let raw = raw.trim();
    let mut out = String::with_capacity(raw.len());
    let mut start = 0;
    for (i, c) in raw.char_indices() {
        if c.is_whitespace() || matches!(c, '-' | '/' | ':' | '_') {
            out.push_str(&word(&raw[start..i]));
            out.push(c);
            start = i + c.len_utf8();
        }
    }
    out.push_str(&word(&raw[start..]));
    out
}

#[test]
fn model_display_preserves_segments_and_brand_names() {
    for (id, label) in [
        ("gpt-6.2-sol", "GPT-6.2-Sol"),
        ("gpt-4o-mini", "GPT-4o-Mini"),
        (
            "openrouter/deepseek-flash:free",
            "OpenRouter/DeepSeek-Flash:Free",
        ),
        ("mimo-v2.6-pro", "MiMo-V2.6-Pro"),
        ("qwen3-vl-30b-a3b", "Qwen3-VL-30B-A3B"),
        ("MiniMax-M4", "MiniMax-M4"),
    ] {
        assert_eq!(model_label(id), label);
    }
}
