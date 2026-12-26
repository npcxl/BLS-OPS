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
        let active = self.app.chat.messages.last().is_some_and(|m| m.id == id)
            && !self.app.chat.active_in_current();
        let open = self.app.workspace.expanded_text.contains(&id);
        let owner = self.owner.clone();
        let mut card = div().flex().flex_col().min_w(px(0.)).w_full().gap(px(7.));
        if !active {
            card = card.child(
                div()
                    .id(format!("past-ask-{id}"))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_color(p.fg_muted)
                    .text_size(p.text(13.))
                    .py(px(4.))
                    .hover(move |d| d.text_color(p.fg))
                    .child(Icon::Chat.tinted(14., p.fg_muted))
                    .child(l.pick("此前提问", "Previous question"))
                    .when(!open, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .child(q.question.clone()),
                        )
                    })
                    .child(if open { Icon::Down } else { Icon::Next }.tinted(12., p.fg_muted))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                                if !a.workspace.expanded_text.remove(&id) {
                                    a.workspace.expanded_text.insert(id);
                                }
                                a.resize_disclosure(i, w, cx);
                                cx.notify()
                            }
                        });
                    }),
            );
            if !open {
                return card;
            }
        }
        let transcript = if active {
            q.question.clone()
        } else {
            q.transcript()
        };
        card = card.child(
            div()
                .text_size(p.text(14.))
                .line_height(relative(1.72))
                .text_color(p.fg)
                .child(
                    gpui_kit::base::SelectableText::new(format!("question-{id}"), transcript)
                        .in_paint_order(),
                ),
        );
        if !active {
            return card;
        }
        let hover = p.hover;
        for (i, choice) in q.options.iter().enumerate() {
            let owner = self.owner.clone();
            card = card.child(
                div()
                    .id(format!("ask-{id}-{i}"))
                    .flex()
                    .items_center()
                    .w_full()
                    .min_w(px(0.))
                    .gap(px(9.))
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(7.))
                    .bg(p.fg.opacity(0.035))
                    .text_size(p.text(13.))
                    .cursor_pointer()
                    .hover(move |e| e.bg(hover))
                    .child(div().text_color(p.fg_muted).child(format!("{}", i + 1)))
                    .child(div().flex_1().min_w(px(0.)).child(choice.clone()))
                    .child(Icon::Next.tinted(13., p.fg_muted))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| a.answer_question(id, Some(i), w, cx));
                    }),
            );
        }
        let owner = self.owner.clone();
        card.child(
            div().flex().items_center().child(
                button(p, ButtonKind::Secondary)
                    .id(format!("answer-{id}"))
                    .motion_icon(Icon::Compose, 13., p.icon())
                    .child(if q.options.is_empty() {
                        l.pick("直接回复", "Reply")
                    } else {
                        l.pick("自己填写", "Other answer")
                    })
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| a.answer_question(id, None, w, cx));
                    }),
            ),
        )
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

fn option_text(q: &Question, i: usize, l: Language) -> Option<String> {
    let choice = q.options.get(i)?;
    Some(if l == Language::En {
        format!("Option {} ({choice})", i + 1)
    } else {
        format!("第 {} 项（{choice}）", i + 1)
    })
}
fn choice_number(input: &str, n: usize) -> Option<usize> {
    let i = match input.trim().as_bytes() {
        [d @ b'1'..=b'5'] => usize::from(*d - b'1'),
        _ => return None,
    };
    (i < n).then_some(i)
}
impl DesktopApp {
    fn pending_question(&self) -> Option<(MessageId, Question)> {
        let last = self.chat.messages.last()?;
        if last.role != "assistant"
            || last.streaming
            || last.cancelled
            || last.error.is_some()
            || self.chat.active_in_current()
        {
            return None;
        }
        Some((last.id, Question::from_steps(&last.steps)?))
    }
    fn answer_question(
        &mut self,
        id: MessageId,
        index: Option<usize>,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, q)) = self.pending_question().filter(|(key, _)| *key == id) else {
            return;
        };
        let l = self.lang();
        if let Some(choice) = index.and_then(|i| option_text(&q, i, l)) {
            let old = self.composer.read(cx).text();
            let replaced = if old.is_empty()
                || (0..q.options.len()).any(|i| option_text(&q, i, l).as_ref() == Some(&old))
            {
                choice
            } else if old.lines().any(|line| line == choice) {
                old
            } else {
                format!("{old}\n{choice}")
            };
            self.composer
                .update(cx, |input, cx| input.set_text(replaced, w, cx));
        }
        self.workspace.replying_to = Some(id);
        self.follow_output();
        self.focus_composer(w, cx);
        cx.notify();
    }
    pub(super) fn answer_bar(&self, p: &OpsPalette, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.workspace.replying_to?;
        let (_, q) = self.pending_question().filter(|(key, _)| *key == id)?;
        let l = self.lang();
        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .mb(px(5.))
                .px(px(10.))
                .py(px(4.))
                .rounded(px(8.))
                .bg(p.fg.opacity(0.035))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(Icon::Chat.tinted(14., p.fg_muted))
                .child(l.pick("回复", "Reply to"))
                .child(
                    div()
                        .id("reply-preview")
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .cursor_pointer()
                        .tooltip(crate::gpui_chrome::hint(p, &q.question))
                        .child(q.question)
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.answer_question(id, None, w, cx)
                        })),
                )
                .child(
                    rust_ops_ui::widgets::icon_button(p)
                        .id("reply-close")
                        .motion_icon(Icon::Close, 13., p.icon())
                        .tooltip(crate::gpui_chrome::hint(
                            p,
                            l.pick("取消引用，保留草稿", "Remove reference and keep draft"),
                        ))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.workspace.replying_to = None;
                            a.focus_composer(w, cx);
                            cx.notify()
                        })),
                ),
        )
    }
    /// Interpret a number only for a currently pending structured question.
    pub(crate) fn prepare_answer(&self, content: &mut String) -> Option<String> {
        let (id, q) = self.pending_question()?;
        let single = self
            .chat
            .current_session
            .is_some_and(|id| self.config.ui.single_turn.contains(&id));
        let explicit = self.workspace.replying_to == Some(id);
        if !explicit && single {
            return None;
        }
        if let Some(answer) =
            choice_number(content, q.options.len()).and_then(|i| option_text(&q, i, self.lang()))
        {
            *content = answer;
        } else if !explicit {
            return None;
        }
        // In single-turn mode include only the question the user deliberately referenced.
        Some(q.transcript())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_must_match_a_current_option() {
        assert_eq!(choice_number("1", 0), None);
        assert_eq!(choice_number(" 2 ", 2), Some(1));
        for raw in ["0", "3", "1.0", "1 + 1", "10", "1\\n2"] {
            assert_eq!(choice_number(raw, 2), None);
        }
    }
}
