use super::Icon;
use crate::theme::OpsPalette;
use gpui::{
    div, point, prelude::*, px, radians, size, svg, Animation, AnimationExt, App, Div, Entity,
    Rgba, Stateful, Transformation, Window,
};
use std::{cell::OnceCell, rc::Rc, time::Duration};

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
    /// Use the common 24-unit artwork throughout a group, even on Windows.
    fn motion_svg(self, icon: Icon, side: f32, ink: IconInk) -> Self;
}

impl MotionIcon for Stateful<Div> {
    fn motion_icon(self, icon: Icon, side: f32, ink: IconInk) -> Self {
        attach_glyph(self, icon, side, ink, true)
    }

    fn motion_svg(self, icon: Icon, side: f32, ink: IconInk) -> Self {
        attach_glyph(self, icon, side, ink, false)
    }
}

fn attach_glyph(
    button: Stateful<Div>,
    icon: Icon,
    side: f32,
    ink: IconInk,
    prefer_system: bool,
) -> Stateful<Div> {
    // RenderOnce runs inside the button's ID namespace. Share its GPUI
    // state with this frame's parent listener without a global hover map.
    let state = Rc::new(OnceCell::<Entity<bool>>::new());
    let listener = state.clone();
    button
        .on_hover(move |hover, _, cx| {
            if let Some(state) = listener.get() {
                state.update(cx, |current, cx| {
                    *current = *hover;
                    cx.notify();
                });
            }
        })
        .child(HoverGlyph {
            icon,
            side,
            ink,
            prefer_system,
            state,
        })
}

#[derive(IntoElement)]
struct HoverGlyph {
    icon: Icon,
    side: f32,
    ink: IconInk,
    prefer_system: bool,
    state: Rc<OnceCell<Entity<bool>>>,
}

impl RenderOnce for HoverGlyph {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = self
            .state
            .get_or_init(|| window.use_state(cx, |_, _| false));
        let Self {
            icon, side, ink, ..
        } = self;
        let active = *hovered.read(cx);
        if self.prefer_system {
            if let Some(symbol) =
                icon.system_symbol(side, if active { ink.hover } else { ink.rest })
            {
                return symbol;
            }
        }
        if !active {
            return icon.tinted(side, ink.rest).into_any_element();
        }
        if cx.reduce_motion() {
            return icon.tinted(side, ink.hover).into_any_element();
        }
        let animation = Animation::new(Duration::from_millis(icon.duration_ms()));
        div()
            .relative()
            .flex_none()
            .size(px(side))
            .with_animation("icon-motion", animation, move |frame, t| {
                if t >= 1. {
                    return frame.child(icon.tinted(side, ink.hover));
                }
                let unit = side / 24.;
                frame.children(icon.art().layers.iter().enumerate().map(|(layer, data)| {
                    let pose = icon.pose(layer, t);
                    let transform = Transformation::alpha(pose.alpha)
                        .with_translation(point(px(pose.x * unit), px(pose.y * unit)))
                        .with_scaling(size(pose.scale, pose.scale))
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
