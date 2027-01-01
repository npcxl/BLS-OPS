//! Airlock Atelier line icons and local full-colour brand marks.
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

    fn brand(self) -> Option<std::sync::Arc<gpui::Image>> {
        use std::sync::{Arc, OnceLock};
        macro_rules! mark {
            ($name:literal) => {{
                static IMAGE: OnceLock<Arc<gpui::Image>> = OnceLock::new();
                IMAGE
                    .get_or_init(|| {
                        let svg = include_str!(concat!(
                            "../../../design/airlock-icons/brands/ops/",
                            $name,
                            ".svg"
                        ))
                        .replacen(
                            "width=\"24\" height=\"24\"",
                            "width=\"72\" height=\"72\"",
                            1,
                        );
                        Arc::new(gpui::Image::from_bytes(
                            gpui::ImageFormat::Svg,
                            svg.into_bytes(),
                        ))
                    })
                    .clone()
            }};
        }
        Some(match self {
            Self::Docker => mark!("docker"),
            Self::Kubernetes => mark!("kubernetes"),
            Self::Nginx => mark!("nginx"),
            Self::Git => mark!("git"),
            Self::Systemd => mark!("systemd"),
            _ => return None,
        })
    }

    pub fn tinted(self, size: f32, color: Rgba) -> AnyElement {
        if let Some(image) = self.brand() {
            return gpui::img(image)
                .size(px(size))
                .flex_none()
                .into_any_element();
        }
        self.at(size).text_color(color).into_any_element()
    }

    pub fn symbol(self, side: f32, ink: Rgba) -> AnyElement {
        self.tinted(side, ink)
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
