use super::*;
use crate::{gpui_app::AuxTab, gpui_transfers::size_label};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Div};
use rust_ops_agent::PermissionMode;
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::OpsPalette,
    widgets::{button, icon_button, progress_bar, ButtonKind},
};

use crate::file_icons::{filename, name_parts};

fn pending_uploads(items: &[Item]) -> (usize, u64) {
    items.iter().fold((0, 0u64), |(count, size), item| {
        if let FileState::Local(bytes) = item.state {
            (count + 1, size.saturating_add(bytes))
        } else {
            (count, size)
        }
    })
}

#[derive(Debug, PartialEq)]
enum Preparation {
    DifferentTarget,
    Failed,
    Local,
    Busy,
}

fn preparation(items: &[Item], target: Option<&Target>, active: bool) -> Option<Preparation> {
    if items.iter().any(|i|matches!(&i.state,FileState::Remote{target:owner,..} | FileState::Upload{target:owner,..} if Some(owner)!=target)){
        Some(Preparation::DifferentTarget)
    } else if items.iter().any(|i| matches!(i.state, FileState::Error(_))) {
        Some(Preparation::Failed)
    } else if items.iter().any(|i| matches!(i.state, FileState::Local(_))) {
        Some(Preparation::Local)
    } else if active && items.iter().any(|i| matches!(i.state, FileState::Reading|FileState::Upload{..})) {
        Some(Preparation::Busy)
    } else {
        None
    }
}

