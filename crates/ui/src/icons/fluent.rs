//! System glyphs for the Windows shell. No fonts are shipped or downloaded.
//! Missing families and icons outside this set use the embedded SVG artwork.
use super::Icon;
#[cfg(windows)]
use gpui::{div, px, FontWeight};
use gpui::{prelude::*, AnyElement, Rgba};

#[cfg(windows)]
static SYMBOLS: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();

#[cfg(windows)]
pub(crate) fn init_symbols(names: &[String]) {
    let _ = SYMBOLS.set(
        ["Segoe Fluent Icons", "Segoe MDL2 Assets"]
            .into_iter()
            .find(|name| names.iter().any(|installed| installed == *name)),
    );
}

impl Icon {
    pub fn symbol(self, side: f32, ink: Rgba) -> AnyElement {
        self.system_symbol(side, ink)
            .unwrap_or_else(|| self.tinted(side, ink).into_any_element())
    }

    pub(super) fn system_symbol(self, side: f32, ink: Rgba) -> Option<AnyElement> {
        #[cfg(not(windows))]
        {
            let _ = (side, ink);
            None
        }
        #[cfg(windows)]
        {
            use Icon::*;
            let family = SYMBOLS.get().copied().flatten()?;
            let code = match self {
                // Keep the mirrored panel artwork. The Windows left glyph is a hamburger menu.
                LeftPanel | RightPanel => return None,
                Sun => '\u{E706}',
                Moon => '\u{E708}',
                Down => '\u{E70D}',
                Up => '\u{E70E}',
                Pencil => '\u{E70F}',
                Plus => '\u{E710}',
                Close => '\u{E711}',
                More => '\u{E712}',
                Settings => '\u{E713}',
                Pin => '\u{E718}',
                Search => '\u{E721}',
                Send => '\u{E724}',
                Forward => '\u{E72A}',
                Back => '\u{E72B}',
                Refresh => '\u{E72C}',
                Lock => '\u{E72E}',
                Next => '\u{E76C}',
                Folder => '\u{E8B7}',
                FolderOpen => '\u{E838}',
                History => '\u{E81C}',
                Copy => '\u{E8C8}',
                Globe => '\u{E909}',
                Clock => '\u{E917}',
                Workflow => '\u{E787}',
                Shield => '\u{EA18}',
                Bell => '\u{EA8F}',
                Chat => '\u{E8BD}',
                Languages if family == "Segoe Fluent Icons" => '\u{F2B7}',
                _ => return None,
            };
            Some(
                div()
                    .flex_none()
                    .size(px(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(family)
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(side))
                    .line_height(px(side))
                    .text_color(ink)
                    .child(code.to_string())
                    .into_any_element(),
            )
        }
    }
}
