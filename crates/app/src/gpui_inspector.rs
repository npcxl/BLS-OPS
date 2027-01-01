//! Native workspace views backed by the existing SSH service and task snapshots.
mod directory;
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
    LocateEdit,
}

impl ReadMode {
    fn locates(self) -> bool {
        matches!(self, Self::Locate | Self::LocateEdit)
    }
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
    pub(crate) fn select_location(&mut self, index: Option<usize>) {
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

pub(crate) enum FilePreview {
    Loaded(RemoteFileContent),
    TooLarge(RemoteFileEntry),
}

enum FileView {
    Directory(
        rust_ops_ssh::TransferFolder,
        Vec<RemoteFileEntry>,
        Option<usize>,
        Option<RemoteFileContent>,
    ),
    File(RemoteFileContent),
}

fn located_file<'a>(
    entries: &'a [RemoteFileEntry],
    index: Option<usize>,
    path: &str,
) -> Option<&'a str> {
    let entry = entries.get(index?)?;
    (entry.kind == KIND_FILE && entry.path == path).then_some(entry.name.as_str())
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
        if matches!(self.aux_tab, AuxTab::Monitor | AuxTab::Docker) {
            self.sample_tick(cx);
        }
        if self.aux_tab == AuxTab::Services
            && self.workspace.native.data.config_files.is_none()
            && self.selected_service().is_some()
            && self.file_target().is_some()
        {
            self.load_selected_config(cx);
        }
        if self.aux_tab == AuxTab::Logs {
            self.open_logs(cx);
        }
        if self.aux_tab == AuxTab::Files && self.workspace.files.target.is_none() {
            self.load_remote(None, false, cx);
        }
    }

    pub(crate) fn file_target(&self) -> Option<(SessionId, ServerId)> {
        let server = self.panel_server()?;
        if self.panel_identity_changed(server) {
            return None;
        }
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
        self.locate_remote_path(path, ReadMode::Locate, cx)
    }

    pub(crate) fn reopen_change(&mut self, path: &str, cx: &mut Context<Self>) {
        self.locate_remote_path(path, ReadMode::LocateEdit, cx)
    }

    fn locate_remote_path(&mut self, path: &str, mode: ReadMode, cx: &mut Context<Self>) {
        if self.workspace.files.upload.is_some() {
            self.notify_error(self.lang().pick(
                "请先完成或取消当前上传",
                "Finish or cancel the pending upload first",
            ));
            return;
        }
        if self.file_target().is_some() {
            // Set the target before showing Files so it won't start a second home lookup.
            self.read_remote(Some(path.to_owned()), mode, cx);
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
        let limit = if mode == ReadMode::Preview {
            self.config.ui.terminal_options.preview_limit()
        } else {
            rust_ops_ssh::MAX_EDIT_BYTES
        };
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
                .find(|entry| Some(&entry.path) == path.as_ref() && entry.size > limit)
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
        let changed = self.lang().pick(
            "文件路径或类型已变化，请重新定位",
            "File path or type changed. Locate it again.",
        );
        let task = handle.spawn(async move {
            tokio::time::timeout(std::time::Duration::from_secs(20), async move {
                if file {
                    service
                        .read_file(target.1, path.as_deref().unwrap_or_default(), limit)
                        .await
                        .map(FileView::File)
                } else if mode.locates() {
                    let requested = path.unwrap_or_default();
                    let (dir, entries, index) = service
                        .sessions
                        .locate_path(
                            &crate::server_service::server_session_key(target.1),
                            requested.clone(),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    // The changes panel can point outside the visible directory. Keep
                    // lookup and read on one folder handle, cancellation and generation.
                    let opened = if mode == ReadMode::LocateEdit {
                        let name = located_file(&entries, index, &requested)
                            .ok_or_else(|| changed.to_owned())?;
                        if dir.child_path(name).ok().as_deref() != Some(requested.as_str()) {
                            return Err(changed.to_owned());
                        }
                        let data = dir.read_edit(name).await.map_err(|e| e.to_string())?;
                        if data.path != requested {
                            return Err(changed.to_owned());
                        }
                        Some(data)
                    } else {
                        None
                    };
                    Ok(FileView::Directory(dir, entries, index, opened))
                } else {
                    service
                        .sessions
                        .browse_folder(&crate::server_service::server_session_key(target.1), path)
                        .await
                        .map(|(path, entries)| FileView::Directory(path, entries, None, None))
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
                    Ok(FileView::Directory(dir, entries, index, opened)) => {
                        let reveal = files.reveal_renamed.take();
                        let index = index.or_else(|| {
                            reveal
                                .as_ref()
                                .and_then(|dest| entries.iter().position(|e| e.path == *dest))
                        });
                        if mode.locates()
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
                        files.edit_on_open = opened.is_some();
                        files.preview = opened.map(FilePreview::Loaded);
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
        if let Some(target) = self.chat.current_session.zip(self.panel_server()) {
            if let Some(bar) = self.editor_tabs(target, width, cx) {
                panel = panel.child(bar);
            }
        }
        let Some(target) = self.file_target() else {
            return panel
                .flex_1()
                .min_h(px(0.))
                .child(self.inspector_offline(cx))
                .into_any_element();
        };
        if files.target != Some(target) {
            return panel
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .p(px(24.))
                        .gap(px(10.))
                        .child(Icon::Folder.tinted(24., p.fg_subtle))
                        .child(
                            div()
                                .text_size(p.text(13.))
                                .text_color(p.fg_muted)
                                .child(l.pick("尚未加载远程目录", "Remote directory not loaded")),
                        )
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id("files-load")
                                .child(l.pick("打开主目录", "Open home directory"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.load_remote(None, false, cx)
                                })),
                        ),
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
        if files.opening_home() {
            return panel
                .flex_1()
                .min_h_0()
                .child(self.connection_placeholder(true, cx))
                .into_any_element();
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
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .p(px(24.))
                        .gap(px(10.))
                        .child(Icon::Folder.tinted(24., p.fg_subtle))
                        .child(
                            div()
                                .text_size(p.text(13.))
                                .text_color(p.fg_muted)
                                .child(l.pick("未打开目录", "No directory open")),
                        )
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id("retry-files")
                                .motion_icon(Icon::Refresh, 14., p.icon())
                                .child(l.pick("打开主目录", "Open home directory"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.load_remote(None, false, cx)
                                })),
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
                .motion_icon(icon, 16., p.icon())
                .aria_label(label)
                .tooltip(crate::gpui_chrome::hint(&p, label))
        };
        let filtering = files.show_filter || !filter.read(cx).is_empty();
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
                    f.select_location(None);
                    cx.notify()
                })),
            )
            .child(
                tool(
                    "files-filter",
                    Icon::Search,
                    if filtering {
                        l.pick("关闭筛选", "Close filter")
                    } else {
                        l.pick("筛选文件", "Filter files")
                    },
                )
                .when(filtering, |b| b.bg(p.accent_soft))
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                    if a.file_target() == Some(target) && a.workspace.files.generation == generation
                    {
                        a.toggle_directory_filter(w, cx);
                    }
                })),
            )
            .child(
                tool("files-more", Icon::More, l.pick("文件操作", "File actions")).on_click(
                    cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.directory_menu(w.mouse_position(), target, generation, path.clone(), cx)
                    }),
                ),
            );
        panel = panel.gap(px(0.)).child(toolbar).when(filtering, |el| {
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
                            .child(format!("{} / {}", entries.len(), files.entries.len())),
                    )
                    .when(!filter.read(cx).is_empty(), |row| {
                        row.child(
                            icon_button(&p)
                                .id("files-clear-search")
                                .aria_label(l.pick("清除筛选", "Clear filter"))
                                .motion_icon(Icon::Close, 14., p.icon())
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
                    .id("files-scroll-wrap")
                    .relative()
                    .flex_1()
                    .min_h(px(40.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        if this.workspace.files_hovered != *over {
                            this.workspace.files_hovered = *over;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .id(format!("directory-rows-{}", files.scroll_key()))
                            .flex_1()
                            .min_h(px(0.))
                            .w_full()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&files.scroll)
                            .children(
                                entries.into_iter().skip(files.page * PAGE).take(PAGE).map(
                                    |entry| self.remote_row(entry, target, generation, &p, cx),
                                ),
                            ),
                    )
                    .child(crate::gpui_views::surfaces::hover_scrollbar(
                        "files-list-scrollbar",
                        &files.scroll,
                        self.workspace.files_hovered,
                        &p,
                        self.motion_enabled(cx),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .h(px(36.))
                    .flex_none()
                    .border_t_1()
                    .border_color(p.hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.))
                    .child(
                        div()
                            .text_size(p.text(11.5))
                            .text_color(p.fg_subtle)
                            .child(l.pick("支持拖入文件到此目录", "Drop files here to upload")),
                    )
                    .child(
                        icon_button(&p)
                            .id("files-upload")
                            .h(px(26.))
                            .px(px(9.))
                            .py(px(0.))
                            .rounded(px(6.))
                            .motion_icon(Icon::Upload, 14., p.icon())
                            .child(l.pick("上传文件", "Upload"))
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
    fn reopening_a_change_requires_the_selected_regular_file_at_the_exact_path() {
        let mut entries = [super::RemoteFileEntry {
            name: "site.conf".into(),
            path: "/b/site.conf".into(),
            kind: super::KIND_FILE.into(),
            size: 12,
            modified_at: None,
            permissions: None,
            hidden: false,
        }];
        assert_eq!(
            super::located_file(&entries, Some(0), "/b/site.conf"),
            Some("site.conf")
        );
        assert!(super::located_file(&entries, Some(0), "/a/site.conf").is_none());
        assert!(super::located_file(&entries, None, "/b/site.conf").is_none());
        assert!(super::located_file(&entries, Some(2), "/b/site.conf").is_none());
        entries[0].kind = super::KIND_DIRECTORY.into();
        assert!(super::located_file(&entries, Some(0), "/b/site.conf").is_none());
        let mut state = super::FilesState {
            pending: true,
            request: Some((Some("/b/site.conf".into()), super::ReadMode::LocateEdit)),
            ..Default::default()
        };
        let generation = state.generation;
        state.cancel_file_open();
        assert_ne!(generation, state.generation);
        assert!(!state.pending && state.request.is_none());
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
