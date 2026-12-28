//! Shell composition: top bar, sidebar and status bar.

use crate::gpui_app::AuxTab;
use crate::gpui_commands::CommandAction;

use gpui::prelude::*;
use gpui::{
    div, px, AnyElement, ClickEvent, Context, FontWeight, IntoElement, Render, SharedString, Window,
};
use rust_ops_common::events::ServerConnectionState;
use rust_ops_storage::{ChatSessionRecord, ServerRecord};
use rust_ops_ui::icons::{Icon, MotionIcon};

use rust_ops_ui::widgets::icon_button;

use crate::gpui_app::DesktopApp;

const SIDEBAR_ITEM_GAP: f32 = 2.0;

/// Drag payload for resizable side panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeDrag {
    /// Left sidebar divider.
    Sidebar,
    /// Right auxiliary panel divider.
    RightPanel,
}

impl ResizeDrag {
    pub(crate) fn width_at(self, x: f32, viewport: f32) -> f32 {
        match self {
            Self::Sidebar => x - crate::gpui_workspace::GUTTER,
            Self::RightPanel => viewport - x,
        }
    }

    fn reset_width(self) -> f32 {
        match self {
            Self::Sidebar => crate::config::DEFAULT_SIDEBAR_WIDTH,
            Self::RightPanel => 360.,
        }
    }

    fn nudge(self, key: &str, shift: bool) -> Option<f32> {
        let step = if shift { 64. } else { 16. };
        let delta = match key {
            "left" => -step,
            "right" => step,
            _ => return None,
        };
        Some(if self == Self::Sidebar { delta } else { -delta })
    }
}

/// Invisible drag preview used only to satisfy GPUI's drag API.
pub(crate) struct ResizeGhost;

impl Render for ResizeGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A single opaque canvas reaches the bottom and right edges of the window.
/// The left inset belongs to the sidebar. The divider is inside the inspector.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PaneLayout {
    pub sidebar: f32,
    pub inset: f32,
    pub chat: f32,
    pub inspector: f32,
    pub overlay: bool,
}

impl PaneLayout {
    pub fn new(viewport: f32, ui: &crate::config::UiConfig, expanded: bool) -> Self {
        if expanded && ui.right_panel_visible {
            return Self {
                sidebar: 0.,
                inset: 0.,
                chat: 0.,
                inspector: viewport,
                overlay: false,
            };
        }
        let inset = if ui.sidebar_visible {
            crate::gpui_workspace::GUTTER
        } else {
            0.
        };
        let left_border = if ui.sidebar_visible { 1. } else { 0. };
        let space = viewport - inset - left_border;
        let sidebar = if ui.sidebar_visible {
            ui.sidebar_width
                .clamp(190., 440.)
                .min((space - 380.).max(0.))
        } else {
            0.
        };
        let available = (space - sidebar).max(0.);
        let overlay = ui.right_panel_visible && available < 620.;
        let inspector = if ui.right_panel_visible {
            let room = available - if overlay { 80. } else { 320. };
            ui.right_panel_width
                .round()
                .clamp(300., room.max(300.))
                .min(available)
        } else {
            0.
        };
        let chat = if overlay {
            available
        } else {
            available - inspector
        };
        Self {
            sidebar,
            inset,
            chat,
            inspector,
            overlay,
        }
    }
}

impl DesktopApp {
    pub(crate) fn resize_pane(
        &mut self,
        side: ResizeDrag,
        width: f32,
        viewport: f32,
        cx: &mut Context<Self>,
    ) {
        let ui = &mut self.config.ui;
        // Save the visible width. Dragging past the stop must not leave an
        // invisible overshoot that eats subsequent keyboard adjustments.
        let mut next = ui.clone();
        match side {
            ResizeDrag::Sidebar => next.sidebar_width = width.round(),
            ResizeDrag::RightPanel => next.right_panel_width = width.round(),
        }
        let layout = PaneLayout::new(viewport, &next, false);
        let (slot, value) = match side {
            ResizeDrag::Sidebar => (&mut ui.sidebar_width, layout.sidebar),
            ResizeDrag::RightPanel => (&mut ui.right_panel_width, layout.inspector),
        };
        if *slot != value {
            *slot = value;
            self.persist_config();
            cx.notify();
        }
    }

