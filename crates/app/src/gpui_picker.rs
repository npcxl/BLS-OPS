//! Native selectors for task history, task targets and model providers.
use crate::gpui_app::{run_background, DesktopApp};
use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, FontWeight, Window,
};
use rust_ops_common::ids::SessionId;
use rust_ops_ui::{
    icons::{Icon, IconInk, MotionIcon},
    widgets::{button, icon_button, ButtonKind},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Picker {
    NewTask,
    Servers,
    Models,
    History,
    Actions(SessionId),
    Rename(SessionId),
    Delete(SessionId),
}

impl DesktopApp {
    pub(crate) fn open_picker(&mut self, mode: Picker, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.picker == Some(Picker::NewTask) {
            if mode == Picker::NewTask {
                return;
            }
            self.close_picker(w, cx);
        }
        if mode == Picker::NewTask {
            self.workspace.task_target = self.selected_server;
        }
        let l = self.lang();
        self.settings_open = false;
        self.set_search_open(false, cx);
        self.workspace.picker = Some(mode);
        if mode == Picker::Models {
            self.open_catalog(cx);
        }
        let initial = match mode {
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
                    Picker::Rename(_) => l.pick("输入对话名称", "Chat name"),
                    Picker::History => l.pick("搜索任务或服务器…", "Find a task or server…"),
                    Picker::Models => l.pick("搜索或输入模型 ID…", "Search or enter a model ID…"),
                    _ => l.pick("搜索名称、地址或分组…", "Search servers or groups…"),
                },
                cx,
            );
            input.set_text(initial, w, cx);
            w.focus(&input.focus_handle_clone(), cx);
        });
        cx.notify();
    }

    pub(crate) fn close_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.picker == Some(Picker::NewTask) {
            if self.workspace.create_after_save {
                self.cancel_server_form(w, cx);
            }
            self.workspace.task_target = None;
        }
        self.workspace.picker = None;
        self.focus_composer(w, cx);
        cx.notify();
    }

    pub(crate) fn finish_rename(&mut self, id: SessionId, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.workspace.input.read(cx).text().trim().to_owned();
        if name.is_empty() {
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
            Picker::NewTask | Picker::Servers => l.pick("选择服务器", "Choose a server"),
            Picker::History => l.pick("任务历史", "Task history"),
            Picker::Models => l.pick("切换默认模型", "Default model"),
            Picker::Actions(_) => l.pick("对话操作", "Chat actions"),
            Picker::Rename(_) => l.pick("重命名", "Rename"),
            Picker::Delete(_) => l.pick("删除这条对话？", "Delete this chat?"),
        };
        let query = self.workspace.input.read(cx).text().trim().to_lowercase();
        let mut body = div().flex().flex_col().gap(px(8.));
        let mut rows = Vec::<AnyElement>::new();
        let row = |id: String, icon: Icon, name: String, detail: String, selected: bool| {
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(5.))
                .cursor_pointer()
                .when(selected, |el| el.bg(p.accent_soft))
                .hover(move |s| s.bg(p.fg.opacity(if selected { 0.105 } else { 0.055 })))
                .motion_icon(icon, 18., p.nav_icon(selected))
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
            body = body.child(
                div()
                    .bg(p.surface2)
                    .p(px(11.))
                    .rounded_lg()
                    .child(self.workspace.input.clone()),
            );
        }
        match mode {
            Picker::Servers => {
                if query.is_empty() {
                    rows.push(
                        row(
                            "plain-chat".into(),
                            Icon::Chat,
                            l.pick("仅对话", "Chat only").into(),
                            l.pick("不绑定服务器", "No remote target").into(),
                            self.selected_server.is_none()
                                && !self.chat.current_session.is_some_and(|id| {
                                    self.config.ui.database_targets.contains_key(&id)
                                }),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_picker(w, cx);
                            if let Some(id) = this.chat.current_session {
                                this.config.ui.database_targets.remove(&id);
                            }
                            this.bind_target(None);
                            this.server_form_visible = false;
                            this.config.ui.right_panel_visible = false;
                            this.persist_config();
                        }))
                        .into_any_element(),
                    );
                }
                for s in &self.servers {
                    let detail = format!("{}@{}:{}   {}", s.username, s.host, s.port, s.group_name);
                    if !format!("{} {detail}", s.name)
                        .to_lowercase()
                        .contains(&query)
                    {
                        continue;
                    }
                    rows.push(crate::gpui_views::render_server_row(&p, self, s, cx));
                }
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
            Picker::NewTask => return self.render_task_page(cx),
            Picker::History => {
                for s in &self.chat.sessions {
                    let id = s.id;
                    let server = self
                        .config
                        .ui
                        .targets
                        .get(&id)
                        .and_then(|id| self.servers.iter().find(|s| s.id == *id));
                    let detail = server
                        .map(|s| format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port))
                        .unwrap_or_else(|| l.pick("未关联服务器", "No server").to_owned());
                    if !format!("{} {detail}", s.title)
                        .to_lowercase()
                        .contains(&query)
                    {
                        continue;
                    }
                    let date = chrono::DateTime::from_timestamp_millis(s.updated_at)
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_default();
                    rows.push(
                        row(
                            format!("history-{id}"),
                            Icon::Chat,
                            crate::display::session_title(l, &s.title).to_string(),
                            format!("{date}   {detail}"),
                            self.chat.current_session == Some(id),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_picker(w, cx);
                            this.select_session(id, w, cx);
                        }))
                        .into_any_element(),
                    );
                }
            }
            Picker::Models => unreachable!(),
            Picker::Actions(id) | Picker::Delete(id) | Picker::Rename(id) => {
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
                            .child(Icon::Chat.tinted(17., p.fg_muted))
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
                if mode == Picker::Rename(id) {
                    body = body.child(
                        button(&p, ButtonKind::Primary)
                            .id("save-name")
                            .child(l.pick("保存名称", "Save name"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.finish_rename(id, w, cx)
                            })),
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
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .children(rows),
            );
        } else if !query.is_empty() && !matches!(mode, Picker::Rename(_)) {
            body = body.child(l.pick("没有匹配结果", "No matches"));
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(p.overlay)
                    .occlude()
                    .id("picker-backdrop")
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_picker(w, cx))),
            )
            .child(
                div()
                    .occlude()
                    .w(px(if matches!(mode, Picker::Delete(_)) {
                        380.
                    } else {
                        490.
                    }))
                    .rounded(px(8.))
                    .bg(p.surface1)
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
                                    .motion_icon(Icon::Close, 18., p.icon())
                                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                                        this.close_picker(w, cx)
                                    })),
                            ),
                    )
                    .child(body),
            )
            .into_any_element()
    }
}
