//! Unified micro-animation tokens and lightweight GPUI motion primitives.
//!
//! Every helper respects `cx.reduce_motion()` as well as the caller-provided
//! `enabled` flag (`UiConfig::interface_motion`), avoids layout thrash on scroll,
//! and requests zero animation frames once settled.

use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    div, point, px, radians, relative, size, svg, Animation, AnimationExt, AnyElement, App,
    ClickEvent, ClipboardItem, Div, ElementId, FontWeight, Rgba, SharedString, Transformation,
    Window,
};
use gpui_base::motion::{spring, transition, Easing, Presence, PresenceSample, Spring, Transition};
use gpui_base::text::TextViewMotion;

use crate::icons::Icon;
use crate::theme::OpsPalette;

/// Fast overlays, submenus, and micro-feedback (`120 ms`).
pub const FAST: Duration = Duration::from_millis(120);
/// Interactive controls, sliding indicators, chevrons, and cards (`170 ms`).
pub const NORMAL: Duration = Duration::from_millis(170);
/// Structural pane transitions, modals, and splash fade-out (`240 ms`).
pub const SMOOTH: Duration = Duration::from_millis(240);
/// Real-time metric progress interpolation (`320 ms`).
pub const DATA: Duration = Duration::from_millis(320);

/// Smooth decelerating cubic curve (`0..=1`).
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// Subtle spring-like overshoot for checkmarks and badges (`0..=1`).
pub fn ease_out_back(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0) - 1.0;
    let c1 = 1.35;
    let c3 = c1 + 1.0;
    1.0 + c3 * x * x * x + c1 * x * x
}

/// Linearly blends two `Rgba` colors.
pub fn mix_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let k = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

/// Builds a `gpui_base` transition that snaps immediately when motion is disabled.
pub fn transition_policy(duration: Duration, enabled: bool) -> Transition {
    Transition::new(if enabled { duration } else { Duration::ZERO }).easing(Easing::EaseOut)
}

/// Builds a `gpui_base` spring that snaps immediately when `travel` is false.
pub fn spring_policy(response: Duration, damping: f32, epsilon: f32, travel: bool) -> Spring {
    Spring::new(response)
        .with_damping(damping)
        .with_epsilon(epsilon)
        .with_travel(travel)
}

