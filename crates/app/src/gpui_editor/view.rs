use super::*;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem};
use rust_ops_common::file_diff::DiffKind;
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::mono_font,
    widgets::{button, icon_button, ButtonKind},
};

impl DesktopApp {
    pub(crate) fn editor_workspace(
        &self,
        target: Target,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, Option<AnyElement>)> {
        let p = self.palette();
        let l = self.lang();
        let book = &self.workspace.editors;
        let mut iter = book.tabs.iter().filter(|t| t.target == target).peekable();
        iter.peek()?;
        let selected = book.active.get(&target).copied();
        let mut editor = None;
        let mut bar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(3.))
            .rounded_md()
            .bg(p.surface2)
            .p(px(4.))
            .child(
                icon_button(&p)
                    .id("editor-files")
                    .motion_icon(Icon::Folder, 14., p.nav_icon(selected.is_none()))
                    .child(l.pick("目录", "Files"))
                    .when(selected.is_none(), |el| el.bg(p.surface1).shadow_sm())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.workspace.editors.active.remove(&target);
                        this.workspace.files.preview = None;
                        cx.notify();
                    })),
            );
        for tab in iter {
            let id = tab.id;
            let active = Some(id) == selected;
            if active {
                editor = Some(self.render_editor(tab, width, cx));
            }
            bar = bar.child(
                icon_button(&p)
                    .id(format!("edit-tab-{id}"))
                    .max_w(px((width - 54.).clamp(125., 260.)))
                    .when(active, |el| el.bg(p.surface1).shadow_sm().text_color(p.fg))
                    .when(tab.dirty, |el| {
                        el.child(div().size(px(6.)).rounded_full().bg(p.warning))
                    })
                    .child(div().min_w(px(0.)).truncate().child(tab.name.clone()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let book = &mut this.workspace.editors;
                        book.active.insert(target, id);
                        if let Some(t) = book.tab(id) {
                            if t.review.is_none() {
                                window.focus(&t.input.read(cx).focus_handle_clone(), cx);
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        Some((bar.into_any_element(), editor))
    }

    fn render_editor(&self, tab: &Tab, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let id = tab.id;
        let target = tab.target;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .w_full()
            .child(
                div()
                    .text_size(p.text(12.))
                    .font(mono_font())
                    .text_color(p.fg_muted)
                    .child(tab.base.path.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        div()
                            .text_color(if tab.dirty { p.warning } else { p.fg_subtle })
                            .text_size(p.text(11.))
                            .child(format!(
                                "{} · UTF-8 · {}",
                                if tab.dirty {
                                    l.pick("未保存", "Modified")
                                } else {
                                    l.pick("已同步", "Loaded")
                                },
                                if crlf(tab.original()) {
                                    "CRLF"
                                } else if tab.original().contains("\r\n") {
                                    "Mixed"
                                } else {
                                    "LF"
                                }
                            )),
                    )
                    .when(!tab.busy, |el| {
                        el.child(
                            icon_button(&p)
                                .id("editor-close")
                                .motion_icon(Icon::Close, 13., p.icon())
                                .child(l.pick("关闭", "Close"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    let book = &mut this.workspace.editors;
                                    if let Some(t) = book.tab(id) {
                                        if t.dirty {
                                            t.discard = true;
                                        } else {
                                            book.active.remove(&target);
                                            book.tabs.retain(|t| t.id != id);
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            );
        if tab.discard {
            return panel
                .child(l.pick(
                    "关闭会丢弃这个文件的未保存修改。",
                    "Closing discards unsaved changes to this file.",
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(5.))
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id("keep-draft")
                                .child(l.pick("继续编辑", "Keep editing"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(t) = this.workspace.editors.tab(id) {
                                        t.discard = false;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Danger)
                                .id("discard-draft")
                                .child(l.pick("丢弃修改", "Discard"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    let book = &mut this.workspace.editors;
                                    book.active.remove(&target);
                                    book.tabs.retain(|t| t.id != id);
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element();
        }
        if let Some(message) = &tab.error {
            panel = panel.child(div().text_color(p.danger).child(message.clone()));
        }
        if let Some(backup) = &tab.backup {
            let path = backup.clone();
            panel = panel.child(
                div()
                    .rounded_md()
                    .bg(p.surface2)
                    .p(px(7.))
                    .text_size(p.text(12.))
                    .child(
                        div()
                            .text_color(p.success)
                            .child(l.pick("上次保存已回读验证", "Last save verified")),
                    )
                    .child(div().text_color(p.fg_muted).child(path.clone()))
                    .child(
                        icon_button(&p)
                            .id("copy-backup")
                            .motion_icon(Icon::Copy, 13., p.icon())
                            .child(l.pick("复制备份路径", "Copy backup path"))
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
                            })),
                    ),
            );
        }
        if tab.conflict.is_some() {
            panel=panel.child(div().text_color(p.warning).child(l.pick(
                "远端内容已变化，本次未写入。草稿已保留。重新比较后，请检查其他人的改动。",
                "Remote content changed. Your draft is intact. Compare against the latest version before saving.")))
                .child(button(&p,ButtonKind::Secondary).id("editor-compare-latest")
                    .child(l.pick("与最新版本比较","Compare with latest"))
                    .on_click(cx.listener(move|this,_:&ClickEvent,_,cx|{
                        if let Some(t)=this.workspace.editors.tab(id){
                            if let Some(base)=t.conflict.take(){
                                t.base=base;
                                t.dirty=t.text(cx)!=t.original();
                                t.revision+=1;
                                this.review_editor(id,cx);
                            }
                        }
                        cx.notify();
                    })));
        }
        if tab.busy {
            return panel
                .child(if tab.review.is_some() {
                    l.pick("正在备份、保存并回读…", "Backing up, saving and verifying…")
                } else {
                    l.pick("正在比较…", "Comparing…")
                })
                .into_any_element();
        }
        if let Some(review) = &tab.review {
            return panel
                .child(self.render_review(id, review, cx))
                .into_any_element();
        }
        tab.input.update(cx, |input, cx| {
            input.set_wrap_width(px((width - 55.).max(80.)), cx);
            input.set_font_size(p.text(13.), cx);
            input.set_color(p.fg.into(), cx);
        });
        panel
            .child(
                div()
                    .w_full()
                    .id("editor-text-area")
                    .min_h(px(170.))
                    .p(px(10.))
                    .rounded_md()
                    .bg(p.code_bg)
                    .border_1()
                    .border_color(p.line)
                    .child(tab.input.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(t) = this.workspace.editors.tab(id) {
                            window.focus(&t.input.read(cx).focus_handle_clone(), cx);
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(p.text(11.))
                            .text_color(p.fg_subtle)
                            .child(format!(
                                "{} · {}",
                                crate::gpui_transfers::size_label(tab.text(cx).len() as u64),
                                if cfg!(target_os = "macos") {
                                    "⌘S"
                                } else {
                                    "Ctrl+S"
                                }
                            )),
                    )
                    .when(tab.dirty && tab.conflict.is_none(), |el| {
                        el.child(
                            button(&p, ButtonKind::Primary)
                                .id("editor-review")
                                .child(l.pick("查看修改", "Review changes"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.review_editor(id, cx)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_review(&self, id: u64, review: &Review, cx: &mut Context<Self>) -> AnyElement {
        const PAGE: usize = 80;
        let p = self.palette();
        let l = self.lang();
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button(&p, ButtonKind::Secondary)
                    .id("editor-back")
                    .child(l.pick("返回编辑", "Edit"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(t) = this.workspace.editors.tab(id) {
                            t.review = None;
                            window.focus(&t.input.read(cx).focus_handle_clone(), cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                button(&p, ButtonKind::Primary)
                    .id("editor-confirm")
                    .child(l.pick("备份并保存", "Back up & save"))
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.save_editor(id, cx)),
                    ),
            );
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(l.pick("修改预览", "Review"))
                    .child(
                        div()
                            .text_color(p.success)
                            .child(format!("+{}", review.additions)),
                    )
                    .child(
                        div()
                            .text_color(p.danger)
                            .child(format!("−{}", review.deletions)),
                    ),
            )
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick(
                        "确认后会替换远程文件，原件保留在同一目录的 .bak 文件中。",
                        "Saving replaces the remote file and keeps a .bak copy beside it.",
                    )),
            )
            .child(controls);
        if review.newline_changed {
            panel = panel.child(div().text_color(p.warning).child(
                if review.bytes.ends_with('\n') {
                    l.pick("新增末尾换行", "Added final newline")
                } else {
                    l.pick("移除末尾换行", "Removed final newline")
                },
            ));
        }
        let pages = review.rows.len().div_ceil(PAGE);
        if pages > 1 {
            let mut nav = div()
                .flex()
                .justify_between()
                .items_center()
                .child(format!("{} / {pages}", review.page + 1));
            for (label, next) in [
                (l.pick("上一页", "Prev"), review.page.checked_sub(1)),
                (
                    l.pick("下一页", "Next"),
                    (review.page + 1 < pages).then_some(review.page + 1),
                ),
            ] {
                if let Some(next) = next {
                    nav = nav.child(
                        icon_button(&p)
                            .id(("review-page", next))
                            .child(label)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(view) = this
                                    .workspace
                                    .editors
                                    .tab(id)
                                    .and_then(|tab| tab.review.as_mut())
                                {
                                    view.page = next;
                                    cx.notify();
                                }
                            })),
                    );
                }
            }
            panel = panel.child(nav);
        }
        let mut lines = div()
            .rounded_md()
            .overflow_hidden()
            .font(mono_font())
            .text_size(p.text(12.))
            .bg(p.code_bg);
        let mut last = None;
        for row in review.rows.iter().skip(PAGE * review.page).take(PAGE) {
            let (sign, color, number) = match row.kind {
                DiffKind::Context => (" ", p.fg_muted, row.new_no),
                DiffKind::Add => ("+", p.success, row.new_no),
                DiffKind::Del => ("−", p.danger, row.old_no),
            };
            if let (Some(prev), Some(n)) = (last, row.new_no) {
                if n > prev + 1 {
                    lines = lines.child(div().text_color(p.fg_subtle).child("  ⋯"));
                }
            }
            if row.new_no.is_some() {
                last = row.new_no;
            }
            lines = lines.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .px(px(5.))
                    .py(px(2.))
                    .text_color(color)
                    .when(row.kind != DiffKind::Context, |el| {
                        el.bg(color.opacity(0.10))
                    })
                    .child(
                        div()
                            .flex_none()
                            .child(format!("{:>3} {sign}", number.unwrap_or(0))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(row.text.replace('\r', "␍")),
                    ),
            );
        }
        panel.child(lines).into_any_element()
    }
}
