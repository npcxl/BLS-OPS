use super::*;
use crate::{gpui_app::AuxTab, gpui_transfers::size_label};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Div};
use rust_ops_agent::PermissionMode;
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::OpsPalette,
    widgets::{button, icon_button, progress_bar, ButtonKind},
};

impl DesktopApp {
    fn start_attachment_upload(
        &mut self,
        id: SessionId,
        key: Uuid,
        generation: u64,
        destination: &str,
        cx: &mut Context<Self>,
    ) {
        let (Some(owner), Some(target)) = (self.file_target(), self.attachment_target()) else {
            return;
        };
        let Some(item) = self
            .workspace
            .attachments
            .get(&id)
            .and_then(|f| f.items.iter().find(|i| i.key == key))
        else {
            return;
        };
        let files = &self.workspace.files;
        if owner.0 != id
            || files.target != Some(owner)
            || generation != files.generation
            || files.pending
            || files.upload.is_some()
            || !matches!(item.state, FileState::Local(_))
            || self.access() == PermissionMode::ReadOnly
            || files
                .folder
                .as_ref()
                .and_then(|f| f.child_path(&item.name).ok())
                .as_deref()
                != Some(destination)
        {
            self.notify_error("当前目录或权限已变化，请重新核对上传目标。");
            return;
        }
        let file = item.file.clone();
        let name = item.name.clone();
        if let Some(task) = self.schedule_file(owner, file, name, true, cx) {
            self.workspace.error = None;
            if let Some(files) = self.workspace.attachments.get_mut(&id) {
                files.settle(
                    key,
                    FileState::Upload {
                        task,
                        path: destination.into(),
                        target,
                    },
                );
            }
        } else {
            self.notify_error("无法启动上传，请刷新远程目录后重试。")
        }
    }
    fn file_row(
        &self,
        id: SessionId,
        item: &Item,
        p: &OpsPalette,
        panel: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let l = self.lang();
        let key = item.key;
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(p.text(12.))
            .min_w(px(0.))
            .child(Icon::File.tinted(14., p.fg_muted))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .child(item.name.clone()),
            );
        let mut section = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(3.))
            .rounded_md()
            .bg(p.surface2)
            .p(px(6.));
        let mut detail = None;
        let mut fraction = None;
        let mut warning = false;
        let mut cancel = None;
        match &item.state {
            FileState::Reading => row = row.child(l.pick("正在读取…", "Reading…")),
            FileState::Text(data) => {
                row = row.child(format!(
                    "{} · {}",
                    size_label(data.len() as u64),
                    l.pick("文本", "Text")
                ));
                if panel {
                    detail = Some(data.chars().take(600).collect::<String>())
                }
            }
            FileState::Error(e) => {
                warning = true;
                detail = Some(e.clone());
                row = row.child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("retry-{panel}-{key}"))
                        .child(l.pick("重试", "Retry"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.cancel_send_intent(id);
                            a.load_item(id, key, cx);
                        })),
                );
            }
            FileState::Local(bytes) => {
                row = row.child(size_label(*bytes));
                let files = &self.workspace.files;
                let gen = files.generation;
                if self.access() == PermissionMode::ReadOnly {
                    detail = Some(
                        l.pick(
                            "非文本或较大附件需上传，当前对话为只读。",
                            "Uploading requires write access.",
                        )
                        .into(),
                    );
                    row = row.child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("access-{panel}-{key}"))
                            .child(l.pick("权限", "Access"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.show_inspector(AuxTab::Access, cx)
                            })),
                    );
                } else if let Some(dest) = files
                    .folder
                    .as_ref()
                    .filter(|_| {
                        files.target.is_some()
                            && files.target == self.file_target()
                            && !files.pending
                            && files.upload.is_none()
                    })
                    .and_then(|f| f.child_path(&item.name).ok())
                {
                    let exists = files.entries.iter().any(|e| e.name == item.name);
                    detail = Some(if exists {
                        format!("已存在同名文件，请切换目录 · {dest}")
                    } else {
                        format!("{} → {dest}", l.pick("上传后仅发送路径", "Send path only"))
                    });
                    if !exists {
                        row = row.child(
                            button(p, ButtonKind::Secondary)
                                .id(format!("up-{panel}-{key}"))
                                .child(l.pick("确认上传", "Upload"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.start_attachment_upload(id, key, gen, &dest, cx)
                                })),
                        );
                    }
                    row = row.child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("dir-{panel}-{key}"))
                            .child(l.pick("更换目录", "Folder"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.show_inspector(AuxTab::Files, cx)
                            })),
                    );
                } else {
                    let connected = self.file_target().is_some();
                    row = row.child(
                        button(p, ButtonKind::Secondary)
                            .id(format!("choose-dir-{panel}-{key}"))
                            .child(if connected {
                                l.pick("选择上传目录", "Folder")
                            } else {
                                l.pick("连接服务器", "Connect")
                            })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.show_inspector(
                                    if connected {
                                        AuxTab::Files
                                    } else {
                                        AuxTab::Server
                                    },
                                    cx,
                                )
                            })),
                    );
                }
            }
            FileState::Upload { task, .. } => {
                cancel = Some(*task);
                let progress = self
                    .model
                    .task(*task)
                    .and_then(|s| s.progress)
                    .unwrap_or(0.);
                fraction = Some(progress);
                row = row.child(format!(
                    "{} {:.0}%",
                    l.pick("上传中", "Uploading"),
                    progress * 100.
                ));
            }
            FileState::Remote { path, target } => {
                warning = self.attachment_target().as_ref() != Some(target);
                row = row.child(if warning {
                    l.pick("其他服务器", "Different server")
                } else {
                    l.pick("已上传", "Uploaded")
                });
                detail = Some(path.clone());
            }
        }
        row = row.child(
            icon_button(p)
                .id(format!("detach-{panel}-{key}"))
                .tooltip(crate::gpui_chrome::hint(
                    p,
                    if cancel.is_some() {
                        l.pick("取消上传", "Cancel upload")
                    } else {
                        l.pick("移除引用，保留文件", "Detach only")
                    },
                ))
                .motion_icon(Icon::Close, 14., p.icon())
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    a.cancel_send_intent(id);
                    if let Some(task) = cancel {
                        a.cancel_task(task, cx);
                        return;
                    }
                    if let Some(f) = a.workspace.attachments.get_mut(&id) {
                        f.items.retain(|i| i.key != key);
                        if f.items.is_empty() {
                            a.workspace.attachments.remove(&id);
                        }
                    }
                    a.workspace.error = None;
                    cx.notify();
                })),
        );
        section = section.child(row);
        if let Some(t) = detail {
            let info = div()
                .min_w(px(0.))
                .text_size(p.text(11.5))
                .text_color(if warning { p.warning } else { p.fg_muted });
            section = section.child(if panel {
                info.child(t)
            } else {
                div().child(
                    info.id(format!("info-{key}"))
                        .truncate()
                        .tooltip(crate::gpui_chrome::hint(p, &t))
                        .child(t),
                )
            })
        }
        if let Some(progress) = fraction {
            section = section.child(progress_bar(p, progress, p.accent))
        }
        section
    }
    pub(crate) fn composer_notices(&self, p: &OpsPalette, cx: &mut Context<Self>) -> AnyElement {
        let mut el = div().w_full().flex().flex_col().gap(px(4.));
        let l = self.lang();
        if let Some(id) = self.chat.current_session {
            if let Some(files) = self.workspace.attachments.get(&id) {
                let mut list = div()
                    .id(format!("composer-files-{id}"))
                    .max_h(px(108.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.));
                for i in &files.items {
                    list = list.child(self.file_row(id, i, p, false, cx))
                }
                el = el.child(list);
                if files.intent.is_some() {
                    el = el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_color(p.ai)
                            .text_size(p.text(12.))
                            .child(div().flex_1().min_w(px(0.)).child(l.pick(
                                "等待附件就绪，完成后自动发送",
                                "Waiting for files before sending",
                            )))
                            .child(
                                button(p, ButtonKind::Ghost)
                                    .id("cancel-file-send")
                                    .child(l.pick("取消发送", "Cancel send"))
                                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                        a.cancel_send_intent(id);
                                        cx.notify()
                                    })),
                            ),
                    )
                }
            }
        }
        if let Some(err) = &self.workspace.error {
            el = el.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.danger)
                    .child(err.clone()),
            );
        }
        el.into_any_element()
    }
    pub(crate) fn file_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut view=div().flex().flex_col().gap(px(10.)).text_size(p.text(12.5))
            .child(button(&p,ButtonKind::Secondary).id("panel-attach").motion_icon(Icon::Paperclip,15.,p.icon())
                .child(l.pick("添加附件","Attach files")).on_click(cx.listener(|a,_:&ClickEvent,_,cx|a.choose_attachment(cx))))
            .child(div().text_color(p.fg_muted).child(l.pick("最多 8 个文件。UTF-8 文本合计 64 KiB 以内随消息发送。压缩包和其他文件需确认上传，只发送服务器路径。移除引用不会删除服务器文件。","Up to 8 files. Text up to 64 KiB total travels with the request. Upload other files explicitly to share server paths. Detaching keeps remote files.")));
        if let Some(id) = self.chat.current_session {
            if let Some(files) = self.workspace.attachments.get(&id) {
                for item in &files.items {
                    view = view.child(self.file_row(id, item, &p, true, cx))
                }
            }
        }
        view.into_any_element()
    }
}
