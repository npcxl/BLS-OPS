//! Native workspace views backed by the existing SSH service and task snapshots.
mod files_status;
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    gpui_picker::Picker,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, FontWeight};
use rust_ops_common::{
    events::ServerConnectionState,
    ids::{ServerId, SessionId},
};
use rust_ops_ssh::{RemoteFileContent, RemoteFileEntry, KIND_DIRECTORY, KIND_FILE};
use rust_ops_ui::{
    icons::{Icon, IconInk, MotionIcon},
    theme::mono_font,
    widgets::{button, icon_button, ButtonKind},
};

#[derive(Default)]
pub(crate) struct FilesState {
    pub(crate) generation: u64,
    pub(crate) target: Option<(SessionId, ServerId)>,
    pub(crate) pending: bool,
    reader: Option<tokio::task::AbortHandle>,
    request: Option<(Option<String>, bool)>,
    pub(crate) folder: Option<rust_ops_ssh::TransferFolder>,
    pub(crate) upload: Option<std::path::PathBuf>,
    pub(crate) entries: Vec<RemoteFileEntry>,
    pub(crate) preview: Option<FilePreview>,
    pub(crate) error: Option<String>,
    pub(crate) page: usize,
    pub(crate) reverse: bool,
    pub(crate) show_filter: bool,
}

impl FilesState {
    pub fn scroll_key(&self) -> String {
        format!(
            "{}-{}-{}",
            self.generation,
            self.page,
            self.preview.is_some()
        )
    }
    fn stop_read(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
        self.pending = false;
        self.request = None;
    }
    pub fn clear(&mut self) {
        self.stop_read();
        *self = Self {
            generation: self.generation,
            ..Self::default()
        };
    }
}

const PREVIEW_LIMIT: u64 = rust_ops_ssh::MAX_EDIT_BYTES;

pub(crate) enum FilePreview {
    Loaded(RemoteFileContent),
    TooLarge(RemoteFileEntry),
}

enum FileView {
    Directory(rust_ops_ssh::TransferFolder, Vec<RemoteFileEntry>),
    File(RemoteFileContent),
}

fn entry_details(entry: &RemoteFileEntry) -> String {
    let size = crate::gpui_transfers::size_label(entry.size);
    if entry.kind == KIND_FILE {
        if let Some(time) = entry
            .modified_at
            .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        {
            return format!(
                "{size} · {}",
                time.with_timezone(&chrono::Local).format("%Y/%m/%d %H:%M")
            );
        }
    }
    size
}

fn breadcrumbs(path: &str) -> Vec<(String, String)> {
    let mut components = vec![("/".to_owned(), "/".to_owned())];
    let mut dir = String::new();
    for part in path.split('/').filter(|s| !s.is_empty()) {
        dir.push('/');
        dir.push_str(part);
        components.push((part.to_owned(), dir.clone()));
    }
    components
}

fn parent_dir(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .filter(|s| !s.is_empty())
        .unwrap_or("/")
        .to_owned()
}

impl DesktopApp {
    pub(crate) fn show_inspector(&mut self, tab: AuxTab, cx: &mut Context<Self>) {
        // The first visible pane can be restored by config before any tab click.
        if self.config.ui.right_panel_visible {
            if let Some(id) = self.chat.current_session {
                if self.workspace.panels.last(id).is_none() {
                    self.workspace.panels.show(id, self.aux_tab);
                }
            }
        }
        self.aux_tab = tab;
        self.config.ui.right_panel_visible = true;
        self.persist_config();
        self.refresh_inspector(cx);
        cx.notify();
    }

    pub(crate) fn refresh_inspector(&mut self, cx: &mut Context<Self>) {
        if !self.config.ui.right_panel_visible {
            return;
        }
        if let Some(id) = self.chat.current_session {
            self.workspace.panels.show(id, self.aux_tab);
        }
        if self.aux_tab == AuxTab::Monitor {
            self.sample_tick(cx);
        }
        if self.aux_tab == AuxTab::Logs {
            self.open_logs(cx);
        }
        if self.aux_tab == AuxTab::Files && self.workspace.files.target.is_none() {
            self.load_remote(None, false, cx);
        }
    }

