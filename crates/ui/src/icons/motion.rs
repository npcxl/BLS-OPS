use super::Icon;
use crate::theme::OpsPalette;
use gpui::{
    div, point, prelude::*, px, radians, size, svg, Animation, AnimationExt, App, Div, Entity,
    Rgba, Stateful, Transformation, Window,
};
use std::{
    cell::OnceCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub struct IconInk {
    rest: Rgba,
    hover: Rgba,
}

impl IconInk {
    /// Preserve foreground contrast on filled buttons and semantic actions.
    pub fn solid(color: Rgba) -> Self {
        Self {
            rest: color,
            hover: color,
        }
    }
}

impl OpsPalette {
    pub fn icon(&self) -> IconInk {
        self.nav_icon(false)
    }

    pub fn nav_icon(&self, selected: bool) -> IconInk {
        IconInk {
            rest: if selected { self.fg } else { self.fg_muted },
            hover: self.fg,
        }
    }
}

/// Attach one leading glyph to the button's existing hover target. The button
/// keeps its click listener, tooltip, accessible name and hit area.
pub trait MotionIcon: Sized {
    fn motion_icon(self, icon: Icon, side: f32, ink: IconInk) -> Self;
}

impl MotionIcon for Stateful<Div> {
    fn motion_icon(self, icon: Icon, side: f32, ink: IconInk) -> Self {
        attach_glyph(self, icon, side, ink)
    }
}

#[derive(Default)]
struct GlyphState {
    hovered: bool,
    pressed: Option<Instant>,
}

fn attach_glyph(button: Stateful<Div>, icon: Icon, side: f32, ink: IconInk) -> Stateful<Div> {
    // RenderOnce runs inside the button's ID namespace. Share its GPUI
    // state with this frame's parent listener without a global hover map.
    let state = Rc::new(OnceCell::<Entity<GlyphState>>::new());
    let listener = state.clone();
    let press = state.clone();
    button
        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
            if crate::motion::enabled(cx) {
                if let Some(state) = press.get() {
                    state.update(cx, |current, cx| {
                        current.pressed = Some(Instant::now());
                        cx.notify();
                    });
                }
            }
        })
        .on_hover(move |hover, _, cx| {
            if let Some(state) = listener.get() {
                state.update(cx, |current, cx| {
                    current.hovered = *hover;
                    cx.notify();
                });
            }
        })
        .child(HoverGlyph {
            icon,
            side,
            ink,
            state,
        })
}

#[derive(IntoElement)]
struct HoverGlyph {
    icon: Icon,
    side: f32,
    ink: IconInk,
    state: Rc<OnceCell<Entity<GlyphState>>>,
}

impl RenderOnce for HoverGlyph {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = self
            .state
            .get_or_init(|| window.use_state(cx, |_, _| GlyphState::default()));
        let Self {
            icon, side, ink, ..
        } = self;
        let state = hovered.read(cx);
        let active = state.hovered;
        let color = if active { ink.hover } else { ink.rest };
        if !crate::motion::enabled(cx) {
            return icon.tinted(side, color).into_any_element();
        }
        let press = crate::motion::press_weight(state.pressed);
        let scale = 1. - 0.09 * press;
        if press > 0. {
            window.request_animation_frame();
        }
        if let Some(image) = icon.brand() {
            return div()
                .size(px(side))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(gpui::img(image).size(px(side * scale)))
                .into_any_element();
        }
        if !active {
            return icon
                .at(side)
                .text_color(color)
                .with_transformation(Transformation::alpha(1.).with_scaling(size(scale, scale)))
                .into_any_element();
        }
        let animation = Animation::new(Duration::from_millis(icon.duration_ms()));
        div()
            .relative()
            .flex_none()
            .size(px(side))
            .with_animation("icon-motion", animation, move |frame, t| {
                if t >= 1. {
                    return frame.child(icon.at(side).text_color(ink.hover).with_transformation(
                        Transformation::alpha(1.).with_scaling(size(scale, scale)),
                    ));
                }
                let unit = side / 24.;
                frame.children(icon.art().layers.iter().enumerate().map(|(layer, data)| {
                    let pose = icon.pose(layer, t);
                    let transform = Transformation::alpha(pose.alpha)
                        .with_translation(point(px(pose.x * unit), px(pose.y * unit)))
                        .with_scaling(size(pose.scale * scale, pose.scale * scale))
                        .with_rotation(radians(pose.rotation));
                    svg()
                        .data(data)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .text_color(ink.hover)
                        .with_transformation(transform)
                }))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast_ratio;

    #[test]
    fn action_icons_use_the_same_high_contrast_ink_in_both_themes() {
        for p in [OpsPalette::light(), OpsPalette::dark()] {
            assert_eq!(p.icon().hover, p.nav_icon(true).rest);
            assert_eq!(p.nav_icon(true).rest, p.fg);
            for bg in [p.content, p.app, p.hover, p.ai_soft, p.accent_soft] {
                assert!(contrast_ratio(p.icon().rest, bg) >= 3.);
                assert!(contrast_ratio(p.icon().hover, bg) >= 3.);
            }
        }
    }
}
