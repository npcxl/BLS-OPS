//! The interface style and the OS brightness preference are independent.
use super::{Language, OpsPalette, ThemeMode};
use gpui::rgb;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceStyle {
    Spring,
    Summer,
    Autumn,
    Winter,
    #[default]
    #[serde(other)]
    Default,
}

impl InterfaceStyle {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Spring,
        Self::Summer,
        Self::Autumn,
        Self::Winter,
    ];

    pub fn label(self, l: Language) -> &'static str {
        match self {
            Self::Default => l.pick("默认", "Default"),
            Self::Spring => l.pick("春 · 新芽", "Spring"),
            Self::Summer => l.pick("夏 · 晴海", "Summer"),
            Self::Autumn => l.pick("秋 · 暖枫", "Autumn"),
            Self::Winter => l.pick("冬 · 霜雪", "Winter"),
        }
    }

    pub fn palette(self, mode: ThemeMode, system_dark: bool) -> OpsPalette {
        use InterfaceStyle::*;
        let base = OpsPalette::resolve(mode, system_dark);
        let mut p = match (self, base.dark) {
            (Default, _) => return base,
            (Spring, false) => OpsPalette {
                app: rgb(0xe6f1e8),
                content: rgb(0xfcfefb),
                surface1: rgb(0xffffff),
                user_bubble: rgb(0xdef0e3),
                line: rgb(0xd3e3d7),
                fg: rgb(0x192c23),
                fg_muted: rgb(0x496355),
                fg_subtle: rgb(0x5c7465),
                accent: rgb(0x22694f),
                on_accent: rgb(0xffffff),
                code_bg: rgb(0xeff6ef),
                active: rgb(0xcfe4d5),
                ..base
            },
            (Spring, true) => OpsPalette {
                app: rgb(0x101b16),
                content: rgb(0x14221d),
                surface1: rgb(0x1b2e26),
                user_bubble: rgb(0x213e31),
                line: rgb(0x30483e),
                fg: rgb(0xe7f5ec),
                fg_muted: rgb(0xb3cabe),
                fg_subtle: rgb(0x97b4a5),
                accent: rgb(0x8fd6ac),
                on_accent: rgb(0x0d291e),
                code_bg: rgb(0x101c17),
                active: rgb(0x274438),
                ..base
            },
            (Summer, false) => OpsPalette {
                app: rgb(0xe3f1f8),
                content: rgb(0xfafdff),
                surface1: rgb(0xffffff),
                user_bubble: rgb(0xd9eff9),
                line: rgb(0xd0e2ec),
                fg: rgb(0x112b39),
                fg_muted: rgb(0x405d6c),
                fg_subtle: rgb(0x5b7180),
                accent: rgb(0x006688),
                on_accent: rgb(0xffffff),
                code_bg: rgb(0xedf5fa),
                active: rgb(0xc8e4f1),
                ..base
            },
            (Summer, true) => OpsPalette {
                app: rgb(0x0b1b25),
                content: rgb(0x10232f),
                surface1: rgb(0x172f3c),
                user_bubble: rgb(0x1b3c50),
                line: rgb(0x294451),
                fg: rgb(0xe7f5fc),
                fg_muted: rgb(0xb2cbd8),
                fg_subtle: rgb(0x96b2c2),
                accent: rgb(0x77d2ef),
                on_accent: rgb(0x0a2331),
                code_bg: rgb(0x0b1c26),
                active: rgb(0x204557),
                ..base
            },
            (Autumn, false) => OpsPalette {
                app: rgb(0xf6eadf),
                content: rgb(0xfffcf7),
                surface1: rgb(0xfffffd),
                user_bubble: rgb(0xf9e6d5),
                line: rgb(0xe9dbce),
                fg: rgb(0x39261e),
                fg_muted: rgb(0x695347),
                fg_subtle: rgb(0x7f695a),
                accent: rgb(0x94451f),
                on_accent: rgb(0xffffff),
                code_bg: rgb(0xf9f0e6),
                active: rgb(0xefd6c3),
                ..base
            },
            (Autumn, true) => OpsPalette {
                app: rgb(0x201814),
                content: rgb(0x29201d),
                surface1: rgb(0x342a24),
                user_bubble: rgb(0x473126),
                line: rgb(0x4c3b32),
                fg: rgb(0xfbf0e6),
                fg_muted: rgb(0xd8c3b2),
                fg_subtle: rgb(0xbca497),
                accent: rgb(0xffb780),
                on_accent: rgb(0x381d0e),
                code_bg: rgb(0x201915),
                active: rgb(0x4c3629),
                ..base
            },
            (Winter, false) => OpsPalette {
                app: rgb(0xeaeaf7),
                content: rgb(0xfcfcff),
                surface1: rgb(0xffffff),
                user_bubble: rgb(0xe6e7fa),
                line: rgb(0xdddfeb),
                fg: rgb(0x24253c),
                fg_muted: rgb(0x505576),
                fg_subtle: rgb(0x696a88),
                accent: rgb(0x53549c),
                on_accent: rgb(0xffffff),
                code_bg: rgb(0xf1f1fa),
                active: rgb(0xd9dbf1),
                ..base
            },
            (Winter, true) => OpsPalette {
                app: rgb(0x171824),
                content: rgb(0x202131),
                surface1: rgb(0x292b40),
                user_bubble: rgb(0x323755),
                line: rgb(0x3b3e56),
                fg: rgb(0xf0f0ff),
                fg_muted: rgb(0xc3c6e2),
                fg_subtle: rgb(0xa4a9cd),
                accent: rgb(0xbcbfff),
                on_accent: rgb(0x1b1b3c),
                code_bg: rgb(0x181a2a),
                active: rgb(0x373b5a),
                ..base
            },
        };
        // Chat (including the animated rim) and inline controls use surface2.
        // Status and syntax categories retain the same semantics for every season.
        p.surface2 = p.user_bubble;
        p.surface3 = p.active;
        p.user_border = p.line;
        p.line_strong = p.line.blend(p.fg.opacity(0.27));
        p.hover = p.app.blend(p.active.opacity(0.55));
        p.hairline = p.fg.opacity(if p.dark { 0.105 } else { 0.09 });
        p.accent_hover = p.accent.blend(p.fg.opacity(0.22));
        p.accent_soft = p.user_bubble;
        p.ai = p.accent;
        p.ai_soft = p.accent_soft;
        p.code_inline = p.accent.opacity(if p.dark { 0.11 } else { 0.075 });
        p.selection = p.accent.opacity(if p.dark { 0.25 } else { 0.18 });
        p.focus_ring = p.accent;
        p.syn_keyword = p.accent;
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast_ratio;

    #[test]
    fn switch_brightness_without_losing_the_style() {
        for style in InterfaceStyle::ALL {
            for dark in [false, true] {
                let mode = if dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                };
                let p = style.palette(mode, !dark);
                assert_eq!(p, style.palette(ThemeMode::System, dark));
                assert_eq!(p.dark, dark);
                let base = OpsPalette::resolve(mode, dark);
                if style == InterfaceStyle::Default {
                    assert_eq!(p, base);
                } else {
                    assert_ne!(p.app, base.app);
                    assert_ne!(p.accent, base.accent);
                }
                assert_eq!(
                    [p.success, p.warning, p.danger],
                    [base.success, base.warning, base.danger]
                );
            }
        }
    }

    #[test]
    fn text_and_controls_stay_legible() {
        for style in InterfaceStyle::ALL {
            for dark in [false, true] {
                let p = style.palette(ThemeMode::System, dark);
                for bg in [
                    p.app, p.content, p.surface1, p.surface2, p.code_bg, p.active,
                ] {
                    for ink in [p.fg, p.fg_muted, p.accent] {
                        assert!(
                            contrast_ratio(ink, bg) >= 4.5,
                            "{style:?} {dark} {ink:?} on {bg:?}"
                        );
                    }
                }
                assert!(contrast_ratio(p.fg_subtle, p.content) >= 4.);
                for fill in [p.accent, p.accent_hover] {
                    assert!(contrast_ratio(p.on_accent, fill) >= 4.5);
                }
            }
        }
    }
}
