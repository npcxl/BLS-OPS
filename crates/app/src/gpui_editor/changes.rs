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
    fn changed_tabs(&self) -> impl Iterator<Item = &Tab> {
        let owner = self.chat.current_session.zip(self.selected_server);
        self.workspace.editors.tabs.iter().filter(move |t| {
            Some(t.target) == owner
                && (t.dirty || t.conflict.is_some() || t.backup.is_some() || t.review.is_some())
        })
    }

    pub(crate) fn changed_file_count(&self) -> usize {
        self.changed_tabs().count()
    }

    pub(crate) fn render_changes(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut column = div().w_full().flex().flex_col().gap(px(10.));
        let mut count = 0;
        for tab in self.changed_tabs() {
            count += 1;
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
                    .when_some(tab.review.as_ref(), |b, r| {
                        b.child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_color(p.success)
                                        .child(format!("+{}", r.additions)),
                                )
                                .child(
                                    div()
                                        .text_color(p.danger)
                                        .child(format!("−{}", r.deletions)),
                                ),
                        )
                    })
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
                                        if this.chat.current_session.zip(this.selected_server)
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
        let header = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(Icon::Diff.tinted(16., p.fg_muted))
            .child(l.pick("文件变更", "File changes"))
            .child(div().text_color(p.fg_subtle).child(count.to_string()));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(header)
            .when(count == 0, |b| {
                b.child(
                    div()
                        .py(px(34.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .child(Icon::Diff.tinted(32., p.fg_subtle))
                        .child(div().text_color(p.fg_muted).text_center().child(
                            l.pick("当前会话没有打开的文件变更", "No open edits for this chat"),
                        ))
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
            .child(column)
            .into_any_element()
    }
}
