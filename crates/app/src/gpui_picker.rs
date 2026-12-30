//! Native selectors for task history, task targets and model providers.
use crate::gpui_app::{run_background, DesktopApp};
use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, FontWeight, Window,
};
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    icons::{Icon, IconInk, MotionIcon},
    widgets::{button, icon_button, ButtonKind},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Picker {
    NewTask,
    Cluster,
    Spaces,
    Servers,
    Remote(crate::gpui_app::AuxTab),
    Models,
    History,
    Actions(SessionId),
    Rename(SessionId),
    RenameCluster(SessionId),
    Delete(SessionId),
}

fn can_rename(current: Option<&str>, input: &str) -> bool {
    let next = input.trim();
    current.is_some_and(|title| !next.is_empty() && next != title)
}

impl DesktopApp {
    // A server-dependent tool can never be satisfied by a chat-only choice.
    pub(crate) fn pick_remote_target(
        &mut self,
        tab: crate::gpui_app::AuxTab,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.servers.is_empty() {
            self.open_new_server(w, cx);
        } else {
            self.open_picker(Picker::Remote(tab), w, cx);
        }
    }
    pub(crate) fn open_picker(&mut self, mode: Picker, w: &mut Window, cx: &mut Context<Self>) {
        if self.deletion.busy {
            return;
        }
        if self.cluster().is_some() && matches!(mode, Picker::Servers | Picker::Remote(_)) {
            self.open_cluster(true, w, cx);
            return;
        }
        self.deletion = Default::default();
        if self.workspace.picker == Some(Picker::NewTask) {
            if mode == Picker::NewTask {
                return;
            }
            self.close_picker(w, cx);
        }
        let l = self.lang();
        self.settings_open = false;
        self.set_search_open(false, cx);
        self.workspace.picker_nav = Default::default();
        self.workspace.picker = Some(mode);
        if mode == Picker::Spaces {
            self.list_spaces(cx);
        }
        if mode == Picker::NewTask {
            self.workspace.picker_nav.choice =
                self.selected_server.map(Choice::Server).or_else(|| {
                    self.bound_database()
                        .map(|db| Choice::Database(db.group_label().0))
                });
        }
        if mode == Picker::Models {
            self.open_catalog(cx);
        }
        let initial = match mode {
            Picker::RenameCluster(folder) => self
                .cluster_folder(folder)
                .map(|g| self.cluster_label(g))
                .unwrap_or_default(),
            Picker::Rename(id) => self
                .chat
                .sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.title.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.workspace.input.update(cx, |input, cx| {
            input.set_placeholder(
                match mode {
                    Picker::Spaces => l.pick("输入新工作区名称", "New workspace name"),
                    Picker::RenameCluster(_) => l.pick("输入集群名称", "Cluster name"),
                    Picker::Rename(_) => l.pick("输入对话名称", "Chat name"),
                    Picker::NewTask => l.pick("搜索服务器或数据库…", "Find a server or database…"),
                    Picker::History => l.pick(
                        "搜索任务、服务器或数据库…",
                        "Find a chat, server or database…",
                    ),
                    Picker::Models => l.pick("搜索或输入模型 ID…", "Search or enter a model ID…"),
                    _ => l.pick("搜索名称、地址或分组…", "Search servers or groups…"),
                },
                cx,
            );
            let length = initial.len();
            input.set_text(initial, w, cx);
            w.focus(&input.focus_handle_clone(), cx);
            if matches!(mode, Picker::Rename(_) | Picker::RenameCluster(_)) {
                input.select_prefix(length, w, cx);
            }
        });
        cx.notify();
    }

    pub(crate) fn close_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.picker == Some(Picker::NewTask) {
            if self.workspace.create_after_save {
                self.cancel_server_form(w, cx);
            }
            self.workspace.picker_nav = Default::default();
        }
        self.workspace.picker = None;
        self.focus_composer(w, cx);
        cx.notify();
    }

