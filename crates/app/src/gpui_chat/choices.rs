//! Native, in-conversation decisions. A selected option sends only that answer. Local connections do not enter the model transcript.
use super::*;
use gpui::Div;
use rust_ops_agent::question::Question;
use rust_ops_ui::text_input::{TextInput, TextInputEvent};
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
        let motion = self.app.config.ui.interface_motion && !self.reduce;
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
                    .child(rust_ops_ui::motion::AnimatedChevron::new(
                        format!("ask-ch-{id}"),
                        open,
                        12.,
                        p.fg_muted,
                        motion,
                    ))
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
        if !active {
            return card.child(rust_ops_ui::motion::enter_slide(
                format!("ask-open-{id}"),
                0.,
                -4.,
                rust_ops_ui::motion::FAST,
                motion,
                div()
                    .text_size(p.text(13.5))
                    .line_height(relative(1.65))
                    .text_color(p.fg_muted)
                    .child(
                        gpui_kit::base::SelectableText::new(format!("question-{id}"), transcript)
                            .in_paint_order(),
                    ),
            ));
        }
        let hover = p.hover;
        let len = q.options.len();
        let mut inner = div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .w_full()
            .px(px(14.))
            .py(px(11.))
            .gap(px(8.))
            .child(
                div()
                    .text_size(p.text(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(relative(1.6))
                    .text_color(p.fg)
                    .child(
                        gpui_kit::base::SelectableText::new(format!("question-{id}"), transcript)
                            .in_paint_order(),
                    ),
            )
            .tab_group();
        for (i, choice) in q.options.iter().enumerate() {
            let owner = self.owner.clone();
            inner = inner.child(
                div()
                    .id(format!("ask-{id}-{i}"))
                    .tab_index(i as isize)
                    .focus(|e| e.bg(p.hover).border_color(p.accent).text_color(p.accent))
                    .on_key_down(self.choice_keys(i, len))
                    .flex()
                    .items_center()
                    .w_full()
                    .min_w(px(0.))
                    .gap(px(10.))
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(8.))
                    .bg(p.content)
                    .border_1()
                    .border_color(p.hairline)
                    .text_size(p.text(13.))
                    .cursor_pointer()
                    .hover(move |e| e.bg(hover).border_color(p.accent.opacity(0.4)))
                    .active(|e| e.relative().top(px(0.5)).opacity(0.84))
                    .child(
                        div()
                            .flex_none()
                            .size(px(20.))
                            .rounded(px(5.))
                            .bg(p.surface2)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(p.text(11.))
                            .text_color(p.fg_muted)
                            .child(format!("{}", i + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_color(p.fg)
                            .child(choice.clone()),
                    )
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        l.pick(
                            "直接回复此选项，保留输入框草稿",
                            "Send only this answer and keep your draft",
                        ),
                    ))
                    .child(Icon::Next.tinted(12., p.fg_subtle))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| a.answer_question(id, Some(i), w, cx));
                    }),
            );
        }
        let owner = self.owner.clone();
        if let Some((_, input)) = self
            .app
            .workspace
            .replying_to
            .as_ref()
            .filter(|(key, _)| *key == id)
        {
            let dismiss = owner.clone();
            inner = inner.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .rounded(px(8.))
                            .bg(p.content)
                            .border_1()
                            .border_color(p.accent.opacity(0.5))
                            .p(px(8.))
                            .child(input.clone()),
                    )
                    .child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("cancel-answer-{id}"))
                            .h(px(28.))
                            .px(px(9.))
                            .py(px(0.))
                            .rounded(px(7.))
                            .child(l.pick("取消", "Cancel"))
                            .on_click(move |_: &ClickEvent, w, cx| {
                                let _ = dismiss.update(cx, |a, cx| {
                                    if a.workspace
                                        .replying_to
                                        .as_ref()
                                        .is_some_and(|(key, _)| *key == id)
                                    {
                                        a.workspace.replying_to = None;
                                        a.focus_composer(w, cx);
                                        cx.notify();
                                    }
                                });
                            }),
                    )
                    .child(
                        button(p, ButtonKind::Primary)
                            .id(format!("submit-answer-{id}"))
                            .h(px(28.))
                            .px(px(11.))
                            .py(px(0.))
                            .rounded(px(7.))
                            .child(l.pick("回复", "Reply"))
                            .on_click(move |_: &ClickEvent, w, cx| {
                                let _ = owner.update(cx, |a, cx| a.submit_custom_answer(id, w, cx));
                            }),
                    ),
            );
        } else {
            inner = inner.child(
                div().flex().items_center().pt(px(2.)).child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("answer-{id}"))
                        .tab_index(len as isize)
                        .h(px(28.))
                        .px(px(9.))
                        .py(px(0.))
                        .rounded(px(7.))
                        .text_size(p.text(12.5))
                        .text_color(p.fg_muted)
                        .focus(|e| e.bg(p.hover).text_color(p.accent))
                        .on_key_down(self.choice_keys(len, len))
                        .motion_icon(Icon::Compose, 14., p.icon())
                        .child(if q.options.is_empty() {
                            l.pick("输入回答", "Type an answer")
                        } else {
                            l.pick("其他回答…", "Other answer…")
                        })
                        .on_click(move |_: &ClickEvent, w, cx| {
                            let _ = owner.update(cx, |a, cx| a.answer_question(id, None, w, cx));
                        }),
                ),
            );
        }

        let shell = div()
            .w_full()
            .min_w(px(0.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.accent.opacity(0.28))
            .bg(p.surface1)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .px(px(14.))
                    .py(px(9.))
                    .bg(p.accent.opacity(0.05))
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(Icon::Chat.tinted(14., p.accent))
                    .child(
                        div()
                            .flex_1()
                            .text_size(p.text(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child(l.pick("需要你的确认", "Question")),
                    )
                    .when(len > 0, |h| {
                        h.child(
                            div()
                                .text_size(p.text(11.))
                                .text_color(p.fg_subtle)
                                .child(format!("1-{len} / Enter")),
                        )
                    }),
            )
            .child(inner);
        div()
            .w_full()
            .min_w(px(0.))
            .child(rust_ops_ui::motion::enter_slide(
                format!("ask-card-{id}"),
                0.,
                8.,
                rust_ops_ui::motion::NORMAL,
                motion,
                shell,
            ))
    }
    fn choice_keys(
        &self,
        index: usize,
        len: usize,
    ) -> impl Fn(&gpui::KeyDownEvent, &mut gpui::Window, &mut App) + 'static {
        let owner = self.owner.clone();
        let id = self.message.id;
        move |e, w, cx| {
            let _ = owner.update(cx, |a, cx| {
                if !a.decision_keys_enabled()
                    || !a.pending_question().is_some_and(|(last, _)| last == id)
                {
                    return;
                }
                let key = e.keystroke.key.as_str();
                let m = &e.keystroke.modifiers;
                if m.alt || m.platform || m.shift || (m.control && key != "enter") {
                    return;
                }
                match key {
                    "escape" => a.focus_composer(w, cx),
                    "up" | "left" if index > 0 => w.focus_prev(cx),
                    "down" | "right" if index < len => w.focus_next(cx),
                    "enter" if !e.is_held => {
                        a.answer_question(id, (index < len).then_some(index), w, cx);
                    }
                    _ if !e.is_held => {
                        let Some(n) = choice_number(key, len) else {
                            return;
                        };
                        a.answer_question(id, Some(n), w, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
            });
        }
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
        [d @ b'1'..=b'9'] => usize::from(*d - b'1'),
        _ => return None,
    };
    (i < n).then_some(i)
}
impl DesktopApp {
    pub(crate) fn pending_question(&self) -> Option<(MessageId, Question)> {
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
        if !self.decision_keys_enabled() || self.pending_approval() {
            return;
        }
        if let Some(index) = index {
            if let Some(choice) = option_text(&q, index, self.lang()) {
                self.send_turn(choice, Some(q.transcript()), w, cx);
            }
            return;
        }
        let p = self.palette();
        let placeholder = self.lang().pick("在这里回答…", "Answer here…");
        let input = cx.new(|cx| TextInput::new(placeholder, false, p.fg.into(), p.text(13.), cx));
        cx.subscribe_in(&input, w, move |a, input, event: &TextInputEvent, w, cx| {
            if matches!(event, TextInputEvent::Submit)
                && a.workspace
                    .replying_to
                    .as_ref()
                    .is_some_and(|(key, current)| *key == id && current == input)
            {
                a.submit_custom_answer(id, w, cx);
            }
        })
        .detach();
        w.focus(&input.read(cx).focus_handle_clone(), cx);
        self.workspace.replying_to = Some((id, input));
        self.follow_output();
        cx.notify();
    }

    fn submit_custom_answer(
        &mut self,
        id: MessageId,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.decision_keys_enabled() || self.pending_approval() {
            return;
        }
        let Some((_, question)) = self.pending_question().filter(|(key, _)| *key == id) else {
            return;
        };
        let Some((_, input)) = self
            .workspace
            .replying_to
            .as_ref()
            .filter(|(key, _)| *key == id)
        else {
            return;
        };
        let answer = input.read(cx).text().trim().to_owned();
        if answer.is_empty() {
            w.focus(&input.read(cx).focus_handle_clone(), cx);
            return;
        }
        let editor = input.clone();
        let original = answer.clone();
        let handle = w.window_handle();
        if self.protect_input(&answer, cx, move |_, clean, cx| {
            cx.spawn(async move |weak, cx| {
                let _ = handle.update(cx, |_, w, cx| {
                    let _ = weak.update(cx, |a, cx| {
                        if a.workspace.replying_to.as_ref() == Some(&(id, editor.clone()))
                            && editor.read(cx).text().trim() == original
                            && a.pending_question()
                                .is_some_and(|(current, _)| current == id)
                        {
                            editor.update(cx, |i, cx| {
                                i.reset_text(cx);
                                i.set_text(clean, w, cx)
                            });
                            a.submit_custom_answer(id, w, cx)
                        }
                    });
                });
            })
            .detach();
        }) {
            return;
        }
        let answer = choice_number(&answer, question.options.len())
            .and_then(|index| option_text(&question, index, self.lang()))
            .unwrap_or(answer);
        self.send_turn(answer, Some(question.transcript()), w, cx);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn option_reply_contains_only_the_selected_answer() {
        let q = Question {
            question: "Choose a site".into(),
            options: vec!["alpha".into(), "beta".into()],
        };
        assert_eq!(
            option_text(&q, 1, Language::En).as_deref(),
            Some("Option 2 (beta)")
        );
        assert!(option_text(&q, 2, Language::En).is_none());
    }
    #[test]
    fn numbers_must_match_a_current_option() {
        assert_eq!(choice_number("1", 0), None);
        assert_eq!(choice_number("9", 9), Some(8));
        assert_eq!(choice_number(" 2 ", 2), Some(1));
        for raw in ["0", "3", "1.0", "1 + 1", "10", "1\\n2"] {
            assert_eq!(choice_number(raw, 2), None);
        }
    }
}
