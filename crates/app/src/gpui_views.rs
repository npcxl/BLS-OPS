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
use crate::gpui_server_view::connection_status;
mod session_row;
pub(crate) mod surfaces;
use session_row::render_session_row;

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
            Self::RightPanel => crate::config::DEFAULT_RIGHT_PANEL_WIDTH,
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

mod layout;
pub(crate) use layout::PaneLayout;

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
        let sessions = self.task_rows(cx);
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
            .child(
                div()
                    .id("session-list-wrap")
                    .relative()
                    .flex_1()
                    .min_h(px(60.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        if this.workspace.sidebar_hovered != *over {
                            this.workspace.sidebar_hovered = *over;
                            cx.notify();
                        }
                    }))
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
                            .min_h(px(0.))
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.workspace.sidebar_scroll)
                            .flex()
                            .flex_col()
                            .gap(px(SIDEBAR_ITEM_GAP))
                            .when(!folded && sessions.is_empty(), |el| {
                                el.child(
                                    div()
                                        .p(px(10.))
                                        .text_size(p.text(12.))
                                        .text_color(p.fg_subtle)
                                        .child(lang.pick("暂无对话", "No conversations")),
                                )
                            })
                            .children(sessions),
                    )
                    .child(surfaces::hover_scrollbar(
                        "session-list-scrollbar",
                        &self.workspace.sidebar_scroll,
                        self.workspace.sidebar_hovered,
                        &p,
                        self.motion_enabled(cx),
                    )),
            )
            .child(div().flex_none().h(px(1.)).mx(px(5.)).bg(p.hairline))
            .child(self.settings_button(cx))
            .into_any_element()
    }
    fn task_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let l = self.lang();
        let ui = &self.config.ui;
        let mut rows = Vec::new();
        if ui.tasks_collapsed {
            rows.push(
                icon_button(&p)
                    .id("expand-task-list")
                    .motion_icon(Icon::Next, 14., p.icon())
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
        let mut clusters = std::collections::HashMap::new();
        let mut pinned = Vec::new();
        let mut groups = std::collections::HashMap::<_, Vec<&ChatSessionRecord>>::new();
        for s in &self.chat.sessions {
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
            if let Some(group) = ui.clusters.get(&s.id) {
                clusters
                    .entry(group.folder)
                    .or_insert_with(|| self.cluster_label(group));
                groups
                    .entry(TaskGroup::Cluster(group.folder))
                    .or_default()
                    .push(s);
            } else if ui.pinned.contains(&s.id) {
                pinned.push(s);
            } else {
                let key = server
                    .map(|v| TaskGroup::Server(v.id))
                    .or_else(|| database.map(TaskGroup::Database))
                    .unwrap_or(TaskGroup::Local);
                groups.entry(key).or_default().push(s);
            }
        }
        if clusters.is_empty() {
            rows.push(
                icon_button(&p)
                    .id("cluster-empty")
                    .mb(px(9.))
                    .flex_none()
                    .w_full()
                    .h(px(32.))
                    .px(px(10.))
                    .gap(px(9.))
                    .text_size(p.text(13.))
                    .text_color(p.fg_muted)
                    .motion_icon(Icon::Cluster, 14., p.icon())
                    .child(l.pick("新增集群", "New cluster"))
                    .on_click(
                        cx.listener(|app, _: &ClickEvent, w, cx| app.open_cluster(false, w, cx)),
                    )
                    .into_any_element(),
            );
        }
        if !pinned.is_empty() {
            rows.push(
                div()
                    .flex_none()
                    .px(px(10.))
                    .pt(px(4.))
                    .pb(px(3.))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg_subtle)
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
        let mut conversations_heading = None;
        if groups
            .iter()
            .any(|(k, _)| !matches!(k, TaskGroup::Cluster(_)))
        {
            conversations_heading = Some(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(24.))
                    .flex_none()
                    .px(px(10.))
                    .mt(px(if rows.is_empty() { 2. } else { 10. }))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg_subtle)
                    .child(l.pick("对话", "Conversations"))
                    .child(
                        icon_button(&p)
                            .id("task-history")
                            .size(px(22.))
                            .px(px(0.))
                            .justify_center()
                            .rounded(px(6.))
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
        if !clusters.is_empty() {
            rows.push(
                div()
                    .id("cluster-heading")
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(24.))
                    .flex_none()
                    .px(px(10.))
                    .mt(px(if rows.is_empty() { 2. } else { 10. }))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg_subtle)
                    .child(l.pick("集群", "Clusters"))
                    .child(
                        icon_button(&p)
                            .id("cluster-new")
                            .size(px(22.))
                            .px(px(0.))
                            .justify_center()
                            .rounded(px(6.))
                            .tooltip(crate::gpui_chrome::hint(
                                &p,
                                l.pick("新增集群", "New cluster"),
                            ))
                            .motion_icon(Icon::Plus, 14., p.icon())
                            .on_click(cx.listener(|app, _: &ClickEvent, w, cx| {
                                app.open_cluster(false, w, cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
        let group_label = |key: TaskGroup| match key {
            TaskGroup::Server(id) => servers[&id].name.as_str(),
            TaskGroup::Database(id) => databases[&id].as_str(),
            TaskGroup::Cluster(id) => clusters[&id].as_str(),
            TaskGroup::Local => l.pick("未关联服务器", "No server"),
        };
        groups.sort_by_cached_key(|(key, entries)| {
            (
                match key {
                    TaskGroup::Cluster(_) => 0,
                    TaskGroup::Server(_) => 1,
                    TaskGroup::Database(_) => 2,
                    TaskGroup::Local => 3,
                },
                group_label(*key).to_lowercase(),
                std::cmp::Reverse(entries[0].updated_at),
                *key,
            )
        });
        let motion = self.motion_enabled(cx);
        for (key, mut entries) in groups {
            if matches!(key, TaskGroup::Cluster(_)) {
                entries.sort_by_key(|s| !ui.pinned.contains(&s.id));
            } else if let Some(header) = conversations_heading.take() {
                rows.push(header);
            }
            let label = group_label(key);
            let folded = self.workspace.folded_groups.contains(&key);
            let lead: AnyElement = match key {
                TaskGroup::Server(id) => {
                    let state = self.server_states.get(&id);
                    let (status, color) = connection_status(state, l, &p);
                    let connecting = matches!(state, Some(ServerConnectionState::Connecting));
                    let ink = match state {
                        None | Some(ServerConnectionState::Disconnected) => p.fg_muted,
                        _ => color,
                    };
                    div()
                        .id(format!("server-folder-{id}"))
                        .flex_none()
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if connecting {
                            rust_ops_ui::motion::pulse_dot(
                                format!("srv-conn-{id}"),
                                6.,
                                color,
                                motion,
                            )
                        } else {
                            crate::gpui_server_view::connection_icon(state).tinted(14., ink)
                        })
                        .tooltip(crate::gpui_chrome::hint(&p, status))
                        .into_any_element()
                }
                TaskGroup::Database(id) => ui
                    .database_profiles
                    .iter()
                    .find(|v| v.group_label().0 == id)
                    .map(|v| v.badge(&p))
                    .unwrap_or_else(|| Icon::Database.tinted(14., p.fg_subtle).into_any_element()),
                TaskGroup::Cluster(_) => Icon::Cluster.tinted(14., p.fg_muted).into_any_element(),
                TaskGroup::Local => Icon::Chat.tinted(14., p.fg_subtle).into_any_element(),
            };
            let header = icon_button(&p)
                .id(format!("task-group-{key:?}"))
                .map(|row| {
                    if let TaskGroup::Cluster(_) = key {
                        let group = &ui.clusters[&entries[0].id];
                        row.tooltip(crate::gpui_chrome::hint(&p, &self.member_names(group)))
                    } else {
                        row
                    }
                })
                .h(px(28.))
                .px(px(8.))
                .rounded(px(8.))
                .gap(px(6.))
                .text_size(p.text(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.fg)
                .active(move |s| s.bg(p.active))
                .flex_1()
                .min_w(px(0.))
                .child(rust_ops_ui::motion::AnimatedChevron::new(
                    format!("grp-chev-{key:?}"),
                    !folded,
                    12.,
                    p.fg_subtle,
                    motion,
                ))
                .child(
                    div()
                        .size(px(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(lead),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .child(label.to_owned()),
                )
                .when(folded, |h| {
                    h.child(
                        div()
                            .flex_none()
                            .text_size(p.text(11.))
                            .text_color(p.fg_subtle)
                            .child(entries.len().to_string()),
                    )
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !this.workspace.folded_groups.remove(&key) {
                        this.workspace.folded_groups.insert(key);
                    }
                    cx.notify();
                }));
            let group = div()
                .flex()
                .items_center()
                .flex_none()
                .mt(px(4.))
                .h(px(28.))
                .group("server-header")
                .child(header)
                .map(|row| {
                    if let TaskGroup::Cluster(folder) = key {
                        row.child(
                            icon_button(&p)
                                .id(format!("rename-cluster-{folder}"))
                                .size(px(22.))
                                .px(px(0.))
                                .justify_center()
                                .invisible()
                                .group_hover("server-header", |s| s.visible())
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    l.pick("重命名集群", "Rename cluster"),
                                ))
                                .motion_icon(Icon::Pencil, 12., p.icon())
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    a.open_picker(
                                        crate::gpui_picker::Picker::RenameCluster(folder),
                                        w,
                                        cx,
                                    )
                                })),
                        )
                    } else {
                        row
                    }
                })
                .child(
                    icon_button(&p)
                        .id(format!("group-new-{key:?}"))
                        .size(px(24.))
                        .px(px(0.))
                        .justify_center()
                        .rounded(px(6.))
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
                let items = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(SIDEBAR_ITEM_GAP))
                    .children(
                        entries
                            .into_iter()
                            .map(|s| render_session_row(&p, &l, self, s, cx)),
                    );
                rows.push(rust_ops_ui::motion::enter_slide(
                    format!("grp-open-{key:?}"),
                    0.,
                    -4.,
                    rust_ops_ui::motion::FAST,
                    motion,
                    items,
                ));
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
            .h(px(34.))
            .text_size(p.text(13.))
            .mt(px(6.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .px(px(10.))
            .gap(px(9.))
            .text_color(p.fg_muted)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover).text_color(p.fg))
            .active(move |s| s.bg(p.active))
            .motion_icon(Icon::Settings, 16., p.icon())
            .child(l.pick("设置", "Settings"))
            .when(self.workspace.native.updates.available(), |row| {
                row.child(Icon::Download.tinted(14., p.accent))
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

pub(crate) fn render_server_row(
    p: &rust_ops_ui::theme::OpsPalette,
    app: &DesktopApp,
    server: &ServerRecord,
    focused: bool,
    cx: &mut Context<DesktopApp>,
) -> AnyElement {
    let selected = app.selected_server == Some(server.id);
    let server_id = server.id;
    let state = app.server_states.get(&server_id);
    let (_, status_color) = connection_status(state, app.lang(), p);
    let connecting = matches!(state, Some(ServerConnectionState::Connecting));
    let motion = app.motion_enabled(cx);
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
                .child(if connecting {
                    div()
                        .absolute()
                        .bottom(px(-2.))
                        .right(px(-2.))
                        .child(rust_ops_ui::motion::pulse_dot(
                            format!("srv-row-conn-{server_id}"),
                            7.,
                            status_color,
                            motion,
                        ))
                        .into_any_element()
                } else {
                    div()
                        .absolute()
                        .bottom(px(-1.))
                        .right(px(-1.))
                        .size(px(9.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.surface1)
                        .bg(status_color)
                        .into_any_element()
                }),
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
        assert_eq!(
            right.reset_width(),
            crate::config::DEFAULT_RIGHT_PANEL_WIDTH
        );
    }
    use crate::config::{UiConfig, MIN_WIDTH};

    #[test]
    fn reference_workspace_preserves_the_chat_column() {
        let ui = UiConfig {
            right_panel_visible: true,
            ..Default::default()
        };
        let p = PaneLayout::new(1440., &ui, false);
        assert_eq!((p.sidebar, p.chat, p.inspector), (240., 791., 400.));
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
            (1000., 580.),
            (720., 300.),
            (719., 639.),
            (390., 310.),
            (1000., 580.),
        ] {
            assert_eq!(PaneLayout::new(available, &ui, false).inspector, right);
        }
        assert_eq!(Reading::new(1179.).outer(), 824.);
        assert_eq!(Reading::new(1180.).outer(), 848.);
        assert_eq!(Reading::new(1440.).outer(), 904.);
        assert_eq!(Reading::new(1920.).outer(), 968.);
    }
}
