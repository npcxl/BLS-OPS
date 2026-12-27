//! Native workspace views backed by the existing SSH service and task snapshots.
mod files_status;
mod rename;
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
    icons::{Icon, MotionIcon},
    theme::mono_font,
    widgets::{button, icon_button, ButtonKind},
};

const PAGE: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadMode {
    Folder,
    Preview,
    Edit,
    Locate,
}

impl ReadMode {
    fn reads_file(self) -> bool {
        matches!(self, Self::Preview | Self::Edit)
    }
}

#[derive(Default)]
pub(crate) struct FilesState {
    pub(crate) generation: u64,
    pub(crate) target: Option<(SessionId, ServerId)>,
    pub(crate) pending: bool,
    show_progress: bool,
    reader: Option<tokio::task::AbortHandle>,
    request: Option<(Option<String>, ReadMode)>,
    scroll: gpui::ScrollHandle,
    pub(crate) folder: Option<rust_ops_ssh::TransferFolder>,
    pub(crate) renaming: Option<rename::Rename>,
    pub(crate) upload: Option<std::path::PathBuf>,
    pub(crate) entries: Vec<RemoteFileEntry>,
    pub(crate) preview: Option<FilePreview>,
    pub(crate) edit_on_open: bool,
    selected: Option<String>,
    reveal_renamed: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) page: usize,
    pub(crate) reverse: bool,
    pub(crate) show_filter: bool,
}

impl FilesState {
    fn select_location(&mut self, index: Option<usize>) {
        self.scroll = gpui::ScrollHandle::new();
        self.page = 0;
        self.selected = None;
        if let Some((i, entry)) = index.and_then(|i| self.entries.get(i).map(|entry| (i, entry))) {
            self.selected = Some(entry.path.clone());
            let row = if self.reverse {
                self.entries.len() - 1 - i
            } else {
                i
            };
            self.page = row / PAGE;
            self.scroll.scroll_to_top_of_item(row % PAGE);
        }
    }
    pub fn scroll_key(&self) -> String {
        format!(
            "{}-{}",
            self.folder.as_ref().map_or("", |f| f.path()),
            self.page
        )
    }
    pub(crate) fn cancel_file_open(&mut self) {
        if matches!(self.request, Some((_, mode)) if mode!=ReadMode::Folder) {
            self.stop_read();
        }
        self.preview = None;
    }
    fn stop_read(&mut self) {
        self.renaming = None;
        self.reveal_renamed = None;
        self.generation = self.generation.wrapping_add(1);
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
        self.edit_on_open = false;
        self.pending = false;
        self.show_progress = false;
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
    Directory(
        rust_ops_ssh::TransferFolder,
        Vec<RemoteFileEntry>,
        Option<usize>,
    ),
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
        self.read_remote(
            path,
            if file {
                ReadMode::Preview
            } else {
                ReadMode::Folder
            },
            cx,
        )
    }

    pub(crate) fn edit_remote(&mut self, path: String, cx: &mut Context<Self>) {
        self.read_remote(Some(path), ReadMode::Edit, cx)
    }

    pub(crate) fn reveal_reply_path(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.workspace.files.upload.is_some() {
            self.notify_error(self.lang().pick(
                "请先完成或取消当前上传",
                "Finish or cancel the pending upload first",
            ));
            return;
        }
        if self.file_target().is_some() {
            // Set the target before showing Files so it won't start a second home lookup.
            self.read_remote(Some(path.to_owned()), ReadMode::Locate, cx);
        } else {
            self.notify_error(self.lang().pick(
                "请连接当前服务器后再定位文件",
                "Connect to this server before locating the file",
            ));
        }
        self.show_inspector(AuxTab::Files, cx);
    }

