//! Presentational building blocks. Callers own all actions, focus and task state.
use gpui::{div, prelude::*, px, relative, AnyElement, Div, FontWeight, SharedString};
use rust_ops_ui::theme::OpsPalette;

/// Both sides of the split have the same baseline and bottom rule.
pub(crate) fn toolbar(p: &OpsPalette) -> Div {
    div()
        .h(px(42.))
        .min_w_0()
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(p.hairline)
}

/// The target remains its own hit area, separate from the conversation title.
pub(crate) fn conversation_heading(
    p: &OpsPalette,
    title: impl Into<SharedString>,
    target: AnyElement,
) -> Div {
    let title = title.into();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .id("conversation-title")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(p.text(14.))
                .line_height(p.text(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.fg)
                .tooltip(crate::gpui_chrome::hint(p, title.as_ref()))
                .child(title),
        )
        .child(div().max_w(relative(0.44)).min_w_0().flex().child(target))
}

/// Keep the composer outline stable so focus changes never reflow a draft.
pub(crate) fn composer(
    p: &OpsPalette,
    focused: bool,
    compact: bool,
    motion: bool,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> Div {
    let k = gpui_kit::base::motion::transition(
        "composer-focus-ring",
        if focused { 1.0_f32 } else { 0.0_f32 },
        rust_ops_ui::motion::transition_policy(rust_ops_ui::motion::FAST, motion),
        window,
        cx,
    )
    .clamp(0.0, 1.0);
    let shadow = if p.dark {
        0.18 + 0.04 * k
    } else {
        0.04 + 0.035 * k
    };
    let focus_rim = p.fg.opacity(if p.dark { 0.5 } else { 0.36 });
    let rim = rust_ops_ui::motion::mix_rgba(p.line, focus_rim, k);
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .rounded(px(if compact { 12. } else { 15. }))
        .shadow(vec![gpui::BoxShadow::new(
            px(0.),
            px(2.),
            gpui::black().opacity(shadow),
        )
        .blur_radius(px(10.))])
        .bg(p.surface1)
        .border_1()
        .border_color(rim)
        .when(!focused, |el| {
            el.hover(move |s| s.border_color(p.line_strong))
        })
}

/// Thin overlay scrollbar: hidden at rest, fades smoothly in/out when hovering the scroll area.
pub(crate) fn hover_scrollbar<H: gpui_kit::base::ScrollbarHandle + Clone + 'static>(
    id: &'static str,
    handle: &H,
    hovered: bool,
    p: &OpsPalette,
    motion: bool,
) -> rust_ops_ui::motion::FadingScrollbar<H> {
    rust_ops_ui::motion::FadingScrollbar::new(id, handle, hovered, p, motion)
}