    pub(crate) fn finish_rename(&mut self, id: SessionId, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.workspace.input.read(cx).text().trim().to_owned();
        if self.workspace.picker == Some(Picker::RenameCluster(id)) {
            if can_rename(
                self.cluster_folder(id)
                    .map(|g| self.cluster_label(g))
                    .as_deref(),
                &name,
            ) {
                self.rename_cluster(id, name);
                self.close_picker(w, cx);
            }
            return;
        }
        if !can_rename(
            self.chat
                .sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.title.as_str()),
            &name,
        ) {
            return;
        }
        self.close_picker(w, cx);
        let store = self.store.clone();
        let Some(workspace) = self.chat.workspace_id else {
            return;
        };
        run_background(
            cx,
            async move {
                if !store.rename_session(id, &name)? {
                    return Err(anyhow::anyhow!("未找到对话"));
                }
                store.list_sessions(workspace)
            },
            move |app, result, _| match result {
                Ok(sessions) if app.chat.workspace_id == Some(workspace) => {
                    app.chat.apply_sessions(sessions)
                }
                Ok(_) => (),
                Err(err) => app.notify_error(err.to_string()),
            },
        );
    }

    pub(crate) fn render_picker(&self, mode: Picker, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        if mode == Picker::Models {
            return self.model_popup(cx);
        }
        let title = match mode {
            Picker::NewTask | Picker::Servers | Picker::Remote(_) => {
                l.pick("选择服务器", "Choose a server")
            }
            Picker::Cluster => return self.cluster_picker(cx),
            Picker::Spaces => l.pick("工作区", "Workspaces"),
            Picker::History => l.pick("任务历史", "Task history"),
            Picker::Models => l.pick("切换默认模型", "Default model"),
            Picker::Actions(_) => l.pick("对话操作", "Chat actions"),
            Picker::RenameCluster(_) => l.pick("重命名集群", "Rename cluster"),
            Picker::Rename(_) => l.pick("重命名", "Rename"),
            Picker::Delete(_) => l.pick("删除这条对话？", "Delete this chat?"),
        };
        let input_text = self.workspace.input.read(cx).text();
        let query = input_text.trim().to_lowercase();
        let mut body = div().flex().flex_col().gap(px(8.));
        let mut rows = Vec::<AnyElement>::new();
        let row = |id: String,
                   icon: Icon,
                   name: String,
                   detail: String,
                   selected: bool,
                   focused: bool| {
            div()
                .id(id)
                .aria_selected(selected)
                .border_1()
                .border_color(if focused { p.accent } else { p.fg.opacity(0.) })
                .tooltip(crate::gpui_chrome::hint(&p, &name))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(selected, |el| el.bg(p.accent_soft))
                .hover(move |s| s.bg(p.fg.opacity(if selected { 0.105 } else { 0.055 })))
                .motion_icon(icon, 16., p.nav_icon(selected))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(div().truncate().text_size(p.text(14.)).child(name))
                        .when(!detail.is_empty(), |el| {
                            el.child(
                                div()
                                    .truncate()
                                    .text_size(p.text(12.))
                                    .text_color(p.fg_subtle)
                                    .child(detail),
                            )
                        }),
                )
        };
        if !matches!(mode, Picker::Actions(_) | Picker::Delete(_)) {
            let rename = matches!(
                mode,
                Picker::Rename(_) | Picker::RenameCluster(_) | Picker::Spaces
            );
            let hint = l.pick("清空搜索", "Clear search");
            body = body.child(
                div()
                    .id("picker-field")
                    .bg(p.surface2)
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.line)
                    .px(px(10.))
                    .h(p.text(22.) + px(16.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_text()
                    .child(
                        if rename { Icon::Pencil } else { Icon::Search }.symbol(14., p.fg_subtle),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .child(self.workspace.input.clone()),
                    )
                    .when(!rename && !input_text.is_empty(), |el| {
                        el.child(
                            icon_button(&p)
                                .id("picker-clear")
                                .aria_label(hint)
                                .tooltip(crate::gpui_chrome::hint(&p, hint))
                                .child(Icon::Close.symbol(12., p.fg_muted))
                                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                                    cx.stop_propagation();
                                    this.workspace.input.update(cx, |input, cx| {
                                        input.clear(w, cx);
                                        w.focus(&input.focus_handle_clone(), cx);
                                    });
                                })),
                        )
                    })
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        w.focus(&a.workspace.input.read(cx).focus_handle_clone(), cx);
                    })),
            );
        }
        match mode {
            Picker::Servers | Picker::Remote(_) | Picker::History => {
                let results = self.picker_results(mode, &query);
                let cursor = self.workspace.picker_nav.candidate(&results, &query);
                let by_server = self
                    .servers
                    .iter()
                    .map(|s| (s.id, s))
                    .collect::<std::collections::HashMap<_, _>>();
                let by_chat = self
                    .chat
                    .sessions
                    .iter()
                    .map(|s| (s.id, s))
                    .collect::<std::collections::HashMap<_, _>>();
                for choice in results {
                    let focused = cursor == Some(choice);
                    let (icon, title, detail, selected) = match choice {
                        Choice::Server(id) => {
                            if let Some(server) = by_server.get(&id) {
                                rows.push(crate::gpui_views::render_server_row(
                                    &p, self, server, focused, cx,
                                ));
                            }
                            continue;
                        }
                        Choice::Database(_) => continue, // Only listed on the full new-chat page.
                        Choice::ChatOnly => (
                            Icon::Chat,
                            l.pick("仅对话", "Chat only").into(),
                            l.pick("不绑定服务器", "No remote target").into(),
                            self.selected_server.is_none() && self.bound_database().is_none(),
                        ),
                        Choice::History(id) => {
                            let Some(s) = by_chat.get(&id) else {
                                continue;
                            };
                            let date = chrono::DateTime::from_timestamp_millis(s.updated_at)
                                .map(|t| {
                                    t.with_timezone(&chrono::Local)
                                        .format("%Y-%m-%d %H:%M")
                                        .to_string()
                                })
                                .unwrap_or_default();
                            (
                                Icon::Chat,
                                crate::display::session_title(l, &s.title).to_string(),
                                format!("{date}   {}", self.history_detail(id)),
                                self.chat.current_session == Some(id),
                            )
                        }
                    };
                    rows.push(
                        row(
                            format!("picker-{choice:?}"),
                            icon,
                            title,
                            detail,
                            selected,
                            focused,
                        )
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.choose_result(choice, w, cx)
                        }))
                        .into_any_element(),
                    );
                }
                if matches!(mode, Picker::Servers | Picker::Remote(_)) {
                    body = body.child(
                        icon_button(&p)
                            .id("picker-add")
                            .motion_icon(Icon::Plus, 16., p.icon())
                            .child(l.pick("添加服务器", "Add server"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.close_picker(w, cx);
                                this.open_new_server(w, cx);
                            })),
                    );
                }
            }
            Picker::Spaces => {
                body = body.child(self.space_buttons(cx));
                rows = self.space_rows(cx);
            }
            Picker::NewTask => return self.render_task_page(cx),
            Picker::Models | Picker::Cluster => unreachable!(),
            Picker::Actions(id)
            | Picker::Delete(id)
            | Picker::Rename(id)
            | Picker::RenameCluster(id) => {
                let session = self.chat.sessions.iter().find(|s| s.id == id);
                let name = session.map(|s| s.title.clone()).unwrap_or_default();
                let active = self.chat.active_for(id).is_some() || self.scheduling(id);
                if mode == Picker::Delete(id) {
                    let name = crate::display::session_title(l, &name);
                    let ui = &self.config.ui;
                    let group = ui
                        .targets
                        .get(&id)
                        .and_then(|key| self.servers.iter().find(|s| s.id == *key))
                        .map(|s| s.name.clone())
                        .or_else(|| {
                            let key = ui.database_targets.get(&id)?;
                            ui.database_profiles
                                .iter()
                                .map(|v| v.group_label())
                                .find(|(k, _)| k == key)
                                .map(|(_, name)| name)
                        });
                    let date = session
                        .and_then(|s| chrono::DateTime::from_timestamp_millis(s.updated_at))
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        });
                    let detail = group
                        .into_iter()
                        .chain(date)
                        .collect::<Vec<_>>()
                        .join(" · ");
                    body = body.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .p(px(10.))
                            .rounded_md()
                            .bg(p.hover)
                            .child(Icon::Chat.tinted(16., p.fg_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .id("delete-chat-title")
                                            .truncate()
                                            .tooltip(crate::gpui_chrome::hint(&p, &name))
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(p.text(12.))
                                            .text_color(p.fg_muted)
                                            .child(detail),
                                    ),
                            ),
                    );
                } else if mode == Picker::Actions(id) {
                    body = body.child(div().text_color(p.fg_muted).truncate().child(name.clone()));
                }
                if mode == Picker::Actions(id) {
                    let pinned = self.config.ui.pinned.contains(&id);
                    body = body
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("pin-chat")
                                .motion_icon(Icon::Star, 16., p.icon())
                                .child(if pinned {
                                    l.pick("取消置顶", "Unpin")
                                } else {
                                    l.pick("置顶对话", "Pin chat")
                                })
                                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    if !this.config.ui.pinned.remove(&id) {
                                        this.config.ui.pinned.insert(id);
                                    }
                                    this.persist_config();
                                    this.close_picker(w, cx);
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("rename-chat")
                                .motion_icon(Icon::Compose, 16., p.icon())
                                .child(l.pick("重命名", "Rename"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    this.open_picker(Picker::Rename(id), w, cx)
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("copy-title")
                                .motion_icon(Icon::Copy, 16., p.icon())
                                .child(l.pick("复制任务名称", "Copy task name"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
                                    this.close_picker(w, cx);
                                })),
                        )
                        .when_some(
                            self.config
                                .ui
                                .targets
                                .get(&id)
                                .copied()
                                .filter(|target| self.servers.iter().any(|s| s.id == *target)),
                            |el, target| {
                                el.child(
                                    button(&p, ButtonKind::Ghost)
                                        .id("new-on-server")
                                        .motion_icon(Icon::Plus, 16., p.icon())
                                        .child(
                                            l.pick("在此服务器新建对话", "New chat on this server"),
                                        )
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, w, cx| {
                                                this.close_picker(w, cx);
                                                this.create_task(Some(target), w, cx);
                                            },
                                        )),
                                )
                            },
                        );
                }
                if matches!(mode, Picker::Rename(_) | Picker::RenameCluster(_)) {
                    let enabled = if mode == Picker::RenameCluster(id) {
                        can_rename(
                            self.cluster_folder(id)
                                .map(|g| self.cluster_label(g))
                                .as_deref(),
                            &input_text,
                        )
                    } else {
                        can_rename(session.map(|s| s.title.as_str()), &input_text)
                    };
                    body = body.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .mt(px(8.))
                            .child(
                                button(&p, ButtonKind::Secondary)
                                    .id("cancel-name")
                                    .px(px(16.))
                                    .child(l.pick("取消", "Cancel"))
                                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                        a.close_picker(w, cx)
                                    })),
                            )
                            .child(
                                button(&p, ButtonKind::Primary)
                                    .id("save-name")
                                    .px(px(16.))
                                    .child(l.pick("保存", "Save"))
                                    .when(!enabled, |button| button.opacity(0.4).cursor_default())
                                    .when(enabled, |button| {
                                        button.on_click(cx.listener(
                                            move |this, _: &ClickEvent, w, cx| {
                                                this.finish_rename(id, w, cx)
                                            },
                                        ))
                                    }),
                            ),
                    );
                } else if session.is_none() {
                    body = body.child(l.pick("这条对话已不存在。", "This chat no longer exists."));
                } else if active {
                    body = body.child(l.pick(
                        "请先停止运行中的任务，再删除对话。",
                        "Stop this task before deleting its chat.",
                    ));
                } else if mode == Picker::Delete(id) {
                    body = body
                        .child(div().text_size(p.text(13.)).text_color(p.fg_muted).child(l.pick(
                            "将从本机永久删除这条对话及其消息，无法撤销。",
                            "This chat and its messages will be permanently deleted from this device. This cannot be undone.",
                        )))
                        .child(div().flex().justify_end().items_center().gap(px(8.)).mt(px(10.))
                            .child(button(&p, ButtonKind::Secondary).id("cancel-delete-chat")
                                .px(px(16.)).child(l.pick("取消", "Cancel"))
                                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_picker(w, cx))))
                            .child(button(&p, ButtonKind::Danger).id("confirm-delete-chat")
                                .px(px(16.)).child(l.pick("删除", "Delete"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    if this.workspace.picker == Some(Picker::Delete(id)) && this.chat.sessions.iter().any(|s| s.id == id) {
                                        this.close_picker(w, cx);
                                        this.delete_session(id, cx);
                                    }
                                }))));
                } else {
                    body = body.child(
                        button(&p, ButtonKind::Ghost)
                            .id("delete-conversation")
                            .motion_icon(Icon::Trash, 16., IconInk::solid(p.danger))
                            .child(l.pick("删除对话", "Delete chat"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.open_picker(Picker::Delete(id), w, cx);
                            })),
                    );
                }
            }
        }
        if !rows.is_empty() {
            body = body.child(
                div()
                    .id(format!("picker-results-{mode:?}"))
                    .track_scroll(&self.workspace.picker_nav.scroll)
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .children(rows),
            );
        } else if matches!(mode, Picker::Servers | Picker::Remote(_) | Picker::History) {
            let text = if !query.is_empty() {
                l.pick(
                    "没有匹配结果，请换个关键词",
                    "No matches. Try a different search.",
                )
            } else {
                l.pick("暂无任务历史", "No task history yet")
            };
            body = body.child(
                div()
                    .py(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .text_color(p.fg_muted)
                    .child(Icon::Search.symbol(15., p.fg_subtle))
                    .child(text),
            );
        }
        let motion = self.motion_enabled(cx);
        let modal_card = div()
            .occlude()
            .w(px(match mode {
                Picker::Delete(_) => 380.,
                Picker::Rename(_) | Picker::RenameCluster(_) => 404.,
                _ => 490.,
            }))
            .rounded(px(12.))
            .bg(p.surface1)
            .border_1()
            .border_color(p.hairline)
            .p(px(20.))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(p.text(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        icon_button(&p)
                            .id("picker-close")
                            .aria_label(l.pick("关闭", "Close"))
                            .motion_icon(Icon::Close, 16., p.icon())
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, w, cx| this.close_picker(w, cx)),
                            ),
                    ),
            )
            .child(body)
            .when(
                matches!(mode, Picker::History | Picker::Servers | Picker::Remote(_)),
                |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .text_color(p.fg_muted)
                            .text_size(p.text(12.))
                            .child(l.pick(
                                "↑ ↓ 选择    Enter 打开    Esc 取消",
                                "↑ ↓ Select    Enter Open    Esc Cancel",
                            )),
                    )
                },
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(rust_ops_ui::motion::enter_fade(
                "picker-backdrop-enter",
                rust_ops_ui::motion::FAST,
                motion,
                div().absolute().inset_0().child(
                    div()
                        .size_full()
                        .bg(p.overlay)
                        .occlude()
                        .id("picker-backdrop")
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, w, cx| this.close_picker(w, cx)),
                        ),
                ),
            ))
            .child(rust_ops_ui::motion::enter_slide(
                gpui::SharedString::from(format!("picker-card-enter-{mode:?}")),
                0.,
                8.,
                rust_ops_ui::motion::NORMAL,
                motion,
                div().child(modal_card),
            ))
            .into_any_element()
    }
}

