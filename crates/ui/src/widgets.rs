//! Small GPUI widget helpers sharing the Airlock spacing, color and button
//! conventions.

use gpui::prelude::*;
use gpui::{div, px, relative, Div, ElementId, FontWeight, Rgba, SharedString, Stateful};

use crate::theme::OpsPalette;

/// OPS-style rounded badge/pill (unscaled helper kept for compact call sites).
pub fn pill(text: impl Into<SharedString>, color: Rgba) -> Div {
    div()
        .px(px(7.))
        .py(px(2.))
        .rounded_md()
        .bg(color.opacity(0.13))
        .text_color(color)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// Scaled badge/pill using the active palette font scale.
pub fn badge(p: &OpsPalette, text: impl Into<SharedString>, color: Rgba) -> Div {
    div()
        .px(px(7.))
        .py(px(2.))
        .rounded_md()
        .bg(color.opacity(0.13))
        .text_color(color)
        .text_size(p.text(11.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// Thin vertical separator.
pub fn v_line(color: Rgba) -> Div {
    div().w(px(1.)).h(px(18.)).bg(color)
}

/// Thin horizontal separator.
pub fn h_line(color: Rgba) -> Div {
    div().h(px(1.)).w_full().bg(color)
}

/// Small status dot.
pub fn dot(color: Rgba) -> Div {
    div().size(px(6.)).rounded_full().bg(color).flex_none()
}

/// Fixed-size brand mark.
pub fn logo(background: Rgba, foreground: Rgba, text: &'static str) -> Div {
    div()
        .size(px(24.))
        .rounded_md()
        .bg(background)
        .text_color(foreground)
        .font_weight(FontWeight::BOLD)
        .text_size(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .child(text)
}

/// Keyboard shortcut hint chip.
pub fn kbd(p: &OpsPalette, label: impl Into<SharedString>) -> Div {
    div()
        .px(px(5.))
        .py(px(1.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.line)
        .bg(p.surface2)
        .text_color(p.fg_subtle)
        .text_size(p.text(10.))
        .line_height(px(14.))
        .child(label.into())
}

/// Button visual variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Solid primary action (near-black in light, near-white in dark).
    Primary,
    /// Outlined secondary action.
    Secondary,
    /// Borderless quiet action.
    Ghost,
    /// Destructive action.
    Danger,
}

/// Apply press feedback once the caller supplies a stable interaction ID.
pub struct Button(Div, Rgba);

type PressTime = std::rc::Rc<std::cell::OnceCell<gpui::Entity<Option<std::time::Instant>>>>;

#[derive(IntoElement)]
struct PressLayer(PressTime, Rgba);

impl RenderOnce for PressLayer {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let state = self.0.get_or_init(|| window.use_state(cx, |_, _| None));
        let weight = crate::motion::press_weight(*state.read(cx));
        // Remain outside flex layout even when idle, including in buttons with a gap.
        div().absolute().inset_0().rounded(px(6.)).when(
            weight > 0. && crate::motion::enabled(cx),
            |layer| {
                window.request_animation_frame();
                layer.bg(self.1.opacity(0.11 * weight))
            },
        )
    }
}

impl Button {
    pub fn id(self, id: impl Into<ElementId>) -> Stateful<Div> {
        let state = PressTime::default();
        let press = state.clone();
        self.0
            .id(id)
            .role(gpui::Role::Button)
            .active(|style| style.opacity(0.92))
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                if crate::motion::enabled(cx) {
                    if let Some(state) = press.get() {
                        state.update(cx, |time, cx| {
                            *time = Some(std::time::Instant::now());
                            cx.notify();
                        });
                    }
                }
            })
            .child(PressLayer(state, self.1))
    }
}

/// Returns a styled button container; the caller adds an id, label and click
/// handler. The height and padding are consistent across the interface.
pub fn button(p: &OpsPalette, kind: ButtonKind) -> Button {
    let base = div()
        .px(px(10.))
        .py(px(5.))
        .rounded(px(6.))
        .text_size(p.text(13.))
        .line_height(p.text(18.))
        .justify_center()
        .font_weight(FontWeight::NORMAL)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .cursor_pointer();
    Button(
        match kind {
            ButtonKind::Primary => base
                .bg(p.accent)
                .text_color(p.on_accent)
                .hover(move |s| s.bg(p.accent_hover)),
            ButtonKind::Secondary => base
                .border_1()
                .border_color(p.line)
                .bg(p.surface1)
                .text_color(p.fg)
                .hover(move |s| s.bg(p.hover)),
            ButtonKind::Ghost => base
                .text_color(p.fg_muted)
                .hover(move |s| s.bg(p.hover).text_color(p.fg)),
            ButtonKind::Danger => base
                .bg(p.danger)
                .text_color(p.on_accent)
                .hover(move |s| s.opacity(0.9)),
        },
        if matches!(kind, ButtonKind::Primary | ButtonKind::Danger) {
            p.on_accent
        } else {
            p.fg
        },
    )
}

/// Quiet, compact icon/text button used in headers and toolbars.
pub fn icon_button(p: &OpsPalette) -> Button {
    Button(
        div()
            .px(px(7.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(p.text(13.))
            .line_height(p.text(18.))
            .text_color(p.fg_muted)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover).text_color(p.fg)),
        p.fg,
    )
}

/// Outlined card container.
pub fn card(p: &OpsPalette) -> Div {
    div()
        .w_full()
        .rounded(px(10.))
        .bg(p.surface1)
        .border_1()
        .border_color(p.line)
}

/// Small uppercase-feeling section caption.
pub fn caption(p: &OpsPalette, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(p.text(12.))
        .line_height(p.text(18.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.fg_subtle)
        .child(text.into())
}

/// Minimal progress bar (real fraction only; never animated when unknown).
pub fn progress_bar(p: &OpsPalette, fraction: f32, color: Rgba) -> Div {
    let clamped = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    div()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .bg(p.surface3)
        .child(div().h_full().w(relative(clamped)).rounded_full().bg(color))
}

/// Leading indicator shared by selected navigation items and list rows.
pub fn selection_bar(p: &OpsPalette) -> Div {
    div()
        .absolute()
        .left(px(0.))
        .w(px(3.))
        .h(px(18.))
        .rounded_full()
        .bg(p.accent)
}
