//! Shared Work header.
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    gpui_commands::CommandAction,
    gpui_workspace::GUTTER,
};
use gpui::{div, prelude::*, px, AnyElement, AnyView, App, ClickEvent, Context, Window};
use rust_ops_ui::{
    icons::{app_mark, Icon, MotionIcon},
    theme::{Language, OpsPalette},
    widgets::{badge, icon_button},
};

pub(crate) const TITLE_HEIGHT: f32 = 48.;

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
// close takes the same WM_CLOSE path as Alt+F4 and hides to the Windows tray.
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
        (
            "window-close",
            Area::Close,
            CLOSE,
            if cfg!(windows) {
                l.pick("隐藏到系统托盘", "Hide to tray")
            } else {
                l.pick("关闭", "Close")
            },
        ),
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

// A native child WebView paints above GPUI, including deferred tooltips.
// Move only intersecting hints after layout, when their actual size is known.
type Rect = gpui::Bounds<gpui::Pixels>;
fn hint_offset(hint: Rect, web: Rect) -> gpui::Point<gpui::Pixels> {
    if !hint.intersects(&web) {
        return gpui::point(px(0.), px(0.));
    }
    let dx = web.origin.x - hint.right() - px(8.);
    if hint.origin.x + dx >= px(0.) {
        gpui::point(dx, px(0.))
    } else {
        gpui::point(
            px(0.),
            (web.origin.y - hint.bottom() - px(8.)).max(-hint.origin.y),
        )
    }
}
struct HintBody(AnyElement);
impl gpui::Element for HintBody {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.0.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Rect,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let web = w
            .root::<DesktopApp>()
            .flatten()
            .and_then(|root| root.read(cx).workspace.native.browser.visible_bounds());
        let offset = web.map(|web| hint_offset(bounds, web)).unwrap_or_default();
        w.with_element_offset(offset, |w| {
            self.0.prepaint(w, cx);
        });
    }
    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Rect,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(w, cx)
    }
}

#[test]
fn gpui_hint_avoids_native_browser() {
    let rect = |x, y, w, h| Rect::new(gpui::point(px(x), px(y)), gpui::size(px(w), px(h)));
    let hint = rect(205., 715., 330., 31.);
    assert_eq!(hint_offset(hint, rect(325., 75., 425., 680.)).y, px(-679.));
    assert_eq!(hint_offset(hint, rect(430., 75., 425., 680.)).x, px(-113.));
    assert_eq!(hint_offset(hint, rect(535., 75., 425., 680.)).x, px(0.));
}

struct Hint(OpsPalette, String);

