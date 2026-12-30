//! Shared Work header.
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    gpui_commands::CommandAction,
    gpui_workspace::GUTTER,
};
use gpui::{div, prelude::*, px, AnyElement, AnyView, App, ClickEvent, Context, Window};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::{Language, OpsPalette},
    widgets::{badge, icon_button},
};

mod brand_motion;

pub(crate) const TITLE_HEIGHT: f32 = 42.;

pub(crate) fn topbar_search_edges(sidebar: f32, window: &Window) -> (f32, f32) {
    let native_buttons = cfg!(target_os = "macos") && !window.is_fullscreen();
    let caption_buttons = cfg!(target_os = "windows") && !window.is_fullscreen();
    let brand_width =
        (sidebar + GUTTER)
            .clamp(216., 272.)
            .max(if native_buttons { 306. } else { 0. });
    let right_edge = if caption_buttons { 146. } else { 12. };
    (brand_width, right_edge)
}

pub(crate) fn drag_region() -> gpui::Div {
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
    window_caption_controls(p, l, maximized, cfg!(windows))
}

pub(crate) fn window_caption_controls(
    p: &OpsPalette,
    l: Language,
    maximized: bool,
    hide_to_tray: bool,
) -> gpui::Div {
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
            if hide_to_tray {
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
    pub(crate) fn chat_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let n = self.model.active_count();
        let label = l.pick("任务工具", "Task tools");
        let open = self.config.ui.right_panel_visible;
        let panel_label = if open {
            l.pick("收起右侧面板", "Hide side panel")
        } else {
            l.pick("展开右侧面板", "Show side panel")
        };
        let tasks = icon_button(&p)
            .id("open-tasks")
            .flex_none()
            .h(px(28.))
            .min_w(px(28.))
            .px(px(6.))
            .justify_center()
            .rounded(px(6.))
            .aria_label(label)
            .tooltip(hint(&p, label))
            .motion_icon(Icon::Workflow, 16., p.icon())
            .when(n > 0 && !self.config.ui.hide_task_badge, |b| {
                b.child(badge(&p, n.to_string(), p.ai))
            })
            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                a.execute_command(CommandAction::ShowAux(AuxTab::Tasks), w, cx)
            }));
        let unread = self.workspace.notices.unread;
        let notice_label = if unread > 0 {
            format!("{} · {unread}", l.pick("通知中心", "Notifications"))
        } else {
            l.pick("通知中心", "Notifications").to_owned()
        };
        let motion = self.motion_enabled(cx);
        let notices = icon_button(&p)
            .id("notice-center")
            .relative()
            .flex_none()
            .size(px(28.))
            .px(px(0.))
            .justify_center()
            .rounded(px(6.))
            .aria_label(notice_label.clone())
            .tooltip(hint(&p, &notice_label))
            .child(rust_ops_ui::motion::bell_icon_with_badge(
                "notice-bell",
                unread,
                16.,
                if unread > 0 { p.accent } else { p.fg_muted },
                p.danger,
                motion,
            ))
            .on_click(cx.listener(|a, e: &ClickEvent, _, cx| {
                a.open_notice_menu(e.position(), cx);
            }));
        let toggle = icon_button(&p)
            .id("toggle-right")
            .flex_none()
            .size(px(28.))
            .px(px(0.))
            .justify_center()
            .rounded(px(6.))
            .aria_label(panel_label)
            .tooltip(hint(&p, panel_label))
            .when(open, |b| b.bg(p.active))
            .motion_icon(Icon::RightPanel, 16., p.nav_icon(open))
            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                a.execute_command(CommandAction::ToggleRightPanel, w, cx)
            }));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(tasks)
            .child(notices)
            .child(toggle)
            .into_any_element()
    }
    pub(crate) fn render_topbar(
        &self,
        sidebar: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let native_buttons = cfg!(target_os = "macos") && !window.is_fullscreen();
        let caption_buttons = cfg!(target_os = "windows") && !window.is_fullscreen();
        let back = self.history_arrow(false, cx);
        let forward = self.history_arrow(true, cx);
        let menu = brand_motion::menu(
            &p,
            sidebar == 0. && self.config.ui.interface_motion,
            window,
            cx,
        );
        let workspace_menu = self.dropdown_button(
            crate::gpui_menu::Dropdown::Workspace,
            menu.aria_label(format!(
                "Airlock · {} · {}",
                crate::display::workspace_name(l, &self.chat.workspace_name),
                l.pick("工作区工具", "Workspace tools")
            ))
            .mr(px(6.)),
            cx,
        );
        let action = |id: &'static str, icon: Icon, label: &str, command: CommandAction| {
            icon_button(&p)
                .id(id)
                .flex_none()
                .size(px(28.))
                .justify_center()
                .rounded(px(6.))
                .active(move |s| s.bg(p.active))
                .aria_label(label.to_owned())
                .tooltip(hint(&p, label))
                .motion_icon(icon, 16., p.icon())
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    this.execute_command(command.clone(), w, cx)
                }))
        };
        let (brand_width, right_edge) = topbar_search_edges(sidebar, window);
        let brand = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .w(px(brand_width))
            .pl(px(if native_buttons { 80. } else { 10. }))
            .child(workspace_menu)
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
            .gap(px(2.))
            .pr(px(if caption_buttons { 0. } else { 12. }))
            .relative()
            .child(brand)
            .child(drag_region().flex_1().min_w(px(12.)))
            .child(self.title_search(brand_width, right_edge, window, cx))
            .when(caption_buttons, |bar| {
                bar.child(caption_controls(&p, l, window.is_maximized()))
            })
            .into_any_element()
    }
}
