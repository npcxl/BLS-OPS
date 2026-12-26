//! Work surfaces, Windows system typography and
//! scaling helpers rendered by GPUI.

use gpui::{px, rgb, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Rgba};
use serde::{Deserialize, Serialize};

/// User-selected appearance mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// Follow the operating system theme.
    #[default]
    System,
    /// Always dark.
    Dark,
    /// Always light.
    Light,
}

/// Interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Simplified Chinese.
    #[default]
    Zh,
    /// English.
    En,
}

impl Language {
    /// Picks the string matching this language.
    pub fn pick<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }
}

/// Resolved Rust-OPS palette for light or dark appearance.
///
/// The visual language is intentionally quiet: neutral grays,
/// stable surfaces with hairline borders, and a restrained blue accent used
/// only for focus, links and primary emphasis.
#[derive(Debug, Clone, Copy)]
pub struct OpsPalette {
    /// Whether dark colors are active.
    pub dark: bool,
    /// Font scale factor applied through [`OpsPalette::text`].
    pub scale: f32,
    /// Application shell and sidebar background.
    pub app: Rgba,
    /// Main conversation paper.
    pub content: Rgba,
    /// Primary raised surface (cards, composer, modals).
    pub surface1: Rgba,
    /// Secondary surface (cards inside panels, code headers).
    pub surface2: Rgba,
    /// Tertiary surface.
    pub surface3: Rgba,
    /// Hover background.
    pub hover: Rgba,
    /// Active / selected background.
    pub active: Rgba,
    /// Hairline border.
    pub line: Rgba,
    /// Stronger border.
    pub line_strong: Rgba,
    /// Very subtle divider.
    pub hairline: Rgba,
    /// Primary text.
    pub fg: Rgba,
    /// Muted text for secondary descriptions.
    pub fg_muted: Rgba,
    /// Subtle text for metadata and captions.
    pub fg_subtle: Rgba,
    /// Primary action fill, also used for focus and navigation indicators.
    pub accent: Rgba,
    /// Hover color for primary actions.
    pub accent_hover: Rgba,
    /// Text color on top of `accent`.
    pub on_accent: Rgba,
    /// Soft accent surface.
    pub accent_soft: Rgba,
    /// Brand / assistant accent (blue).
    pub ai: Rgba,
    /// Soft brand accent tint.
    pub ai_soft: Rgba,
    /// Success color.
    pub success: Rgba,
    /// Warning color.
    pub warning: Rgba,
    /// Danger color.
    pub danger: Rgba,
    /// User message bubble background.
    pub user_bubble: Rgba,
    /// User message bubble border.
    pub user_border: Rgba,
    /// Code block background.
    pub code_bg: Rgba,
    /// Inline code background.
    pub code_inline: Rgba,
    /// Modal backdrop.
    pub overlay: Rgba,
    /// Text selection highlight.
    pub selection: Rgba,
    /// Focus ring color.
    pub focus_ring: Rgba,
    /// Syntax: keywords and commands.
    pub syn_keyword: Rgba,
    /// Syntax: strings.
    pub syn_string: Rgba,
    /// Syntax: comments.
    pub syn_comment: Rgba,
    /// Syntax: numbers.
    pub syn_number: Rgba,
    /// Syntax: variables and flags.
    pub syn_variable: Rgba,
}