/// Samples a keyed presence (`Entering` / `Present` / `Exiting` / `Absent`).
pub fn sample_presence(
    id: impl Into<ElementId>,
    present: bool,
    duration: Duration,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> PresenceSample {
    Presence::new(id.into(), present)
        .transition(transition_policy(duration, enabled))
        .sample(window, cx)
}

/// Streaming text fade-in policy used only for the live tail block during generation.
pub fn stream_text_motion(enabled: bool) -> TextViewMotion {
    if !enabled {
        return TextViewMotion::default();
    }
    TextViewMotion::default()
        .with_stream_fade(Duration::from_millis(200))
        .with_stream_fade_stagger(Duration::from_millis(14))
        .with_stream_fade_easing(Easing::EaseOut)
}

/// One-shot entrance animation: fades in and slides gently from `(dx, dy)` to `(0, 0)`.
/// Zero frames are requested once finished; snaps immediately if `!enabled` or `reduce_motion`.
pub fn enter_slide(
    id: impl Into<ElementId>,
    dx: f32,
    dy: f32,
    duration: Duration,
    enabled: bool,
    el: Div,
) -> AnyElement {
    if !enabled || duration.is_zero() {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(duration).with_easing(ease_out_cubic),
        move |node, t| {
            let rem = 1.0 - t;
            let node = node.opacity(t.clamp(0.0, 1.0));
            if dx.abs() < 0.01 && dy.abs() < 0.01 {
                node
            } else {
                node.relative().left(px(dx * rem)).top(px(dy * rem))
            }
        },
    )
    .into_any_element()
}

/// Shared by controls created below the desktop root, including icon-only actions.
struct InterfaceMotion(bool);
impl gpui::Global for InterfaceMotion {}

pub fn set_interface_motion(enabled: bool, cx: &mut App) {
    if cx.try_global::<InterfaceMotion>().map(|m| m.0) != Some(enabled) {
        cx.set_global(InterfaceMotion(enabled));
    }
}

pub(crate) fn enabled(cx: &App) -> bool {
    !cx.reduce_motion() && cx.try_global::<InterfaceMotion>().is_none_or(|m| m.0)
}

pub(crate) fn press_weight(start: Option<std::time::Instant>) -> f32 {
    start.map_or(0., |at| {
        let elapsed = at.elapsed().as_secs_f32() / NORMAL.as_secs_f32();
        (1. - elapsed).max(0.).powi(2)
    })
}

/// Use a stable destination ID. A refresh within a view must never blank its contents.
pub fn settle(id: impl Into<ElementId>, enabled: bool, el: Div) -> AnyElement {
    if !enabled {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(NORMAL).with_easing(ease_out_cubic),
        |node, t| node.opacity(0.82 + 0.18 * t),
    )
    .into_any_element()
}

#[derive(IntoElement)]
pub struct SelectionFill {
    pub selected: bool,
    pub color: Rgba,
}

impl RenderOnce for SelectionFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = transition(
            "selection-fill",
            if self.selected { 1.0_f32 } else { 0.0 },
            transition_policy(FAST, enabled(cx)),
            window,
            cx,
        );
        div()
            .absolute()
            .inset_0()
            .rounded(px(8.))
            .bg(self.color.opacity(amount))
    }
}

/// One-shot entrance fade without positional shift (for backdrops and content swaps).
pub fn enter_fade(
    id: impl Into<ElementId>,
    duration: Duration,
    enabled: bool,
    el: Div,
) -> AnyElement {
    enter_slide(id, 0.0, 0.0, duration, enabled, el)
}

/// Staggered entrance for welcome hero / cards: delays by `delay_ms` then slides up gently.
pub fn enter_stagger(
    id: impl Into<ElementId>,
    dy: f32,
    delay_ms: u64,
    duration_ms: u64,
    enabled: bool,
    el: Div,
) -> AnyElement {
    if !enabled || duration_ms == 0 {
        return el.into_any_element();
    }
    let total = delay_ms + duration_ms;
    let split = delay_ms as f32 / total as f32;
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(total)),
        move |node, raw| {
            let local = if raw <= split {
                0.0
            } else {
                ((raw - split) / (1.0 - split).max(0.001)).clamp(0.0, 1.0)
            };
            let t = ease_out_cubic(local);
            node.opacity(t).relative().top(px(dy * (1.0 - t)))
        },
    )
    .into_any_element()
}

/// Smoothly rotating disclosure chevron (`0°` collapsed → `90°` expanded).
#[derive(IntoElement)]
pub struct AnimatedChevron {
    id: ElementId,
    expanded: bool,
    side: f32,
    color: Rgba,
    enabled: bool,
}

impl AnimatedChevron {
    pub fn new(
        id: impl Into<ElementId>,
        expanded: bool,
        side: f32,
        color: Rgba,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            expanded,
            side,
            color,
            enabled,
        }
    }
}

impl RenderOnce for AnimatedChevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = if self.expanded { 1.0_f32 } else { 0.0_f32 };
        let progress = transition(
            self.id,
            target,
            transition_policy(NORMAL, self.enabled),
            window,
            cx,
        );
        let angle = progress * FRAC_PI_2;
        div().flex_none().size(px(self.side)).child(
            svg()
                .data(Icon::Next.svg_bytes())
                .size_full()
                .text_color(self.color)
                .with_transformation(Transformation::alpha(1.0).with_rotation(radians(angle))),
        )
    }
}

