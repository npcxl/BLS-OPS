//! Native, in-conversation decisions. Suggested replies only fill an editable
//! draft. Local connections do not enter the model transcript.
use super::*;
use gpui::Div;
use rust_ops_agent::question::Question;
impl timeline::Timeline<'_> {
    fn decision(&self, title: String) -> Div {
        let p = self.p;
        div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .w_full()
            .rounded(px(12.))
            .p(px(12.))
            .gap(px(8.))
            .border_1()
            .border_color(p.hairline)
            .bg(p.fg.opacity(0.016))
            .text_size(p.text(13.))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(title),
            )
    }
    pub(super) fn question_card(&self, q: &Question) -> Div {
        let p = self.p;
        let l = self.lang;
        let id = self.message.id;
        let answered = self
            .app
            .chat
            .messages
            .iter()
            .rev()
            .take_while(|m| m.id != id)
            .any(|m| m.role == "user");
        let mut card = self.decision(q.question.clone());
        if answered {
            return card.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick("已回复", "Replied")),
            );
        }
        for (i, choice) in q.options.iter().enumerate() {
            let owner = self.owner.clone();
            let hover = p.hover;
            let answer = if l == Language::En {
                format!("I choose option {} ({choice}).", i + 1)
            } else {
                format!("我选择第 {} 项（{choice}）。", i + 1)
            };
            card = card.child(
                div()
                    .id(format!("ask-{id}-{i}"))
                    .flex()
                    .items_center()
                    .w_full()
                    .min_w(px(0.))
                    .gap(px(10.))
                    .border_1()
                    .border_color(p.hairline)
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(7.))
                    .cursor_pointer()
                    .hover(move |e| e.bg(hover))
                    .child(div().text_color(p.fg_muted).child(format!("{}", i + 1)))
                    .child(div().flex_1().min_w(px(0.)).child(choice.clone()))
                    .child(Icon::Next.tinted(13., p.fg_muted))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if a.chat.active_in_current()
                                || !a.chat.messages.iter().any(|m| m.id == id)
                            {
                                return;
                            }
                            if !a.composer.read(cx).is_empty() {
                                a.notify_error(a.lang().pick(
                                    "已保留当前草稿，请先处理草稿。",
                                    "Finish the current draft first.",
                                ));
                                return;
                            }
                            a.composer
                                .update(cx, |input, cx| input.set_text(answer.clone(), w, cx));
                            a.focus_composer(w, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        card.child(div().text_size(p.text(12.)).text_color(p.fg_muted).child(
            if q.options.is_empty() {
                l.pick("请在输入框中补充信息。", "Reply in the composer.")
            } else {
                l.pick(
                    "选择一项填入草稿，或直接在输入框回复。",
                    "Choose a draft or type your own response.",
                )
            },
        ))
    }
    pub(super) fn database_card(&self) -> Div {
        let p = self.p;
        let l = self.lang;
        let id = self.message.id;
        let owner = self.owner.clone();
        let items = &self.app.config.ui.database_profiles;
        let mut card = self.decision(format!(
            "{} · {}",
            l.pick("本机数据库连接", "Local database connections"),
            items.len()
        ));
        if items.is_empty() {
            card = card.child(div().text_color(p.fg_muted).child(l.pick(
                "还没有保存连接。可在右侧 SQL 面板添加。",
                "Add a connection in the SQL panel.",
            )));
        } else {
            let mut rows = div()
                .id(format!("db-list-{id}"))
                .max_h(px(250.))
                .overflow_y_scroll();
            for entry in items {
                let (key, label) = entry.chat_label();
                let owner = self.owner.clone();
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .min_w(px(0.))
                        .py(px(5.))
                        .gap(px(8.))
                        .child(div().flex_1().min_w(px(0.)).truncate().child(label))
                        .child(
                            button(p, ButtonKind::Secondary)
                                .id(format!("db-{id}-{key}"))
                                .child(l.pick("打开 SQL", "Open SQL"))
                                .on_click(move |_: &ClickEvent, w, cx| {
                                    let _ = owner.update(cx, |a, cx| {
                                        if a.chat.messages.iter().any(|m| m.id == id) {
                                            a.open_database_from_chat(Some(key), w, cx);
                                        }
                                    });
                                }),
                        ),
                );
            }
            card = card.child(rows);
        }
        card.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(p.text(11.5))
                        .text_color(p.fg_muted)
                        .flex_1()
                        .min_w(px(0.))
                        .child(l.pick(
                            "仅本机展示，打开后不会自动查询。",
                            "Local only. No query runs on open.",
                        )),
                )
                .child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("db-manage-{id}"))
                        .child(l.pick("管理连接", "Manage connections"))
                        .on_click(move |_: &ClickEvent, w, cx| {
                            let _ =
                                owner.update(cx, |a, cx| a.open_database_from_chat(None, w, cx));
                        }),
                ),
        )
    }
}
