//! The sidebar spring drives both directions. Keep the menu hit target and
//! sidebar toggle stationary while the lettering folds into the A.
mod shapes;
use gpui::{div, prelude::*, px, size, svg, Div, Rgba, Stateful, Transformation};
use rust_ops_ui::{icons::Icon, theme::OpsPalette, widgets::icon_button};

const UNIT: f32 = 0.22; // 346 × 100 Airlock wordmark

pub(super) fn menu(p: &OpsPalette, sidebar_reveal: f32) -> Stateful<Div> {
    icon_button(p)
        .id("app-menu")
        .px(px(1.))
        .flex_none()
        .child(draw(p, 1. - sidebar_reveal))
}

fn ease(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// Rasterise at a fixed size. Only sprite transforms change, never the atlas key.
fn layer(
    data: &'static [u8],
    width: f32,
    x: f32,
    y: f32,
    color: Rgba,
    pose: Transformation,
) -> gpui::Svg {
    svg()
        .absolute()
        .data(data)
        .text_color(color)
        .size(px(width * UNIT))
        .left(px((x - width / 2.) * UNIT))
        .top(px((y - width / 2.) * UNIT))
        .with_transformation(pose)
}

fn draw(p: &OpsPalette, t: f32) -> Div {
    let mut row = div()
        .relative()
        .flex_none()
        .w(px(346. * UNIT + 15.))
        .h(px(100. * UNIT));
    for (i, (data, x, side)) in shapes::LETTERS.into_iter().enumerate() {
        let start = 0.31 * (1. - i as f32 / 5.);
        let fold = ease(t, start, start + 0.22);
        if fold >= 1. {
            continue;
        }
        let stem = i == 0;
        let x = if stem { x } else { x - 10. * fold };
        let pose = Transformation::alpha(1. - ease(fold, 0.4, 1.))
            .with_scaling(size(1. - 0.67 * fold, 1. - 0.98 * fold));
        row = row.child(layer(
            data,
            side,
            x,
            if stem { 17. } else { 58. },
            p.accent,
            pose,
        ));
    }
    // The A is a single stationary sprite, with no animated transform.
    row = row.child(layer(
        shapes::MARK,
        100.,
        50.,
        50.,
        p.accent,
        Transformation::default(),
    ));
    let travel = ease(t, 0.40, 1.);
    let arc = 13. * travel * (1. - travel);
    let radius = (1. - 0.84 * ease(travel, 0.16, 0.60)) * (1. - ease(travel, 0.80, 1.));
    if radius > 0. {
        row = row.child(layer(
            shapes::DOT,
            16.,
            91. - 49.2 * travel,
            17. + 22.1 * travel - arc,
            p.accent,
            Transformation::default().with_scaling(size(radius, radius)),
        ));
    }
    row.child(
        div()
            .absolute()
            .left(px((346. - 265. * ease(t, 0.10, 0.66)) * UNIT + 5.))
            .top(px(6.))
            .size(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::Down.symbol(10., p.fg_muted)),
    )
}