/// Toggle switch track + knob with spring knob travel and smooth color blend.
#[derive(IntoElement)]
pub struct AnimatedSwitch {
    id: ElementId,
    checked: bool,
    accent: Rgba,
    track_off: Rgba,
    knob_on: Rgba,
    knob_off: Rgba,
    enabled: bool,
}

impl AnimatedSwitch {
    pub fn new(id: impl Into<ElementId>, checked: bool, p: &OpsPalette, enabled: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            accent: p.accent,
            track_off: p.line_strong,
            knob_on: p.on_accent,
            knob_off: p.content,
            enabled,
        }
    }
}

impl RenderOnce for AnimatedSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = if self.checked { 1.0_f32 } else { 0.0_f32 };
        let pos = spring(
            self.id,
            target,
            spring_policy(NORMAL, 0.88, 0.004, self.enabled),
            window,
            cx,
        );
        let clamped = pos.clamp(0.0, 1.0);
        let track_bg = mix_rgba(self.track_off, self.accent, clamped);
        let knob_bg = mix_rgba(self.knob_off, self.knob_on, clamped);
        let offset = 3.0 + 14.0 * pos;
        div()
            .relative()
            .rounded_full()
            .flex_none()
            .w(px(34.))
            .h(px(20.))
            .bg(track_bg)
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(offset))
                    .rounded_full()
                    .size(px(14.))
                    .bg(knob_bg),
            )
    }
}

/// Equal-width segmented track with an elastic sliding active pill underneath.
#[derive(IntoElement)]
pub struct SlidingSegmentedPill {
    id: ElementId,
    active_index: usize,
    count: usize,
    bg: Rgba,
    border: Rgba,
    radius: f32,
    enabled: bool,
}

impl SlidingSegmentedPill {
    pub fn new(
        id: impl Into<ElementId>,
        active_index: usize,
        count: usize,
        bg: Rgba,
        border: Rgba,
        radius: f32,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            active_index,
            count: count.max(1),
            bg,
            border,
            radius,
            enabled,
        }
    }
}

impl RenderOnce for SlidingSegmentedPill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = self.active_index.min(self.count - 1) as f32;
        let current = spring(
            self.id,
            target,
            spring_policy(NORMAL, 0.90, 0.003, self.enabled),
            window,
            cx,
        );
        let frac = 1.0 / self.count as f32;
        div().absolute().inset(px(2.)).child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative((current * frac).clamp(0.0, 1.0 - frac)))
                .w(relative(frac))
                .rounded(px(self.radius))
                .bg(self.bg)
                .border_1()
                .border_color(self.border),
        )
    }
}

/// Horizontal sliding underline indicator for tab bars with known `(left, width)`.
#[derive(IntoElement)]
pub struct SlidingUnderline {
    id: ElementId,
    left: f32,
    width: f32,
    color: Rgba,
    enabled: bool,
}

impl SlidingUnderline {
    pub fn new(
        id: impl Into<ElementId>,
        left: f32,
        width: f32,
        color: Rgba,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            left,
            width,
            color,
            enabled,
        }
    }
}

impl RenderOnce for SlidingUnderline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let left = spring(
            ElementId::NamedChild(self.id.clone().into(), "x".into()),
            self.left,
            spring_policy(NORMAL, 0.90, 0.35, self.enabled),
            window,
            cx,
        );
        let width = spring(
            ElementId::NamedChild(self.id.into(), "w".into()),
            self.width,
            spring_policy(NORMAL, 0.90, 0.35, self.enabled),
            window,
            cx,
        );
        div()
            .absolute()
            .bottom_0()
            .left(px(left))
            .w(px(width.max(0.0)))
            .h(px(2.))
            .rounded_full()
            .bg(self.color)
    }
}

/// Progress bar whose fill width smoothly interpolates across live telemetry ticks.
#[derive(IntoElement)]
pub struct AnimatedProgressBar {
    id: ElementId,
    fraction: f32,
    track: Rgba,
    fill: Rgba,
    enabled: bool,
}

