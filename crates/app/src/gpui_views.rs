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

const SIDEBAR_ITEM_GAP: f32 = 4.0;

/// Drag payload for resizable side panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeDrag {
    /// Left sidebar divider.
    Sidebar,
    /// Right auxiliary panel divider.
    RightPanel,
}

/// Invisible drag preview used only to satisfy GPUI's drag API.
pub(crate) struct ResizeGhost;

impl Render for ResizeGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Keep both resize handles usable without letting the composer disappear.
pub(crate) fn panel_widths(viewport: f32, ui: &crate::config::UiConfig) -> (f32, f32) {
    let left = if ui.sidebar_visible {
        ui.sidebar_width.clamp(190., 440.)
    } else {
        0.
    };
    let right = if ui.right_panel_visible {
        ui.right_panel_width.clamp(230., 560.)
    } else {
        0.
    };
    let available = (viewport - crate::gpui_workspace::FRAME_WIDTH - 410.).max(0.);
    let left = left.min((available - right.min(260.)).max(190.));
    (left, right.min((available - left).max(230.)))
}

impl DesktopApp {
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
        let query = self
            .workspace
            .task_query
            .read(cx)
            .text()
            .trim()
            .to_lowercase();

        let (count, sessions) =
            self.task_rows(if folded { "" } else { &query }, running && !folded, cx);
        div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(p.fg.opacity(if p.dark { 0.025 } else { 0.028 }))
            .px(px(6.))
            .child(self.sidebar_navigation(cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(35.))
                    .gap(px(4.))
                    .child(
                        icon_button(&p)
                            .id("fold-tasks")
                            .flex_1()
                            .motion_icon(
                                if folded { Icon::Next } else { Icon::Down },
                                12.,
                                p.icon(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_color(p.fg)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(lang.pick("任务", "Tasks")),
                            )
                            .child(
                                div()
                                    .text_size(p.text(11.))
                                    .text_color(p.fg_subtle)
                                    .child(count.to_string()),
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.config.ui.tasks_collapsed = !this.config.ui.tasks_collapsed;
                                this.persist_config();
                                cx.notify();
                            })),
                    )
                    .when(has_active && !folded, |row| {
                        row.child(
                            icon_button(&p)
                                .id("task-filter")
                                .text_color(if running { p.ai } else { p.fg_subtle })
                                .child(if running {
                                    lang.pick("运行中", "Running")
                                } else {
                                    lang.pick("全部", "All")
                                })
                                .motion_icon(Icon::Down, 12., p.icon())
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.workspace.running_only = !this.workspace.running_only;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(!folded, |row| {
                row.child(
                    div()
                        .mx(px(2.))
                        .mb(px(16.))
                        .h(px(28.))
                        .flex_none()
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.hairline)
                        .bg(p.content)
                        .child(Icon::Search.tinted(14., p.fg_subtle))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .child(self.workspace.task_query.clone()),
                        )
                        .when(!query.is_empty(), |el| {
                            el.child(
                                icon_button(&p)
                                    .id("clear-task-query")
                                    .px(px(1.))
                                    .motion_icon(Icon::Close, 13., p.icon())
                                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                                        this.workspace
                                            .task_query
                                            .update(cx, |input, cx| input.clear(w, cx))
                                    })),
                            )
                        }),
                )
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
                                .child(if !query.is_empty() {
                                    lang.pick("没有匹配的任务", "No matches")
                                } else if running {
                                    lang.pick("暂无运行中的任务", "No tasks running")
                                } else {
                                    lang.pick("暂无任务", "No tasks")
                                }),
                        )
                    })
                    .children(sessions),
            )
            .child(self.workspace_menu(cx))
            .child(
                div()
                    .id("resize-sidebar")
                    .absolute()
                    .top(px(0.))
                    .bottom(px(0.))
                    .right(px(-2.))
                    .w(px(5.))
                    .cursor_col_resize()
                    .hover(move |s| s.bg(p.line_strong))
                    .on_drag(ResizeDrag::Sidebar, |_, _, _, cx| cx.new(|_| ResizeGhost)),
            )
            .into_any_element()
    }
    fn task_rows(
        &self,
        query: &str,
        running: bool,
        cx: &mut Context<Self>,
    ) -> (usize, Vec<AnyElement>) {
        let p = self.palette();
        let l = self.lang();
        let ui = &self.config.ui;
        let mut rows = Vec::new();
        if ui.tasks_collapsed {
            if let Some(session) = self
                .chat
                .sessions
                .iter()
                .find(|s| Some(s.id) == self.chat.current_session)
            {
                rows.push(render_session_row(&p, &l, self, session, cx));
            }
            return (self.chat.sessions.len(), rows);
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
        let mut count = 0;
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
            if !query.is_empty()
                && !database.is_some_and(|id| databases[&id].to_lowercase().contains(query))
                && !crate::display::session_title(l, &s.title)
                    .to_lowercase()
                    .contains(query)
                && !server.is_some_and(|v| {
                    v.name.to_lowercase().contains(query) || v.host.to_lowercase().contains(query)
                })
            {
                continue;
            }
            count += 1;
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
                    .text_color(p.fg_subtle)
                    .child(format!("{}  {}", l.pick("已置顶", "Pinned"), pinned.len()))
                    .into_any_element(),
            );
            rows.extend(
                pinned
                    .into_iter()
                    .map(|s| render_session_row(&p, &l, self, s, cx)),
            );
        }
        let mut groups = groups.into_iter().collect::<Vec<_>>();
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
            let id = if let TaskGroup::Server(id) = key {
                Some(id)
            } else {
                None
            };
            let can_fold = query.is_empty() && !running;
            let folded = can_fold && self.workspace.folded_groups.contains(&key);
            let header = icon_button(&p)
                .id(format!("task-group-{key:?}"))
                .active(move |s| s.bg(p.active))
                .flex_1()
                .min_w(px(0.))
                .child(if folded { Icon::Next } else { Icon::Down }.tinted(11., p.fg_subtle))
                .child(
                    if matches!(key, TaskGroup::Database(_)) {
                        Icon::Disk
                    } else {
                        Icon::Folder
                    }
                    .tinted(14., p.fg_subtle),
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
                .h(px(28.))
                .group("server-header")
                .child(header)
                .when_some(id, |g, target| {
                    g.child(
                        icon_button(&p)
                            .id(format!("group-new-{target}"))
                            .invisible()
                            .group_hover("server-header", |s| s.visible())
                            .tooltip(crate::gpui_chrome::hint(
                                &p,
                                l.pick("在此服务器新建任务", "New task on this server"),
                            ))
                            .motion_icon(Icon::Plus, 14., p.icon())
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                if this.servers.iter().any(|v| v.id == target) {
                                    this.workspace
                                        .folded_groups
                                        .remove(&TaskGroup::Server(target));
                                    this.create_task(Some(target), w, cx);
                                }
                            })),
                    )
                });
            rows.push(group.into_any_element());
            if !folded {
                rows.extend(
                    entries
                        .into_iter()
                        .map(|s| render_session_row(&p, &l, self, s, cx)),
                );
            }
        }
        (count, rows)
    }

    fn workspace_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let folded = self.config.ui.tools_collapsed;
        let live = self
            .chat
            .current_session
            .is_some_and(|id| self.workspace.logs.following(id));
        let dot = || div().size(px(6.)).rounded_full().bg(p.success);
        let mut menu = div()
            .flex_none()
            .border_t_1()
            .border_color(p.hairline)
            .py(px(7.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                icon_button(&p)
                    .id("fold-tools")
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        &crate::display::workspace_name(l, &self.chat.workspace_name),
                    ))
                    .motion_icon(if folded { Icon::Next } else { Icon::Down }, 12., p.icon())
                    .child(l.pick("工作区", "Workspace"))
                    .when(folded && live, |b| b.child(dot()))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.config.ui.tools_collapsed = !this.config.ui.tools_collapsed;
                        this.persist_config();
                        cx.notify();
                    })),
            );
        if !folded {
            for (tab, icon, label) in [
                (AuxTab::Server, Icon::Server, l.pick("服务器", "Servers")),
                (
                    AuxTab::Files,
                    Icon::Folder,
                    l.pick("远程文件", "Remote files"),
                ),
                (AuxTab::Logs, Icon::Pulse, l.pick("实时日志", "Live logs")),
                (
                    AuxTab::Changes,
                    Icon::Diff,
                    l.pick("文件变更", "File changes"),
                ),
                (
                    AuxTab::Output,
                    Icon::Terminal,
                    l.pick("执行输出", "Execution output"),
                ),
            ] {
                let selected = self.config.ui.right_panel_visible && self.aux_tab == tab;
                menu = menu.child(
                    icon_button(&p)
                        .id(format!("shortcut-{tab:?}"))
                        .active(move |s| s.bg(p.active))
                        .w_full()
                        .px(px(9.))
                        .gap(px(9.))
                        .h(px(30.))
                        .when(selected, |b| b.bg(p.fg.opacity(0.085)).text_color(p.fg))
                        .motion_icon(icon, 14., p.nav_icon(selected))
                        .child(label)
                        .when(tab == AuxTab::Logs && live, |b| b.child(dot()))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            if selected {
                                this.execute_command(CommandAction::ToggleRightPanel, w, cx);
                            } else {
                                this.show_inspector(tab, cx);
                            }
                        })),
                );
            }
        }
        menu.into_any_element()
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
    let selected = app.chat.current_session == Some(session.id);
    let title = crate::display::session_title(*lang, &session.title);
    let session_id = session.id;
    div()
        .id(SharedString::from(format!("session-{}", session.id)))
        .w_full()
        .flex_none()
        .pl(px(10.))
        .pr(px(3.))
        .min_h(px(32.))
        .py(px(3.))
        .rounded(px(8.))
        .when(selected, |row| {
            row.bg(p.fg.opacity(0.085)).font_weight(FontWeight::MEDIUM)
        })
        .flex()
        .flex_row()
        .items_center()
        .group("chat-row")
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
                .w(px(18.))
                .flex_none()
                .when(app.config.ui.pinned.contains(&session_id), |d| {
                    d.child(Icon::Star.tinted(13., p.fg_muted))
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
                .text_size(p.text(13.5))
                .text_color(if selected { p.fg } else { p.fg_muted })
                .flex()
                .flex_col()
                .child(div().truncate().child(title))
                .when_some(
                    (app.config.ui.tasks_collapsed || app.config.ui.pinned.contains(&session_id))
                        .then_some(&app.config.ui.targets)
                        .and_then(|targets| targets.get(&session_id))
                        .and_then(|id| app.servers.iter().find(|s| s.id == *id)),
                    |col, s| {
                        col.child(
                            div()
                                .text_size(p.text(11.))
                                .truncate()
                                .text_color(p.fg_subtle)
                                .child(format!("{} · {}", s.name, s.host)),
                        )
                    },
                ),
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
                .invisible()
                .group_hover("chat-row", |el| el.visible())
                .motion_icon(Icon::More, 14., p.icon())
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    this.session_menu(session_id, _window.mouse_position(), cx);
                })),
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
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
    cx: &mut Context<DesktopApp>,
) -> AnyElement {
    let selected = app.selected_server == Some(server.id);
    let server_id = server.id;
    div()
        .id(SharedString::from(format!("server-{}", server.id)))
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
                                .text_size(p.text(13.5))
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
            this.close_picker(_window, cx);
            this.server_form_visible = false;
            this.bind_target(Some(server_id));
            this.show_inspector(AuxTab::Server, cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod layout_tests {
    use super::panel_widths;
    use crate::config::{UiConfig, MIN_WIDTH};
    use crate::gpui_workspace::FRAME_WIDTH;

    #[test]
    fn reference_workspace_preserves_the_chat_column() {
        let ui = UiConfig {
            right_panel_visible: true,
            ..Default::default()
        };
        let (left, right) = panel_widths(1440., &ui);
        assert_eq!(
            (left, 1440. - FRAME_WIDTH - left - right, right),
            (240., 678., 454.)
        );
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
                    let (left, right) = panel_widths(width, &ui);
                    assert_eq!(left > 0., sidebar_visible);
                    assert_eq!(right > 0., right_panel_visible);
                    assert!(width - FRAME_WIDTH - left - right >= 410.);
                }
            }
        }
    }
}
