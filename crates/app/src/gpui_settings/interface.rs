//! Brightness and interface style are separate choices. Previews use the real palettes.
use super::*;
use crate::gpui_management::switch;
use gpui::{svg, Rgba};
use rust_ops_ui::icons::{app_mark, Icon};
use rust_ops_ui::theme::{InterfaceStyle, ThemeMode};

impl DesktopApp {
    pub(super) fn interface_controls(&self, p: &OpsPalette, cx: &mut Context<Self>) -> Div {
        let lang = self.lang();
        let ui = &self.config.ui;
        let modes = [
            (
                ThemeMode::System,
                Icon::Display,
                lang.pick("跟随系统", "System"),
            ),
            (ThemeMode::Light, Icon::Sun, lang.pick("浅色", "Light")),
            (ThemeMode::Dark, Icon::Moon, lang.pick("深色", "Dark")),
        ];
        let active_mode_ix = modes
            .iter()
            .position(|(mode, _, _)| ui.theme == *mode)
            .unwrap_or(0);
        let motion = self.motion_enabled(cx);
        let seg_w = 104. * p.scale;
        let brightness = div()
            .relative()
            .self_start()
            .w(px(seg_w * modes.len() as f32 + 6.))
            .h(px(34.))
            .p(px(3.))
            .rounded(px(8.))
            .bg(p.surface2)
            .border_1()
            .border_color(p.hairline)
            .child(rust_ops_ui::motion::SlidingSegmentedPill::new(
                "brightness-seg-pill",
                active_mode_ix,
                modes.len(),
                p.content,
                p.hairline,
                6.,
                motion,
            ))
            .child(
                div().relative().size_full().flex().items_center().children(
                    modes
                        .into_iter()
                        .enumerate()
                        .map(|(i, (mode, icon, label))| {
                            let active = ui.theme == mode;
                            let ink = if active { p.fg } else { p.fg_muted };
                            div()
                                .id(("brightness", i))
                                .role(gpui::Role::Button)
                                .aria_selected(active)
                                .aria_label(label)
                                .flex_1()
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .rounded(px(6.))
                                .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                                .when(!active, |d| d.hover(move |s| s.text_color(p.fg)))
                                .text_size(p.text(12.5))
                                .text_color(ink)
                                .cursor_pointer()
                                .active(|s| s.opacity(0.75))
                                .child(icon.tinted(14., ink))
                                .child(label)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if this.config.ui.theme != mode {
                                        this.interface_transition = None;
                                        this.config.ui.theme = mode;
                                        this.persist_config();
                                        cx.notify();
                                    }
                                }))
                        }),
                ),
            );
        let cards = div().mt(px(5.)).w_full().flex().gap(px(10.)).children(
            InterfaceStyle::ALL
                .into_iter()
                .enumerate()
                .map(|(index, style)| {
                    let active = ui.interface_style == style;
                    let colors = style.palette(ui.theme, self.system_dark);
                    let label = style.label(lang);
                    div()
                        .id(("interface-style", index))
                        .role(gpui::Role::Button)
                        .aria_selected(active)
                        .aria_label(label)
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(128.))
                        .flex()
                        .flex_col()
                        .p(px(6.))
                        .gap(px(6.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if active { p.accent } else { p.line })
                        .bg(if active { p.accent_soft } else { p.surface1 })
                        .cursor_pointer()
                        .hover(move |s| {
                            s.border_color(p.accent).bg(if active {
                                p.accent_soft
                            } else {
                                p.hover
                            })
                        })
                        .active(|s| s.opacity(0.85))
                        .child(preview(&colors))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .px(px(2.))
                                .child(
                                    svg()
                                        .data(symbol(style))
                                        .size(px(16.))
                                        .flex_none()
                                        .text_color(colors.accent),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .whitespace_nowrap()
                                        .text_size(p.text(12.))
                                        .when(active, |s| {
                                            s.font_weight(FontWeight::SEMIBOLD).text_color(p.accent)
                                        })
                                        .child(label),
                                )
                                .when(active, |s| {
                                    s.child(
                                        div()
                                            .size(px(16.))
                                            .flex_none()
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .bg(p.accent)
                                            .child(Icon::Check.tinted(10., p.on_accent)),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if this.config.ui.interface_style == style {
                                return;
                            }
                            this.interface_transition = motion::Transition::start(
                                this.palette(),
                                style,
                                this.config.ui.interface_motion,
                                cx.reduce_motion(),
                            );
                            this.config.ui.interface_style = style;
                            this.persist_config();
                            cx.notify();
                        }))
                }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(p.text(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(lang.pick("主题", "Theme")),
                    )
                    .child(brightness),
            )
            .child(h_line(p.hairline))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(setting_block(
                        p,
                        lang.pick("界面风格", "Interface style"),
                        lang.pick(
                            "选择风格后立即生效，切换浅色或深色时保留。",
                            "Styles apply immediately and stay selected in light and dark modes.",
                        ),
                        cards,
                    ))
                    .child(
                        switch(
                            p,
                            "interface-motion",
                            lang.pick("切换动效", "Style transitions"),
                            if cx.reduce_motion() {
                                lang.pick(
                                    "系统已启用减少动态效果。",
                                    "Reduced motion is enabled on this system.",
                                )
                            } else {
                                ""
                            },
                            ui.interface_motion,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.config.ui.interface_motion = !this.config.ui.interface_motion;
                                this.interface_transition = None;
                                this.persist_config();
                                cx.notify();
                            },
                        )),
                    ),
            )
    }
}

