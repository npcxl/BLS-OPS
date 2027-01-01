//! File changes are scoped to the selected chat and server, just like editor tabs.
use super::*;
use crate::gpui_app::AuxTab;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, FontWeight};
use rust_ops_ui::{
    icons::Icon,
    theme::mono_font,
    widgets::{button, ButtonKind},
};

impl DesktopApp {
    // Only the verified, server-returned version and its own backup can be restored.
    pub(crate) fn capture_agent_edit(
        &mut self,
        applied: crate::approval::Applied,
        cx: &mut Context<Self>,
    ) {
        let crate::approval::Applied {
            target,
            folder,
            file,
            backup,
            run,
            diff,
        } = applied;
        if !self.chat.sessions.iter().any(|s| s.id == target.0)
            || !self.servers.iter().any(|s| s.id == target.1)
        {
            return;
        }
        let Some(name) = file.path.rsplit('/').next().map(str::to_owned) else {
            return;
        };
        if folder.child_path(&name).ok().as_ref() != Some(&file.path) {
            return;
        }
        let p = self.palette();
        let book = &mut self.workspace.editors;
        book.journal
            .record(target, Origin::Agent(run), &file, backup.clone(), diff);
        let content = file.content.as_deref().unwrap_or_default();
        if let Some(tab) = book
            .tabs
            .iter_mut()
            .find(|t| t.target == target && t.base.path == file.path)
        {
            if tab.dirty || tab.busy || tab.conflict.is_some() || tab.review.is_some() {
                tab.conflict = Some(file);
                tab.review = None;
            } else {
                tab.input = Self::new_editor_input(tab.id, content, &p, cx);
                tab.base = file;
                tab.folder = folder;
                tab.backup = backup;
                tab.revision = tab.revision.wrapping_add(1);
            }
        } else if backup.is_some() {
            // A creation has no version to restore. Don't open an invisible editor
            // that would block renaming the new file in the remote file panel.
            book.serial += 1;
            let id = book.serial;
            book.tabs.push(Tab {
                id,
                target,
                folder,
                name,
                input: Self::new_editor_input(id, content, &p, cx),
                base: file,
                dirty: false,
                revision: 0,
                busy: false,
                review: None,
                discard: false,
                conflict: None,
                error: None,
                backup,
                force_lf: self.config.ui.terminal_options.force_lf,
            });
        }
        cx.notify();
    }
    fn changed_tabs(&self) -> impl Iterator<Item = &Tab> {
        let owner = self.chat.current_session.zip(self.panel_server());
        self.workspace.editors.tabs.iter().filter(move |t| {
            Some(t.target) == owner
                && (t.dirty || t.conflict.is_some() || t.backup.is_some() || t.review.is_some())
        })
    }

    pub(crate) fn changed_paths(&self) -> Vec<&str> {
        let Some(target) = self.chat.current_session.zip(self.panel_server()) else {
            return Vec::new();
        };
        self.workspace.editors.journal.paths(
            target,
            self.reviewing_paths()
                .chain(self.changed_tabs().map(|tab| tab.base.path.as_str())),
        )
    }

    pub(crate) fn open_rewind(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.chat.current_session.zip(self.panel_server()) else {
            self.notify_error(
                self.lang()
                    .pick("请先选择服务器对话", "Select a server chat first"),
            );
            return;
        };
        self.workspace.editors.rewind = Some(target);
        cx.notify()
    }

