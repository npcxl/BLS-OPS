//! Read-only history of verified writes. Expanding a row never starts SFTP.
use super::*;
use crate::{
    file_changes::{Write, LIMIT},
    gpui_app::AuxTab,
};
use gpui::{div, prelude::*, px, ClickEvent, ClipboardItem, Div, FontWeight};
use rust_ops_ui::{
    icons::Icon,
    theme::mono_font,
    widgets::{button, icon_button, ButtonKind},
};

impl DesktopApp {
    pub(super) fn write_history(&self, target: Target, cx: &mut Context<Self>) -> Option<Div> {
        let journal = &self.workspace.editors.journal;
        let groups = journal.groups(target);
        if groups.is_empty() {
            return None;
        }
        let p = self.palette();
        let l = self.lang();
        let total: usize = groups.iter().map(Vec::len).sum();
        let last = journal.last_ai(target);
        let filtered = last.is_some() && journal.last_ai_for == Some(target);
        let mut body = div().w_full().flex().flex_col().gap(px(4.)).child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .items_center()
                .child(Icon::Check.tinted(15., p.success))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(l.pick("已验证写入", "Verified writes")),
                )
                .child(
                    div()
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .child(format!(
                            "{} {} · {total} {}",
                            groups.len(),
                            l.pick("个文件", "files"),
                            l.pick("次", "writes")
                        )),
                )
                .when(
                    last.is_some_and(|run| {
                        filtered
                            || journal
                                .for_target(target)
                                .any(|w| w.origin != Origin::Agent(run))
                    }),
                    |row| {
                        row.child(
                            button(&p, ButtonKind::Secondary)
                                .id("write-scope")
                                .text_size(p.text(12.))
                                .child(if filtered {
                                    l.pick("显示全部写入", "All writes")
                                } else {
                                    l.pick("仅最近 AI 写入轮次", "Latest AI run with writes")
                                })
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if a.chat.current_session.zip(a.panel_server()) == Some(target)
                                    {
                                        let history = &mut a.workspace.editors.journal;
                                        history.last_ai_for = (!filtered).then_some(target);
                                        history.expanded = None;
                                        cx.notify();
                                    }
                                })),
                        )
                    },
                ),
        );
        for versions in groups {
            body = body.child(self.write_row(&versions, cx));
        }
        Some(
            body.child(
                div()
                    .mt(px(6.))
                    .text_color(p.fg_subtle)
                    .text_size(p.text(11.5))
                    .child(format!(
                        "{}{LIMIT}{}",
                        l.pick("仅保留本次启动后最近 ", "In memory since launch · last "),
                        l.pick(
                            " 次文本写入。按次展示差异，不含终端命令或上传。",
                            " text writes. Diffs are per write. Excludes shell commands and uploads."
                        )
                    )),
            ),
        )
    }

    fn write_row(&self, versions: &[&Write], cx: &mut Context<Self>) -> Div {
        let book = &self.workspace.editors;
        let p = self.palette();
        let l = self.lang();
        let selected = versions
            .iter()
            .position(|w| Some(w.seq) == book.journal.expanded);
        let index = selected.unwrap_or(0);
        let open = selected.is_some();
        let w = versions[index];
        let seq = w.seq;
        let target = w.target;
        let label = match w.origin {
            Origin::Editor => l.pick("手动保存", "Editor"),
            Origin::Restore => l.pick("恢复备份", "Restore"),
            Origin::Agent(_) if w.backup.is_none() => l.pick("AI 新建", "AI created"),
            Origin::Agent(_) => l.pick("AI 修改", "AI edited"),
        };
        let path = redact_str(&w.path);
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let toggle = div()
            .id(format!("write-{seq}"))
            .role(gpui::Role::Button)
            .cursor_pointer()
            .w_full()
            .rounded(px(5.))
            .px(px(5.))
            .py(px(7.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .hover(move |s| s.bg(p.surface2))
            .tooltip(crate::gpui_chrome::hint(&p, &path))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(if open { Icon::Down } else { Icon::Next }.tinted(13., p.fg_muted))
                    .child(crate::file_icons::file(&name, 16., p.fg_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .when_some(w.diff.counts.filter(|n| *n != (0, 0)), |row, (add, del)| {
                        row.child(
                            div()
                                .text_size(p.text(12.))
                                .text_color(p.success)
                                .child(format!("+{add}")),
                        )
                        .child(
                            div()
                                .text_size(p.text(12.))
                                .text_color(p.danger)
                                .child(format!("−{del}")),
                        )
                    }),
            )
            .child(
                div()
                    .pl(px(19.))
                    .font(mono_font())
                    .text_size(p.text(11.5))
                    .text_color(p.fg_muted)
                    .truncate()
                    .child(path.clone()),
            )
            .child(
                div()
                    .pl(px(19.))
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .text_color(p.fg_subtle)
                    .text_size(p.text(11.5))
                    .child(format!("{label} · {}", w.time.format("%m/%d %H:%M:%S")))
                    .when(versions.len() > 1, |row| {
                        row.child(format!(
                            "· {} {}/{}",
                            l.pick("版本", "Version"),
                            versions.len() - index,
                            versions.len()
                        ))
                    })
                    .when(w.returned_to_previous, |row| {
                        row.child(
                            div()
                                .text_color(p.fg_muted)
                                .child(l.pick("与此前版本一致", "Matches an earlier version")),
                        )
                    })
                    .when(w.diff.omission.is_some(), |row| {
                        row.child(
                            div()
                                .text_color(p.warning)
                                .child(l.pick("差异受限", "Limited diff")),
                        )
                    }),
            )
            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                if a.chat.current_session.zip(a.panel_server()) == Some(target) {
                    a.workspace.editors.journal.expanded = (!open).then_some(seq);
                    cx.notify();
                }
            }));
        let mut row = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(5.))
            .border_b_1()
            .border_color(p.hairline)
            .pb(px(5.))
            .child(toggle);
        if !open {
            return row;
        }
        let mut tools = div().flex().items_center().flex_wrap().gap(px(5.));
        for (next, text) in [
            (versions.get(index + 1), l.pick("上一次", "Previous")),
            (
                index.checked_sub(1).and_then(|i| versions.get(i)),
                l.pick("下一次", "Next"),
            ),
        ] {
            if let Some(other) = next {
                let next = other.seq;
                tools = tools.child(
                    button(&p, ButtonKind::Secondary)
                        .id(format!("version-{next}"))
                        .child(text)
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.chat.current_session.zip(a.panel_server()) == Some(target) {
                                a.workspace.editors.journal.expanded = Some(next);
                                cx.notify();
                            }
                        })),
                );
            }
        }
        let location = w.path.clone();
        tools = tools.child(
            icon_button(&p)
                .id(format!("locate-write-{seq}"))
                .child(Icon::Folder.tinted(14., p.fg_muted))
                .child(l.pick("定位文件", "Locate"))
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if a.chat.current_session.zip(a.panel_server()) == Some(target) {
                        a.reveal_reply_path(&location, cx);
                    }
                })),
        );
        let copy = |key: &str, label: &'static str, text: String| {
            icon_button(&p)
                .id(format!("copy-{key}-{seq}"))
                .child(Icon::Copy.tinted(13., p.fg_muted))
                .child(label)
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                })
        };
        tools = tools.child(copy("path", l.pick("复制路径", "Copy path"), path));
        if let Some(backup) = &w.backup {
            tools = tools.child(copy(
                "backup",
                l.pick("复制备份路径", "Copy backup path"),
                redact_str(&backup.path),
            ));
        }
        // A previous version is a receipt only. Never let it operate the newest editor's restore control.
        if book
            .journal
            .latest(target, &w.path)
            .is_some_and(|latest| latest.seq == seq)
        {
            if let Some(tab) = book
                .tabs
                .iter()
                .find(|t| t.target == target && t.base.path == w.path)
            {
                if tab.can_restore()
                    && tab.base.version.sha256 == w.hash
                    && tab.backup.as_ref().map(|b| &b.path) == w.backup.as_ref().map(|b| &b.path)
                {
                    let id = tab.id;
                    tools = tools
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id(format!("open-saved-{seq}"))
                                .child(l.pick("打开文件", "Open file"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if a.chat.current_session.zip(a.panel_server()) == Some(target)
                                    {
                                        a.workspace.files.cancel_file_open();
                                        a.workspace.editors.active.insert(target, id);
                                        a.show_inspector(AuxTab::Files, cx);
                                    }
                                })),
                        )
                        .child(self.restore_button(id, cx));
                }
            } else {
                let path = w.path.clone();
                tools = tools.child(
                    button(&p, ButtonKind::Secondary)
                        .id(format!("reopen-saved-{seq}"))
                        .child(l.pick("打开编辑器", "Open editor"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.chat.current_session.zip(a.panel_server()) != Some(target) {
                                return;
                            }
                            a.reopen_change(&path, cx);
                        })),
                );
            }
        }
        row = row.child(tools);
        if !w.diff.lines.is_empty() {
            let mut body = div()
                .id(format!("diff-{seq}"))
                .w_full()
                .overflow_x_scroll()
                .flex()
                .flex_col()
                .font(mono_font())
                .text_size(p.text(12.))
                .line_height(p.text(19.))
                .rounded(px(4.));
            for line in &w.diff.lines {
                let color = if line.starts_with('+') {
                    p.success
                } else {
                    p.danger
                };
                body = body.child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .whitespace_nowrap()
                        .bg(color.opacity(0.07))
                        .text_color(color)
                        .child(line.clone()),
                );
            }
            row = row.child(body);
        }
        if let Some(note) = w.diff.note(l) {
            row = row.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.warning)
                    .child(note),
            );
        } else if w.diff.lines.is_empty() {
            row = row.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick("没有可展示的行差异", "No line differences to display")),
            );
        }
        row
    }
}
