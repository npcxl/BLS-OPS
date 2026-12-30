//! Session-scoped remote file tabs. Text remains in memory. A review always
//! captures the exact bytes and version which will be submitted to SFTP.
mod changes;
mod dialog;
pub(crate) mod inline;
mod preflight;
mod receipts;
mod view;
use crate::{
    file_changes::{Backup, Journal, Origin, Preview},
    gpui_app::DesktopApp,
    gpui_inspector::FilePreview,
};
use gpui::{AppContext, Context, Entity, Window};
use rust_ops_common::{
    file_diff::{diff_lines, DiffLine},
    ids::{ServerId, SessionId},
    redact::redact_str,
};
use rust_ops_ssh::{EditResult, RemoteFileContent, TransferFolder, MAX_EDIT_BYTES};
use rust_ops_ui::{text_area::TextArea, text_input::TextInputEvent};
use std::collections::HashMap;

type Target = (SessionId, ServerId);

#[derive(Default)]
pub(crate) struct EditorBook {
    inline: Option<inline::Inline>,
    tabs: Vec<Tab>,
    active: HashMap<Target, u64>,
    serial: u64,
    closing: bool,
    rewind: Option<Target>,
    journal: Journal,
}

struct Tab {
    force_lf: bool,
    id: u64,
    target: Target,
    folder: TransferFolder,
    name: String,
    base: RemoteFileContent,
    input: Entity<TextArea>,
    dirty: bool,
    revision: u64,
    busy: bool,
    discard: bool,
    review: Option<Review>,
    conflict: Option<RemoteFileContent>,
    error: Option<String>,
    backup: Option<Backup>,
}

struct Review {
    checked: Option<&'static str>,
    restore: bool,
    bytes: String,
    rows: Vec<DiffLine>,
    counts: Option<(u32, u32)>,
    newline_changed: bool,
    page: usize,
}

fn editable(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if crlf(text) {
        text.replace("\r\n", "\n")
    } else {
        text.to_owned()
    }
}

fn crlf(text: &str) -> bool {
    text.contains("\r\n")
        && text
            .match_indices('\n')
            .all(|(i, _)| i > 0 && text.as_bytes()[i - 1] == b'\r')
}

fn encode(original: &str, draft: &str) -> String {
    let mut output = String::new();
    if original.starts_with('\u{feff}') {
        output.push('\u{feff}');
    }
    if crlf(original) {
        output.push_str(&draft.replace("\r\n", "\n").replace('\n', "\r\n"));
    } else if original.contains("\r\n") {
        output.push_str(draft);
    } else {
        output.push_str(&draft.replace("\r\n", "\n"));
    }
    output
}

fn compare(before: &str, bytes: String) -> Result<Review, String> {
    if bytes.len() as u64 > MAX_EDIT_BYTES || bytes.contains('\0') {
        return Err("仅支持 128 KiB 以内的 UTF-8 文本 / UTF-8 text up to 128 KiB".into());
    }
    let diff = diff_lines(before, &bytes);
    if diff.too_large {
        return Err(diff.note.unwrap_or_else(|| "Diff too large".into()));
    }
    Ok(Review {
        checked: None,
        restore: false,
        newline_changed: before.ends_with('\n') != bytes.ends_with('\n'),
        bytes,
        rows: diff.hunks.into_iter().flat_map(|h| h.lines).collect(),
        counts: diff
            .note
            .is_none()
            .then_some((diff.additions, diff.deletions)),
        page: 0,
    })
}

