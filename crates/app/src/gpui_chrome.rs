//! Shared window header and the compact Extreme navigation rail.
use crate::{
    gpui_app::{AuxTab, DesktopApp, SettingsTab},
    gpui_commands::CommandAction,
    gpui_workspace::{GUTTER, RAIL_WIDTH},
};
use gpui::{
    div, prelude::*, px, AnyElement, AnyView, App, ClickEvent, Context, FontWeight, Window,
};
use rust_ops_ui::{
    icons::{app_mark, Icon, MotionIcon},
    theme::{Language, OpsPalette, ThemeMode},
    widgets::{badge, icon_button},
};

pub(crate) const TITLE_HEIGHT: f32 = 40.;

fn drag_region() -> gpui::Div {
    div()
        .h_full()
        .window_control_area(gpui::WindowControlArea::Drag)
        .when(cfg!(target_os = "macos"), |bar| {
            bar.on_mouse_down(gpui::MouseButton::Left, |event, w, _| {
                if event.click_count == 2 {
                    w.titlebar_double_click();
                } else if !w.is_fullscreen() {
                    w.start_window_move();
                }
            })
        })
}

// GPUI maps these hit areas to the platform's non-client controls. In particular,
// close takes the same WM_CLOSE path as Alt+F4, including unsaved draft checks.
fn caption_controls(p: &OpsPalette, l: Language, maximized: bool) -> gpui::Div {
    use gpui::WindowControlArea as Area;
    const MIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><path d="M1 6.5h10" stroke="black"/></svg>"#;
    const MAX: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><rect x="1.5" y="1.5" width="9" height="9" rx="1" fill="none" stroke="black"/></svg>"#;
    const RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><path d="M1.5 3.5h7v7h-7zM3.5 3V1.5h7v7H9" fill="none" stroke="black"/></svg>"#;
    const CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><path d="M1 1l10 10M1 11L11 1" stroke="black"/></svg>"#;
    let items = [
        ("window-min", Area::Min, MIN, l.pick("最小化", "Minimize")),
        (
            "window-max",
            Area::Max,
            if maximized { RESTORE } else { MAX },
            if maximized {
                l.pick("还原", "Restore")
            } else {
                l.pick("最大化", "Maximize")
            },
        ),
        ("window-close", Area::Close, CLOSE, l.pick("关闭", "Close")),
    ];
    div()
        .flex()
        .h_full()
        .flex_none()
        .ml(px(8.))
        .children(items.into_iter().map(|(id, area, glyph, label)| {
            div()
                .id(id)
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .group(id)
                .role(gpui::Role::Button)
                .aria_label(label)
                .window_control_area(area)
                .tooltip(hint(p, label))
                .text_color(p.fg)
                .hover(move |style| {
                    if area == Area::Close {
                        style
                            .bg(gpui::rgb(0xc42b1c))
                            .text_color(gpui::rgb(0xffffff))
                    } else {
                        style.bg(p.fg.opacity(0.07))
                    }
                })
                .child(
                    gpui::svg()
                        .data(glyph)
                        .size(px(12.))
                        .text_color(p.fg)
                        .when(area == Area::Close, |svg| {
                            svg.group_hover(id, |s| s.text_color(gpui::rgb(0xffffff)))
                        }),
                )
        }))
}

struct Hint(OpsPalette, String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(self.0.fg)
            .text_color(self.0.content)
            .text_size(self.0.text(12.))
            .rounded_md()
            .px(px(9.))
            .py(px(5.))
            .shadow_sm()
            .child(self.1.clone())
    }
}

pub(crate) fn hint(
    p: &OpsPalette,
    label: &str,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let p = *p;
    let label = label.to_owned();
    move |_, cx| cx.new(|_| Hint(p, label.clone())).into()
}

