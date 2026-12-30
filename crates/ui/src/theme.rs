//! Work surfaces, Windows system typography and
//! scaling helpers rendered by GPUI.

use gpui::{px, rgb, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Rgba};
use serde::{Deserialize, Serialize};

mod season;
pub use season::InterfaceStyle;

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

/// Resolved Airlock palette for light or dark appearance.
///
/// Keep navigation neutral and reserve stronger colors for actions and status.
#[derive(Debug, Clone, Copy, PartialEq)]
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
    /// Brand / assistant accent.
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
    /// White canvas with black actions and a neutral sidebar.
    pub fn light() -> Self {
        let accent = rgb(0x000000);
        let accent_soft = rgb(0xededed);
        Self {
            dark: false,
            scale: 1.0,
            app: rgb(0xf6f6f6),
            content: rgb(0xffffff),
            surface1: rgb(0xffffff),
            surface2: rgb(0xf3f3f3),
            surface3: rgb(0xececec),
            hover: rgb(0xeeeeee),
            active: rgb(0xe4e4e4),
            line: rgb(0xe0e0e0),
            line_strong: rgb(0xa0a0a0),
            hairline: accent.opacity(0.075),
            fg: rgb(0x191919),
            fg_muted: rgb(0x505050),
            fg_subtle: rgb(0x656565),
            accent,
            accent_hover: rgb(0x292929),
            on_accent: rgb(0xffffff),
            accent_soft,
            ai: accent,
            ai_soft: accent_soft,
            success: rgb(0x226346),
            warning: rgb(0x804000),
            danger: rgb(0xb01c2a),
            user_bubble: rgb(0xf3f3f3),
            user_border: rgb(0xe9e9e9),
            code_bg: rgb(0xf7f7f7),
            code_inline: accent.opacity(0.06),
            overlay: accent.opacity(0.32),
            selection: accent.opacity(0.14),
            focus_ring: accent,
            syn_keyword: accent,
            syn_string: rgb(0x286047),
            syn_comment: rgb(0x646e66),
            syn_number: rgb(0x834812),
            syn_variable: rgb(0x5f425e),
        }
    }

    /// Charcoal surfaces with white actions.
    pub fn dark() -> Self {
        let accent = rgb(0xffffff);
        let accent_soft = rgb(0x363636);
        Self {
            dark: true,
            scale: 1.0,
            app: rgb(0x161616),
            content: rgb(0x1d1d1d),
            surface1: rgb(0x252525),
            surface2: rgb(0x292929),
            surface3: rgb(0x333333),
            hover: rgb(0x303030),
            active: rgb(0x393939),
            line: rgb(0x414141),
            line_strong: rgb(0x747474),
            hairline: accent.opacity(0.075),
            fg: rgb(0xf5f5f5),
            fg_muted: rgb(0xcccccc),
            fg_subtle: rgb(0xb0b0b0),
            accent,
            accent_hover: rgb(0xe2e2e2),
            on_accent: rgb(0x000000),
            accent_soft,
            ai: accent,
            ai_soft: accent_soft,
            success: rgb(0x92deb2),
            warning: rgb(0xffac70),
            danger: rgb(0xff948b),
            user_bubble: rgb(0x292929),
            user_border: rgb(0x414141),
            code_bg: rgb(0x181818),
            code_inline: accent.opacity(0.08),
            overlay: rgb(0x000000).opacity(0.55),
            selection: accent.opacity(0.20),
            focus_ring: accent,
            syn_keyword: accent,
            syn_string: rgb(0x9bd9b1),
            syn_comment: rgb(0x9a998f),
            syn_number: rgb(0xffac70),
            syn_variable: rgb(0xd8bada),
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
    fn default_work_surfaces_are_neutral_and_captions_stay_readable() {
        assert_eq!(OpsPalette::light().content, rgb(0xffffff));
        for p in [OpsPalette::light(), OpsPalette::dark()] {
            for surface in [
                p.app,
                p.content,
                p.surface1,
                p.surface2,
                p.active,
                p.hover,
                p.code_bg,
                p.user_bubble,
                p.line,
                p.line_strong,
            ] {
                assert_eq!((surface.r, surface.g), (surface.g, surface.b));
            }
            for bg in [p.app, p.content, p.surface1, p.surface2] {
                assert!(contrast_ratio(p.fg_subtle, bg) >= 4.5);
            }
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