    pub(crate) fn split_handle(
        &self,
        side: ResizeDrag,
        x: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match side {
            ResizeDrag::Sidebar => "resize-sidebar",
            ResizeDrag::RightPanel => "resize-right-panel",
        };
        let p = self.palette();
        div()
            .id(id)
            .group(id)
            .absolute()
            .top(px(0.))
            .bottom(px(0.))
            .left(px(x - 4.))
            .w(px(9.))
            .cursor_col_resize()
            .tab_index(0)
            .focus(|s| s.bg(p.accent.opacity(0.07)))
            .on_key_down(cx.listener(move |a, e: &gpui::KeyDownEvent, window, cx| {
                let mods = e.keystroke.modifiers;
                if mods.control || mods.alt || mods.platform {
                    return;
                }
                if let Some(delta) = side.nudge(&e.keystroke.key, mods.shift) {
                    cx.stop_propagation();
                    a.resize_pane(side, width + delta, window.viewport_size().width.into(), cx);
                }
            }))
            .on_click(cx.listener(move |a, e: &ClickEvent, window, cx| {
                if e.click_count() == 2 {
                    a.resize_pane(
                        side,
                        side.reset_width(),
                        window.viewport_size().width.into(),
                        cx,
                    );
                }
            }))
            .on_drag(side, |_, _, _, cx| cx.new(|_| ResizeGhost))
            .child(
                div()
                    .h_full()
                    .ml(px(3.))
                    .w(px(3.))
                    .group_hover(id, move |s| s.bg(p.line_strong)),
            )
            .into_any_element()
    }