impl AnimatedProgressBar {
    pub fn new(
        id: impl Into<ElementId>,
        fraction: f32,
        p: &OpsPalette,
        fill: Rgba,
        enabled: bool,
    ) -> Self {
        let clamped = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            id: id.into(),
            fraction: clamped,
            track: p.surface3,
            fill,
            enabled,
        }
    }
}

impl RenderOnce for AnimatedProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let frac = transition(
            self.id,
            self.fraction,
            transition_policy(DATA, self.enabled),
            window,
            cx,
        )
        .clamp(0.0, 1.0);
        div()
            .w_full()
            .h(px(4.))
            .rounded_full()
            .bg(self.track)
            .child(
                div()
                    .h_full()
                    .w(relative(frac))
                    .rounded_full()
                    .bg(self.fill),
            )
    }
}

/// Low-power synchronized breathing dot (e.g. live monitoring or connecting state).
pub fn pulse_dot(id: impl Into<ElementId>, side: f32, color: Rgba, enabled: bool) -> AnyElement {
    let core = div().size(px(side)).rounded_full().bg(color).flex_none();
    if !enabled {
        return core.into_any_element();
    }
    div()
        .relative()
        .flex_none()
        .size(px(side + 4.))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .bg(color)
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(2200))
                        .repeat_synced()
                        .with_max_fps(20.)
                        .with_easing(gpui::pulsating_between(0.08, 0.34)),
                    |ring, alpha| ring.opacity(alpha),
                ),
        )
        .child(core)
        .into_any_element()
}

/// One-shot subtle pop animation for status SVG icons (checkmarks, badges).
pub fn pop_icon(
    id: impl Into<ElementId>,
    icon: Icon,
    side: f32,
    color: Rgba,
    enabled: bool,
) -> AnyElement {
    if !enabled {
        return icon.tinted(side, color).into_any_element();
    }
    div()
        .flex_none()
        .size(px(side))
        .child(
            svg()
                .data(icon.svg_bytes())
                .size_full()
                .text_color(color)
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(240)),
                    |glyph, t| {
                        let s = 0.72 + 0.28 * ease_out_back(t);
                        glyph.with_transformation(
                            Transformation::alpha(t.clamp(0.0, 1.0)).with_scaling(size(s, s)),
                        )
                    },
                ),
        )
        .into_any_element()
}

/// Self-contained copy button that shows a popping green checkmark + "Copied"
/// confirmation for `1.4s` before smoothly returning to its resting state.
#[derive(IntoElement)]
pub struct CopyActionButton {
    id: ElementId,
    payload: SharedString,
    label: Option<SharedString>,
    copied_label: SharedString,
    icon_size: f32,
    text_size: f32,
    fg_muted: Rgba,
    fg: Rgba,
    hover: Rgba,
    success: Rgba,
    enabled: bool,
}

impl CopyActionButton {
    pub fn text(
        id: impl Into<ElementId>,
        payload: impl Into<SharedString>,
        label: impl Into<SharedString>,
        copied_label: impl Into<SharedString>,
        p: &OpsPalette,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            payload: payload.into(),
            label: Some(label.into()),
            copied_label: copied_label.into(),
            icon_size: 12.,
            text_size: 11.,
            fg_muted: p.fg_muted,
            fg: p.fg,
            hover: p.hover,
            success: p.success,
            enabled,
        }
    }

    pub fn icon_only(
        id: impl Into<ElementId>,
        payload: impl Into<SharedString>,
        copied_label: impl Into<SharedString>,
        icon_size: f32,
        p: &OpsPalette,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            payload: payload.into(),
            label: None,
            copied_label: copied_label.into(),
            icon_size,
            text_size: 11.,
            fg_muted: p.fg_muted,
            fg: p.fg,
            hover: p.hover,
            success: p.success,
            enabled,
        }
    }
}