fn attachment_icon(item: &Item, size: f32, p: &OpsPalette) -> AnyElement {
    if let Some(Part::Media {
        pictures: Some(pictures),
        ..
    }) = item.part()
    {
        return div()
            .size(p.text(size))
            .rounded(px(6.))
            .overflow_hidden()
            .bg(p.content)
            .border_1()
            .border_color(p.hairline)
            .flex_none()
            .child(
                gpui::img(pictures.thumbnail.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            )
            .into_any_element();
    }
    crate::file_icons::file(&item.name, (size - 6.) * p.scale, p)
}

impl DesktopApp {
    fn route_controls(
        &self,
        id: SessionId,
        item: &Item,
        p: &OpsPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let l = self.lang();
        let key = item.key;
        let mut row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .w_full()
            .gap(px(3.))
            .p(px(3.))
            .bg(p.surface2)
            .rounded(px(7.));
        for (route, hint) in [
            (
                Route::Chat,
                l.pick(
                    "仅将附件内容随本次对话发送，不上传到服务器",
                    "Include in this chat without uploading to the server",
                ),
            ),
            (
                Route::Server,
                l.pick(
                    "上传后只发送远程路径",
                    "Upload and share the remote path only",
                ),
            ),
            (
                Route::Both,
                l.pick(
                    "上传后，将附件内容和服务器路径一起发到对话",
                    "Upload and send the content and path to the model",
                ),
            ),
        ] {
            let selected = item.route == route;
            let label = route.label(l);
            row = row.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("destination-{key}-{route:?}"))
                    .flex_1()
                    .min_w(px(if route == Route::Both { 106. } else { 74. }))
                    .justify_center()
                    .px(px(6.))
                    .py(px(3.))
                    .text_size(p.text(12.))
                    .tooltip(crate::gpui_chrome::hint(p, hint))
                    .when(selected, |d| {
                        d.bg(p.surface1).text_color(p.accent).shadow_sm()
                    })
                    .child(label)
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.switch_attachment(id, key, route, cx)
                    })),
            );
        }
        row
    }
    /// Button, Enter and the queue share the same next step. This only navigates,
    /// it never grants access or starts a transfer.
    pub(crate) fn attachment_step(&self) -> Option<(AuxTab, &'static str)> {
        let files = self
            .workspace
            .attachments
            .get(&self.chat.current_session?)?;
        let l = self.lang();
        let reason = preparation(
            &files.items,
            self.attachment_target().as_ref(),
            self.chat.active_in_current(),
        )?;
        let label = match reason {
            Preparation::DifferentTarget => l.pick(
                "请移除其他服务器的附件或切回原服务器",
                "Review attachments from a different server",
            ),
            Preparation::Failed => l.pick(
                "查看失败的附件并重试或移除",
                "Retry or remove failed attachments",
            ),
            Preparation::Busy => l.pick(
                "查看上传进度，就绪后可排队",
                "Check progress before queuing",
            ),
            Preparation::Local => {
                if let Some(setup) = self.upload_setup() {
                    return Some(setup);
                }
                l.pick("核对附件并确认上传", "Review and confirm uploads")
            }
        };
        Some((AuxTab::Attachments, label))
    }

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
            || files.renaming.is_some()
            || target.0 != owner.1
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
        let Some(file) = item.origin.local().cloned() else {
            return;
        };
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
        }
    }

    // Connection, permission and directory are conversation-wide. Keep upload
    // confirmation, collisions, progress, retry and cancellation per file.
    fn upload_setup(&self) -> Option<(AuxTab, &'static str)> {
        let l = self.lang();
        let Some(target) = self.file_target() else {
            return Some((AuxTab::Server, l.pick("连接服务器", "Connect")));
        };
        if self.access() == PermissionMode::ReadOnly {
            return Some((AuxTab::Access, l.pick("需写入权限", "Write access")));
        }
        let files = &self.workspace.files;
        if files.target != Some(target) || files.folder.is_none() {
            return Some((AuxTab::Files, l.pick("选择目录", "Folder")));
        }
        None
    }

    fn attachment_rows(
        &self,
        id: SessionId,
        items: &[Item],
        panel: bool,
        p: &OpsPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let setup = self.upload_setup();
        let mut list = div()
            .w_full()
            .min_w_0()
            .flex()
            .gap(px(if panel { 10. } else { 6. }))
            .when(panel, |d| d.flex_col().flex_none())
            .when(!panel, |d| {
                d.flex_wrap().items_start().max_h(px(26. + 84. * p.scale))
            });
        let (count, total) = pending_uploads(items);
        let shared = setup.filter(|_| count > 1);
        let motion = self.motion_enabled(cx);
        for item in items {
            let row = self.file_row(id, item, p, panel, shared.is_some(), cx);
            if panel {
                list = list.child(row);
            } else {
                list = list.child(rust_ops_ui::motion::enter_slide(
                    format!("attach-chip-{id}-{}", item.key),
                    0.,
                    4.,
                    std::time::Duration::from_millis(140),
                    motion,
                    row,
                ));
            }
        }
        let mut view = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(if panel { 8. } else { 4. }));
        if let Some((tab, label)) = shared {
            let l = self.lang();
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(p.fg_muted)
                    .text_size(p.text(11.5))
                    .line_height(p.text(17.))
                    .child(Icon::TransferQueue.tinted(14., p.fg_muted))
                    .child(div().min_w_0().truncate().child(format!(
                        "{count}{} · {}",
                        l.pick(" 个待上传文件", " files pending"),
                        size_label(total)
                    )))
                    .child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("shared-upload-{panel}-{id}"))
                            .flex_none()
                            .py(px(1.))
                            .px(px(4.))
                            .text_size(p.text(11.5))
                            .line_height(p.text(17.))
                            .text_color(p.accent)
                            .child(label)
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.chat.current_session == Some(id) {
                                    a.show_inspector(tab, cx);
                                }
                            })),
                    ),
            );
        }
        if count > 0 && setup.is_none() {
            if let Some(folder) = self.workspace.files.folder.as_ref() {
                let dest = format!(
                    "{}  {}",
                    self.lang().pick("上传至", "Upload to"),
                    folder.path()
                );
                view = view.child(
                    div()
                        .flex_none()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .id(format!("upload-destination-{panel}-{id}"))
                        .cursor_pointer()
                        .tooltip(crate::gpui_chrome::hint(p, &dest))
                        .text_size(p.text(11.5))
                        .text_color(p.fg_muted)
                        .child(Icon::Folder.symbol(13., p.fg_muted))
                        .child(div().min_w_0().truncate().child(dest))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.chat.current_session == Some(id) {
                                a.show_inspector(AuxTab::Files, cx);
                            }
                        })),
                );
            }
        }
        if panel {
            view.child(list)
        } else {
            view.child(list.id(format!("composer-files-{id}")).overflow_y_scroll())
        }
    }

    fn file_row(
        &self,
        id: SessionId,
        item: &Item,
        p: &OpsPalette,
        panel: bool,
        shared_setup: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let l = self.lang();
        let key = item.key;
        let mut row = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(if panel { 6. } else { 3. }))
            .text_size(p.text(if panel { 12. } else { 11.5 }))
            .line_height(p.text(17.))
            .text_color(p.fg_muted)
            .when(panel, |d| d.flex_wrap().w_full())
            .when(!panel, |d| d.whitespace_nowrap().overflow_hidden());
        let action = |label: &str, kind| {
            button(p, if panel { kind } else { ButtonKind::Ghost })
                .id(format!("{label}-{panel}-{key}"))
                .flex_none()
                .when(!panel, |d| {
                    d.px(px(3.))
                        .py(px(0.))
                        .line_height(p.text(17.))
                        .text_size(p.text(11.5))
                        .text_color(p.accent)
                })
        };
        if !panel && item.adjustable() {
            let route = item.route;
            let label = route.label(l);
            row = row.child(
                action("route", ButtonKind::Ghost)
                    .aria_label(l.pick("更改附件去向", "Change destination"))
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        l.pick("更改附件去向", "Choose chat, server or both"),
                    ))
                    .gap(px(2.))
                    .child(label)
                    .motion_icon(Icon::Down, 10., p.icon())
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.attachment_menu_at(w.mouse_position(), id, key, route, cx)
                    })),
            );
        }
        let mut detail = None;
        let mut fraction = None;
        let mut warning = false;
        let mut cancel = None;
        match &item.state {
            FileState::Reading => row = row.child(l.pick("正在读取…", "Reading…")),
            FileState::Model(part) => {
                let size = size_label(part.original_size());
                row = row.child(div().min_w_0().truncate().child(size));
                if panel {
                    detail = Some(l.pick(
                        "附件仅用于本次对话，不上传到服务器。发送前请确认内容不含敏感信息。",
                        "Included in this chat only. Check for sensitive information before sending."
                    ).to_string());
                }
                if matches!(part, Part::Text(_)) && panel {
                    row = row.child(
                        action("preview", ButtonKind::Ghost)
                            .child(l.pick("预览", "Preview"))
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                if let Some(files) = app.workspace.attachments.get_mut(&id) {
                                    files.preview = Some(key);
                                    cx.notify();
                                }
                            })),
                    );
                }
            }
            FileState::Error(e) => {
                warning = true;
                detail = Some(e.clone());
                row = row.child(div().text_color(p.danger).child(l.pick("失败", "Failed")));
                if !matches!(item.origin, Origin::Server) {
                    row = row.child(
                        action("retry", ButtonKind::Ghost)
                            .child(l.pick("重试", "Retry"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.cancel_send_intent(id);
                                a.load_item(id, key, cx);
                            })),
                    );
                }
            }
            FileState::Local(bytes) => {
                let size = size_label(*bytes);
                let with_size =
                    |row: Div| row.child(div().min_w_0().truncate().child(size.clone()));
                let files = &self.workspace.files;
                let gen = files.generation;
                if let Some((tab, label)) = self.upload_setup() {
                    if tab == AuxTab::Access && !shared_setup {
                        detail = Some(
                            l.pick(
                                "上传文件需要写入权限，当前对话为只读。",
                                "Uploading requires write access.",
                            )
                            .into(),
                        );
                    }
                    if shared_setup {
                        let suffix = name_parts(&item.name).1.trim_start_matches('.');
                        row = row.child(if suffix.is_empty() {
                            size
                        } else {
                            format!("{} · {size}", suffix.to_ascii_uppercase())
                        });
                    } else {
                        row = with_size(row).child(
                            action("setup", ButtonKind::Ghost)
                                .child(label)
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if a.chat.current_session == Some(id) {
                                        a.show_inspector(tab, cx)
                                    }
                                })),
                        );
                    }
                } else if files.pending || files.upload.is_some() || files.renaming.is_some() {
                    row = row.child(if files.renaming.is_some() {
                        l.pick("请先完成重命名", "Finish renaming first")
                    } else if files.pending {
                        l.pick("正在读取目录…", "Loading folder…")
                    } else {
                        l.pick("等待上传完成", "Waiting for upload")
                    });
                } else if let Some(dest) = files
                    .folder
                    .as_ref()
                    .and_then(|f| f.child_path(&item.name).ok())
                {
                    let exists = files.entries.iter().any(|e| e.name == item.name);
                    warning = exists;
                    detail = Some(if exists {
                        format!(
                            "{} · {dest}",
                            l.pick(
                                "已存在同名文件，请切换目录",
                                "File exists, choose another folder"
                            )
                        )
                    } else {
                        format!(
                            "{} → {dest}",
                            if item.route == Route::Both {
                                l.pick("上传后同时发送内容与路径", "Share content and path")
                            } else {
                                l.pick("上传后仅发送路径", "Send path only")
                            }
                        )
                    });
                    if panel {
                        row = with_size(row);
                    } else if exists {
                        row = row.child(
                            div()
                                .text_color(p.warning)
                                .child(l.pick("同名文件", "File exists")),
                        );
                    }
                    if !exists {
                        row = row.child(
                            action("up", ButtonKind::Secondary)
                                .tooltip(crate::gpui_chrome::hint(
                                    p,
                                    detail.as_deref().unwrap_or_default(),
                                ))
                                .child(l.pick("确认上传", "Upload"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.start_attachment_upload(id, key, gen, &dest, cx)
                                })),
                        );
                    }
                    row = row.child(
                        action("dir", ButtonKind::Ghost)
                            .child(l.pick("更换目录", "Folder"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.show_inspector(AuxTab::Files, cx)
                            })),
                    );
                } else {
                    warning = true;
                    detail = Some(
                        l.pick(
                            "此文件名不适用于当前目录。",
                            "Invalid filename for this folder.",
                        )
                        .into(),
                    );
                    row = row.child(
                        div()
                            .text_color(p.warning)
                            .child(l.pick("文件名无效", "Invalid filename")),
                    );
                }
            }
            FileState::Upload { task, path, .. } => {
                detail = Some(path.clone());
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
                    if item.route == Route::Both {
                        l.pick("已上传 · 已附到对话", "Uploaded + chat")
                    } else if matches!(item.origin, Origin::Server) {
                        l.pick("服务器文件 · 仅发路径", "Server file · path only")
                    } else {
                        l.pick("已上传 · 仅发路径", "Uploaded · path only")
                    }
                });
                detail = Some(path.clone());
            }
        }
        let remove_label = if cancel.is_some() {
            l.pick("取消上传", "Cancel upload")
        } else {
            l.pick("移除引用，保留文件", "Detach only")
        };
        let remove = icon_button(p)
            .id(format!("detach-{panel}-{key}"))
            .aria_label(remove_label)
            .flex_none()
            .when(!panel, |d| {
                d.size(px(21.)).p(px(0.)).justify_center().rounded_full()
            })
            .tooltip(crate::gpui_chrome::hint(p, remove_label))
            .motion_icon(Icon::Close, if panel { 14. } else { 12. }, p.icon())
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
            }));
        let label_text = crate::attachments::sent::display_name(&item.name, l).into_owned();
        let has_thumb = matches!(
            item.part(),
            Some(Part::Media {
                pictures: Some(_),
                ..
            })
        );
        let name = div()
            .id(format!("attach-name-{panel}-{key}"))
            .min_w_0()
            .text_color(p.fg)
            .text_size(p.text(12.5))
            .line_height(p.text(18.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(filename(&label_text));
        let section = div()
            .flex_none()
            .min_w_0()
            .flex()
            .border_1()
            .border_color(p.hairline);
        if !panel {
            let hint = match detail {
                Some(text) => format!("{label_text}\n{text}"),
                None => label_text.clone(),
            };
            return section
                .relative()
                .w(p.text(
                    if item.adjustable() && matches!(item.state, FileState::Local(_)) {
                        252.
                    } else if shared_setup && matches!(item.state, FileState::Local(_)) {
                        182.
                    } else if has_thumb {
                        178.
                    } else {
                        196.
                    },
                ))
                .max_w_full()
                .items_center()
                .rounded(px(10.))
                .bg(p.surface2)
                .gap(px(7.))
                .pl(px(if has_thumb { 6. } else { 8. }))
                .pr(px(4.))
                .py(px(if has_thumb { 5. } else { 4. }))
                .child(attachment_icon(item, if has_thumb { 40. } else { 32. }, p))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            name.cursor_pointer()
                                .role(gpui::Role::Button)
                                .aria_label(format!(
                                    "{} · {}",
                                    l.pick("查看附件详情", "View attachment details"),
                                    label_text
                                ))
                                .tooltip(crate::gpui_chrome::hint(p, &hint))
                                .hover(move |d| d.text_color(p.accent))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if a.chat.current_session == Some(id) {
                                        a.show_inspector(AuxTab::Attachments, cx)
                                    }
                                })),
                        )
                        .child(row),
                )
                .child(remove)
                .when_some(fraction, |d, value| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(1.))
                            .left(px(8.))
                            .right(px(8.))
                            .child(progress_bar(p, value, p.accent).h(px(2.))),
                    )
                });
        }
        section
            .w_full()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(p.surface1)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(6.))
                    .child(attachment_icon(item, if has_thumb { 42. } else { 28. }, p))
                    .child(
                        name.flex_1()
                            .tooltip(crate::gpui_chrome::hint(p, &label_text)),
                    )
                    .child(remove),
            )
            .when(item.adjustable(), |el| {
                el.child(self.route_controls(id, item, p, cx))
            })
            .child(row)
            .when_some(detail, |d, t| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .text_size(p.text(11.5))
                        .text_color(if warning { p.warning } else { p.fg_muted })
                        .child(t),
                )
            })
            .when_some(fraction, |d, value| {
                d.child(progress_bar(p, value, p.accent))
            })
    }
    pub(crate) fn composer_attachments(
        &self,
        p: &OpsPalette,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let id = self.chat.current_session?;
        let files = self.workspace.attachments.get(&id)?;
        if files.items.is_empty() {
            return None;
        }
        let mut el = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pt(px(10.))
            .px(px(12.));
        let l = self.lang();
        el = el.child(self.attachment_rows(id, &files.items, false, p, cx));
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
        Some(el)
    }

    pub(crate) fn file_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let Some(id) = self.chat.current_session else {
            return div()
                .text_color(p.fg_muted)
                .child(l.pick("请先新建或选择对话", "Start or select a conversation first"))
                .into_any_element();
        };
        let items = self
            .workspace
            .attachments
            .get(&id)
            .map(|f| f.items.as_slice())
            .unwrap_or_default();
        let upload = div()
            .id("panel-attach")
            .aria_label(l.pick("选择要上传的文件", "Choose files to upload"))
            .w_full()
            .flex_none()
            .min_h(px(if items.is_empty() { 176. } else { 128. }))
            .py(px(16.))
            .px(px(12.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .rounded(px(12.))
            .border_1()
            .border_dashed()
            .border_color(p.line)
            .bg(p.surface2)
            .cursor_pointer()
            .hover(move |d| d.bg(p.accent_soft).border_color(p.accent))
            .active(move |d| d.border_color(p.accent).opacity(0.82))
            .drag_over::<gpui::ExternalPaths>(move |d, _, _, _| {
                d.bg(p.accent_soft).border_color(p.accent)
            })
            .child(Icon::Upload.symbol(24., p.accent))
            .child(
                div()
                    .text_size(p.text(14.))
                    .text_color(p.fg)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(l.pick("上传到服务器", "Upload to server")),
            )
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick(
                        "拖入或点击选择，上传后仅发送服务器路径",
                        "Drop or browse. Only server paths are shared.",
                    )),
            )
            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                if a.chat.current_session == Some(id) {
                    a.choose_attachment(true, cx)
                }
            }));
        let mut view = div()
            .w_full()
            .min_w(px(0.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(p.text(12.5))
            .child(upload)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(format!(
                        "{}  {} / {}",
                        l.pick("对话附件", "Attachments"),
                        items.len(),
                        MAX_FILES
                    )))
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("panel-attach-text")
                            .motion_icon(Icon::File, 14., p.icon())
                            .child(l.pick("添加到对话", "Add to chat"))
                            .tooltip(crate::gpui_chrome::hint(
                                &p,
                                l.pick(
                                    "随本轮发送图片、PDF 或文本，不上传到服务器。",
                                    "Send images, PDFs or text directly to the model.",
                                ),
                            ))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.chat.current_session == Some(id) {
                                    a.choose_attachment(false, cx)
                                }
                            })),
                    ),
            );
        if items.is_empty() {
            view = view.child(div().text_color(p.fg_muted).child(l.pick(
                "粘贴或拖入聊天框的文件默认仅用于对话，可单独更改去向。",
                "Files pasted or dropped in chat default to chat only. Choose a destination for each file.",
            )));
        }
        if !items.is_empty() {
            view = view.child(self.attachment_rows(id, items, true, &p, cx));
        }
        view.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_total_excludes_inline_text_failed_reads_and_uploads_in_progress() {
        let items = [
            FileState::Local(57),
            FileState::Local(103),
            FileState::Error("failed".into()),
            FileState::Model(Part::Text("inline".into())),
            FileState::Reading,
            FileState::Upload {
                task: TaskId::new(),
                path: "/srv/tmp".into(),
                target: Target(ServerId::new(), "test".into(), 22, "demo".into()),
            },
        ]
        .map(|state| Item {
            key: Uuid::new_v4(),
            name: "test.zip".into(),
            route: Route::Server,
            also: None,
            origin: Origin::Upload("test.zip".into()),
            state,
        });
        assert_eq!(pending_uploads(&items), (2, 160));
        assert_eq!(pending_uploads(&items[2..]), (0, 0));
    }

    #[test]
    fn keeps_original_suffix_visible_without_reserving_space_for_long_or_hidden_names() {
        assert_eq!(
            name_parts("一份特别长的工作表.2026.XLSX"),
            ("一份特别长的工作表.2026", ".XLSX")
        );
        assert_eq!(name_parts("archive.tar.gz"), ("archive.tar", ".gz"));
        for file in ["README", ".env", "file.", "file.unusuallylong", "文件.原稿"] {
            assert_eq!(name_parts(file), (file, ""));
        }
    }
}

#[test]
fn preparation_preserves_automatic_send_only_for_pending_transfers_in_idle_chat() {
    let make = |state| Item {
        key: Uuid::new_v4(),
        name: "docs.zip".into(),
        route: Route::Server,
        also: None,
        origin: Origin::Server,
        state,
    };
    let server = Target(ServerId::new(), "example.invalid".into(), 22, "work".into());
    let mut items = vec![make(FileState::Reading)];
    assert_eq!(preparation(&items, None, false), None);
    assert_eq!(preparation(&items, None, true), Some(Preparation::Busy));
    items.push(make(FileState::Local(14)));
    assert_eq!(preparation(&items, None, false), Some(Preparation::Local));
    items.push(make(FileState::Error("failed".into())));
    assert_eq!(preparation(&items, None, false), Some(Preparation::Failed));
    items.push(make(FileState::Remote {
        path: "/tmp/report".into(),
        target: server.clone(),
    }));
    assert_eq!(
        preparation(&items, None, false),
        Some(Preparation::DifferentTarget)
    );
    assert_eq!(preparation(&items[3..], Some(&server), true), None);
}