    pub(crate) fn restore_workspace_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_page(window, cx);
        let ui = &mut self.config.ui;
        ui.sidebar_width = crate::config::DEFAULT_SIDEBAR_WIDTH;
        ui.right_panel_width = crate::config::DEFAULT_RIGHT_PANEL_WIDTH;
        ui.sidebar_visible = true;
        ui.tasks_collapsed = false;
        ui.tools_collapsed = true;
        self.workspace.expanded = false;
        self.show_inspector(AuxTab::Files, cx);
    }

    pub(crate) fn render_sidebar(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        if width == 0. {
            return div().into_any_element();
        }
        let p = self.palette();
        let lang = self.lang();
        let folded = self.config.ui.tasks_collapsed;
        let has_active = self
            .chat
            .sessions
            .iter()
            .any(|s| self.chat.active_for(s.id).is_some());
        let running = has_active && self.workspace.running_only;
        let sessions = self.task_rows(running && !folded, cx);
        div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .pr(px(9.))
            .pb(px(crate::gpui_workspace::GUTTER))
            .child(self.sidebar_navigation(cx))
            .when(has_active && !folded, |d| {
                d.child(div().flex().items_center().gap(px(3.)).mb(px(8.)).children(
                    [false, true].into_iter().map(|filter| {
                        let label = if filter {
                            lang.pick("运行中", "Running")
                        } else {
                            lang.pick("全部", "All")
                        };
                        let count = if filter {
                            self.chat
                                .sessions
                                .iter()
                                .filter(|s| self.chat.active_for(s.id).is_some())
                                .count()
                        } else {
                            self.chat.sessions.len()
                        };
                        icon_button(&p)
                            .id(format!("filter-{filter}"))
                            .text_size(p.text(12.))
                            .when(filter == running, |b| b.bg(p.content))
                            .child(format!("{label}  {count}"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.workspace.running_only = filter;
                                cx.notify()
                            }))
                    }),
                ))
            })
            .child(
                div()
                    .id("session-list")
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.workspace_menu_at(e.position, cx)
                        }),
                    )
                    .flex_1()
                    .min_h(px(60.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(SIDEBAR_ITEM_GAP))
                    .when(!folded && sessions.is_empty(), |el| {
                        el.child(
                            div()
                                .p(px(10.))
                                .text_size(p.text(12.))
                                .text_color(p.fg_subtle)
                                .child(if running {
                                    lang.pick("暂无运行中的任务", "No tasks running")
                                } else {
                                    lang.pick("暂无任务", "No tasks")
                                }),
                        )
                    })
                    .children(sessions),
            )
            .child(div().flex_none().h(px(1.)).mx(px(5.)).bg(p.hairline))
            .child(self.settings_button(cx))
            .into_any_element()
    }
    fn task_rows(&self, running: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let l = self.lang();
        let ui = &self.config.ui;
        let mut rows = Vec::new();
        if ui.tasks_collapsed {
            rows.push(
                icon_button(&p)
                    .id("expand-task-list")
                    .motion_icon(Icon::Next, 13., p.icon())
                    .child(l.pick("展开任务列表", "Show all chats"))
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        a.config.ui.tasks_collapsed = false;
                        a.persist_config();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if let Some(session) = self
                .chat
                .sessions
                .iter()
                .find(|s| Some(s.id) == self.chat.current_session)
            {
                rows.push(render_session_row(&p, &l, self, session, cx));
            }
            return rows;
        }

        let servers: std::collections::HashMap<_, _> =
            self.servers.iter().map(|s| (s.id, s)).collect();
        use crate::gpui_workspace::TaskGroup;
        let databases: std::collections::HashMap<_, _> = ui
            .database_profiles
            .iter()
            .map(|v| v.group_label())
            .collect();
        let mut pinned = Vec::new();
        let mut groups = std::collections::HashMap::<_, Vec<&ChatSessionRecord>>::new();
        for s in &self.chat.sessions {
            if running && self.chat.active_for(s.id).is_none() {
                continue;
            }
            let server = ui
                .targets
                .get(&s.id)
                .and_then(|id| servers.get(id))
                .copied();
            let database = ui
                .database_targets
                .get(&s.id)
                .filter(|id| databases.contains_key(id))
                .copied();
            if ui.pinned.contains(&s.id) {
                pinned.push(s);
            } else {
                let key = server
                    .map(|v| TaskGroup::Server(v.id))
                    .or_else(|| database.map(TaskGroup::Database))
                    .unwrap_or(TaskGroup::Local);
                groups.entry(key).or_default().push(s);
            }
        }
        if !pinned.is_empty() {
            rows.push(
                div()
                    .flex_none()
                    .px(px(9.))
                    .py(px(5.))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg_muted)
                    .child(l.pick("置顶", "Pinned"))
                    .into_any_element(),
            );
            rows.extend(
                pinned
                    .into_iter()
                    .map(|s| render_session_row(&p, &l, self, s, cx)),
            );
        }
        let mut groups = groups.into_iter().collect::<Vec<_>>();
        if !groups.is_empty() {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(26.))
                    .flex_none()
                    .px(px(9.))
                    .mt(px(if rows.is_empty() { 1. } else { 13. }))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg_muted)
                    .child(l.pick("任务", "Tasks"))
                    .child(
                        icon_button(&p)
                            .id("task-history")
                            .tooltip(crate::gpui_chrome::hint(
                                &p,
                                l.pick("任务历史", "Task history"),
                            ))
                            .motion_icon(Icon::History, 14., p.icon())
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                a.execute_command(CommandAction::TaskHistory, w, cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
        let group_label = |key: TaskGroup| match key {
            TaskGroup::Server(id) => servers[&id].name.as_str(),
            TaskGroup::Database(id) => databases[&id].as_str(),
            TaskGroup::Local => l.pick("未关联服务器", "No server"),
        };
        groups.sort_by_cached_key(|(key, entries)| {
            (
                match key {
                    TaskGroup::Server(_) => 0,
                    TaskGroup::Database(_) => 1,
                    TaskGroup::Local => 2,
                },
                group_label(*key).to_lowercase(),
                std::cmp::Reverse(entries[0].updated_at),
                *key,
            )
        });
        for (key, entries) in groups {
            let label = group_label(key);
            let can_fold = !running;
            let folded = can_fold && self.workspace.folded_groups.contains(&key);
            let header = icon_button(&p)
                .id(format!("task-group-{key:?}"))
                .px(px(12.))
                .gap(px(10.))
                .text_size(p.text(14.))
                .text_color(p.fg)
                .active(move |s| s.bg(p.active))
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .relative()
                        .size(px(16.))
                        .flex_none()
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .group_hover("server-header", |s| s.invisible())
                                .child(match key {
                                    TaskGroup::Database(id) => ui
                                        .database_profiles
                                        .iter()
                                        .find(|v| v.group_label().0 == id)
                                        .map(|v| v.badge(&p))
                                        .unwrap_or_else(|| {
                                            Icon::Disk.tinted(15., p.fg_muted).into_any_element()
                                        }),
                                    _ => if folded {
                                        Icon::Folder
                                    } else {
                                        Icon::FolderOpen
                                    }
                                    .symbol(16., p.fg_muted)
                                    .into_any_element(),
                                }),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .invisible()
                                .group_hover("server-header", |s| s.visible())
                                .child(
                                    if folded { Icon::Next } else { Icon::Down }
                                        .tinted(14., p.fg_subtle),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .child(label.to_owned()),
                )
                .when(can_fold, |b| {
                    b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !this.workspace.folded_groups.remove(&key) {
                            this.workspace.folded_groups.insert(key);
                        }
                        cx.notify();
                    }))
                });
            let group = div()
                .flex()
                .items_center()
                .flex_none()
                .mt(px(3.))
                .h(px(32.))
                .group("server-header")
                .child(header)
                .child(
                    icon_button(&p)
                        .id(format!("group-new-{key:?}"))
                        .invisible()
                        .group_hover("server-header", |s| s.visible())
                        .tooltip(crate::gpui_chrome::hint(
                            &p,
                            l.pick("在此新建对话", "New chat here"),
                        ))
                        .motion_icon(Icon::Plus, 14., p.icon())
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.create_group_task(key, w, cx);
                        })),
                );
            rows.push(group.into_any_element());
            if !folded {
                rows.extend(
                    entries
                        .into_iter()
                        .map(|s| render_session_row(&p, &l, self, s, cx)),
                );
            }
        }
        rows
    }

    pub(crate) fn settings_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        div()
            .id("settings-bottom")
            .flex_none()
            .w_full()
            .h(px(38.))
            .text_size(p.text(14.))
            .mt(px(6.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .px(px(13.))
            .gap(px(12.))
            .text_color(p.fg)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .active(move |s| s.bg(p.active))
            .motion_icon(Icon::Settings, 16., p.icon())
            .child(l.pick("设置", "Settings"))
            .when(self.workspace.native.updates.available(), |row| {
                row.child(div().size(px(7.)).rounded_full().bg(p.danger))
            })
            .child(div().flex_1())
            .tooltip(crate::gpui_chrome::hint(
                &p,
                l.pick("设置  Ctrl+,", "Settings  Ctrl+,"),
            ))
            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                a.open_settings(
                    if a.workspace.native.updates.available() {
                        crate::gpui_app::SettingsTab::Release
                    } else {
                        a.settings_tab
                    },
                    cx,
                )
            }))
            .into_any_element()
    }
}