    pub(crate) fn rewind_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = self.workspace.editors.rewind?;
        if Some(target) != self.chat.current_session.zip(self.panel_server()) {
            return None;
        }
        let p = self.palette();
        let l = self.lang();
        let mut list = div()
            .id("rollback-list")
            .max_h(p.text(128.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(3.));
        let mut count = 0;
        for tab in self.changed_tabs().filter(|t| t.backup.is_some()) {
            let id = tab.id;
            count += 1;
            list = list.child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(8.))
                    .items_center()
                    .child(
                        div()
                            .id(format!("restore-path-{id}"))
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .tooltip(crate::gpui_chrome::hint(&p, &tab.base.path))
                            .child(tab.base.path.clone()),
                    )
                    .when(tab.can_restore(), |d| d.child(self.restore_button(id, cx)))
                    .when(!tab.can_restore(), |d| {
                        d.child(
                            div()
                                .text_color(p.fg_muted)
                                .child(l.pick("请先处理编辑或冲突", "Resolve changes first")),
                        )
                    }),
            );
        }
        let label = if count == 0 {
            l.pick(
                "当前对话没有可核验的文件备份",
                "No verified backups in this chat",
            )
        } else {
            l.pick(
                "选择备份查看差异，确认后再恢复",
                "Preview a backup before restoring",
            )
        };
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .rounded(px(9.))
                .border_1()
                .border_color(p.line)
                .bg(p.surface1)
                .py(px(7.))
                .px(px(12.))
                .text_size(p.text(12.))
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .items_center()
                        .child(Icon::History.symbol(14., p.fg_muted))
                        .child(div().flex_1().min_w(px(0.)).child(label))
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("rewind-close")
                                .child(l.pick("关闭", "Close"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.workspace.editors.rewind = None;
                                    cx.notify()
                                })),
                        ),
                )
                .when(count != 0, |d| d.child(list))
                .into_any_element(),
        )
    }

    pub(crate) fn render_changes(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut column = div().w_full().flex().flex_col().gap(px(10.));
        let count = self.changed_paths().len();
        if let Some(review) = self.reviewing_file_panel(cx) {
            column = column
                .child(
                    div()
                        .text_size(p.text(12.))
                        .text_color(p.warning)
                        .child(l.pick("待审批 · 尚未写入", "Pending approval · not written")),
                )
                .child(review);
        }
        for tab in self.changed_tabs() {
            if !tab.dirty
                && !tab.busy
                && tab.conflict.is_none()
                && tab.review.is_none()
                && self
                    .workspace
                    .editors
                    .journal
                    .latest(tab.target, &tab.base.path)
                    .is_some_and(|w| w.hash == tab.base.version.sha256)
            {
                continue; // The verified row below owns this clean editor's actions.
            }
            let id = tab.id;
            let target = tab.target;
            let (status, color) = if tab.conflict.is_some() {
                (l.pick("远端已更改", "Conflict"), p.danger)
            } else if tab.busy {
                (l.pick("处理中", "Working"), p.ai)
            } else if tab.review.is_some() {
                (l.pick("待确认", "In review"), p.warning)
            } else if tab.dirty {
                (l.pick("未保存", "Unsaved"), p.warning)
            } else {
                (l.pick("已保存", "Saved"), p.success)
            };
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(Icon::File.tinted(16., p.fg_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(tab.name.clone()),
                            )
                            .child(div().text_size(p.text(11.)).text_color(color).child(status)),
                    )
                    .child(
                        div()
                            .font(mono_font())
                            .text_size(p.text(12.))
                            .text_color(p.fg_subtle)
                            .child(tab.base.path.clone()),
                    )
                    .when_some(tab.review.as_ref(), |b, r| b.child(r.line_summary(&p, l)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .flex_wrap()
                            .child(
                                button(&p, ButtonKind::Secondary)
                                    .id(format!("inspect-edit-{id}"))
                                    .child(if tab.dirty && tab.conflict.is_none() {
                                        l.pick("查看差异", "Review diff")
                                    } else {
                                        l.pick("打开文件", "Open file")
                                    })
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if this.chat.current_session.zip(this.panel_server())
                                            != Some(target)
                                        {
                                            return;
                                        }
                                        this.workspace.files.cancel_file_open();
                                        this.workspace.editors.active.insert(target, id);
                                        this.show_inspector(AuxTab::Files, cx);
                                        this.review_editor(id, cx);
                                    })),
                            )
                            .when(tab.can_restore(), |v| v.child(self.restore_button(id, cx)))
                            .when_some(tab.backup.as_ref().map(|b| b.path.clone()), |b, path| {
                                b.child(
                                    button(&p, ButtonKind::Ghost)
                                        .id(format!("copy-edit-backup-{id}"))
                                        .child(l.pick("复制备份路径", "Copy backup path"))
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                path.clone(),
                                            ))
                                        }),
                                )
                            }),
                    ),
            );
        }
        if let Some(target) = self.chat.current_session.zip(self.panel_server()) {
            if let Some(history) = self.write_history(target, cx) {
                column = column.child(history);
            }
        }
        let receipts = if count == 0 {
            self.file_receipt_links(cx)
        } else {
            None
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(Icon::Diff.tinted(16., p.fg_muted))
            .child(l.pick("文件变更", "File changes"))
            .when(count > 0, |d| {
                d.child(div().text_color(p.fg_subtle).child(count.to_string()))
            });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(header)
            .when(count == 0 && receipts.is_none(), |b| {
                b.child(
                    div()
                        .py(px(34.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .child(Icon::Diff.tinted(32., p.fg_subtle))
                        .child(div().text_color(p.fg_muted).text_center().child(
                            l.pick("暂无可查看的变更", "No file changes to display"),
                        ))
                        .child(div().text_color(p.fg_subtle).text_size(p.text(12.)).text_center().child(
                            l.pick("这里显示草稿、待审批和已验证的文本写入。\n终端命令和上传不会生成逐行差异。","Shows drafts, pending approvals and verified writes.\nCommands and uploads do not produce line diffs.")))
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id("changes-open-files")
                                .child(l.pick("远程文件", "Remote files"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.show_inspector(AuxTab::Files, cx)
                                })),
                        ),
                )
            })
            .when_some(receipts,|b,rows| b.child(rows))
            .child(column)
            .into_any_element()
    }
}