#[derive(Default)]
struct CopyState {
    serial: u64,
    copied: bool,
}

impl RenderOnce for CopyActionButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            ElementId::NamedChild(self.id.clone().into(), "copied".into()),
            cx,
            |_, _| CopyState::default(),
        );
        let copied = state.read(cx).copied;
        let serial = state.read(cx).serial;
        let payload = self.payload;
        let hover = self.hover;
        let fg = self.fg;
        let fg_muted = self.fg_muted;
        let success = self.success;
        let enabled = self.enabled;
        let icon_size = self.icon_size;
        let button_id = self.id.clone();

        let mut btn = div()
            .id(self.id)
            .role(gpui::Role::Button)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .rounded(px(6.))
            .cursor_pointer()
            .active(|s| s.relative().top(px(0.5)).opacity(0.84))
            .hover(move |s| s.bg(hover).text_color(if copied { success } else { fg }))
            .text_size(px(self.text_size))
            .text_color(if copied { success } else { fg_muted })
            .on_click(move |_: &ClickEvent, _w, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(payload.to_string()));
                let next = state.update(cx, |s, cx| {
                    s.serial = s.serial.wrapping_add(1);
                    s.copied = true;
                    cx.notify();
                    s.serial
                });
                let weak = state.downgrade();
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1400))
                        .await;
                    let _ = weak.update(cx, |s, cx| {
                        if s.serial == next {
                            s.copied = false;
                            cx.notify();
                        }
                    });
                })
                .detach();
            });

        if let Some(label) = self.label {
            btn = btn.px(px(6.)).py(px(2.)).font_weight(if copied {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            });
            if copied {
                btn = btn
                    .child(pop_icon(
                        ElementId::NamedChild(
                            button_id.into(),
                            SharedString::from(format!("ok-{serial}")),
                        ),
                        Icon::Check,
                        icon_size,
                        success,
                        enabled,
                    ))
                    .child(self.copied_label);
            } else {
                btn = btn.child(label);
            }
        } else {
            btn = btn.px(px(7.)).py(px(4.));
            if copied {
                btn = btn.child(pop_icon(
                    ElementId::NamedChild(
                        button_id.into(),
                        SharedString::from(format!("ok-{serial}")),
                    ),
                    Icon::Check,
                    icon_size,
                    success,
                    enabled,
                ));
            } else {
                btn = btn.child(Icon::Copy.tinted(icon_size, fg_muted));
            }
        }
        btn
    }
}

/// Smoothly fades a hover-triggered overlay scrollbar in and out instead of snapping.
#[derive(IntoElement)]
pub struct FadingScrollbar<H: gpui_base::ScrollbarHandle + Clone + 'static> {
    id: &'static str,
    handle: H,
    hovered: bool,
    dark: bool,
    fg: Rgba,
    enabled: bool,
}

impl<H: gpui_base::ScrollbarHandle + Clone + 'static> FadingScrollbar<H> {
    pub fn new(id: &'static str, handle: &H, hovered: bool, p: &OpsPalette, enabled: bool) -> Self {
        Self {
            id,
            handle: handle.clone(),
            hovered,
            dark: p.dark,
            fg: p.fg,
            enabled,
        }
    }
}

impl<H: gpui_base::ScrollbarHandle + Clone + 'static> RenderOnce for FadingScrollbar<H> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = if self.hovered { 1.0_f32 } else { 0.0_f32 };
        let alpha = transition(
            SharedString::from(format!("{}-fade", self.id)),
            target,
            transition_policy(Duration::from_millis(140), self.enabled),
            window,
            cx,
        )
        .clamp(0.0, 1.0);
        let bar = gpui_base::Scrollbar::vertical(&self.handle)
            .id(self.id)
            .mode(if alpha > 0.01 {
                gpui_base::ScrollbarMode::Always
            } else {
                gpui_base::ScrollbarMode::Hover
            });
        style_scrollbar(bar, self.fg, self.dark, alpha)
    }
}

