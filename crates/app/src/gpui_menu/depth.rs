//! Model and reasoning share one compact control. The preview stays local to
//! the popup until release or Enter, so scraping across stops writes only once.
use super::*;
use crate::{gpui_chrome::hint, workflow::depth_label};
use gpui::{relative, Bounds, Div, FontWeight, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use rust_ops_ui::theme::OpsPalette;
use std::cell::Cell;

const RADIUS: f32 = 12.;
const LAST: u8 = 4;
const BOLT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linejoin="round"><path d="M13.5 2 3 14h8l-.5 8L21 10h-8z"/></svg>"#;

pub(super) struct DepthPicker {
    session: Option<SessionId>,
    target: Option<String>,
    selected: u8,
    dragging: Option<Bounds<Pixels>>,
}

fn level_at(bounds: Bounds<Pixels>, x: Pixels) -> u8 {
    let span = (f32::from(bounds.size.width) - 2. * RADIUS).max(1.);
    let t = (f32::from(x - bounds.origin.x) - RADIUS) / span;
    (t.clamp(0., 1.) * LAST as f32).round() as u8
}

impl DesktopApp {
    fn pick_model(&mut self, _: &ClickEvent, w: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.workspace.menu = None;
        if self.providers.iter().any(|v| v.enabled) {
            self.open_picker(Picker::Models, w, cx);
        } else {
            self.open_settings(crate::gpui_app::SettingsTab::Model, cx);
        }
    }

    pub(crate) fn model_depth_control(
        &self,
        p: &OpsPalette,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let l = self.lang();
        let provider = self.chat_provider();
        let label = provider
            .as_ref()
            .map(|v| crate::brands::model_label(&v.model))
            .unwrap_or_else(|| {
                if self.chat_choice().is_some() {
                    l.pick("重新选择模型", "Reselect model").to_owned()
                } else {
                    l.pick("选择模型", "Choose model").to_owned()
                }
            });
        let button = div()
            .id("composer-model")
            .role(gpui::Role::Button)
            .flex()
            .items_center()
            .min_w(px(0.))
            .max_w(px(if compact { 161. } else { 226. }))
            .h(px(26.))
            .rounded_full()
            .bg(p.fg.opacity(0.05))
            .when(self.dropdown_open(Dropdown::Depth), |d| d.bg(p.active))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .text_size(p.text(12.))
            .text_color(p.fg);
        if provider.is_none() {
            return div().min_w(px(0.)).child(
                button
                    .px(px(10.))
                    .aria_label(label.clone())
                    .child(div().truncate().child(label))
                    .on_click(cx.listener(Self::pick_model)),
            );
        }
        let depth = depth_label(self.thinking_depth(), l);
        let button = button
            .aria_label(format!("{label} · {depth}"))
            .child(
                div()
                    .id("choose-model")
                    .min_w(px(0.))
                    .truncate()
                    .pl(px(10.))
                    .pr(px(3.))
                    .line_height(px(26.))
                    .tooltip(hint(p, &label))
                    .child(label)
                    .on_click(cx.listener(Self::pick_model)),
            )
            .child(
                div()
                    .id("depth")
                    .flex_none()
                    .pl(px(2.))
                    .pr(px(10.))
                    .line_height(px(26.))
                    .text_color(p.fg_muted)
                    .tooltip(hint(p, l.pick("思考深度", "Reasoning effort")))
                    .child(depth),
            );
        self.dropdown_button(Dropdown::Depth, button, cx)
    }

    pub(super) fn depth_menu_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let mut menu = Menu::at(at);
        menu.depth = Some(DepthPicker {
            session: self.chat.current_session,
            target: self.work_id(),
            selected: self.thinking_depth(),
            dragging: None,
        });
        self.show_menu(menu, cx);
    }

    fn depth_preview(&mut self) -> Option<&mut DepthPicker> {
        self.workspace.menu.as_mut()?.depth.as_mut()
    }

    fn commit_depth(&mut self, level: u8, w: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.workspace.menu.as_mut().and_then(|m| m.depth.take()) else {
            return;
        };
        self.workspace.menu = None;
        if picker.session == self.chat.current_session && picker.target == self.work_id() {
            self.choose_depth(level, cx);
            self.focus_composer(w, cx);
        }
        cx.notify();
    }

    pub(super) fn depth_key(
        &mut self,
        event: &KeystrokeEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.depth_preview() else {
            return;
        };
        let selected = d.selected;
        match event.keystroke.key.as_str() {
            "left" | "down" => d.selected = selected.saturating_sub(1),
            "right" | "up" => d.selected = (selected + 1).min(LAST),
            "home" => d.selected = 0,
            "end" => d.selected = LAST,
            "enter" | "space" => self.commit_depth(selected, w, cx),
            "escape" => self.workspace.menu = None,
            _ => {
                self.workspace.menu = None;
                cx.notify();
                return;
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn release_depth(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(bounds) = self.depth_preview().and_then(|d| d.dragging.take()) {
            self.commit_depth(level_at(bounds, e.position.x), w, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn depth_panel(
        &self,
        picker: &DepthPicker,
        p: OpsPalette,
        cx: &Context<Self>,
    ) -> Div {
        let l = self.lang();
        let model = self
            .chat_provider()
            .map(|v| crate::brands::model_label(&v.model))
            .unwrap_or_default();
        let level = picker.selected;
        let label = depth_label(level, l);
        let blue = gpui::rgb(if p.dark { 0x46a5ff } else { 0x0087ff });
        let icon_button = |id: &'static str, title: &'static str| {
            div()
                .id(id)
                .role(gpui::Role::Button)
                .size(px(25.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .text_color(p.fg_muted)
                .hover(move |s| s.bg(p.hover))
                .aria_label(title)
                .tooltip(hint(&p, title))
        };
        let header = div()
            .w_full()
            .flex()
            .items_start()
            .child(
                icon_button(
                    "quick-depth",
                    l.pick("低 · 快速响应", "Low · Fast response"),
                )
                .child(gpui::svg().data(BOLT).size(px(15.)).text_color(p.fg_muted))
                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.commit_depth(1, w, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(blue)
                            .text_size(p.text(14.))
                            .line_height(p.text(20.))
                            .child(label),
                    )
                    .child(
                        div()
                            .id("depth-model")
                            .min_w(px(0.))
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .text_size(p.text(11.5))
                            .line_height(p.text(18.))
                            .text_color(p.fg_muted)
                            .hover(move |s| s.text_color(p.fg))
                            .cursor_pointer()
                            .child(div().min_w(px(0.)).truncate().child(model))
                            .child(Icon::Next.tinted(9., p.fg_subtle))
                            .on_click(cx.listener(Self::pick_model)),
                    ),
            )
            .child(
                icon_button(
                    "reset-depth",
                    l.pick("恢复默认思考深度", "Reset reasoning effort"),
                )
                .child(Icon::Refresh.tinted(14., p.fg_muted))
                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.commit_depth(0, w, cx))),
            );
        let measured = Rc::new(Cell::new(None));
        let saved = measured.clone();
        let t = level as f32 / LAST as f32;
        let track = div()
            .relative()
            .w_full()
            .h(px(RADIUS * 2.))
            .rounded_full()
            .bg(p.fg.opacity(0.10))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .h_full()
                    .w(relative(t))
                    .rounded_full()
                    .bg(blue),
            )
            .child(
                div()
                    .absolute()
                    .left(px(RADIUS))
                    .right(px(RADIUS))
                    .top_0()
                    .bottom_0()
                    .children((0..=LAST).map(|i| {
                        div()
                            .absolute()
                            .size(px(4.))
                            .rounded_full()
                            .left(relative(i as f32 / LAST as f32))
                            .ml(px(-2.))
                            .top(px(RADIUS - 2.))
                            .bg(if i < level {
                                gpui::white().opacity(0.37).into()
                            } else {
                                p.fg.opacity(0.23)
                            })
                    }))
                    .child(
                        div()
                            .absolute()
                            .left(relative(t))
                            .ml(px(-13.))
                            .top(px(-1.))
                            .size(px(26.))
                            .rounded_full()
                            .border_1()
                            .border_color(gpui::black().opacity(0.13))
                            .bg(gpui::white())
                            .shadow_sm(),
                    ),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(9.))
            .px(px(8.))
            .pt(px(5.))
            .pb(px(6.))
            .child(header)
            .child(
                div()
                    .on_children_prepainted(move |children, _, _| {
                        measured.set(children.first().copied())
                    })
                    .id("reasoning-slider")
                    .w_full()
                    .py(px(3.))
                    .cursor_pointer()
                    .role(gpui::Role::Slider)
                    .aria_label(format!(
                        "{} · {label}",
                        l.pick("思考深度", "Reasoning effort")
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |a, e: &MouseDownEvent, _, cx| {
                            if let (Some(d), Some(bounds)) = (a.depth_preview(), saved.get()) {
                                d.dragging = Some(bounds);
                                d.selected = level_at(bounds, e.position.x);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|a, e: &MouseMoveEvent, _, cx| {
                        if e.pressed_button != Some(MouseButton::Left) {
                            return;
                        }
                        let Some(d) = a.depth_preview() else { return };
                        if let Some(bounds) = d.dragging {
                            let level = level_at(bounds, e.position.x);
                            if level != d.selected {
                                d.selected = level;
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::release_depth))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_depth))
                    .child(track),
            )
    }
}

#[test]
fn slider_tracks_all_five_stops_and_clamps_at_edges() {
    for width in [152., 230.] {
        let bounds = Bounds::new(
            gpui::point(px(83.), px(20.)),
            gpui::size(px(width), px(24.)),
        );
        for i in 0..=LAST {
            let center = 83. + RADIUS + (width - 2. * RADIUS) * i as f32 / LAST as f32;
            assert_eq!(level_at(bounds, px(center)), i);
        }
        assert_eq!(level_at(bounds, px(0.)), 0);
        assert_eq!(level_at(bounds, px(999.)), LAST);
    }
}