impl OpsPalette {
    /// Light theme: paper-white conversation on a soft neutral shell.
    pub fn light() -> Self {
        Self {
            dark: false,
            scale: 1.0,
            app: rgb(0xeff4f9),
            content: rgb(0xffffff),
            surface1: rgb(0xffffff),
            surface2: rgb(0xf5f7fa),
            surface3: rgb(0xe9eef3),
            hover: rgb(0xe6edf4),
            active: rgb(0xdfe7ef),
            line: rgb(0xdfe3e8),
            line_strong: rgb(0xaeb8c2),
            hairline: rgb(0x242527).opacity(0.07),
            fg: rgb(0x1a1a1a),
            fg_muted: rgb(0x444b53),
            fg_subtle: rgb(0x606b75),
            accent: rgb(0x0067c0),
            accent_hover: rgb(0x005fb1),
            on_accent: rgb(0xffffff),
            accent_soft: rgb(0xe5effa),
            ai: rgb(0x005fb8),
            ai_soft: rgb(0xeaf3fc),
            success: rgb(0x10713a),
            warning: rgb(0x975600),
            danger: rgb(0xc42b1c),
            user_bubble: rgb(0xedf4fc),
            user_border: rgb(0xdbe9f9),
            code_bg: rgb(0xf5f7fa),
            code_inline: rgb(0x242527).opacity(0.06),
            overlay: rgb(0x111114).opacity(0.34),
            selection: rgb(0x0078d4).opacity(0.21),
            focus_ring: rgb(0x0067c0),
            syn_keyword: rgb(0x7c3aed),
            syn_string: rgb(0x15803d),
            syn_comment: rgb(0x7a7c84),
            syn_number: rgb(0xb45309),
            syn_variable: rgb(0x465bd8),
        }
    }

    /// Dark theme: charcoal conversation with quiet gray surfaces.
    pub fn dark() -> Self {
        Self {
            dark: true,
            scale: 1.0,
            app: rgb(0x1c2025),
            content: rgb(0x24272c),
            surface1: rgb(0x2d3137),
            surface2: rgb(0x343940),
            surface3: rgb(0x3b4149),
            hover: rgb(0x30363d),
            active: rgb(0x383f47),
            line: rgb(0x41464e),
            line_strong: rgb(0x687581),
            hairline: rgb(0xffffff).opacity(0.07),
            fg: rgb(0xf8f9fb),
            fg_muted: rgb(0xd4dae0),
            fg_subtle: rgb(0xabb4be),
            accent: rgb(0x60cdff),
            accent_hover: rgb(0x99e0ff),
            on_accent: rgb(0x0b202b),
            accent_soft: rgb(0x223f52),
            ai: rgb(0x76d5ff),
            ai_soft: rgb(0x263e4e),
            success: rgb(0x67db94),
            warning: rgb(0xffbf71),
            danger: rgb(0xff9999),
            user_bubble: rgb(0x253e51),
            user_border: rgb(0x355569),
            code_bg: rgb(0x1e2126),
            code_inline: rgb(0xffffff).opacity(0.08),
            overlay: rgb(0x000000).opacity(0.55),
            selection: rgb(0x60cdff).opacity(0.21),
            focus_ring: rgb(0x60cdff),
            syn_keyword: rgb(0xc4a1ff),
            syn_string: rgb(0x7ddba0),
            syn_comment: rgb(0x7c7f87),
            syn_number: rgb(0xf0b34a),
            syn_variable: rgb(0x7db4ff),
        }
    }

    /// Resolves the effective palette from preference and system appearance.
    pub fn resolve(mode: ThemeMode, system_dark: bool) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
            ThemeMode::System => {
                if system_dark {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }

    /// Applies the configured font scale (clamped to a safe range).
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = if scale.is_finite() {
            scale.clamp(0.85, 1.35)
        } else {
            1.0
        };
        self
    }

    /// Scales a base font size by the configured UI font scale.
    pub fn text(&self, base: f32) -> Pixels {
        px(base * self.scale)
    }

    /// Converts an RGBA color to GPUI's HSLA representation.
    pub fn hsla(color: Rgba) -> Hsla {
        color.into()
    }
}

/// WCAG relative luminance of an opaque sRGB color.
pub fn luminance(color: Rgba) -> f32 {
    fn channel(value: f32) -> f32 {
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

/// WCAG contrast ratio between two opaque colors.
pub fn contrast_ratio(first: Rgba, second: Rgba) -> f32 {
    let a = luminance(first);
    let b = luminance(second);
    let (lighter, darker) = if a > b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

#[cfg(windows)]
static WINDOWS_TEXT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Resolve locally installed fonts once, before any cached text layouts.
#[cfg(windows)]
pub fn init_windows_fonts(cx: &gpui::App) {
    let names = cx.text_system().all_font_names();
    let available = |name: &&str| names.iter().any(|n| n == *name);
    let family = ["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"]
        .into_iter()
        .find(available)
        .unwrap_or("Segoe UI");
    let _ = WINDOWS_TEXT.set(family);
    crate::icons::init_symbols(&names);
}

/// Primary UI font family for the host platform.
pub fn font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        WINDOWS_TEXT.get().copied().unwrap_or("Segoe UI")
    }
    #[cfg(target_os = "macos")]
    {
        "SF Pro Text"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "Noto Sans"
    }
}

/// CJK fallback UI font family if the primary family lacks glyphs.
pub fn fallback_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Microsoft YaHei UI"
    }
    #[cfg(target_os = "macos")]
    {
        "PingFang SC"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "Noto Sans CJK SC"
    }
}