fn bar(fraction: f32, color: Rgba) -> Div {
    div()
        .w(relative(fraction))
        .h(px(2.5))
        .rounded_full()
        .bg(color)
}

fn preview(p: &OpsPalette) -> Div {
    let sidebar = div()
        .w(relative(0.26))
        .flex()
        .flex_col()
        .gap(px(2.))
        .children((0..4).map(|i| {
            let ink = if i == 1 {
                p.accent
            } else {
                p.fg_muted.opacity(0.55)
            };
            div()
                .flex()
                .items_center()
                .h(px(9.))
                .gap(px(3.))
                .px(px(3.))
                .rounded(px(2.))
                .when(i == 1, |s| s.bg(p.active))
                .child(div().size(px(3.)).rounded_full().bg(ink))
                .child(bar(0.48 + i as f32 * 0.05, ink))
        }));
    let chat = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .justify_between()
        .bg(p.content)
        .rounded(px(3.))
        .p(px(5.))
        .child(
            div().flex().justify_end().child(
                div()
                    .w(relative(0.58))
                    .h(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .bg(p.user_bubble)
                    .child(bar(0.68, p.accent.opacity(0.65))),
            ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(bar(0.57, p.fg.opacity(0.67)))
                .child(bar(0.87, p.fg.opacity(0.3)))
                .child(bar(0.34, p.fg.opacity(0.3))),
        )
        .child(
            div()
                .h(px(17.))
                .rounded(px(5.))
                .bg(p.surface1)
                .border_1()
                .border_color(p.line)
                .flex()
                .items_center()
                .justify_end()
                .pr(px(3.))
                .child(
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .bg(p.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::ArrowDown.tinted(7., p.on_accent).with_transformation(
                                gpui::Transformation::alpha(1.)
                                    .with_rotation(gpui::radians(std::f32::consts::PI)),
                            ),
                        ),
                ),
        );
    div()
        .h(px(80.))
        .flex_none()
        .flex()
        .flex_col()
        .p(px(2.))
        .gap(px(2.))
        .bg(p.app)
        .border_1()
        .border_color(p.line)
        .rounded(px(5.))
        .child(
            div()
                .flex()
                .items_center()
                .pl(px(2.))
                .gap(relative(0.31))
                .child(app_mark(p, 6.))
                .child(bar(0.27, p.fg.opacity(0.12))),
        )
        .child(div().flex().flex_1().gap(px(3.)).child(sidebar).child(chat))
}

fn symbol(style: InterfaceStyle) -> &'static [u8] {
    macro_rules! glyph {
        ($d:literal) => {
            concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.65" stroke-linejoin="round" stroke-linecap="round"><path d=""#,$d,r#""/></svg>"#).as_bytes()
        };
    }
    match style {
        InterfaceStyle::Default=>glyph!("M4 4h16v16H4zM4 10h16M10 10v10"),
        InterfaceStyle::Spring=>glyph!("M4 21Q8 13 15 10M6 18C1 7 14 7 20 3Q21 21 6 18Z"),
        InterfaceStyle::Summer=>glyph!("M2 8q2-3 5 0t5 0t5 0t5 0M2 13q2-3 5 0t5 0t5 0t5 0M2 18q2-3 5 0t5 0t5 0t5 0"),
        InterfaceStyle::Autumn=>glyph!("M12 22v-6M12 16l-4 2 .7-2.8L2 11l3.7-.5L5 6l4 2L12 2l3 6 4-2-.7 4.5L22 11l-6.7 4.2L16 18z"),
        InterfaceStyle::Winter=>glyph!("M12 1V23M9 3l3 3 3-3M9 21l3-3 3 3M2.47 6.5l19.06 11M3 10l4-1.1L6 5m15 9-4 1.1 1 3.9M2.47 17.5l19.06-11M6 19l1-3.9L3 14M18 5l-1 3.9 4 1.1"),
    }
}