fn render_session_row(
    p: &rust_ops_ui::theme::OpsPalette,
    lang: &rust_ops_ui::theme::Language,
    app: &DesktopApp,
    session: &ChatSessionRecord,
    cx: &mut Context<DesktopApp>,
) -> AnyElement {
    let hover = p.hover;
    let selected =
        app.workspace.native.page.is_none() && app.chat.current_session == Some(session.id);
    let title = crate::display::session_title(*lang, &session.title);
    let session_id = session.id;
    let menu_open = app.workspace.menu.as_ref().and_then(|m| m.session) == Some(session_id);
    div()
        .id(SharedString::from(format!("session-{}", session.id)))
        .w_full()
        .flex_none()
        .relative()
        .pl(px(13.))
        .pr(px(4.))
        .min_h(px(34.))
        .py(px(4.))
        .rounded(px(5.))
        .when(selected, |row| {
            row.bg(p.active)
                .child(rust_ops_ui::widgets::selection_bar(p))
        })
        .flex()
        .flex_row()
        .items_center()
        .group("chat-row")
        .when(menu_open && !selected, |row| row.bg(p.hover))
        .when(app.workspace.menu.is_none(), |row| {
            row.tooltip(crate::gpui_chrome::hint(p, &session.title))
        })
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.session_menu(session_id, event.position, cx);
            }),
        )
        .active(move |s| s.bg(p.active))
        .gap(px(4.))
        .child(
            div()
                .w(px(21.))
                .flex_none()
                .when(app.config.ui.pinned.contains(&session_id), |d| {
                    d.child(Icon::Pin.symbol(14., p.fg_muted))
                }),
        )
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if selected {
                p.fg.opacity(0.095)
            } else {
                p.hover
            })
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(p.text(14.))
                .text_color(p.fg)
                .flex()
                .flex_col()
                .child(div().truncate().child(title)),
        )
        .when(app.workspace.logs.following(session_id), |row| {
            row.child(
                div()
                    .id(format!("session-live-{session_id}"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .text_size(p.text(11.))
                    .text_color(p.success)
                    .px(px(4.))
                    .py(px(3.))
                    .rounded_sm()
                    .hover(move |s| s.bg(hover))
                    .child(Icon::Pulse.tinted(14., p.success))
                    .child(lang.pick("日志", "Live"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.aux_tab = AuxTab::Logs;
                        this.select_session(session_id, window, cx);
                        this.show_inspector(AuxTab::Logs, cx);
                    })),
            )
        })
        .when(
            app.config
                .ui
                .targets
                .get(&session_id)
                .is_some_and(|id| app.workspace.native.health.is_reconnecting(*id)),
            |row| {
                row.child(
                    div()
                        .text_color(p.ai)
                        .text_size(p.text(11.))
                        .child(lang.pick("重连中", "Reconnecting")),
                )
            },
        )
        .when(app.chat.active_for(session_id).is_some(), |row| {
            if app.workspace.native.approvals.waiting(session_id) {
                row.child(
                    div()
                        .text_color(p.warning)
                        .text_size(p.text(11.))
                        .child(lang.pick("待确认", "Review")),
                )
            } else {
                row.child(div().size(px(6.)).rounded_full().bg(p.ai))
            }
        })
        .child(
            div()
                .id(SharedString::from(format!("actions-{}", session.id)))
                .px(px(4.))
                .rounded_sm()
                .text_size(p.text(12.))
                .text_color(p.fg_subtle)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover).text_color(p.fg))
                .size(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .aria_label(lang.pick("对话操作", "Chat actions"))
                .when(!menu_open, |el| {
                    el.invisible().group_hover("chat-row", |el| el.visible())
                })
                .motion_icon(Icon::More, 14., p.icon())
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    this.session_menu(session_id, _window.mouse_position(), cx);
                })),
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if event.click_count() == 2 {
                this.open_picker(crate::gpui_picker::Picker::Rename(session_id), window, cx);
                return;
            }
            this.select_session(session_id, window, cx);
        }))
        .into_any_element()
}

