//! Small, monochrome vector glyphs shared by the native workspace.
//! Geometry is embedded in the executable and rasterized by GPUI at display scale.
use gpui::{div, prelude::*, px, svg, Div, Rgba, Svg};

use crate::theme::OpsPalette;

mod art;
mod fluent;
#[cfg(windows)]
pub(crate) use fluent::init_symbols;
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
}

/// The same transparent artwork used by BrandLogoMark, embedded for offline use.
pub fn app_mark(_p: &OpsPalette, size: f32) -> Div {
    use std::sync::{Arc, OnceLock};
    static LOGO: OnceLock<Arc<gpui::Image>> = OnceLock::new();
    let image = LOGO.get_or_init(|| {
        Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            include_bytes!("../../../public/logo.png").to_vec(),
        ))
    });
    div()
        .size(px(size))
        .flex_none()
        .child(gpui::img(image.clone()).size_full())
}
