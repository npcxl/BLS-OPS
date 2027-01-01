//! One window-level surface for SFTP files and already-read text attachments.
use super::*;
use crate::gpui_app::AuxTab;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, FontWeight};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::mono_font,
    widgets::{button, icon_button, ButtonKind},
};

enum Dialog<'a> {
    Attachment(&'a str, &'a str),
    Preview(Target, &'a FilePreview),
    Editor(&'a Tab),
}

impl FilePreview {
    fn editable(&self) -> bool {
        matches!(self, Self::Loaded(file) if !file.binary && file.content.is_some())
    }
}

#[derive(Debug, PartialEq)]
enum Close {
    Wait,
    Resume,
    Confirm,
    Remove,
}

fn close_action(escape: bool, busy: bool, discard: bool, reviewing: bool, dirty: bool) -> Close {
    if busy {
        Close::Wait
    } else if escape && (discard || reviewing) {
        Close::Resume
    } else if dirty {
        Close::Confirm
    } else {
        Close::Remove
    }
}

impl DesktopApp {
    fn file_dialog(&self) -> Option<Dialog<'_>> {
        if self.settings_open
            || self.palette_open
            || self.workspace.picker.is_some()
            || self.workspace.native.page.is_some()
        {
            return None;
        }
        let session = self.chat.current_session?;
        if let Some((name, text)) = self
            .workspace
            .attachments
            .get(&session)
            .and_then(|a| a.preview_text())
        {
            return Some(Dialog::Attachment(name, text));
        }
        if self.aux_tab != AuxTab::Files || !self.config.ui.right_panel_visible {
            return None;
        }
        let target = (session, self.panel_server()?);
        let book = &self.workspace.editors;
        if let Some(id) = book.active.get(&target) {
            if let Some(t) = book.tabs.iter().find(|t| t.id == *id && t.target == target) {
                return Some(Dialog::Editor(t));
            }
        }
        let files = &self.workspace.files;
        if files.target != Some(target) || self.file_target() != Some(target) {
            return None;
        }
        Some(Dialog::Preview(target, files.preview.as_ref()?))
    }

    pub(crate) fn file_dialog_open(&self) -> bool {
        self.workspace.pictures.active.is_some() || self.file_dialog().is_some()
    }

    pub(crate) fn close_file_dialog(&mut self, escape: bool, cx: &mut Context<Self>) {
        if self.workspace.pictures.close(cx) {
            cx.notify();
            return;
        }
        match self.file_dialog() {
            Some(Dialog::Attachment(..)) => {
                if let Some(files) = self
                    .chat
                    .current_session
                    .and_then(|id| self.workspace.attachments.get_mut(&id))
                {
                    files.preview = None;
                }
            }
            Some(Dialog::Preview(..)) => self.workspace.files.preview = None,
            Some(Dialog::Editor(tab)) => {
                let (target, id) = (tab.target, tab.id);
                let action = close_action(
                    escape,
                    tab.busy,
                    tab.discard,
                    tab.review.is_some(),
                    tab.dirty,
                );
                let book = &mut self.workspace.editors;
                if book.cancel_inline_for(inline::Owner::File(id)) && escape {
                    cx.notify();
                    return;
                }
                let Some(t) = book.tab(id) else { return };
                match action {
                    Close::Wait => return,
                    Close::Resume if t.discard => t.discard = false,
                    Close::Resume => t.review = None,
                    Close::Confirm => t.discard = true,
                    Close::Remove => {
                        book.active.remove(&target);
                        book.tabs.retain(|t| t.id != id);
                    }
                }
            }
            None => return,
        }
        cx.notify();
    }

    pub(crate) fn render_file_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // A direct open waits for the actual read and its target/generation checks.
        if self.workspace.pictures.active.is_none() {
            if let Some(Dialog::Preview(target, preview)) = self.file_dialog() {
                let editable = preview.editable();
                if std::mem::take(&mut self.workspace.files.edit_on_open) && editable {
                    self.open_editor(target, window, cx);
                }
            }
        }
        if !self.file_dialog_open() {
            if let Some(previous) = self.file_restore.take() {
                if !self.settings_open && !self.palette_open && self.workspace.picker.is_none() {
                    window.focus(&previous, cx);
                }
            }
            return None;
        }
        if self.file_restore.is_none() {
            self.file_restore = window
                .focused(cx)
                .or_else(|| Some(self.composer.read(cx).focus_handle_clone()));
        }
        if self.workspace.pictures.active.is_some() {
            if !self.file_focus.is_focused(window) {
                window.focus(&self.file_focus, cx);
            }
            return self.render_picture(window, cx);
        }
        let dialog = self.file_dialog()?;
        let focus = match dialog {
            Dialog::Editor(t) if !t.busy && !t.discard && t.review.is_none() => self
                .inline_focus(t.id, cx)
                .unwrap_or_else(|| t.input.read(cx).focus_handle_clone()),
            _ => self.file_focus.clone(),
        };
        if self.workspace.menu.is_none() && !focus.is_focused(window) {
            window.focus(&focus, cx);
        }
        let p = self.palette();
        let l = self.lang();
        let width = (f32::from(window.viewport_size().width) - 48.).clamp(240., 940.);
        let height = (f32::from(window.viewport_size().height) - 64.).clamp(180., 760.);
        let mut tools = div().flex().items_center().flex_wrap().gap(px(5.));
        let mut busy = false;
        let (path, subtitle, key, body) = match dialog {
            Dialog::Editor(t) => {
                busy = t.busy;
                if !busy && !t.discard {
                    let target = t.target;
                    let id = t.id;
                    let shortcut = if cfg!(target_os = "macos") {
                        "⌘S"
                    } else {
                        "Ctrl+S"
                    };
                    tools = tools.child(
                        div()
                            .flex_1()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child(crate::gpui_transfers::size_label(t.text(cx).len() as u64)),
                    );
                    tools = tools.child(
                        icon_button(&p)
                            .id("editor-files")
                            .motion_icon(Icon::Folder, 14., p.icon())
                            .child(l.pick("返回目录", "Back to files"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.workspace
                                    .editors
                                    .cancel_inline_for(inline::Owner::File(id));
                                a.workspace.editors.active.remove(&target);
                                cx.notify();
                            })),
                    );
                    if t.review.is_none()
                        && t.conflict.is_none()
                        && self.inline_focus(id, cx).is_none()
                    {
                        let fix = t.error.as_deref().is_some_and(|s| s.starts_with("预检"));
                        tools = tools.child(
                            button(&p, ButtonKind::Secondary)
                                .id("editor-ai")
                                .child(if fix {
                                    "AI 纠错"
                                } else if cfg!(target_os = "macos") {
                                    "AI 改写 · ⌘I"
                                } else {
                                    "AI 改写 · Ctrl+I"
                                })
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    a.begin_file_inline(id, fix, w, cx)
                                })),
                        );
                        tools = tools.child(
                            button(
                                &p,
                                if t.dirty {
                                    ButtonKind::Primary
                                } else {
                                    ButtonKind::Secondary
                                },
                            )
                            .id("editor-review")
                            .gap(px(5.))
                            .child(
                                Icon::Save
                                    .tinted(14., if t.dirty { p.on_accent } else { p.fg_muted }),
                            )
                            .child(format!(
                                "{} ({shortcut})",
                                l.pick("预览并保存", "Review & save")
                            ))
                            .when(!t.dirty, |el| el.opacity(0.5))
                            .when(t.dirty, |el| {
                                el.on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.review_editor(id, cx)
                                }))
                            }),
                        );
                    }
                }
                (
                    t.base.path.clone(),
                    if self.inline_focus(t.id, cx).is_some() {
                        l.pick("AI 改写", "AI rewrite")
                    } else {
                        l.pick("编辑", "Edit")
                    }
                    .to_owned(),
                    self.workspace.editors.scroll_key(Some(t.target)),
                    self.render_editor(t, width - 48., height, cx),
                )
            }
            Dialog::Attachment(name, text) => (
                name.to_owned(),
                l.pick("附件预览 · 只读", "Attachment · Read only")
                    .to_owned(),
                "attachment".to_owned(),
                self.preview_text(name, text),
            ),
            Dialog::Preview(target, file) => {
                let generation = self.workspace.files.generation;
                let (path,size,text,logs) = match file {
                    FilePreview::Loaded(data) => (&data.path,data.size,data.content.as_deref().unwrap_or_else(||
                        l.pick("二进制文件可下载到本地查看。","Download this binary file to view it locally.")), !data.binary),
                    FilePreview::TooLarge(entry) => (&entry.path,entry.size,l.pick(
                        "文件超过当前预览上限。可完整下载，或打开日志查看最新内容。",
                        "This file exceeds the configured preview limit. Download the file or follow recent log lines."),true),
                };
                let name = path.rsplit('/').next().unwrap_or_default().to_owned();
                let log_path = path.clone();
                let copy_path = path.clone();
                let valid = move |a: &Self| {
                    a.file_target() == Some(target) && a.workspace.files.generation == generation
                };
                tools = tools
                    .child(
                        icon_button(&p)
                            .id("preview-copy-path")
                            .motion_icon(Icon::Copy, 14., p.icon())
                            .child(l.pick("复制路径", "Copy path"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()))
                            }),
                    )
                    .when(logs, |el| {
                        el.child(
                            icon_button(&p)
                                .id("preview-live-log")
                                .motion_icon(Icon::Journal, 14., p.icon())
                                .child(l.pick("日志", "Logs"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if valid(a) {
                                        a.workspace.files.preview = None;
                                        a.follow_file(log_path.clone(), cx);
                                    }
                                })),
                        )
                    })
                    .child(
                        icon_button(&p)
                            .id("preview-download")
                            .motion_icon(Icon::Download, 14., p.icon())
                            .child(l.pick("下载", "Download"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if valid(a) {
                                    a.pick_download(target, generation, name.clone(), cx);
                                }
                            })),
                    )
                    .when(file.editable(), |el| {
                        el.child(
                            button(&p, ButtonKind::Primary)
                                .id("preview-edit")
                                .child(l.pick("编辑", "Edit"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    if valid(a) {
                                        a.open_editor(target, w, cx);
                                    }
                                })),
                        )
                    });
                (
                    path.clone(),
                    format!(
                        "{} · {}",
                        l.pick("预览", "Preview"),
                        crate::gpui_transfers::size_label(size)
                    ),
                    format!("preview-{generation}"),
                    self.preview_text(path, text),
                )
            }
        };
        let title = path.rsplit('/').next().unwrap_or_default().to_owned();
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(p.text(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_color(p.fg_muted)
                    .text_size(p.text(12.))
                    .child(subtitle),
            )
            .when(!busy, |el| {
                el.child(
                    icon_button(&p)
                        .id("close-file-dialog")
                        .motion_icon(Icon::Close, 16., p.icon())
                        .tooltip(crate::gpui_chrome::hint(
                            &p,
                            l.pick("关闭 · Esc", "Close · Esc"),
                        ))
                        .on_click(
                            cx.listener(|a, _: &ClickEvent, _, cx| a.close_file_dialog(false, cx)),
                        ),
                )
            });
        let panel = div()
            .id("file-dialog")
            .occlude()
            .track_focus(&self.file_focus)
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .rounded_xl()
            .shadow_lg()
            .bg(p.content)
            .border_1()
            .border_color(p.line)
            .child(header)
            .when(path.contains('/'), |el| {
                el.child(
                    div()
                        .flex_none()
                        .truncate()
                        .text_color(p.fg_muted)
                        .id("file-dialog-path")
                        .tooltip(crate::gpui_chrome::hint(&p, &path))
                        .child(path),
                )
            })
            .child(
                rust_ops_ui::motion::ScrollRegion::new(
                    format!("file-scroll-{key}"),
                    div()
                        .id(format!("file-dialog-body-{key}"))
                        .flex_1()
                        .min_h_0()
                        .pr(px(12.))
                        .overflow_y_scroll()
                        .child(body),
                    gpui_kit::base::ScrollbarAxis::Vertical,
                    &p,
                )
                .fill(),
            )
            .child(tools.flex_none().justify_end());
        Some(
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
                        .id("file-backdrop")
                        .on_click(
                            cx.listener(|a, _: &ClickEvent, _, cx| a.close_file_dialog(false, cx)),
                        ),
                )
                .child(panel)
                .into_any_element(),
        )
    }

    pub(super) fn preview_text(&self, name: &str, text: &str) -> AnyElement {
        let p = self.palette();
        let lang = name.rsplit(['/', '.']).next().unwrap_or_default();
        let ranges = rust_ops_ui::syntax::highlight_code(&p, lang, text);
        div()
            .w_full()
            .min_h(px(200.))
            .p(px(12.))
            .rounded_md()
            .bg(p.code_bg)
            .font(mono_font())
            .text_size(p.text(13.))
            .line_height(gpui::relative(1.55))
            .child(
                gpui_kit::base::SelectableText::new("file-preview-text", text.to_owned())
                    .highlights(ranges),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_ssh::{RemoteFileEntry, RemoteFileVersion, KIND_FILE};

    #[test]
    fn only_loaded_utf8_files_can_enter_the_editor() {
        let mut file = RemoteFileContent {
            path: "/srv/test.conf".into(),
            size: 0,
            binary: false,
            content: Some(String::new()),
            version: RemoteFileVersion {
                size: 0,
                modified_at: None,
                sha256: String::new(),
            },
        };
        assert!(FilePreview::Loaded(file.clone()).editable());
        file.binary = true;
        assert!(!FilePreview::Loaded(file.clone()).editable());
        file.content = None;
        file.binary = false;
        assert!(!FilePreview::Loaded(file).editable());
        assert!(!FilePreview::TooLarge(RemoteFileEntry {
            name: "test.log".into(),
            path: "/srv/test.log".into(),
            kind: KIND_FILE.into(),
            size: MAX_EDIT_BYTES + 1,
            modified_at: None,
            permissions: None,
            hidden: false
        })
        .editable());
    }

    #[test]
    fn close_never_discards_a_draft_or_interrupts_a_write() {
        for escape in [true, false] {
            assert_eq!(close_action(escape, true, false, true, true), Close::Wait);
            assert_eq!(
                close_action(escape, false, false, false, true),
                Close::Confirm
            );
            assert_eq!(
                close_action(escape, false, false, false, false),
                Close::Remove
            );
        }
        assert_eq!(close_action(true, false, true, false, true), Close::Resume);
        assert_eq!(close_action(true, false, false, true, true), Close::Resume);
        assert_eq!(
            close_action(false, false, false, true, true),
            Close::Confirm
        );
    }
}