fn server_state_color(
    app: &DesktopApp,
    id: rust_ops_common::ids::ServerId,
    p: &rust_ops_ui::theme::OpsPalette,
) -> gpui::Rgba {
    match app.server_states.get(&id) {
        Some(ServerConnectionState::Connected { .. }) => p.success,
        Some(ServerConnectionState::Connecting) => p.ai,
        Some(ServerConnectionState::HostKeyUnknown { .. })
        | Some(ServerConnectionState::HostKeyChanged { .. })
        | Some(ServerConnectionState::Failed { .. }) => p.warning,
        _ => p.fg_subtle,
    }
}

pub(crate) fn render_server_row(
    p: &rust_ops_ui::theme::OpsPalette,
    app: &DesktopApp,
    server: &ServerRecord,
    focused: bool,
    cx: &mut Context<DesktopApp>,
) -> AnyElement {
    let selected = app.selected_server == Some(server.id);
    let server_id = server.id;
    div()
        .id(SharedString::from(format!("server-{}", server.id)))
        .border_1()
        .border_color(if focused { p.accent } else { p.fg.opacity(0.) })
        .w_full()
        .flex_none()
        .px(px(10.))
        .py(px(9.))
        .rounded(px(9.))
        .when(selected, |b| b.bg(p.accent_soft))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(p.fg.opacity(if selected { 0.105 } else { 0.055 })))
        .child(
            div()
                .size(px(30.))
                .flex_none()
                .rounded(px(8.))
                .bg(p.surface1)
                .flex()
                .items_center()
                .justify_center()
                .relative()
                .child(Icon::Server.tinted(16., p.fg_muted))
                .child(
                    div()
                        .absolute()
                        .bottom(px(-1.))
                        .right(px(-1.))
                        .size(px(9.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.surface1)
                        .bg(server_state_color(app, server.id, p)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(p.text(13.))
                                .text_color(p.fg)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(server.name.clone()),
                        )
                        .when(server.favorite, |this| {
                            this.child(
                                div()
                                    .text_size(p.text(11.5))
                                    .text_color(p.warning)
                                    .child(Icon::Star.tinted(12., p.warning)),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(p.text(11.5))
                        .text_color(p.fg_subtle)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!(
                            "{}@{}:{}  {}",
                            server.username, server.host, server.port, server.group_name
                        )),
                ),
        )
        .when(selected, |row| {
            row.child(Icon::Next.tinted(14., p.fg_subtle))
        })
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.choose_result(crate::gpui_picker::Choice::Server(server_id), _window, cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod layout_tests {
    use super::{PaneLayout, ResizeDrag};

    #[test]
    fn divider_motion_tracks_the_visual_edge_in_both_directions() {
        let left = ResizeDrag::Sidebar;
        let right = ResizeDrag::RightPanel;
        assert_eq!(left.width_at(248., 1440.), 240.);
        assert_eq!(right.width_at(986., 1440.), 454.);
        assert_eq!(left.nudge("left", false), Some(-16.));
        assert_eq!(right.nudge("left", true), Some(64.));
        assert_eq!(right.nudge("right", false), Some(-16.));
        assert_eq!(right.nudge("tab", false), None);
        assert_eq!(right.reset_width(), 360.);
    }
    use crate::config::{UiConfig, MIN_WIDTH};

    #[test]
    fn reference_workspace_preserves_the_chat_column() {
        let ui = UiConfig {
            right_panel_visible: true,
            ..Default::default()
        };
        let p = PaneLayout::new(1440., &ui, false);
        assert_eq!((p.sidebar, p.chat, p.inspector), (240., 737., 454.));
        assert_eq!(p.inset + p.sidebar + 1. + p.chat + p.inspector, 1440.);
    }

    #[test]
    fn chat_stays_visible_even_with_two_large_saved_panels() {
        for width in [MIN_WIDTH, 1024., 1280., 1920.] {
            for sidebar_visible in [true, false] {
                for right_panel_visible in [true, false] {
                    let ui = UiConfig {
                        sidebar_visible,
                        right_panel_visible,
                        sidebar_width: 440.,
                        right_panel_width: 560.,
                        ..Default::default()
                    };
                    let p = PaneLayout::new(width, &ui, false);
                    assert_eq!(p.sidebar > 0., sidebar_visible);
                    assert_eq!(p.inspector > 0., right_panel_visible);
                    let left = if sidebar_visible {
                        p.inset + p.sidebar + 1.
                    } else {
                        0.
                    };
                    let split = if p.overlay { 0. } else { p.inspector };
                    assert_eq!(left + p.chat + split, width);
                    assert!(p.chat >= 320.);
                    if p.overlay {
                        assert!(p.chat - p.inspector >= 80.)
                    }
                    if right_panel_visible {
                        let full = PaneLayout::new(width, &ui, true);
                        assert_eq!(
                            (full.inset, full.sidebar, full.chat, full.inspector),
                            (0., 0., 0., width)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn overlay_preserves_preference_and_reading_edges() {
        use crate::gpui_workspace::Reading;
        let ui = UiConfig {
            right_panel_visible: true,
            sidebar_visible: false,
            right_panel_width: 650.,
            ..Default::default()
        };
        for (available, right) in [
            (1000., 650.),
            (620., 300.),
            (619., 539.),
            (390., 310.),
            (1000., 650.),
        ] {
            assert_eq!(PaneLayout::new(available, &ui, false).inspector, right);
        }
        assert_eq!(Reading::new(1179.).outer(), 832.);
        assert_eq!(Reading::new(1180.).outer(), 864.);
        assert_eq!(Reading::new(1440.).outer(), 928.);
        assert_eq!(Reading::new(1920.).outer(), 1024.);
    }
}