impl Render for Hint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Delayed hints are painted above the root, even after a popup opens.
        if window
            .root::<DesktopApp>()
            .flatten()
            .is_some_and(|root| root.read(cx).workspace.menu.is_some())
        {
            return HintBody(div().into_any_element());
        }
        HintBody(
            div()
                .max_w(px(
                    (f32::from(window.viewport_size().width) * 0.4).clamp(210., 356.)
                ))
                .whitespace_normal()
                .line_height(self.0.text(19.))
                .bg(self.0.fg)
                .text_color(self.0.content)
                .text_size(self.0.text(12.))
                .rounded_md()
                .px(px(9.))
                .py(px(5.))
                .shadow_sm()
                .child(self.1.clone())
                .into_any_element(),
        )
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
    pub(crate) fn task_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let n = self.model.active_count();
        let label = l.pick("任务工具", "Task tools");
        icon_button(&p)
            .id("open-tasks")
            .flex_none()
            .h(px(28.))
            .aria_label(label)
            .tooltip(hint(&p, label))
            .motion_icon(Icon::Workflow, 16., p.icon())
            .when(n > 0 && !self.config.ui.hide_task_badge, |b| {
                b.child(badge(&p, n.to_string(), p.ai))
            })
            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                a.execute_command(CommandAction::ShowAux(AuxTab::Tasks), w, cx)
            }))
            .into_any_element()
    }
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
        let in_chat = self.workspace.picker != Some(crate::gpui_picker::Picker::NewTask)
            && self.workspace.native.page.is_none();
        let open = in_chat && self.config.ui.right_panel_visible;

        let back = self.history_arrow(false, cx);
        let forward = self.history_arrow(true, cx);
        let action = |id: &'static str, icon: Icon, label: &str, command: CommandAction| {
            icon_button(&p)
                .id(id)
                .flex_none()
                .h(px(32.))
                .active(move |s| s.bg(p.active))
                .aria_label(label.to_owned())
                .tooltip(hint(&p, label))
                .when(id == "toggle-right" && open, |button| button.bg(p.active))
                .motion_icon(icon, 16., p.nav_icon(id == "toggle-right" && open))
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    this.execute_command(command.clone(), w, cx)
                }))
        };
        let quick = |id: &'static str, icon: Icon, label: &'static str, language: bool| {
            icon_button(&p)
                .id(id)
                .flex_none()
                .size(px(32.))
                .justify_center()
                .aria_label(label)
                .tooltip(hint(&p, label))
                .motion_icon(icon, 16., p.icon())
                .on_click(cx.listener(move |a, e: &ClickEvent, _, cx| {
                    a.appearance_menu(language, e.position(), cx)
                }))
        };
        let theme_icon = match self.config.ui.theme {
            rust_ops_ui::theme::ThemeMode::System => Icon::Display,
            rust_ops_ui::theme::ThemeMode::Light => Icon::Sun,
            rust_ops_ui::theme::ThemeMode::Dark => Icon::Moon,
        };
        let brand = div()
            .flex()
            .flex_none()
            .items_center()
            .w(px((sidebar + GUTTER)
                .clamp(232., 280.)
                .max(if native_buttons { 306. } else { 0. })))
            .pl(px(if native_buttons { 80. } else { 10. }))
            .child(
                icon_button(&p)
                    .id("app-menu")
                    .px(px(1.))
                    .mr(px(6.))
                    .tooltip(hint(
                        &p,
                        &format!(
                            "{} · {}",
                            crate::display::workspace_name(l, &self.chat.workspace_name),
                            l.pick("工作区工具", "Workspace tools")
                        ),
                    ))
                    .child(app_mark(&p, 24.))
                    .child(
                        div()
                            .text_color(p.fg)
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("BLS-OPS"),
                    )
                    .child(Icon::Down.symbol(10., p.fg_muted))
                    .on_click(cx.listener(|a, e: &ClickEvent, _, cx| {
                        a.workspace_menu_at(e.position(), cx)
                    })),
            )
            .child(action(
                "sidebar-switch",
                Icon::LeftPanel,
                l.pick("切换会话列表", "Toggle chats"),
                CommandAction::ToggleSidebar,
            ))
            .when(sidebar == 0., |bar| {
                bar.child(action(
                    "header-settings",
                    Icon::Settings,
                    l.pick("设置", "Settings"),
                    CommandAction::OpenSettings(self.settings_tab),
                ))
            })
            .child(back)
            .child(forward)
            .child(drag_region().flex_1());
        div()
            .flex()
            .w_full()
            .flex_none()
            .h(px(TITLE_HEIGHT))
            .items_center()
            .pr(px(if caption_buttons { 0. } else { 12. }))
            .relative()
            .child(brand)
            .child(drag_region().flex_1().min_w(px(12.)))
            .child(quick(
                "theme-menu",
                theme_icon,
                l.pick("主题", "Theme"),
                false,
            ))
            .child(quick(
                "language-menu",
                Icon::Languages,
                l.pick("语言", "Language"),
                true,
            ))
            .map(|bar| {
                #[cfg(windows)]
                {
                    let pinned = self.window_pinned;
                    let label = if pinned {
                        l.pick("取消窗口置顶", "Unpin window")
                    } else {
                        l.pick("窗口置顶", "Always on top")
                    };
                    bar.child(
                        icon_button(&p)
                            .id("pin-window")
                            .flex_none()
                            .size(px(32.))
                            .justify_center()
                            .aria_label(label)
                            .tooltip(hint(&p, label))
                            .when(pinned, |b| b.bg(p.active))
                            .motion_icon(Icon::Pin, 16., p.nav_icon(pinned))
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                if let Some(pinned) = crate::platform::toggle_window_pin(w) {
                                    a.window_pinned = pinned;
                                } else {
                                    a.notify_error(l.pick(
                                        "无法调整窗口置顶状态",
                                        "Could not change window pinning",
                                    ));
                                }
                                cx.notify()
                            })),
                    )
                }
                #[cfg(not(windows))]
                {
                    bar
                }
            })
            .child(
                icon_button(&p)
                    .id("notice-center")
                    .aria_label(l.pick("通知中心", "Notifications"))
                    .flex_none()
                    .h(px(32.))
                    .tooltip(hint(&p, l.pick("通知中心", "Notifications")))
                    .motion_icon(Icon::Bell, 16., p.icon())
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
            .child(self.title_search(window, cx))
            .when(caption_buttons, |bar| {
                bar.child(caption_controls(&p, l, window.is_maximized()))
            })
            .into_any_element()
    }
}