/// A bounded viewport with a draggable thumb whenever content overflows.
/// Keep the offset per region across redraws, without storing a handle for
/// every step in the transcript.
#[derive(IntoElement)]
pub struct ScrollRegion {
    id: SharedString,
    content: gpui::Stateful<Div>,
    axis: gpui_base::ScrollbarAxis,
    fill: bool,
    fg: Rgba,
    dark: bool,
}

impl ScrollRegion {
    /// The content supplies its own maximum height and overflow behavior.
    pub fn new(
        id: impl Into<SharedString>,
        content: gpui::Stateful<Div>,
        axis: gpui_base::ScrollbarAxis,
        p: &OpsPalette,
    ) -> Self {
        Self {
            id: id.into(),
            content,
            axis,
            fill: false,
            fg: p.fg,
            dark: p.dark,
        }
    }

    /// Fill the remaining space in a column, leaving the toolbar outside the viewport.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

impl RenderOnce for ScrollRegion {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(format!("{}-offset", self.id), cx, |_, _| {
            gpui::ScrollHandle::new()
        });
        let handle = state.read(cx);
        let scroll = handle.clone();
        let last = std::cell::Cell::new(handle.offset());
        let bar = gpui_base::Scrollbar::new(handle)
            .axis(self.axis)
            .id("region-thumb")
            .mode(gpui_base::ScrollbarMode::Always);
        div()
            .id(self.id)
            .relative()
            .w_full()
            .min_w_0()
            .when(self.fill, |d| d.flex().flex_col().flex_1().min_h_0())
            .when(!self.fill, |d| d.flex_none())
            .overflow_hidden()
            // GPUI applies the wheel delta to the child before bubbling it.
            // Pass it on to the batch or transcript only at the boundary.
            .on_scroll(move |_, _, cx| {
                let offset = scroll.offset();
                let max = scroll.max_offset();
                let bounded = point(
                    offset.x.clamp(-max.x, px(0.)),
                    offset.y.clamp(-max.y, px(0.)),
                );
                scroll.set_offset(bounded);
                if last.replace(bounded) != bounded {
                    cx.stop_propagation();
                }
            })
            .child(self.content.track_scroll(handle))
            .child(style_scrollbar(bar, self.fg, self.dark, 1.))
    }
}

/// Scrollbars on virtual lists must track the list's existing handle.
pub fn list_scrollbar(
    id: &'static str,
    handle: &gpui::UniformListScrollHandle,
    p: &OpsPalette,
) -> gpui_base::Scrollbar {
    let bar = gpui_base::Scrollbar::vertical(handle)
        .id(id)
        .mode(gpui_base::ScrollbarMode::Always);
    style_scrollbar(bar, p.fg, p.dark, 1.)
}

fn style_scrollbar(
    bar: gpui_base::Scrollbar,
    fg: Rgba,
    dark: bool,
    alpha: f32,
) -> gpui_base::Scrollbar {
    let rest_alpha = if dark { 0.30 } else { 0.28 } * alpha;
    let hover_alpha = if dark { 0.50 } else { 0.46 } * alpha;
    let thumb: gpui::Hsla = fg.opacity(rest_alpha).into();
    let thumb_hover: gpui::Hsla = fg.opacity(hover_alpha).into();
    let clear: gpui::Hsla = gpui::transparent_black();
    bar.styles(move |s| {
        s.track(|t| t.bg(clear).border_color(clear).width(px(10.)))
            .track_hover(|t| t.bg(clear).border_color(clear).width(px(12.)))
            .track_active(|t| t.bg(clear).border_color(clear).width(px(12.)))
            .thumb(|t| t.bg(thumb).width(px(5.)).inset(px(2.)).radius(px(99.)))
            .thumb_hover(|t| {
                t.bg(thumb_hover)
                    .width(px(7.))
                    .inset(px(2.))
                    .radius(px(99.))
            })
            .thumb_active(|t| {
                t.bg(thumb_hover)
                    .width(px(7.))
                    .inset(px(2.))
                    .radius(px(99.))
            })
    })
}