#[test]
fn rename_requires_a_changed_nonempty_title_and_an_existing_chat() {
    assert!(!can_rename(None, "对话"));
    assert!(!can_rename(Some("对话"), "  "));
    assert!(!can_rename(Some("对话"), " 对话 "));
    assert!(can_rename(Some("对话"), " 新对话 "));
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Choice {
    ChatOnly,
    Server(ServerId),
    Database(uuid::Uuid),
    History(SessionId),
}

#[derive(Default)]
pub(crate) struct PickerNav {
    pub(crate) scroll: gpui::ScrollHandle,
    pub(crate) choice: Option<Choice>,
}

impl PickerNav {
    // Keep a stable ID rather than an index while incoming events reorder the list.
    pub(crate) fn candidate(&self, choices: &[Choice], query: &str) -> Option<Choice> {
        match self.choice {
            Some(c) => choices.contains(&c).then_some(c),
            None if !query.is_empty() && choices.len() == 1 => choices.first().copied(),
            None => None,
        }
    }

    fn step(&mut self, choices: &[Choice], down: bool) -> Option<usize> {
        let n = choices.len();
        if n == 0 {
            self.choice = None;
            return None;
        }
        let old = choices.iter().position(|c| Some(*c) == self.choice);
        let i = match (old, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.choice = Some(choices[i]);
        Some(i)
    }
}

impl DesktopApp {
    fn history_detail(&self, id: SessionId) -> String {
        let ui = &self.config.ui;
        if let Some(s) = ui
            .targets
            .get(&id)
            .and_then(|target| self.servers.iter().find(|s| s.id == *target))
        {
            return format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port);
        }
        if let Some(target) = ui.database_targets.get(&id) {
            if let Some((_, label)) = ui
                .database_profiles
                .iter()
                .map(|p| p.group_label())
                .find(|(k, _)| k == target)
            {
                return format!("{} · {label}", self.lang().pick("数据库", "Database"));
            }
        }
        self.lang().pick("未关联服务器", "No server").to_owned()
    }

    pub(crate) fn picker_results(&self, mode: Picker, query: &str) -> Vec<Choice> {
        match mode {
            Picker::NewTask | Picker::Servers | Picker::Remote(_) => (mode == Picker::Servers
                && query.is_empty())
            .then_some(Choice::ChatOnly)
            .into_iter()
            .chain(
                self.servers
                    .iter()
                    .filter(|s| {
                        query.is_empty()
                            || format!(
                                "{} {}@{}:{} {}",
                                s.name, s.username, s.host, s.port, s.group_name
                            )
                            .to_lowercase()
                            .contains(query)
                    })
                    .map(|s| Choice::Server(s.id)),
            )
            .chain(
                self.config
                    .ui
                    .database_profiles
                    .iter()
                    .take_while(|_| mode == Picker::NewTask)
                    .filter(|db| {
                        query.is_empty() || db.chat_label().1.to_lowercase().contains(query)
                    })
                    .map(|db| Choice::Database(db.group_label().0)),
            )
            .collect(),
            Picker::History => self
                .chat
                .sessions
                .iter()
                .filter(|s| {
                    query.is_empty()
                        || format!(
                            "{} {}",
                            crate::display::session_title(self.lang(), &s.title),
                            self.history_detail(s.id)
                        )
                        .to_lowercase()
                        .contains(query)
                })
                .map(|s| Choice::History(s.id))
                .collect(),
            _ => vec![],
        }
    }

    pub(crate) fn navigate_picker(
        &mut self,
        event: &gpui::KeyDownEvent,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mode @ (Picker::NewTask | Picker::History | Picker::Servers | Picker::Remote(_))) =
            self.workspace.picker
        else {
            return false;
        };
        let input = self.workspace.input.read(cx);
        let key = event.keystroke.key.as_str();
        if (mode == Picker::NewTask && self.workspace.create_after_save)
            || event.keystroke.modifiers.modified()
            || !matches!(key, "up" | "down")
            || !input.focus_handle_clone().is_focused(w)
        {
            return false;
        }
        let items = self.picker_results(mode, &input.text().trim().to_lowercase());
        let nav = &mut self.workspace.picker_nav;
        if let Some(i) = nav.step(&items, key == "down") {
            nav.scroll.scroll_to_item(i);
        }
        cx.stop_propagation();
        cx.notify();
        true
    }

    pub(crate) fn handle_picker_enter(
        &mut self,
        mode: Picker,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match mode {
            Picker::Spaces => self.save_space(cx),
            Picker::Rename(id) | Picker::RenameCluster(id) => self.finish_rename(id, w, cx),
            Picker::Models => self.submit_model(w, cx),
            Picker::NewTask if self.workspace.create_after_save => return,
            Picker::NewTask | Picker::History | Picker::Servers | Picker::Remote(_) => {
                let input = self.workspace.input.read(cx);
                if !input.focus_handle_clone().is_focused(w) {
                    return;
                }
                let query = input.text().trim().to_lowercase();
                let choices = self.picker_results(mode, &query);
                if let Some(choice) = self.workspace.picker_nav.candidate(&choices, &query) {
                    self.choose_result(choice, w, cx);
                } else if let Some(first) = choices.first() {
                    self.workspace.picker_nav.choice = Some(*first);
                    self.workspace.picker_nav.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    pub(crate) fn choose_result(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.workspace.picker else {
            return;
        };
        let q = self.workspace.input.read(cx).text().trim().to_lowercase();
        let choices = self.picker_results(mode, &q);
        if !choices.contains(&choice) {
            return;
        }
        // New chat must never rebind the current conversation through the server picker.
        if mode == Picker::NewTask {
            if self.workspace.create_after_save
                || self.workspace.picker_nav.candidate(&choices, &q) != Some(choice)
            {
                return;
            }
            let group = match choice {
                Choice::Server(id) => crate::gpui_workspace::TaskGroup::Server(id),
                Choice::Database(id) => crate::gpui_workspace::TaskGroup::Database(id),
                _ => return,
            };
            self.close_picker(w, cx);
            self.create_group_task(group, w, cx);
            return;
        }
        self.close_picker(w, cx);
        match choice {
            Choice::Database(_) => {}
            Choice::History(id) => self.select_session(id, w, cx),
            Choice::Server(server) => {
                self.server_form_visible = false;
                self.bind_target(Some(server), cx);
                let tab = match mode {
                    Picker::Remote(tab) => tab,
                    _ => crate::gpui_app::AuxTab::Server,
                };
                self.show_inspector(tab, cx);
            }
            Choice::ChatOnly => {
                if let Some(id) = self.chat.current_session {
                    self.config.ui.database_targets.remove(&id);
                }
                self.bind_target(None, cx);
                self.server_form_visible = false;
                self.config.ui.right_panel_visible = false;
                self.persist_config();
            }
        }
    }
}

#[test]
fn picker_selects_a_stable_visible_target_and_never_detaches_by_default() {
    let mut nav = PickerNav::default();
    let a = Choice::Server(ServerId::new());
    let b = Choice::Server(ServerId::new());
    assert_eq!(nav.candidate(&[Choice::ChatOnly], ""), None);
    assert_eq!(nav.candidate(&[a, b], "srv"), None);
    assert_eq!(nav.candidate(&[a], "srv"), Some(a));
    assert_eq!(nav.step(&[a, b], false), Some(1));
    assert_eq!(nav.candidate(&[b, a], "srv"), Some(b));
    assert_eq!(nav.candidate(&[a], "srv"), None);
    assert_eq!(nav.step(&[a, b], true), Some(0));
    assert_eq!(nav.step(&[], true), None);
}

#[test]
fn new_chat_uses_only_the_visible_connection_and_keeps_target_types_separate() {
    let server = Choice::Server(ServerId::new());
    let db = Choice::Database(uuid::Uuid::new_v4());
    let mut nav = PickerNav::default();
    assert_eq!(nav.candidate(&[db, server], "demo"), None);
    assert_eq!(nav.candidate(&[db], "demo"), Some(db));
    assert_eq!(nav.step(&[db, server], true), Some(0));
    assert_eq!(nav.candidate(&[server, db], "demo"), Some(db));
    assert_eq!(nav.candidate(&[server], "demo"), None);
    assert_eq!(nav.step(&[db, server], false), Some(1));
    assert_eq!(nav.candidate(&[db, server], "demo"), Some(server));
    assert_eq!(nav.candidate(&[], "missing"), None);
}