impl DesktopApp {
    pub(crate) fn render_topbar(
        &self,
        sidebar: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let native_buttons = cfg!(target_os = "macos") && !window.is_fullscreen();
        let caption_buttons = cfg!(target_os = "windows") && !window.is_fullscreen();
        let open = !self.full_page() && self.config.ui.right_panel_visible;
        let active = self.model.active_count();
        let action = |id: &'static str, icon: Icon, label: &str, command: CommandAction| {
            icon_button(&p)
                .id(id)
                .flex_none()
                .h(px(30.))
                .active(move |s| s.bg(p.active))
                .aria_label(label.to_owned())
                .tooltip(hint(&p, label))
                .when(id == "toggle-right" && open, |button| {
                    button.bg(p.fg.opacity(0.09))
                })
                .motion_icon(icon, 15., p.nav_icon(id == "toggle-right" && open))
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    this.execute_command(command.clone(), w, cx)
                }))
        };
        let brand = drag_region()
            .flex()
            .flex_none()
            .items_center()
            .w(px((sidebar + RAIL_WIDTH + GUTTER).max(if native_buttons {
                254.
            } else {
                160.
            })))
            .when(native_buttons, |b| b.pl(px(80.)))
            .child(
                div()
                    .w(px(RAIL_WIDTH))
                    .flex()
                    .justify_center()
                    .child(app_mark(&p, 32.)),
            )
            .child(
                div()
                    .pl(px(1.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.ai)
                    .text_size(p.text(12.))
                    .child("Work"),
            )
            .child(
                div()
                    .ml(px(14.))
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(format!(
                        "v{}  dev",
                        env!("CARGO_PKG_VERSION").split('-').next().unwrap()
                    )),
            );
        div()
            .flex()
            .w_full()
            .flex_none()
            .h(px(TITLE_HEIGHT))
            .items_center()
            .pr(px(if caption_buttons { 0. } else { 12. }))
            .child(brand)
            .when(sidebar == 0. && !self.workspace.expanded, |bar| {
                bar.child(action(
                    "expand-sidebar",
                    Icon::LeftPanel,
                    l.pick("显示对话", "Show chats"),
                    CommandAction::ToggleSidebar,
                ))
                .child(action(
                    "new-chat-mini",
                    Icon::Compose,
                    l.pick("新建任务", "New task"),
                    CommandAction::NewChat,
                ))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(!self.full_page(), |el| {
                        el.child(crate::gpui_chat::bound_server_pill(self, &p, &l, cx))
                    })
                    .when(!self.full_page() && self.chat.active_in_current(), |b| {
                        b.child(badge(&p, l.pick("生成中", "Replying"), p.ai))
                    })
                    .child(drag_region().flex_1().min_w(px(32.))),
            )
            .child(action(
                "open-palette",
                Icon::Search,
                l.pick("搜索命令", "Search commands"),
                CommandAction::OpenPalette,
            ))
            .child(
                action(
                    "open-tasks",
                    Icon::Tasks,
                    l.pick("后台任务", "Background tasks"),
                    CommandAction::ShowAux(AuxTab::Tasks),
                )
                .when(active > 0 && !self.config.ui.hide_task_badge, |b| {
                    b.child(badge(&p, active.to_string(), p.ai))
                }),
            )
            .child(
                icon_button(&p)
                    .id("notice-center")
                    .aria_label(l.pick("通知中心", "Notifications"))
                    .flex_none()
                    .h(px(30.))
                    .tooltip(hint(&p, l.pick("通知中心", "Notifications")))
                    .motion_icon(Icon::Bell, 15., p.icon())
                    .on_click(cx.listener(|app, event: &ClickEvent, _, cx| {
                        app.open_notice_menu(event.position(), cx);
                    }))
                    .relative()
                    .when(self.workspace.notices.unread > 0, |b| {
                        b.child(
                            div()
                                .absolute()
                                .right(px(4.))
                                .top(px(3.))
                                .rounded_full()
                                .size(px(7.))
                                .bg(p.ai),
                        )
                    }),
            )
            .child(action(
                "theme",
                if p.dark { Icon::Sun } else { Icon::Moon },
                l.pick("切换主题", "Switch theme"),
                CommandAction::SetTheme(if p.dark {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                }),
            ))
            .child(action(
                "language",
                Icon::Languages,
                l.pick("English", "中文"),
                CommandAction::SetLanguage(if l == Language::Zh {
                    Language::En
                } else {
                    Language::Zh
                }),
            ))
            .child(action(
                "toggle-right",
                Icon::RightPanel,
                l.pick("切换工作区", "Toggle workspace"),
                CommandAction::ToggleRightPanel,
            ))
            .child(action(
                "top-history",
                Icon::History,
                l.pick("任务历史", "Task history"),
                CommandAction::TaskHistory,
            ))
            .when(caption_buttons, |bar| {
                bar.child(caption_controls(&p, l, window.is_maximized()))
            })
            .into_any_element()
    }

    pub(crate) fn render_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let item = |id: &'static str, icon: Icon, label: &str, selected: bool| {
            div()
                .id(id)
                .size(px(40.))
                .flex_none()
                .rounded(px(10.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .tooltip(hint(&p, label))
                .when(selected, |b| b.bg(p.accent_soft))
                .hover(move |s| s.bg(p.fg.opacity(if selected { 0.105 } else { 0.055 })))
                .active(move |s| s.bg(p.fg.opacity(0.13)))
                .motion_icon(icon, 19., p.nav_icon(selected))
        };
        let mut rail = div()
            .w(px(RAIL_WIDTH))
            .flex_none()
            .h_full()
            .pt(px(GUTTER))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .child(
                item(
                    "rail-home",
                    Icon::Home,
                    l.pick("首页", "Home"),
                    !self.settings_open,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    this.workspace.native.page = None;
                    if this.full_page() {
                        this.leave_page(w, cx);
                        return;
                    }
                    this.workspace.expanded = false;
                    this.config.ui.right_panel_visible = false;
                    this.config.ui.sidebar_visible = true;
                    this.persist_config();
                    this.focus_composer(w, cx);
                    cx.notify();
                })),
            );
        for (id, icon, label, tab) in [
            (
                "rail-memory",
                Icon::Memory,
                l.pick("记忆", "Memory"),
                SettingsTab::Memory,
            ),
            (
                "rail-settings",
                Icon::Settings,
                l.pick("设置", "Settings"),
                SettingsTab::Model,
            ),
            (
                "rail-access",
                Icon::Shield,
                l.pick("权限", "Permissions"),
                SettingsTab::Access,
            ),
            ("rail-mcp", Icon::Plug, "MCP", SettingsTab::Market),
        ] {
            let command = CommandAction::OpenSettings(tab);
            let selected = self.settings_open && self.settings_tab.navigation(l).1.contains(&tab);
            rail = rail.child(item(id, icon, label, selected).on_click(cx.listener(
                move |this, _: &ClickEvent, w, cx| this.execute_command(command.clone(), w, cx),
            )));
        }
        rail.into_any_element()
    }
}

