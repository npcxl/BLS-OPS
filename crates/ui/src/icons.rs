//! Unified monochrome Lucide vector glyphs shared across Windows and macOS.
//! Geometry is embedded in the executable and rasterized by GPUI at display scale.
use gpui::{div, prelude::*, px, svg, AnyElement, Div, Rgba, Svg};

use crate::theme::OpsPalette;

mod art;
mod motion;
mod poses;

pub use art::Icon;
pub use motion::{IconInk, MotionIcon};

impl Icon {
    fn at(self, size: f32) -> Svg {
        svg().data(self.art().full).size(px(size)).flex_none()
    }

    pub fn tinted(self, size: f32, color: Rgba) -> Svg {
        self.at(size).text_color(color)
    }

    pub fn symbol(self, side: f32, ink: Rgba) -> AnyElement {
        self.tinted(side, ink).into_any_element()
    }
}

/// Tint the original Airlock silhouette with the current action color.
pub fn app_mark(p: &OpsPalette, size: f32) -> Div {
    div().size(px(size)).flex_none().child(
        svg()
            .data(include_bytes!("../../../public/airlock-mark.svg"))
            .size_full()
            .text_color(p.accent),
    )
}

/// The supplied Airlock lettering contains the A mark. Display it on its own.
pub fn app_wordmark(p: &OpsPalette, height: f32) -> Svg {
    let art: &[u8] = if p.dark {
        include_bytes!("../../../public/airlock-white.svg")
    } else {
        include_bytes!("../../../public/airlock-ink.svg")
    };
    svg()
        .data(art)
        .w(px(height * 3.46))
        .h(px(height))
        .text_color(p.accent)
        .flex_none()
}