    pub(crate) fn file_target(&self) -> Option<(SessionId, ServerId)> {
        let server = self.selected_server?;
        if !matches!(
            self.server_states.get(&server),
            Some(ServerConnectionState::Connected { .. })
        ) {
            return None;
        }
        Some((self.chat.current_session?, server))
    }

    pub(crate) fn load_remote(&mut self, path: Option<String>, file: bool, cx: &mut Context<Self>) {
        let Some(target) = self.file_target() else {
            return;
        };
        let Some(handle) = self.runtime.handle() else {
            return;
        };
        let service = self.server_service.clone();
        let files = &mut self.workspace.files;
        if files.target != Some(target) {
            files.clear();
        }
        files.target = Some(target);
        files.error = None;
        files.stop_read();
        let generation = files.generation;
        if file {
            if let Some(large) = files
                .entries
                .iter()
                .find(|entry| Some(&entry.path) == path.as_ref() && entry.size > PREVIEW_LIMIT)
            {
                files.preview = Some(FilePreview::TooLarge(large.clone()));
                cx.notify();
                return;
            }
        }
        files.pending = true;
        files.request = Some((path.clone(), file));
        let timeout_label = self.lang().pick(
            "读取超时，请检查连接后重试",
            "Read timed out. Check the connection and retry.",
        );
        let task = handle.spawn(async move {
            tokio::time::timeout(std::time::Duration::from_secs(20), async move {
                if file {
                    service
                        .read_file(target.1, path.as_deref().unwrap_or_default(), PREVIEW_LIMIT)
                        .await
                        .map(FileView::File)
                } else {
                    service
                        .sessions
                        .browse_folder(&crate::server_service::server_session_key(target.1), path)
                        .await
                        .map(|(path, entries)| FileView::Directory(path, entries))
                }
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|_| Err(timeout_label.to_owned()))
        });
        self.workspace.files.reader = Some(task.abort_handle());
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                if app.file_target() != Some(target) || app.workspace.files.generation != generation
                {
                    return;
                }
                let files = &mut app.workspace.files;
                files.pending = false;
                files.reader = None;
                if result.is_ok() {
                    files.request = None;
                }
                match result {
                    Ok(FileView::Directory(dir, entries)) => {
                        if files.folder.as_ref().map(|f| f.path()) != Some(dir.path()) {
                            app.workspace
                                .transfers
                                .query
                                .update(cx, |input, cx| input.reset_text(cx));
                        }
                        files.folder = Some(dir);
                        files.entries = entries;
                        files.page = 0;
                        files.preview = None;
                    }
                    Ok(FileView::File(data)) => {
                        if files
                            .entries
                            .iter()
                            .any(|entry| entry.path == data.path && entry.kind == KIND_FILE)
                        {
                            files.preview = Some(FilePreview::Loaded(data));
                        } else {
                            files.error =
                                Some("文件路径已变化，请刷新目录 / File path changed".into());
                        }
                    }
                    Err(err) => files.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_files(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        const PAGE: usize = 80;
        let p = self.palette();
        let l = self.lang();
        let files = &self.workspace.files;
        let mut panel = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(9.))
            .text_size(p.text(13.));
        if let Some(target) = self.chat.current_session.zip(self.selected_server) {
            if let Some((bar, editor)) = self.editor_workspace(target, width, cx) {
                panel = panel.child(bar);
                if let Some(view) = editor {
                    return panel.child(view).into_any_element();
                }
            }
        }
        let Some(target) = self.file_target() else {
            return panel
                .flex_1()
                .min_h(px(0.))
                .child(self.files_offline(cx))
                .into_any_element();
        };
        if files.target != Some(target) {
            return panel
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("files-load")
                        .child(l.pick("打开主目录", "Open home directory"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.load_remote(None, false, cx)
                        })),
                )
                .into_any_element();
        }
        let generation = files.generation;
        if let Some(summary) = self.transfer_summary(target, cx) {
            panel = panel.child(summary);
        }
        if let Some((path, file)) = &files.request {
            let dest = path.as_deref().unwrap_or("~");
            let pending = files.pending;
            let title = if !pending {
                l.pick("读取失败", "Read failed")
            } else if *file {
                l.pick("正在打开文件", "Opening file")
            } else if files.folder.as_ref().map(|f| f.path()) == Some(dest) {
                l.pick("正在刷新", "Refreshing")
            } else {
                l.pick("正在打开目录", "Opening folder")
            };
            let bar = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .when(pending, |d| {
                    d.child(crate::gpui_chat::activity_dots(&p, cx.reduce_motion()))
                })
                .child(title)
                .child(
                    div()
                        .id("read-path")
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .font(mono_font())
                        .text_color(p.fg)
                        .tooltip(crate::gpui_chrome::hint(&p, dest))
                        .child(dest.to_owned()),
                )
                .child(
                    button(&p, ButtonKind::Ghost)
                        .id("files-read-action")
                        .child(if pending {
                            l.pick("取消", "Cancel")
                        } else {
                            l.pick("重试", "Retry")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.file_target() != Some(target)
                                || a.workspace.files.generation != generation
                            {
                                return;
                            }
                            let state = &mut a.workspace.files;
                            if pending && state.pending {
                                state.stop_read();
                                cx.notify();
                            } else if !pending && !state.pending {
                                if let Some((path, file)) = state.request.clone() {
                                    a.load_remote(path, file, cx);
                                }
                            }
                        })),
                );
            panel = panel.child(
                div()
                    .px(px(10.))
                    .py(px(5.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(bar),
            );
        }
        if let Some(error) = &files.error {
            panel = panel.child(div().px(px(10.)).text_color(p.danger).child(error.clone()));
        }
        if files.request.is_some() && files.folder.is_none() {
            return panel.into_any_element();
        }
        if files.upload.is_some() {
            return panel
                .child(self.upload_prompt(target, cx))
                .into_any_element();
        }
        if let Some(preview) = &files.preview {
            let (path, size, body, logs) = match preview {
                FilePreview::Loaded(data) => (
                    &data.path,
                    data.size,
                    data.content.clone().unwrap_or_else(|| {
                        l.pick(
                            "二进制文件可下载到本地查看。",
                            "Download this binary file to view it locally.",
                        )
                        .to_owned()
                    }),
                    !data.binary,
                ),
                FilePreview::TooLarge(entry) => (
                    &entry.path,
                    entry.size,
                    l.pick(
                        "文件超过 128 KiB 预览上限。可完整下载，或打开日志查看最新内容。",
                        "Preview limit is 128 KiB. Download the file or follow recent log lines.",
                    )
                    .to_owned(),
                    true,
                ),
            };
            let name = path.rsplit('/').next().unwrap_or_default().to_owned();
            let log_path = path.clone();
            let copy_path = path.clone();
            return panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            icon_button(&p)
                                .id("files-back")
                                .child(l.pick("返回目录", "Back to files"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.workspace.files.preview = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_color(p.fg_subtle)
                                .child(crate::gpui_transfers::size_label(size)),
                        ),
                )
                .child(
                    div()
                        .font(mono_font())
                        .text_size(p.text(12.))
                        .child(path.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(4.))
                        .when(
                            matches!(preview,FilePreview::Loaded(data) if !data.binary),
                            |el| {
                                el.child(
                                    button(&p, ButtonKind::Primary)
                                        .id("preview-edit")
                                        .motion_icon(
                                            Icon::Compose,
                                            15.,
                                            IconInk::solid(p.on_accent),
                                        )
                                        .child(l.pick("编辑", "Edit"))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, w, cx| {
                                                if this.file_target() == Some(target)
                                                    && this.workspace.files.generation == generation
                                                {
                                                    this.open_editor(target, w, cx);
                                                }
                                            },
                                        )),
                                )
                            },
                        )
                        .child(
                            icon_button(&p)
                                .id("preview-download")
                                .motion_icon(Icon::Download, 15., p.icon())
                                .child(l.pick("下载", "Download"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.pick_download(target, generation, name.clone(), cx)
                                })),
                        )
                        .when(logs, |el| {
                            el.child(
                                icon_button(&p)
                                    .id("preview-live-log")
                                    .motion_icon(Icon::Pulse, 15., p.icon())
                                    .child(l.pick("日志", "Logs"))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if this.file_target() == Some(target)
                                            && this.workspace.files.generation == generation
                                        {
                                            this.follow_file(log_path.clone(), cx)
                                        }
                                    })),
                            )
                        })
                        .child(
                            icon_button(&p)
                                .id("preview-copy-path")
                                .motion_icon(Icon::Copy, 14., p.icon())
                                .child(l.pick("复制路径", "Copy path"))
                                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_path.clone(),
                                    ))
                                })),
                        ),
                )
                .child(
                    div()
                        .bg(p.code_bg)
                        .rounded_md()
                        .p(px(10.))
                        .font(mono_font())
                        .text_size(p.text(12.5))
                        .child(body),
                )
                .into_any_element();
        }
        let path = files.folder.as_ref().map(|f| f.path().to_owned());
        let filter = &self.workspace.transfers.query;
        let query = filter.read(cx).text().trim().to_lowercase();
        let mut entries: Vec<_> = files
            .entries
            .iter()
            .filter(|e| query.is_empty() || e.name.to_lowercase().contains(&query))
            .collect();
        if files.reverse {
            entries.reverse();
        }
        let Some(path) = path else {
            return panel
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("retry-files")
                        .motion_icon(Icon::Refresh, 14., p.icon())
                        .child(l.pick("打开主目录", "Open home directory"))
                        .on_click(
                            cx.listener(|a, _: &ClickEvent, _, cx| a.load_remote(None, false, cx)),
                        ),
                )
                .into_any_element();
        };
        let parent = parent_dir(&path);
        let toolbar = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(6.))
            .border_b_1()
            .border_color(p.line)
            .child(
                icon_button(&p)
                    .id("files-up")
                    .px(px(5.))
                    .child("‹")
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("上级目录", "Parent directory"),
                    ))
                    .when(path != "/", |b| {
                        b.on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.load_remote(Some(parent.clone()), false, cx)
                        }))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .font(mono_font())
                    .text_size(p.text(12.))
                    .children(breadcrumbs(&path).into_iter().enumerate().map(
                        |(i, (label, dir))| {
                            let current = dir == path;
                            div()
                                .id(("files-crumb", i))
                                .min_w(px(0.))
                                .truncate()
                                .cursor_pointer()
                                .rounded_sm()
                                .tooltip(crate::gpui_chrome::hint(&p, &dir))
                                .hover(move |s| s.bg(p.hover))
                                .child(if i <= 1 { label } else { format!("/{label}") })
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if current {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            dir.clone(),
                                        ));
                                    } else if a.file_target() == Some(target)
                                        && a.workspace.files.generation == generation
                                    {
                                        a.load_remote(Some(dir.clone()), false, cx)
                                    }
                                }))
                        },
                    )),
            )
            .child(
                icon_button(&p)
                    .id("files-refresh")
                    .motion_icon(Icon::Refresh, 14., p.icon())
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("刷新当前目录", "Refresh folder"),
                    ))
                    .when(!files.pending, |b| {
                        b.on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.file_target() == Some(target)
                                && a.workspace.files.generation == generation
                            {
                                let path = a
                                    .workspace
                                    .files
                                    .folder
                                    .as_ref()
                                    .map(|f| f.path().to_owned());
                                a.load_remote(path, false, cx)
                            }
                        }))
                    }),
            )
            .child(
                icon_button(&p)
                    .id("files-sort")
                    .child(if files.reverse { "↓↑" } else { "↑↓" })
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("反转列表顺序", "Reverse order"),
                    ))
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        let f = &mut a.workspace.files;
                        f.reverse = !f.reverse;
                        f.page = 0;
                        cx.notify()
                    })),
            )
            .child(
                icon_button(&p)
                    .id("files-more")
                    .motion_icon(Icon::More, 15., p.icon())
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("文件操作", "File actions"),
                    ))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.directory_menu(w.mouse_position(), target, generation, path.clone(), cx)
                    })),
            );
        panel =
            panel
                .gap(px(0.))
                .child(toolbar)
                .when(files.show_filter || !query.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .rounded_md()
                            .bg(p.surface2)
                            .p(px(7.))
                            .child(Icon::Search.tinted(14., p.fg_subtle))
                            .child(div().flex_1().min_w(px(0.)).child(filter.clone()))
                            .child(
                                div()
                                    .text_size(p.text(11.))
                                    .text_color(p.fg_subtle)
                                    .child(entries.len().to_string()),
                            )
                            .when(!filter.read(cx).is_empty(), |row| {
                                row.child(
                                    icon_button(&p)
                                        .id("files-clear-search")
                                        .motion_icon(Icon::Close, 13., p.icon())
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                            this.workspace
                                                .transfers
                                                .query
                                                .update(cx, |input, cx| input.reset_text(cx))
                                        })),
                                )
                            }),
                    )
                });
        if entries.is_empty() && files.error.is_none() {
            panel = panel.child(if query.is_empty() {
                l.pick("空目录", "Empty directory")
            } else {
                l.pick("没有匹配的文件", "No matching files")
            });
        }
        if entries.len() > PAGE {
            panel = panel.child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .when(files.page > 0, |el| {
                        el.child(
                            icon_button(&p)
                                .id("files-prev")
                                .child(l.pick("上一页", "Previous"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.workspace.files.page -= 1;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(format!(
                        "{} / {}",
                        files.page + 1,
                        entries.len().div_ceil(PAGE)
                    ))
                    .when((files.page + 1) * PAGE < entries.len(), |el| {
                        el.child(
                            icon_button(&p)
                                .id("files-next")
                                .child(l.pick("下一页", "Next"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.workspace.files.page += 1;
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        panel
            .min_h(px(0.))
            .flex_1()
            .child(
                div()
                    .id(format!("directory-rows-{}", files.scroll_key()))
                    .flex_1()
                    .min_h(px(40.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(entries.into_iter().skip(files.page * PAGE).take(PAGE).map(
                        |entry| {
                            let path = entry.path.clone();
                            let dir = entry.kind == KIND_DIRECTORY;
                            let file = entry.kind == KIND_FILE;
                            div()
                                .id(format!("entry-{path}"))
                                .when(file || dir, |row| {
                                    let context_path = path.clone();
                                    let name = entry.name.clone();
                                    row.on_mouse_down(
                                        gpui::MouseButton::Right,
                                        cx.listener(move |a, e: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            a.file_menu(
                                                e.position,
                                                target,
                                                generation,
                                                context_path.clone(),
                                                name.clone(),
                                                file,
                                                cx,
                                            );
                                        }),
                                    )
                                })
                                .flex()
                                .items_center()
                                .group("remote-row")
                                .gap(px(8.))
                                .px(px(12.))
                                .h(px(46.))
                                .flex_none()
                                .child(if dir {
                                    Icon::Folder.tinted(15., gpui::rgb(0xdba225))
                                } else {
                                    Icon::File.tinted(14., p.fg_muted)
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .child(div().truncate().child(entry.name.clone()))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(p.text(11.))
                                                .text_color(p.fg_muted)
                                                .child(entry_details(entry)),
                                        ),
                                )
                                .when(file, |row| {
                                    let name = entry.name.clone();
                                    row.child(
                                        icon_button(&p)
                                            .id(format!("download-{path}"))
                                            .invisible()
                                            .group_hover("remote-row", |b| b.visible())
                                            .motion_icon(Icon::Download, 15., p.icon())
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    this.pick_download(
                                                        target,
                                                        generation,
                                                        name.clone(),
                                                        cx,
                                                    );
                                                },
                                            )),
                                    )
                                })
                                .when(file, |row| {
                                    let log_path = path.clone();
                                    row.child(
                                        icon_button(&p)
                                            .id(format!("follow-{log_path}"))
                                            .invisible()
                                            .group_hover("remote-row", |b| b.visible())
                                            .motion_icon(Icon::Pulse, 15., p.icon())
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    if this.file_target() == Some(target) {
                                                        this.follow_file(log_path.clone(), cx);
                                                    }
                                                },
                                            )),
                                    )
                                })
                                .when(file || dir, |row| {
                                    row.cursor_pointer().hover(move |s| s.bg(p.hover)).on_click(
                                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            if this.file_target() == Some(target)
                                                && this.workspace.files.generation == generation
                                            {
                                                this.load_remote(Some(path.clone()), file, cx)
                                            }
                                        }),
                                    )
                                })
                        },
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .py(px(9.))
                    .px(px(10.))
                    .child(
                        icon_button(&p)
                            .id("files-upload")
                            .rounded_full()
                            .border_1()
                            .border_color(p.line)
                            .bg(p.surface1)
                            .shadow_sm()
                            .px(px(12.))
                            .py(px(7.))
                            .motion_icon(Icon::Upload, 15., p.icon())
                            .child(l.pick("拖入文件或点击上传", "Drop or upload a file"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.pick_upload(cx))),
                    ),
            )
            .on_drop(cx.listener(move |a, paths: &gpui::ExternalPaths, _, cx| {
                a.stage_upload(target, generation, paths.paths(), cx)
            }))
            .into_any_element()
    }

    pub(crate) fn render_output(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut panel = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(12.))
            .text_size(p.text(13.));
        let steps = self
            .chat
            .messages
            .iter()
            .rev()
            .flat_map(|m| m.steps.iter().rev())
            .filter(|s| {
                s.tool != rust_ops_agent::plan::NAME && s.tool != rust_ops_agent::question::NAME
            });
        let mut empty = true;
        for step in steps {
            empty = false;
            let output = if step.tool == "service_snapshot"
                && step.status == rust_ops_common::events::AgentToolStatus::Succeeded
            {
                serde_json::from_str::<crate::resources::Snapshot>(&step.output)
                    .map(|data| {
                        data.items
                            .into_iter()
                            .map(|r| r.evidence)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_else(|_| step.output.clone())
            } else {
                step.output.clone()
            };
            let display = output.clone();
            panel = panel.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(step.tool.clone()),
                            )
                            .when(!output.is_empty(), |row| {
                                row.child(
                                    icon_button(&p)
                                        .id(format!("copy-output-{}", step.step_id))
                                        .motion_icon(Icon::Copy, 14., p.icon())
                                        .child(l.pick("复制", "Copy"))
                                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                output.clone(),
                                            ))
                                        })),
                                )
                            }),
                    )
                    .child(step.summary.clone())
                    .child(
                        div()
                            .bg(p.code_bg)
                            .rounded_md()
                            .p(px(10.))
                            .text_size(p.text(12.))
                            .font(mono_font())
                            .child(display),
                    ),
            );
        }
        if empty {
            panel = panel.child(l.pick("当前对话暂无工具输出。", "No tool output in this chat."));
        }
        panel.into_any_element()
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn posix_parents_are_platform_independent() {
        assert_eq!(super::parent_dir("/a/b"), "/a");
        assert_eq!(super::parent_dir("/a"), "/");
        assert_eq!(super::parent_dir("/"), "/");
        let crumbs = super::breadcrumbs("/data/日报 目录/worker");
        assert_eq!(crumbs[0].1, "/");
        assert_eq!(crumbs[2].1, "/data/日报 目录");
        assert_eq!(crumbs[3].0, "worker");
    }
}