    fn read_remote(&mut self, path: Option<String>, mode: ReadMode, cx: &mut Context<Self>) {
        if self
            .workspace
            .files
            .renaming
            .as_ref()
            .is_some_and(|edit| edit.busy)
        {
            self.notify_error(
                self.lang()
                    .pick("正在重命名，请稍候", "Rename in progress. Please wait."),
            );
            return;
        }
        let file = mode.reads_file();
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
        files.preview = None;
        files.edit_on_open = mode == ReadMode::Edit;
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
        files.request = Some((path.clone(), mode));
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
                } else if mode == ReadMode::Locate {
                    service
                        .sessions
                        .locate_path(
                            &crate::server_service::server_session_key(target.1),
                            path.unwrap_or_default(),
                        )
                        .await
                        .map(|(dir, entries, index)| FileView::Directory(dir, entries, index))
                } else {
                    service
                        .sessions
                        .browse_folder(&crate::server_service::server_session_key(target.1), path)
                        .await
                        .map(|(path, entries)| FileView::Directory(path, entries, None))
                }
                .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|_| Err(timeout_label.to_owned()))
        });
        self.workspace.files.reader = Some(task.abort_handle());
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            let _ = weak.update(cx, |a, cx| {
                if a.workspace.files.reveal_progress(generation) && a.aux_tab == AuxTab::Files {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                if app.file_target() != Some(target) || app.workspace.files.generation != generation
                {
                    return;
                }
                let files = &mut app.workspace.files;
                files.pending = false;
                files.show_progress = false;
                files.reader = None;
                if result.is_ok() {
                    files.request = None;
                }
                match result {
                    Ok(FileView::Directory(dir, entries, index)) => {
                        let reveal = files.reveal_renamed.take();
                        let index = index.or_else(|| {
                            reveal
                                .as_ref()
                                .and_then(|dest| entries.iter().position(|e| e.path == *dest))
                        });
                        if mode == ReadMode::Locate
                            || reveal.is_some()
                            || files.folder.as_ref().map(|f| f.path()) != Some(dir.path())
                        {
                            app.workspace
                                .transfers
                                .query
                                .update(cx, |input, cx| input.reset_text(cx));
                        }
                        files.folder = Some(dir);
                        files.entries = entries;
                        files.select_location(None);
                        files.preview = None;
                        if index.is_some() {
                            // Clearing the search emits Changed, which resets pagination.
                            // Reveal only after that event and only for the same read.
                            let owner = cx.weak_entity();
                            cx.defer(move |cx| {
                                let _ = owner.update(cx, |app, cx| {
                                    let files = &mut app.workspace.files;
                                    if files.target == Some(target)
                                        && files.generation == generation
                                    {
                                        files.select_location(index);
                                        cx.notify();
                                    }
                                });
                            });
                        }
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
            if let Some(bar) = self.editor_tabs(target, width, cx) {
                panel = panel.child(bar);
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
        if let Some((path, mode)) = files.request.as_ref().filter(|_| !files.pending) {
            let retry = (path.clone(), *mode);
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .gap(px(6.))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(format!(
                        "{} · {}",
                        l.pick("读取失败", "Read failed"),
                        path.as_deref().unwrap_or("~")
                    )))
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("files-read-retry")
                            .child(l.pick("重试", "Retry"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.file_target() == Some(target)
                                    && a.workspace.files.generation == generation
                                    && !a.workspace.files.pending
                                {
                                    a.read_remote(retry.0.clone(), retry.1, cx);
                                }
                            })),
                    ),
            );
        }
        if let Some(error) = &files.error {
            panel = panel.child(div().px(px(10.)).text_color(p.danger).child(error.clone()));
        }
        if files.request.is_some() && files.folder.is_none() {
            return panel.into_any_element();
        }
        if let Some(edit) = &files.renaming {
            return panel.child(self.rename_prompt(edit, cx)).into_any_element();
        }
        if files.upload.is_some() {
            return panel
                .child(self.upload_prompt(target, cx))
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
        let tool = |id: &'static str, icon: Icon, label: &'static str| {
            icon_button(&p)
                .id(id)
                .size(px(28.))
                .flex_none()
                .px(px(0.))
                .py(px(0.))
                .justify_center()
                .motion_svg(icon, 18., p.icon())
                .aria_label(label)
                .tooltip(crate::gpui_chrome::hint(&p, label))
        };
        let toolbar = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .border_b_1()
            .border_color(p.line)
            .child(
                tool(
                    "files-up",
                    Icon::Back,
                    l.pick("上级目录", "Parent directory"),
                )
                .when(path == "/", |b| b.opacity(0.42).cursor_default())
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
                tool(
                    "files-refresh",
                    Icon::Refresh,
                    l.pick("刷新当前目录", "Refresh folder"),
                )
                .when(files.pending, |b| b.cursor_default())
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
                tool(
                    "files-sort",
                    if files.reverse {
                        Icon::SortDescending
                    } else {
                        Icon::SortAscending
                    },
                    if files.reverse {
                        l.pick("切换为正序", "Sort ascending")
                    } else {
                        l.pick("切换为倒序", "Sort descending")
                    },
                )
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                    let f = &mut a.workspace.files;
                    f.reverse = !f.reverse;
                    f.page = 0;
                    f.scroll = gpui::ScrollHandle::new();
                    cx.notify()
                })),
            )
            .child(
                tool("files-more", Icon::More, l.pick("文件操作", "File actions")).on_click(
                    cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.directory_menu(
                            w,
                            w.mouse_position(),
                            target,
                            generation,
                            path.clone(),
                            cx,
                        )
                    }),
                ),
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
                                    this.workspace.files.scroll = gpui::ScrollHandle::new();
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
                                    this.workspace.files.scroll = gpui::ScrollHandle::new();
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
                    .track_scroll(&files.scroll)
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
                                    row.on_mouse_up(
                                        gpui::MouseButton::Right,
                                        cx.listener(move |a, e: &gpui::MouseUpEvent, w, cx| {
                                            cx.stop_propagation();
                                            if a.file_target() != Some(target)
                                                || a.workspace.files.generation != generation
                                                || a.workspace.files.pending
                                            {
                                                return;
                                            }
                                            a.workspace.files.selected = Some(context_path.clone());
                                            cx.notify();
                                            a.file_menu(
                                                w,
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
                                .when(files.selected.as_ref() == Some(&path), |el| {
                                    el.bg(p.surface2)
                                })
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
                                    let preview = path.clone();
                                    row.child(
                                        icon_button(&p)
                                            .id(format!("preview-{preview}"))
                                            .invisible()
                                            .group_hover("remote-row", |b| b.visible())
                                            .child(l.pick("预览", "Preview"))
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    if this.file_target() == Some(target)
                                                        && this.workspace.files.generation
                                                            == generation
                                                    {
                                                        this.load_remote(
                                                            Some(preview.clone()),
                                                            true,
                                                            cx,
                                                        );
                                                    }
                                                },
                                            )),
                                    )
                                })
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
                                        cx.listener(move |this, event: &ClickEvent, _, cx| {
                                            if this.file_target() == Some(target)
                                                && this.workspace.files.generation == generation
                                            {
                                                if file && event.click_count() == 1 {
                                                    this.workspace.files.cancel_file_open();
                                                    this.workspace.files.selected =
                                                        Some(path.clone());
                                                    cx.notify();
                                                } else {
                                                    if file {
                                                        this.edit_remote(path.clone(), cx);
                                                    } else {
                                                        this.load_remote(
                                                            Some(path.clone()),
                                                            false,
                                                            cx,
                                                        );
                                                    }
                                                }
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
}
#[cfg(test)]
mod tests {
    #[test]
    fn new_selection_invalidates_pending_file_without_resetting_directory_scroll() {
        let mut state = super::FilesState {
            pending: true,
            edit_on_open: true,
            page: 3,
            generation: 8,
            request: Some((Some("/srv/a.conf".into()), super::ReadMode::Edit)),
            ..Default::default()
        };
        let key = state.scroll_key();
        state.cancel_file_open();
        assert_eq!(state.generation, 9);
        assert!(!state.pending && !state.edit_on_open);
        assert_eq!(state.scroll_key(), key);
    }

    #[test]
    fn locate_path_selects_the_matching_page_in_both_sort_orders() {
        let mut files = super::FilesState::default();
        files.entries = (0..170)
            .map(|i| super::RemoteFileEntry {
                name: format!("f{i}"),
                path: format!("/srv/f{i}"),
                kind: super::KIND_FILE.into(),
                size: 42,
                modified_at: None,
                permissions: None,
                hidden: false,
            })
            .collect();
        files.select_location(Some(164));
        assert_eq!(files.page, 2);
        assert_eq!(files.selected.as_deref(), Some("/srv/f164"));
        files.reverse = true;
        files.select_location(Some(164));
        assert_eq!(files.page, 0);
        assert_eq!(files.selected.as_deref(), Some("/srv/f164"));
        files.select_location(None);
        assert!(files.selected.is_none() && files.preview.is_none());
    }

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