/// Monospace font family for code and terminal text.
pub fn mono_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Cascadia Mono"
    }
    #[cfg(target_os = "macos")]
    {
        "SF Mono"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "DejaVu Sans Mono"
    }
}

/// Monospace fallback family if the primary monospace font is unavailable.
pub fn mono_fallback_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Consolas"
    }
    #[cfg(target_os = "macos")]
    {
        "Menlo"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "DejaVu Sans Mono"
    }
}

/// Monospace [`Font`] with UI fallbacks for CJK glyphs.
pub fn mono_font() -> Font {
    Font {
        family: mono_family().into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            mono_fallback_family().to_owned(),
            font_family().to_owned(),
            fallback_family().to_owned(),
        ])),
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    }
}

/// UI [`Font`] with fallbacks for CJK and symbols.
pub fn ui_font() -> Font {
    Font {
        family: font_family().into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            fallback_family().to_owned(),
            mono_fallback_family().to_owned(),
        ])),
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    }
}

/// Platform-appropriate label for the primary modifier key.
pub fn primary_modifier() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    }
}

/// Platform-appropriate shortcut label, e.g. `Ctrl+Shift+P` or `⌘⇧P`.
pub fn shortcut_label(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.replace("cmd-", "⌘")
            .replace("shift-", "⇧")
            .replace("ctrl-", "⌃")
            .replace("alt-", "⌥")
            .replace('-', "")
            .to_uppercase()
    } else {
        keys.split('-')
            .map(|part| match part {
                "cmd" | "ctrl" => "Ctrl".to_owned(),
                "shift" => "Shift".to_owned(),
                "alt" => "Alt".to_owned(),
                other => other.to_uppercase(),
            })
            .collect::<Vec<_>>()
            .join("+")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_theme_modes() {
        assert!(!OpsPalette::resolve(ThemeMode::Light, true).dark);
        assert!(OpsPalette::resolve(ThemeMode::Dark, false).dark);
        assert!(OpsPalette::resolve(ThemeMode::System, true).dark);
        assert!(!OpsPalette::resolve(ThemeMode::System, false).dark);
    }

    #[test]
    fn font_scale_clamps_and_scales_text() {
        let palette = OpsPalette::light().with_scale(1.15);
        assert_eq!(palette.text(10.), px(11.5));
        let clamped = OpsPalette::light().with_scale(9.0);
        assert_eq!(clamped.scale, 1.35);
        let fallback = OpsPalette::light().with_scale(f32::NAN);
        assert_eq!(fallback.scale, 1.0);
    }

    #[test]
    fn palettes_keep_readable_text_contrast() {
        for palette in [OpsPalette::light(), OpsPalette::dark()] {
            assert!(
                contrast_ratio(palette.fg, palette.content) >= 10.0,
                "primary text contrast too low"
            );
            assert!(
                contrast_ratio(palette.fg_muted, palette.content) >= 4.5,
                "muted text contrast too low"
            );
            assert!(
                contrast_ratio(palette.fg_subtle, palette.content) >= 4.0,
                "subtle text contrast too low"
            );
            assert!(
                contrast_ratio(palette.on_accent, palette.accent) >= 4.5,
                "button text contrast too low"
            );
            assert!(
                contrast_ratio(palette.fg, palette.surface1) >= 10.0,
                "surface text contrast too low"
            );
        }
    }

    #[test]
    fn shortcut_labels_follow_platform() {
        let label = shortcut_label("cmd-shift-p");
        if cfg!(target_os = "macos") {
            assert_eq!(label, "⌘⇧P");
        } else {
            assert_eq!(label, "Ctrl+Shift+P");
        }
    }
}