impl EditorBook {
    fn tab(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    pub(crate) fn showing_editor(&self, target: Target) -> bool {
        self.active
            .get(&target)
            .is_some_and(|id| self.tabs.iter().any(|t| t.id == *id && t.target == target))
    }
    pub(crate) fn editing_path(&self, server: ServerId, path: &str) -> bool {
        self.tabs.iter().any(|tab| {
            tab.target.1 == server
                && (tab.base.path == path
                    || tab
                        .base
                        .path
                        .strip_prefix(path)
                        .is_some_and(|tail| tail.starts_with('/')))
        })
    }
    pub fn has_drafts(&self, session: Option<SessionId>, server: Option<ServerId>) -> bool {
        self.tabs.iter().any(|tab| {
            (tab.busy || tab.dirty)
                && session.map_or(true, |s| tab.target.0 == s)
                && server.map_or(true, |s| tab.target.1 == s)
        })
    }

    pub fn forget_session(&mut self, session: SessionId) {
        if self
            .inline
            .as_ref()
            .is_some_and(|i| i.session == Some(session))
        {
            self.inline = None;
        }
        self.journal.forget(|(s, _)| s == session);
        self.active.retain(|(s, _), _| *s != session);
        self.tabs.retain(|t| t.target.0 != session);
    }
    pub fn forget_server(&mut self, server: ServerId) {
        self.inline = None;
        self.journal.forget(|(_, s)| s == server);
        self.active.retain(|(_, s), _| *s != server);
        self.tabs.retain(|t| t.target.1 != server);
    }
    pub fn scroll_key(&self, owner: Option<Target>) -> String {
        let Some(id) = owner.and_then(|t| self.active.get(&t)) else {
            return String::new();
        };
        let page = self
            .tabs
            .iter()
            .find(|t| t.id == *id)
            .and_then(|t| t.review.as_ref())
            .map(|review| review.page);
        format!("{id}-{page:?}")
    }
}

impl Tab {
    fn can_restore(&self) -> bool {
        self.backup.is_some()
            && !self.busy
            && !self.dirty
            && !self.discard
            && self.review.is_none()
            && self.conflict.is_none()
    }
    fn original(&self) -> &str {
        self.base.content.as_deref().unwrap_or_default()
    }
    fn text(&self, cx: &gpui::App) -> String {
        let encoded = encode(self.original(), &self.input.read(cx).text());
        if self.force_lf && encoded != self.original() {
            encoded.replace("\r\n", "\n")
        } else {
            encoded
        }
    }
}

impl DesktopApp {
    pub(crate) fn can_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.deletion.busy {
            self.notify_error(self.lang().pick(
                "正在删除本地数据，请稍后再退出。",
                "Local deletion in progress. Please wait before quitting.",
            ));
            return false;
        }
        let book = &mut self.workspace.editors;
        if book.closing {
            return false;
        }
        if !book.has_drafts(None, None) {
            self.prepare_exit(window);
            return true;
        }
        let saving = book.tabs.iter().any(|tab| tab.busy && tab.review.is_some());
        book.closing = true;
        let l = self.lang();
        let mut buttons = vec![gpui::PromptButton::Cancel(l.pick("返回", "Go back").into())];
        if !saving {
            buttons.push(gpui::PromptButton::Other(
                l.pick("丢弃并退出", "Discard and quit").into(),
            ));
        }
        let message = if saving {
            l.pick(
                "远程文件正在保存，请等待保存结果后再退出。",
                "A remote save is in progress. Wait for it to finish before quitting.",
            )
        } else {
            l.pick(
                "仍有未保存的远程文件。退出会丢弃编辑草稿。",
                "Quitting will discard unsaved remote file drafts.",
            )
        };
        let choice = window.prompt(gpui::PromptLevel::Warning, message, None, &buttons, cx);
        let weak = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let discard = matches!(choice.await, Ok(1)) && !saving;
                let _ = cx.update(|window, cx| {
                    let _ = weak.update(cx, |app, _| {
                        app.workspace.editors.closing = false;
                        if discard {
                            app.prepare_exit(window);
                            window.remove_window();
                        }
                    });
                });
            })
            .detach();
        false
    }

    pub(crate) fn open_editor(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = &self.workspace.files;
        let (Some(FilePreview::Loaded(file)), Some(folder)) = (&files.preview, &files.folder)
        else {
            return;
        };
        if files.target != Some(target) || self.file_target() != Some(target) || file.binary {
            return;
        }
        let Some(text) = file.content.as_deref() else {
            return;
        };
        let Some(name) = file.path.rsplit('/').next() else {
            return;
        };
        if folder.child_path(name).ok().as_deref() != Some(&file.path) {
            return;
        }
        let p = self.palette();
        let book = &mut self.workspace.editors;
        let backup = book.journal.backup(target, file);
        let id = if let Some(tab) = book
            .tabs
            .iter_mut()
            .find(|t| t.target == target && t.base.path == file.path)
        {
            if !tab.busy {
                tab.folder = folder.clone();
                tab.review = None;
                tab.discard = false;
                if tab.base.version.sha256 != file.version.sha256 && tab.dirty {
                    tab.conflict = Some(file.clone());
                } else {
                    tab.conflict = None;
                    if !tab.dirty && tab.base.version.sha256 != file.version.sha256 {
                        tab.backup = backup;
                        tab.base = file.clone();
                        tab.input
                            .update(cx, |field, cx| field.set_text(editable(text), window, cx));
                    }
                }
                tab.error = None;
            }
            tab.id
        } else {
            book.serial += 1;
            let id = book.serial;
            let input = Self::new_editor_input(id, text, &p, cx);
            book.tabs.push(Tab {
                force_lf: self.config.ui.terminal_options.force_lf,
                id,
                target,
                folder: folder.clone(),
                name: name.to_owned(),
                base: file.clone(),
                input: input.clone(),
                dirty: false,
                revision: 0,
                busy: false,
                review: None,
                discard: false,
                conflict: None,
                error: None,
                backup,
            });
            id
        };
        book.active.insert(target, id);
        self.workspace.files.preview = None;
        cx.notify();
    }

    fn new_editor_input(
        id: u64,
        text: &str,
        p: &rust_ops_ui::theme::OpsPalette,
        cx: &mut Context<Self>,
    ) -> Entity<TextArea> {
        let input =
            cx.new(|cx| TextArea::file_editor(editable(text), p.fg.into(), p.text(13.), cx));
        cx.subscribe(&input, move |app, _, event: &TextInputEvent, cx| {
            let Some(tab) = app.workspace.editors.tab(id) else {
                return;
            };
            match event {
                TextInputEvent::Changed => {
                    tab.dirty = tab.original() != tab.text(cx);
                    tab.revision = tab.revision.wrapping_add(1);
                    tab.review = None;
                    tab.discard = false;
                    tab.error = None;
                    app.workspace
                        .editors
                        .cancel_inline_for(inline::Owner::File(id));
                    cx.notify();
                }
                TextInputEvent::Submit => app.review_editor(id, cx),
            }
        })
        .detach();
        input
    }
    fn preview_restore(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(target) = self.file_target() else {
            return;
        };
        let Some(rt) = self.runtime.handle() else {
            self.notify_error("后台服务不可用");
            return;
        };
        let Some(tab) = self.workspace.editors.tab(id) else {
            return;
        };
        if tab.target != target || !tab.can_restore() || tab.text(cx) != tab.original() {
            return;
        }
        let Some(backup) = &tab.backup else { return };
        let path = backup.path.clone();
        let hash = backup.hash.clone();
        let before = tab.original().to_owned();
        let version = tab.revision;
        let folder = tab.folder.clone();
        tab.busy = true;
        tab.error = None;
        self.workspace.files.cancel_file_open();
        self.workspace.editors.active.insert(target, id);
        self.show_inspector(crate::gpui_app::AuxTab::Files, cx);
        let task = rt.spawn(async move {
            let bytes = folder
                .read_edit_backup(&path, &hash)
                .await
                .map_err(|e| redact_str(&format!("{e:#}")))?;
            if before == bytes {
                return Err("备份与当前内容一致，无需恢复。".into());
            }
            let mut review = compare(&before, bytes)?;
            review.restore = true;
            Ok::<_, String>(review)
        });
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err("备份读取中断，未写入。".into()));
            let _ = this.update(cx, |app, cx| {
                let Some(tab) = app.workspace.editors.tab(id) else {
                    return;
                };
                tab.busy = false;
                if tab.revision == version && tab.target == target && tab.can_restore() {
                    match result {
                        Ok(review) => tab.review = Some(review),
                        Err(e) => tab.error = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn review_editor(&mut self, id: u64, cx: &mut Context<Self>) {
        self.workspace
            .editors
            .cancel_inline_for(inline::Owner::File(id));
        let Some(tab) = self.workspace.editors.tab(id) else {
            return;
        };
        if !tab.dirty || tab.conflict.is_some() || tab.busy || tab.review.is_some() {
            return;
        }
        tab.discard = false;
        let version = tab.revision;
        let bytes = tab.text(cx);
        let path = tab.base.path.clone();
        let before = tab.original().to_owned();
        tab.busy = true;
        tab.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let checked = preflight::check(&path, &bytes)?;
                    let mut review = compare(&before, bytes)?;
                    review.checked = checked;
                    Ok::<_, String>(review)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(tab) = app.workspace.editors.tab(id) else {
                    return;
                };
                tab.busy = false;
                if tab.revision == version {
                    match result {
                        Ok(review) => tab.review = Some(review),
                        Err(e) => tab.error = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_editor(&mut self, id: u64, test_nginx: bool, cx: &mut Context<Self>) {
        let Some(target) = self.file_target() else {
            self.notify_error(self.lang().pick(
                "请重新连接服务器后打开文件核对版本。",
                "Reconnect and reopen the file to verify its version.",
            ));
            return;
        };
        if self.access() == rust_ops_agent::PermissionMode::ReadOnly {
            self.notify_error(self.lang().pick(
                "当前为只读，未修改远程文件。",
                "Read-only mode. The remote file was not changed.",
            ));
            return;
        }
        let Some(policy) = self.panel_policy(target) else {
            self.notify_error("无法核实当前目标与权限，未保存。请重新连接并核对文件。");
            return;
        };
        let book = &mut self.workspace.editors;
        if book.active.get(&target) != Some(&id) {
            return;
        }
        let Some(tab) = book.tab(id) else { return };
        let Some(review) = tab.review.as_ref() else {
            return;
        };
        let restore = review.restore;
        if test_nginx && (restore || tab.name != "nginx.conf") {
            return;
        }
        let valid = if restore {
            !tab.dirty && tab.backup.is_some() && tab.text(cx) == tab.original()
        } else {
            tab.text(cx) == review.bytes
        };
        if tab.target != target || tab.busy || tab.conflict.is_some() || !valid {
            return;
        }
        // The user confirmed these exact bytes in the editor's Diff. Honor a
        // mandatory denial even if it was configured after the preview opened.
        if tab.folder.child_path(&tab.name).ok().as_deref() != Some(tab.base.path.as_str()) {
            self.notify_error("预览路径与保存目标不一致，请重新打开文件。");
            return;
        }
        if let Err(reason) = policy.confirmed_file(&tab.base.path, true) {
            self.notify_error(reason);
            return;
        }
        if test_nginx {
            // The final argument is a fresh, private staging name minted in SFTP.
            if let rust_ops_agent::Decision::Deny(reason) = policy.rules.evaluate(
                policy.mode,
                &rust_ops_agent::ToolInvocation::RunCommand {
                    command: "nginx -t -q -c".into(),
                    timeout_seconds: 15,
                },
            ) {
                self.notify_error(reason);
                return;
            }
        }
        let revision = tab.revision;
        let text = review.bytes.clone();
        let folder = tab.folder.clone();
        let name = tab.name.clone();
        let expected = tab.base.version.clone();
        let before = tab.original().to_owned();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let title = format!("SFTP · {}", tab.name);
        let task = self
            .runtime
            .scheduler()
            .spawn(title, move |ctx| async move {
                let result = folder
                    .save_checked_edit(&name, &expected, &text, test_nginx, || ctx.begin_publish())
                    .await;
                let result = result.map_err(|e| redact_str(&format!("{e:#}")));
                let outcome = match &result {
                    Ok(EditResult::Saved { .. }) => Ok(()),
                    Ok(EditResult::Conflict(_)) => {
                        Err(anyhow::anyhow!("版本冲突，未写入 / Version conflict"))
                    }
                    Err(err) => Err(anyhow::anyhow!("{err}")),
                };
                let preview = match &result {
                    Ok(EditResult::Saved { file, .. }) => file
                        .content
                        .as_deref()
                        .map(|after| Preview::new(&before, after)),
                    _ => None,
                };
                let _ = tx.send((result, preview));
                outcome
            });
        if let Err(err) = task {
            tab.error = Some(err.to_string());
            cx.notify();
            return;
        }
        tab.busy = true;
        tab.error = None;
        cx.spawn(async move|this,cx|{
            let (result,preview)=rx.await.unwrap_or_else(|_|(Err("保存结果未确认 / Save unverified".into()),None));
            let _=this.update(cx,|app,cx|{
                let current=app.file_target();
                let p=app.palette();
                let book = &mut app.workspace.editors;
                let Some(tab) = book.tabs.iter_mut().find(|t| t.id==id && t.target==target) else{return};
                tab.busy=false;
                tab.review=None;
                match result {
                    Ok(EditResult::Saved{file,backup})=>{
                        tab.backup=Some(Backup{path:backup,hash:tab.base.version.sha256.clone()});
                        if let Some(diff) = preview {
                            let origin = if restore {Origin::Restore} else {Origin::Editor};
                            book.journal.record(target, origin, &file, tab.backup.clone(), diff);
                        }
                        if restore && tab.revision==revision {
                            tab.input=Self::new_editor_input(id,file.content.as_deref().unwrap_or_default(),&p,cx);
                            tab.revision=tab.revision.wrapping_add(1);
                        }
                        tab.base=file;
                        tab.dirty=tab.text(cx)!=tab.original();
                        let files=&mut app.workspace.files;
                        if current==Some(target) && files.target==Some(target) {
                            if let Some(entry)=files.entries.iter_mut().find(|e|e.path==tab.base.path){
                                entry.size=tab.base.size;
                                entry.modified_at=tab.base.version.modified_at;
                            }
                            if matches!(&files.preview,Some(FilePreview::Loaded(f)) if f.path==tab.base.path){
                                files.preview=Some(FilePreview::Loaded(tab.base.clone()));
                            }
                        }
                    }
                    Ok(EditResult::Conflict(latest))=>tab.conflict=Some(latest),
                    Err(err)=>tab.error=Some(err),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_round_trip_preserves_existing_endings_and_bom() {
        for original in ["", "a\n", "x\r\ny", "\u{feff}中文\r\n", "x\r\nfoo\nbar"] {
            assert_eq!(encode(original, &editable(original)), original);
        }
        assert_eq!(encode("\u{feff}x\r\n", "a\nb\r\n"), "\u{feff}a\r\nb\r\n");
    }
    #[test]
    fn review_includes_trailing_newline_and_line_numbers() {
        let r = compare("a\nb\n", "a\n中".into()).unwrap();
        assert_eq!(r.counts, Some((1, 1)));
        assert!(r.newline_changed);
        assert_eq!(r.rows.last().unwrap().new_no, Some(2));
        let r = compare("a", "a\n".into()).unwrap();
        assert!(r.newline_changed);
        assert!(compare("", "a".repeat(MAX_EDIT_BYTES as usize + 1)).is_err());
    }
}
