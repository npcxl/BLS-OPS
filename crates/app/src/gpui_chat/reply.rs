//! User bubble, reply actions and recovery. Editing never overwrites history.
use super::*;
use gpui::Div;
use rust_ops_ui::widgets::icon_button;

fn clock(created: i64) -> String {
    Local
        .timestamp_millis_opt(created)
        .single()
        .map(|value| {
            let fmt = if value.date_naive() == Local::now().date_naive() {
                "%H:%M"
            } else {
                "%m/%d %H:%M"
            };
            value.format(fmt).to_string()
        })
        .unwrap_or_default()
}
fn draft(a: &mut DesktopApp, text: &str, w: &mut gpui::Window, cx: &mut Context<DesktopApp>) {
    if !a.composer.read(cx).is_empty() {
        a.notify_error(a.lang().pick(
            "输入框中还有草稿，请先处理草稿。",
            "Finish the current draft first.",
        ));
        return;
    }
    a.composer
        .update(cx, |input, cx| input.set_text(text.to_owned(), w, cx));
    a.focus_composer(w, cx);
    cx.notify()
}

impl timeline::Timeline<'_> {
    fn actions(&self, user: bool) -> Div {
        let p = self.p;
        let lang = self.lang;
        let msg = self.message;
        let copy = msg.content.clone();
        let text = copy.clone();
        let owner = self.owner.clone();
        let time = clock(msg.created_at);
        let mut tools = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .w_full()
            .min_w(px(0.))
            .text_size(p.text(11.5))
            .text_color(p.fg_subtle);
        if user {
            tools = tools
                .justify_end()
                .when(!self.app.config.ui.hide_timestamps, |el| {
                    el.child(time.clone())
                });
        }
        if !copy.is_empty() {
            tools = tools.child(
                icon_button(p)
                    .id(format!("copy-msg-{}", msg.id))
                    .tooltip(crate::gpui_chrome::hint(p, lang.pick("复制", "Copy")))
                    .motion_icon(Icon::Copy, 13., p.icon())
                    .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()))
                    }),
            );
            let id = msg.id;
            let action = icon_button(p)
                .id(format!("use-msg-{id}"))
                .tooltip(crate::gpui_chrome::hint(
                    p,
                    if user {
                        lang.pick("编辑后重新发送", "Edit as new message")
                    } else {
                        lang.pick("引用到对话", "Quote")
                    },
                ))
                .on_click(move |_: &ClickEvent, w, cx| {
                    let _ = owner.update(cx, |a, cx| {
                        if user {
                            draft(a, &text, w, cx)
                        } else {
                            a.quote_draft(&text, w, cx)
                        }
                    });
                });
            tools = if user {
                tools.child(action.motion_icon(Icon::Compose, 13., p.icon()))
            } else {
                tools.child(
                    action.child(
                        div()
                            .text_size(p.text(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("❞"),
                    ),
                )
            };
        }
        if !user {
            tools = tools.child(div().flex_1());
            if !msg.model.is_empty() {
                tools = tools.child(div().min_w(px(0.)).truncate().child(format!(
                    "{}{}",
                    lang.pick("模型：", "Model: "),
                    msg.model
                )))
            }
            if !self.app.config.ui.hide_timestamps {
                tools = tools.child(time)
            }
        }
        tools
    }
    pub fn footer(&self) -> Div {
        let m = self.message;
        let p = self.p;
        let l = self.lang;
        let mut el = div().flex().flex_col().w_full().child(self.actions(false));
        if let Some(&seconds) = self
            .app
            .workspace
            .reply_durations
            .get(&m.id)
            .filter(|&&v| v >= 30)
        {
            let line = || div().flex_1().h(px(1.)).bg(p.hairline);
            let mut text = format!(
                "{} {} {}",
                l.pick("已用时间", "Elapsed"),
                seconds,
                l.pick("秒", "s")
            );
            if !m.steps.is_empty() {
                text.push_str(&format!(
                    "  ·  {} {}",
                    m.steps.len(),
                    l.pick("个操作", "actions")
                ))
            }
            el = el.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mt(px(10.))
                    .text_size(p.text(11.))
                    .text_color(p.fg_subtle)
                    .child(line())
                    .child(text)
                    .child(line()),
            );
        }
        el
    }
    pub fn user(&self) -> Div {
        let m = self.message;
        let p = self.p;
        let l = self.lang;
        let id = m.id;
        let owner = self.owner.clone();
        let long = m.content.chars().nth(600).is_some() || m.content.lines().nth(10).is_some();
        let open = self.app.workspace.expanded_text.contains(&id);
        let body = if long && !open {
            let mut text = m
                .content
                .chars()
                .take(380)
                .collect::<String>()
                .lines()
                .take(7)
                .collect::<Vec<_>>()
                .join("\n");
            text.push('…');
            text
        } else {
            m.content.to_string()
        };
        let bubble = div()
            .max_w(relative(0.89))
            .min_w(px(0.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .gap(px(5.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(13.))
            .bg(if p.dark {
                p.surface2
            } else {
                gpui::rgb(0xeeeeee)
            })
            .border_1()
            .border_color(p.fg.opacity(0.065))
            .text_size(p.text(14.))
            .line_height(relative(1.55))
            .text_color(p.fg)
            .child(
                div()
                    .min_w(px(0.))
                    .child(gpui_kit::base::SelectableText::new("user-text", body).in_paint_order()),
            )
            .when(long, |el| {
                el.child(
                    div().flex().child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("long-{id}"))
                            .text_size(p.text(12.))
                            .child(if open {
                                l.pick("收起", "Collapse")
                            } else {
                                l.pick("展开全文", "Show full message")
                            })
                            .on_click(move |_: &ClickEvent, _, cx| {
                                let _ = owner.update(cx, |a, cx| {
                                    if !a.workspace.expanded_text.remove(&id) {
                                        a.workspace.expanded_text.insert(id);
                                    }
                                    if let Some(i) = a.chat.messages.iter().position(|m| m.id == id)
                                    {
                                        a.chat_list.remeasure_items(i..i + 1);
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
                )
            });
        let group = format!("msg-{id}");
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(1.))
            .items_end()
            .group(group.clone())
            .child(bubble)
            .child(
                self.actions(true)
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.)),
            )
    }
    pub fn orphaned(&self) -> Div {
        let p = self.p;
        let l = self.lang;
        let id = self.message.id;
        let owner = self.owner.clone();
        let prompt=format!("继续之前的任务。先只读核对现场，上次没有留下完成记录，不要直接重放变更。原请求如下\n{}",self.message.content);
        div()
            .w_full()
            .flex()
            .gap(px(8.))
            .items_center()
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .child(div().flex_1().min_w(px(0.)).child(l.pick(
                "上次没有收到完整回复，执行结果待核对。",
                "No final reply was saved. Verify the result before retrying.",
            )))
            .child(
                button(p, ButtonKind::Secondary)
                    .id(format!("verify-last-{id}"))
                    .child(l.pick("继续核对", "Resume"))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if a.chat.messages.last().is_some_and(|m| m.id == id) {
                                draft(a, &prompt, w, cx)
                            }
                        });
                    }),
            )
    }
    pub fn interrupted(&self) -> Div {
        let m = self.message;
        let p = self.p;
        let l = self.lang;
        let id = m.id;
        let owner = self.owner.clone();
        let previous = self
            .app
            .chat
            .messages
            .iter()
            .position(|x| x.id == id)
            .and_then(|i| {
                self.app.chat.messages[..i]
                    .iter()
                    .rev()
                    .find(|x| x.role == "user")
            });
        let mut el = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(9.))
            .rounded(px(10.))
            .py(px(6.))
            .px(px(11.))
            .text_size(p.text(12.5))
            .bg(if m.cancelled {
                p.hover
            } else {
                p.danger.opacity(0.075)
            })
            .text_color(if m.cancelled { p.fg_muted } else { p.danger })
            .child(div().flex_1().min_w(px(0.)).child(if m.cancelled {
                l.pick("已停止", "Stopped").to_string()
            } else {
                m.error
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| l.pick("回复中断", "Reply interrupted").into())
            }));
        if let Some(request) = previous {
            let safe_retry = m.steps.is_empty();
            let prompt = if safe_retry {
                request.content.clone()
            } else {
                let evidence = m
                    .steps
                    .iter()
                    .rev()
                    .take(6)
                    .rev()
                    .map(|s| {
                        format!(
                            "{} · {}",
                            s.summary.chars().take(120).collect::<String>(),
                            match s.status {
                                AgentToolStatus::Succeeded => "已完成",
                                AgentToolStatus::Failed => "未成功",
                                AgentToolStatus::Blocked => "受权限限制，未执行",
                                AgentToolStatus::Unapproved => "未获批准，不重复请求",
                                AgentToolStatus::Running => "结果未知",
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("继续此前任务。先只读核对现场，已完成的操作不要重复，结果未知的操作先确认状态。\n原请求\n{}\n上次操作记录\n{}",request.content,evidence)
            };
            el = el.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("retry-{id}"))
                    .child(if safe_retry {
                        l.pick("重新编辑", "Edit request")
                    } else {
                        l.pick("继续任务", "Resume task")
                    })
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        l.pick("填入草稿，核对后发送", "Review the draft before sending"),
                    ))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| draft(a, &prompt, w, cx));
                    }),
            );
        }
        el
    }
}