/// Subtle one-shot horizontal shake for a notification bell when unread count increases.
pub fn bell_icon_with_badge(
    id: impl Into<ElementId>,
    unread: usize,
    side: f32,
    ink: Rgba,
    badge_color: Rgba,
    enabled: bool,
) -> AnyElement {
    let base_id: ElementId = id.into();
    let bell = if unread > 0 && enabled {
        div()
            .flex_none()
            .size(px(side))
            .child(
                svg()
                    .data(Icon::Bell.svg_bytes())
                    .size_full()
                    .text_color(ink)
                    .with_animation(
                        ElementId::NamedChild(
                            base_id.clone().into(),
                            SharedString::from(format!("ring-{unread}")),
                        ),
                        Animation::new(Duration::from_millis(420)),
                        |glyph, t| {
                            let swing = (std::f32::consts::TAU * 2.0 * t).sin() * (1.0 - t) * 11.0;
                            glyph.with_transformation(
                                Transformation::alpha(1.0)
                                    .with_rotation(radians(swing.to_radians())),
                            )
                        },
                    ),
            )
            .into_any_element()
    } else {
        Icon::Bell.tinted(side, ink).into_any_element()
    };

    let dot = (unread > 0).then(|| {
        let dot_el = div()
            .absolute()
            .top(px(-1.))
            .right(px(-1.))
            .size(px(6.))
            .rounded_full()
            .bg(badge_color);
        if enabled {
            dot_el
                .with_animation(
                    ElementId::NamedChild(
                        base_id.into(),
                        SharedString::from(format!("dot-{unread}")),
                    ),
                    Animation::new(Duration::from_millis(240)).with_easing(ease_out_back),
                    |el, t| {
                        let s = (6.0 * t.clamp(0.0, 1.25)).max(1.0);
                        el.size(px(s)).opacity(t.clamp(0.0, 1.0))
                    },
                )
                .into_any_element()
        } else {
            dot_el.into_any_element()
        }
    });

    div()
        .relative()
        .flex_none()
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .child(bell)
        .children(dot)
        .into_any_element()
}

/// Helper to nudge a point along a gentle entry offset.
pub fn offset_point(dx: f32, dy: f32, t: f32) -> gpui::Point<gpui::Pixels> {
    let rem = 1.0 - ease_out_cubic(t);
    point(px(dx * rem), px(dy * rem))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves_hit_endpoints_and_overshoot_cleanly() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.8);

        assert!((ease_out_back(0.0)).abs() < 1e-4);
        assert!((ease_out_back(1.0) - 1.0).abs() < 1e-4);
        assert!(ease_out_back(0.6) > 1.0);
    }

    #[test]
    fn mix_rgba_interpolates_all_channels() {
        let a = Rgba {
            r: 0.0,
            g: 0.2,
            b: 0.4,
            a: 0.5,
        };
        let b = Rgba {
            r: 1.0,
            g: 0.6,
            b: 0.8,
            a: 1.0,
        };
        let mid = mix_rgba(a, b, 0.5);
        assert!((mid.r - 0.5).abs() < 1e-5);
        assert!((mid.g - 0.4).abs() < 1e-5);
        assert!((mid.b - 0.6).abs() < 1e-5);
        assert!((mid.a - 0.75).abs() < 1e-5);
    }

    #[test]
    fn disabled_policies_collapse_to_instant() {
        let disabled = stream_text_motion(false);
        assert_eq!(disabled.stream_fade(), Duration::ZERO);
        let enabled = stream_text_motion(true);
        assert!(enabled.stream_fade() > Duration::ZERO);
    }
}
