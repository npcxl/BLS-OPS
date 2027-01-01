use super::*;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem};
use rust_ops_common::file_diff::DiffKind;
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::mono_font,
    widgets::{button, icon_button, ButtonKind},
};

impl Review {
    pub(super) fn line_summary(
        &self,
        p: &rust_ops_ui::theme::OpsPalette,
        l: rust_ops_ui::theme::Language,
    ) -> gpui::Div {
        let row = div().flex().gap(px(8.));
        match self.counts {
            Some((0, 0)) if self.newline_changed => row
                .items_center()
                .child(Icon::WrapText.symbol(14., p.fg_muted))
                .child(l.pick("末尾换行", "Final newline")),
            Some((add, del)) => row
                .child(div().text_color(p.success).child(format!("+{add}")))
                .child(div().text_color(p.danger).child(format!("−{del}"))),
            None => row
                .text_color(p.warning)
                .child(l.pick("按整段替换展示", "Shown as a block replacement")),
        }
    }
}

impl DesktopApp {
    pub(super) fn restore_button(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        button(&self.palette(), ButtonKind::Secondary)
            .id(format!("preview-restore-{id}"))
            .child(self.lang().pick("预览恢复", "Preview restore"))
            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| a.preview_restore(id, cx)))
            .into_any_element()
    }

    pub(crate) fn editor_tabs(
        &self,
        target: Target,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let l = self.lang();
        let book = &self.workspace.editors;
        let mut iter = book.tabs.iter().filter(|t| t.target == target).peekable();
        iter.peek()?;
        let mut bar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(3.))
            .px(px(8.))
            .child(
                div()
                    .text_color(p.fg_muted)
                    .text_size(p.text(12.))
                    .child(l.pick("已打开", "Open files")),
            );
        for tab in iter {
            let id = tab.id;
            bar = bar.child(
                icon_button(&p)
                    .id(format!("edit-tab-{id}"))
                    .max_w(px((width - 54.).clamp(125., 260.)))
                    .bg(p.surface2)
                    .when(tab.dirty, |el| {
                        el.child(Icon::Pencil.tinted(12., p.warning))
                    })
                    .child(div().min_w(px(0.)).truncate().child(tab.name.clone()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.workspace.files.cancel_file_open();
                        this.workspace.editors.active.insert(target, id);
                        cx.notify();
                    })),
            );
        }
        Some(bar.into_any_element())
    }

    pub(super) fn render_editor(
        &self,
        tab: &Tab,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let id = tab.id;
        let target = tab.target;
        if !tab.discard && tab.review.is_none() && tab.conflict.is_none() {
            if let Some(rewrite) =
                self.inline_panel(inline::Owner::File(id), (height - 288.).max(124.), cx)
            {
                return rewrite;
            }
        }
        let mut panel = div().flex().flex_col().gap(px(9.)).w_full().child(
            div()
                .text_color(if tab.dirty { p.warning } else { p.fg_subtle })
                .text_size(p.text(12.))
                .child(format!(
                    "{} · UTF-8 · {}",
                    if tab.dirty {
                        l.pick("未保存", "Modified")
                    } else if tab.backup.is_some() {
                        l.pick("已保存", "Saved")
                    } else {
                        l.pick("已同步", "Loaded")
                    },
                    if tab.force_lf && tab.dirty {
                        "LF"
                    } else if crlf(tab.original()) {
                        "CRLF"
                    } else if tab.original().contains("\r\n") {
                        "Mixed"
                    } else {
                        "LF"
                    }
                )),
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
            let path = backup.path.clone();
            panel = panel.child(
                div()
                    .rounded(px(8.))
                    .bg(p.surface2)
                    .border_1()
                    .border_color(p.hairline)
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(p.text(12.))
                    .child(
                        div()
                            .text_color(p.success)
                            .child(l.pick("上次保存已回读验证", "Last save verified")),
                    )
                    .child(div().text_color(p.fg_muted).child(path.clone()))
                    .when(tab.can_restore(), |v| v.child(self.restore_button(id, cx)))
                    .child(
                        icon_button(&p)
                            .id("copy-backup")
                            .motion_icon(Icon::Copy, 14., p.icon())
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
                        let book = &mut this.workspace.editors;
                        if let Some(t)=book.tabs.iter_mut().find(|t| t.id==id){
                            if let Some(base)=t.conflict.take(){
                                t.backup=book.journal.backup(t.target,&base);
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
                .child(self.render_review(
                    id,
                    review,
                    tab.name == "nginx.conf" && !review.restore,
                    cx,
                ))
                .into_any_element();
        }
        tab.input.update(cx, |input, cx| {
            input.set_file_viewport(px((height - 216.).max(96.)), cx);
            input.configure_file(&tab.name, p, px((width - 24.).max(80.)), cx);
            input.set_font_size(p.text(13.), cx);
            input.set_color(p.fg.into(), cx);
        });
        panel
            .child(
                div()
                    .w_full()
                    .id("editor-text-area")
                    .capture_key_down(cx.listener(move |a, e: &gpui::KeyDownEvent, w, cx| {
                        if inline::shortcut(e) {
                            cx.stop_propagation();
                            a.begin_file_inline(id, false, w, cx)
                        }
                    }))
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
            .into_any_element()
    }

    fn render_review(
        &self,
        id: u64,
        review: &Review,
        main_nginx: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            .when(
                main_nginx && self.access() != rust_ops_agent::PermissionMode::ReadOnly,
                |el| {
                    el.child(
                        button(&p, ButtonKind::Primary)
                            .id("editor-check-nginx")
                            .child(l.pick("nginx -t 通过后保存", "Test with nginx -t & save"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.save_editor(id, true, cx)
                            })),
                    )
                },
            )
            .child(
                button(
                    &p,
                    if main_nginx {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Primary
                    },
                )
                .id("editor-confirm")
                .child(
                    if self.access() == rust_ops_agent::PermissionMode::ReadOnly {
                        l.pick("当前只读", "Read only")
                    } else if main_nginx {
                        l.pick("跳过远程预检并保存", "Save without remote test")
                    } else if review.restore {
                        l.pick("备份并恢复", "Back up & restore")
                    } else {
                        l.pick("备份并保存", "Back up & save")
                    },
                )
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.save_editor(id, false, cx)),
                ),
            );
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(main_nginx, |el| el.child(div().text_color(p.fg_muted).child(l.pick(
                "远程预检会在当前主机加载草稿指定的模块和引用文件。通过后备份并替换，不会重载服务。",
                "The remote test loads modules and includes specified in the draft. Success backs up and replaces the file without a reload.",
            ))))
            .when_some(review.checked.filter(|_| !main_nginx), |el, note| {
                el.child(div().text_color(p.fg_muted).child(note))
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(if review.restore {
                        l.pick("恢复预览", "Restore preview")
                    } else {
                        l.pick("修改预览", "Review")
                    })
                    .child(review.line_summary(&p,l)),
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
        panel
            .child(review.render_lines(&p, PAGE * review.page, PAGE))
            .into_any_element()
    }
}

impl Review {
    pub(super) fn render_lines(
        &self,
        p: &rust_ops_ui::theme::OpsPalette,
        start: usize,
        count: usize,
    ) -> gpui::Div {
        let mut lines = div()
            .line_height(gpui::relative(1.6))
            .rounded_md()
            .overflow_hidden()
            .font(mono_font())
            .text_size(p.text(12.))
            .bg(p.code_bg);
        let mut last = None;
        for row in self.rows.iter().skip(start).take(count) {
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
        lines
    }
}
