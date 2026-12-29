//! Switch between conversation lists without discarding per-chat drafts.
use crate::{
    chat_state::load_session_messages,
    gpui_app::{run_background, DesktopApp},
    gpui_picker::Picker,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_common::ids::WorkspaceId;
use rust_ops_storage::WorkspaceRecord;
use rust_ops_ui::{
    icons::Icon,
    widgets::{button, ButtonKind},
};

#[derive(Default)]
pub(crate) struct Spaces {
    items: Vec<WorkspaceRecord>,
    busy: bool,
    pub(crate) branching: bool,
    edit: Option<WorkspaceId>,
}
impl DesktopApp {
    pub(crate) fn list_spaces(&mut self, cx: &mut Context<Self>) {
        if self.workspace.spaces.busy {
            return;
        }
        self.workspace.spaces.edit = None;
        self.workspace.spaces.busy = true;
        let store = self.store.clone();
        run_background(cx, async move { store.workspaces() }, |a, rows, _| {
            a.workspace.spaces.busy = false;
            match rows {
                Ok(rows) => a.workspace.spaces.items = rows,
                Err(e) => a.notify_error(e.to_string()),
            }
        });
    }
    pub(crate) fn space_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let l = self.lang();
        let mut rows = vec![];
        let current = self.chat.workspace_id;
        for item in &self.workspace.spaces.items {
            let id = item.id;
            let active = Some(id) == current;
            let name = item.name.clone();
            let select = button(&p, ButtonKind::Ghost)
                .id(format!("space-{id}"))
                .flex_1()
                .min_w(px(0.))
                .justify_start()
                .when(active, |v| v.bg(p.accent_soft).text_color(p.accent))
                .child(Icon::Folder.symbol(15., p.fg_muted))
                .child(div().flex_1().min_w(px(0.)).truncate().child(name.clone()))
                .when(active, |v| v.child(l.pick("当前", "Active")))
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                    if active {
                        a.close_picker(w, cx)
                    } else {
                        a.activate_space(Some(id), None, cx)
                    }
                }));
            let rename = button(&p, ButtonKind::Ghost)
                .id(format!("space-edit-{id}"))
                .child(Icon::Pencil.symbol(14., p.fg_muted))
                .aria_label(l.pick("重命名工作区", "Rename workspace"))
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                    if a.workspace.spaces.busy {
                        return;
                    }
                    a.workspace.spaces.edit = Some(id);
                    a.workspace.input.update(cx, |i, cx| {
                        i.set_text(name.clone(), w, cx);
                        w.focus(&i.focus_handle_clone(), cx);
                        i.select_prefix(name.len(), w, cx)
                    });
                    cx.notify()
                }));
            rows.push(
                div()
                    .flex()
                    .gap(px(6.))
                    .items_center()
                    .child(select)
                    .child(rename)
                    .into_any_element(),
            );
        }
        rows
    }
    pub(crate) fn space_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let edit = self.workspace.spaces.edit.is_some();
        let text = if self.workspace.spaces.busy {
            l.pick("请稍候…", "Working…")
        } else if edit {
            l.pick("保存名称", "Save name")
        } else {
            l.pick("新建并切换", "Create and switch")
        };
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w(px(130.))
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick(
                        "按工作区分开对话，共用本机服务器和模型。",
                        "Separate chats. Servers and models are shared.",
                    )),
            )
            .when(edit, |d| {
                d.child(
                    button(&p, ButtonKind::Ghost)
                        .id("space-cancel")
                        .child(l.pick("取消", "Cancel"))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.workspace.spaces.edit = None;
                            a.workspace.input.update(cx, |i, cx| i.clear(w, cx));
                            cx.notify()
                        })),
                )
            })
            .child(
                button(&p, ButtonKind::Primary)
                    .id("space-save")
                    .child(text)
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.save_space(cx))),
            )
            .into_any_element()
    }
    pub(crate) fn save_space(&mut self, cx: &mut Context<Self>) {
        let name = self.workspace.input.read(cx).text();
        self.activate_space(self.workspace.spaces.edit, Some(name), cx)
    }
    fn can_switch_space(&self) -> bool {
        !self.chat.any_active()
            && self.workspace.loading.is_none()
            && !self.workspace.spaces.branching
            && self
                .workspace
                .pending
                .values()
                .all(|queue| queue.is_empty())
    }
    pub(crate) fn switch_space_from_menu(
        &mut self,
        id: WorkspaceId,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.deletion.busy || self.chat.workspace_id == Some(id) {
            return;
        }
        if self.workspace.picker == Some(Picker::NewTask) {
            self.close_picker(window, cx);
        }
        if self.workspace.picker.is_none() {
            self.apply_space(Some(id), None, cx);
        }
    }

    fn activate_space(
        &mut self,
        key: Option<WorkspaceId>,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.picker != Some(Picker::Spaces) {
            return;
        }
        self.apply_space(key, name, cx)
    }

    fn apply_space(
        &mut self,
        key: Option<WorkspaceId>,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.spaces.busy {
            return;
        }
        let origin = self.workspace.picker;
        let previous = self.chat.workspace_id;
        let rename = key.is_some() && name.is_some();
        if !rename && !self.can_switch_space() {
            self.notify_error(self.lang().pick(
                "请等待当前工作区的任务和排队消息处理完再切换。",
                "Wait for tasks and queued messages to finish before switching workspaces.",
            ));
            return;
        }
        let store = self.store.clone();
        self.workspace.spaces.busy = true;
        run_background(
            cx,
            async move {
                let id = if let Some(name) = name {
                    store.save_workspace(key, &name)?
                } else {
                    key.ok_or_else(|| anyhow::anyhow!("工作区不存在"))?
                };
                let rows = store.workspaces()?;
                let selected = rows
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| anyhow::anyhow!("工作区已变更"))?
                    .clone();
                let data = if rename {
                    None
                } else {
                    let mut sessions = store.list_sessions(id)?;
                    if sessions.is_empty() {
                        sessions.push(store.create_session(id, None)?)
                    }
                    let target = sessions[0].id;
                    let messages =
                        load_session_messages(&store, target).map_err(anyhow::Error::msg)?;
                    Some((sessions, target, messages))
                };
                Ok::<_, anyhow::Error>((rows, selected, data))
            },
            move |a, result, cx| {
                a.workspace.spaces.busy = false;
                let (rows, selected, data) = match result {
                    Ok(data) => data,
                    Err(e) => return a.notify_error(e.to_string()),
                };
                a.workspace.spaces.items = rows;
                a.workspace.spaces.edit = None;
                if a.chat.workspace_id == Some(selected.id) {
                    a.chat.workspace_name = selected.name.clone();
                }
                if a.workspace.picker != origin || a.chat.workspace_id != previous {
                    return;
                }
                if origin == Some(Picker::Spaces) {
                    a.workspace.input.update(cx, |i, cx| i.reset_text(cx));
                }
                if let Some((sessions, target, messages)) = data {
                    if !a.can_switch_space() {
                        a.notify_error(a.lang().pick(
                            "当前工作区仍有任务，未切换。",
                            "This workspace still has active tasks. Switch cancelled.",
                        ));
                        return;
                    }
                    a.workspace.picker = None;
                    a.chat.workspace_id = Some(selected.id);
                    a.chat.workspace_name = selected.name;
                    a.chat.apply_sessions(sessions);
                    a.switch_task(target, cx);
                    a.workspace.trail = Default::default();
                    a.chat.apply_loaded_messages(target, Ok(messages));
                    a.reset_chat_snapshot();
                    a.follow_output();
                }
            },
        )
    }
}
