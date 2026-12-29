//! Native Work menus share one surface, including remote files and text fields.
use super::*;
use gpui::{point, Anchor, Bounds, BoxShadow, MouseMoveEvent, TextRun};
use rust_ops_ui::theme::{shortcut_label, ui_font, OpsPalette};

const MARGIN: f32 = 6.;
const PADDING: f32 = 4.;
const INSET: f32 = 11.;
const GAP: f32 = 11.;
const LABEL: f32 = 14.;
const KEY: f32 = 12.;

fn glyph_size(p: OpsPalette) -> f32 {
    (16. * p.scale).round().max(15.)
}

fn line_width(window: &Window, text: &str, size: Pixels) -> Pixels {
    let run = TextRun {
        len: text.len(),
        font: ui_font(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.to_owned().into(), size, &[run], None)
        .width
}

impl Menu {
    // The browser host must reserve exactly the width used by the popup.
    pub(crate) fn width(&self, window: &Window, p: OpsPalette) -> Pixels {
        let limit = window.viewport_size().width - px(2. * MARGIN);
        if self.depth.is_some() {
            return px(256.).min(limit);
        }
        if self.notifications {
            return px(386.).min(limit);
        }
        let fixed = px(2. * (1. + PADDING + INSET) + glyph_size(p) + GAP);
        let mut width = px(if self.message { 166. } else { 184. });
        for item in &self.items {
            let trailing = match item.hint {
                Hint::None => px(0.),
                Hint::Shortcut(key) => {
                    px(32.) + line_width(window, &shortcut_label(key), p.text(KEY))
                }
                Hint::Choice(_) | Hint::Next => px(24. + glyph_size(p)),
            };
            let label = line_width(window, item.label, p.text(LABEL));
            width = width.max(fixed + label + trailing + px(12.));
        }
        width.ceil().min(limit)
    }

    fn anchor(&self, width: Pixels, browser_left: Option<Pixels>) -> gpui::Anchored {
        let at = self.position(width, browser_left);
        let layer = gpui::anchored().snap_to_window_with_margin(px(MARGIN));
        if let Some(trigger) = self.trigger {
            return if trigger.above() {
                layer.anchor(Anchor::BottomLeft).position(at)
            } else {
                layer.anchor(Anchor::TopLeft).position(at)
            };
        }
        if self.notifications {
            return layer.anchor(Anchor::TopRight).position(at);
        }
        // Let GPUI flip above or to the left on overflow, without covering the
        // pointer on release or painting under a native browser child window.
        layer
            .anchor(Anchor::TopLeft)
            .attach(Bounds::new(at, gpui::Size::default()), Anchor::BottomRight)
            .offset(point(px(1.), px(3.)))
    }
}

impl DesktopApp {
    fn menu_row(
        &self,
        index: usize,
        item: &Item,
        menu: &Menu,
        p: OpsPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let danger = item.icon == Icon::Trash;
        let selected = menu.selected == Some(index);
        let checked = item.hint == Hint::Choice(true);
        let color = if !item.enabled {
            p.fg.opacity(0.4)
        } else if danger {
            p.danger
        } else {
            p.fg
        };
        let ink = if !item.enabled || danger {
            color
        } else if checked {
            p.accent
        } else {
            p.fg_muted
        };
        let hover = if danger {
            p.danger.opacity(0.10)
        } else {
            p.fg.opacity(if p.dark { 0.085 } else { 0.055 })
        };
        let pressed = if danger {
            p.danger.opacity(0.16)
        } else {
            p.fg.opacity(0.11)
        };
        let side = glyph_size(p);
        // One direct scroll child per command, including its trailing divider.
        let row = div()
            .id(("context-item", index))
            .role(gpui::Role::MenuItem)
            .aria_label(item.label)
            .when(matches!(item.hint, Hint::Choice(_)), |row| {
                row.aria_selected(checked)
            })
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(GAP))
            .rounded(px(5.))
            .h(p.text(20.).ceil() + px(13.))
            .px(px(INSET))
            .text_size(p.text(LABEL))
            .line_height(p.text(20.))
            .text_color(color)
            .when(selected, |row| {
                row.bg(hover)
                    .border_1()
                    .border_color(p.focus_ring)
                    .px(px(INSET - 1.))
            })
            .when(item.enabled, |row| {
                row.cursor_pointer()
                    .when(menu.keyboard_at.is_none(), |r| {
                        r.hover(move |s| s.bg(hover))
                    })
                    .active(move |s| s.bg(pressed))
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, w, cx| a.menu_select(index, w, cx)),
                    )
            })
            .child(item.icon.symbol(side, ink))
            .child(div().flex_1().min_w(px(0.)).truncate().child(item.label))
            .map(|row| match item.hint {
                Hint::Shortcut(key) => row.child(
                    div()
                        .flex_none()
                        .text_size(p.text(KEY))
                        .text_color(if item.enabled { p.fg_subtle } else { color })
                        .child(shortcut_label(key)),
                ),
                Hint::Choice(true) => {
                    row.child(Icon::Check.tinted(side, if item.enabled { p.accent } else { color }))
                }
                Hint::Next => row.child(Icon::Next.symbol(side - 4., p.fg_subtle)),
                _ => row,
            });
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .child(row)
            .when(item.divider_after, |group| {
                group.child(div().flex_none().h(px(1.)).my(px(4.)).mx(px(6.)).bg(p.line))
            })
    }

    pub(crate) fn render_menu(&self, w: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.workspace.menu.as_ref()?;
        let p = self.palette();
        let width = menu.width(w, p);
        let browser_left = self
            .workspace
            .native
            .browser
            .visible_bounds()
            .map(|b| b.origin.x);
        let popup = div()
            .id("work-popup")
            .occlude()
            .w(width)
            .p(px(PADDING))
            .rounded(px(if menu.depth.is_some() { 14. } else { 9. }))
            .border_1()
            .border_color(if p.dark { p.fg.opacity(0.16) } else { p.line })
            .shadow(vec![
                BoxShadow::new(
                    px(0.),
                    px(7.),
                    gpui::black().opacity(if p.dark { 0.32 } else { 0.12 }),
                )
                .blur_radius(px(22.)),
                BoxShadow::new(px(0.), px(1.), gpui::black().opacity(0.08)).blur_radius(px(4.)),
            ])
            .bg(p.surface1)
            .flex()
            .flex_col()
            .when_some(menu.keyboard_at, |el, last| {
                el.on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                    if e.position != last {
                        if let Some(menu) = this.workspace.menu.as_mut() {
                            menu.keyboard_at = None;
                            menu.selected = None;
                            cx.notify();
                        }
                    }
                }))
            })
            .when(menu.notifications, |popup| {
                popup.child(self.recent_notices(cx))
            })
            .when_some(menu.depth.as_ref(), |el, picker| {
                el.child(self.depth_panel(picker, p, cx))
            })
            .when(menu.depth.is_none(), |el| {
                el.child(
                    div()
                        .id("popup-commands")
                        .role(gpui::Role::Menu)
                        .w_full()
                        .max_h(w.viewport_size().height - px(2. * (MARGIN + PADDING + 1.)))
                        .overflow_y_scroll()
                        .track_scroll(&menu.scroll)
                        .flex()
                        .flex_col()
                        .children(
                            menu.items
                                .iter()
                                .enumerate()
                                .map(|(i, item)| self.menu_row(i, item, menu, p, cx)),
                        ),
                )
            });
        let mut dismiss = div().id("dismiss-context").absolute().inset_0().occlude();
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            dismiss = dismiss.on_mouse_down(
                button,
                cx.listener(|a, _, _, cx| {
                    a.workspace.menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .child(dismiss)
                .child(menu.anchor(width, browser_left).child(popup))
                .into_any_element(),
        )
    }
}