/// Keep the original light shards and dark star field still. Two cached masks
/// avoid a separate layout node per particle and need no frame timer.
pub(crate) fn welcome_art(p: &OpsPalette) -> gpui::Div {
    use std::{fmt::Write as _, sync::OnceLock};
    static LIGHT: OnceLock<[String; 2]> = OnceLock::new();
    static DARK: OnceLock<[String; 2]> = OnceLock::new();
    let cache = if p.dark { &DARK } else { &LIGHT };
    let masks = cache.get_or_init(|| {
        let mut seed = 1729u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 16
        };
        std::array::from_fn(|layer| {
            let mut svg = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="760" viewBox="0 0 1000 760" preserveAspectRatio="none">"#);
            let count = if layer == 0 { 290 } else { 100 };
            for _ in 0..count {
                let x = random() % 1000;
                let y = random() % 760;
                if (170..830).contains(&x) && (65..475).contains(&y) {
                    continue;
                }
                let alpha = 2 + random() % 8;
                if p.dark {
                    let r = 4 + random() % 6;
                    let _ = write!(svg, r#"<circle cx="{x}" cy="{y}" r="0.{r}" opacity="0.{alpha}"/>"#);
                } else if random() % 8 == 0 {
                    let _ = write!(svg, r#"<path d="M{x} {y}h7m-3.5 -3.5v7" stroke="black" opacity="0.{alpha}"/>"#);
                } else {
                    let dx = random() as i32 % 19 - 9;
                    let dy = random() as i32 % 17 - 8;
                    let _ = write!(svg, r#"<path d="M{x} {y}l{dx} {dy} 2 -1Z" opacity="0.{alpha}"/>"#);
                }
            }
            svg.push_str("</svg>");
            svg
        })
    });
    div()
        .absolute()
        .inset_0()
        .children(masks.iter().zip([p.fg_muted, p.ai]).map(|(mask, color)| {
            gpui::svg()
                .data(mask.as_bytes())
                .absolute()
                .inset_0()
                .size_full()
                .text_color(color.opacity(if p.dark { 0.55 } else { 0.18 }))
        }))
}
