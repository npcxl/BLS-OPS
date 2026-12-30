//! User bubble, reply actions and recovery. Editing never overwrites history.
use super::*;
use gpui::Div;
use rust_ops_ui::widgets::icon_button;

mod timestamp;
pub(super) use timestamp::clock;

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
        let copy = if user {
            Arc::<str>::from(crate::attachments::sent::clean_text(&msg.content))
        } else {
            msg.content.clone()
        };
        let text = copy.clone();
        let owner = self.owner.clone();
        let time = || timestamp::Stamp {
            id: msg.id,
            created: msg.created_at,
            size: p.text(11.5),
            ink: p.fg_muted,
        };
        let meta = |label: String| div().min_w(px(0.)).truncate().child(label);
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
                .when_some(self.access_at_send(), |el, label| el.child(meta(label)))
                .when(!self.app.config.ui.hide_timestamps, |el| el.child(time()));
        }
        if !copy.is_empty() {
            let copy_tip = lang.pick("复制", "Copy");
            let copied_tip = lang.pick("已复制", "Copied");
            tools = tools.child(
                div()
                    .id(format!("copy-msg-wrap-{}", msg.id))
                    .tooltip(crate::gpui_chrome::hint(p, copy_tip))
                    .aria_label(copy_tip)
                    .child(rust_ops_ui::motion::CopyActionButton::icon_only(
                        format!("copy-msg-{}", msg.id),
                        copy.to_string(),
                        copied_tip,
                        14.,
                        p,
                        self.app.config.ui.interface_motion,
                    )),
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
                tools.child(action.motion_icon(Icon::Compose, 14., p.icon()))
            } else {
                tools.child(action.motion_icon(Icon::Quote, 14., p.icon()))
            };
        }
        if !user {
            if !msg.steps.is_empty() {
                let count = msg.steps.len();
                let id = msg.id;
                let owner = self.owner.clone();
                let review =
                    msg.finish == progress::Finish::Review && !msg.cancelled && msg.error.is_none();
                let hint = if review {
                    lang.pick(
                        "查看失败、未执行或未完成的操作",
                        "Review failed, skipped or unfinished actions",
                    )
                } else {
                    lang.pick("查看本轮操作", "View actions in this turn")
                };
                tools = tools.child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("records-{id}"))
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .text_size(p.text(11.5))
                        .aria_label(hint)
                        .tooltip(crate::gpui_chrome::hint(p, hint))
                        .child(
                            Icon::Journal.tinted(13., if review { p.warning } else { p.fg_subtle }),
                        )
                        .child(
                            div()
                                .text_color(if review { p.warning } else { p.fg_muted })
                                .child(if review {
                                    msg.finish.label(lang).to_owned()
                                } else {
                                    format!("{} {count}", lang.pick("操作", "Actions"))
                                }),
                        )
                        .on_click(move |_: &ClickEvent, _, cx| {
                            let _ = owner.update(cx, |a, cx| a.inspect_turn(id, None, review, cx));
                        }),
                );
            }
            tools = tools.child(div().flex_1());
            if let Some(label) = self.different_access() {
                tools = tools.child(meta(label));
            }
            if !msg.model.is_empty() {
                tools = tools.child(meta(crate::brands::model_label(&msg.model)))
            }
            if !self.app.config.ui.hide_timestamps {
                if !msg.model.is_empty() {
                    tools = tools.child(div().px(px(5.)).child("·"));
                }
                tools = tools.child(time())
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
    pub fn user(&self, window: &mut gpui::Window) -> Div {
        let m = self.message;
        let p = self.p;
        let l = self.lang;
        let id = m.id;
        let owner = self.owner.clone();
        let reading = self.app.workspace.reading;
        let outer = reading.inner(self.app.workspace.center_width);
        let wrap_px = (outer * bubble::MAX_FRACTION - 2. * (bubble::PADDING_X + 1.)).max(48.);
        let wrap = px(wrap_px);
        let (body, attachments) = crate::attachments::sent::render(
            &m.content,
            &m.previews,
            p,
            l,
            Some((
                owner.clone(),
                crate::attachments::viewer::Source::Sent(id, &self.app.workspace.pictures),
            )),
        );
        let file = rust_ops_ai::message_file::unpack(&m.content);
        let long = file.is_some()
            || body.as_deref().is_some_and(|text| {
                // Short single-line messages can never exceed 5 wrapped lines.
                if text.len() < 40 && !text.contains('\n') {
                    return false;
                }
                let font_px: f32 = p.text(14.).into();
                let key = ((wrap_px.round() as u64).min(0xFFFF) << 17)
                    | (((font_px * 10.).round() as u64).min(0xFFFF) << 1);
                let cached = m.user_long_cache.load(std::sync::atomic::Ordering::Relaxed);
                if cached != 0 && (cached & !1) == key {
                    return (cached & 1) != 0;
                }
                let run = gpui::TextRun {
                    len: text.len(),
                    font: rust_ops_ui::theme::ui_font(),
                    color: p.fg.into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let is_long = window
                    .text_system()
                    .shape_text(
                        text.to_owned().into(),
                        p.text(14.),
                        &[run],
                        Some(wrap),
                        None,
                    )
                    .is_ok_and(|lines| {
                        lines
                            .iter()
                            .map(|l| l.wrap_boundaries.len() + 1)
                            .sum::<usize>()
                            > 5
                    });
                m.user_long_cache.store(
                    key | u64::from(is_long),
                    std::sync::atomic::Ordering::Relaxed,
                );
                is_long
            });
        let open = self.app.workspace.expanded_text.contains(&id);
        let body = match file {
            Some((text, _)) if !open => Some(format!(
                "message.txt · {} {} · {}",
                text.chars().count(),
                l.pick("字", "characters"),
                l.pick("仅模型", "Model only")
            )),
            _ => body,
        };
        let motion = body.as_ref().and_then(|_| {
            self.app
                .workspace
                .outgoing_bubble
                .as_ref()
                .and_then(|entrance| entrance.frame(id, self.reduce, long))
        });
        if motion.is_some() {
            window.request_animation_frame();
        }
        let bubble = body.map(|body| {
            div()
                .max_w(relative(bubble::MAX_FRACTION))
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(5.))
                // Identical text width and row height on every frame. Only the
                // painted outline moves independently of the message content.
                .when(motion.is_none(), |d| {
                    d.overflow_hidden()
                        .px(px(bubble::PADDING_X))
                        .py(px(bubble::PADDING_Y))
                        .rounded(px(bubble::RADIUS))
                        .bg(p.surface2)
                        .border_1()
                        .border_color(p.hairline)
                })
                .when_some(motion, |d, frame| frame.decorate(d, p))
                .text_size(p.text(14.))
                .line_height(relative(1.65))
                .text_color(p.fg)
                .child(
                    div()
                        .min_w(px(0.))
                        .when_some(motion, |d, frame| d.opacity(frame.ink))
                        .when(file.is_some() && !open, |d| {
                            d.flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(p.text(13.))
                                .child(Icon::File.tinted(16., p.fg_muted))
                        })
                        .when(long && !open, |d| {
                            d.max_h(p.text(14. * 1.65 * 5.)).overflow_hidden()
                        })
                        .child(
                            gpui_kit::base::SelectableText::new("user-text", body).in_paint_order(),
                        ),
                )
                .when(long, |el| {
                    el.child(
                        div()
                            .flex()
                            .when_some(motion, |d, frame| d.opacity(frame.ink))
                            .child(
                                button(p, ButtonKind::Ghost)
                                    .id(format!("long-{id}"))
                                    .text_size(p.text(12.))
                                    .child(if open {
                                        l.pick("收起", "Collapse")
                                    } else {
                                        l.pick("展开全文", "Show full message")
                                    })
                                    .on_click(move |_: &ClickEvent, window, cx| {
                                        let _ = owner.update(cx, |a, cx| {
                                            if !a.workspace.expanded_text.remove(&id) {
                                                a.workspace.expanded_text.insert(id);
                                            }
                                            if let Some(i) =
                                                a.chat.messages.iter().position(|m| m.id == id)
                                            {
                                                a.resize_disclosure(i, window, cx);
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                })
        });
        let group = format!("msg-{id}");
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .items_end()
            .group(group.clone())
            .when_some(attachments, |d, v| d.child(v))
            .when_some(bubble, |d, v| d.child(v))
            .child(self.actions(true).opacity(0.).when(motion.is_none(), |d| {
                d.group_hover(group, |s| s.opacity(1.))
            }))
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
        let key = format!("error-{id}");
        let expanded = self.app.workspace.expanded_text.contains(&id) && !m.cancelled;
        let latest = self
            .app
            .chat
            .messages
            .last()
            .is_some_and(|last| last.id == id);
        let raw = m.error.as_deref().unwrap_or("").trim();
        let reason = if m.cancelled {
            if self.app.workspace.interruptions.stopped.contains(&id) {
                l.pick("已手动停止", "Stopped by you")
            } else {
                l.pick("任务已停止", "Task stopped")
            }
        } else {
            error_title(raw, l)
        };
        let show_details = !raw.is_empty() && !m.cancelled && raw != reason;
        let detail_owner = owner.clone();
        let mut el = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .text_size(p.text(12.5))
            .text_color(p.fg_muted)
            .when(m.cancelled, |d| {
                d.child(Icon::Close.tinted(13., p.fg_subtle))
            })
            .when(!m.cancelled, |d| {
                d.child(Icon::Info.tinted(14., if latest { p.danger } else { p.fg_subtle }))
            })
            .child(reason.to_owned())
            .when(show_details, |d| {
                d.child(
                    button(p, ButtonKind::Ghost)
                        .id(key)
                        .px(px(5.))
                        .py(px(3.))
                        .child(if expanded {
                            l.pick("收起", "Hide")
                        } else {
                            l.pick("详情", "Details")
                        })
                        .child(
                            if expanded { Icon::Down } else { Icon::Next }.tinted(11., p.fg_subtle),
                        )
                        .on_click(move |_: &ClickEvent, window, cx| {
                            let _ = detail_owner.update(cx, |a, cx| {
                                if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                                    if !a.workspace.expanded_text.remove(&id) {
                                        a.workspace.expanded_text.insert(id);
                                    }
                                    a.resize_disclosure(i, window, cx);
                                    cx.notify()
                                }
                            });
                        }),
                )
            });
        if let Some(request) = previous.filter(|_| latest && !self.app.chat.active_in_current()) {
            let direct =
                self.app.workspace.interruptions.can_resume(
                    &self.app.chat.messages,
                    self.app.selected_server,
                    id,
                ) && !self.app.chat.current_session.is_some_and(|session| {
                    self.app.config.ui.database_targets.contains_key(&session)
                });
            let edit = (!direct).then(|| request.content.clone());
            el = el.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("retry-{id}"))
                    .child(if direct {
                        l.pick("继续任务", "Continue task")
                    } else {
                        l.pick("重新编辑", "Edit request")
                    })
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if let Some(text) = &edit {
                                draft(a, text, w, cx)
                            } else {
                                a.continue_task(id, w, cx)
                            }
                        });
                    }),
            );
        }
        div()
            .w_full()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(el)
            .when(expanded && show_details, |d| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .bg(p.surface2)
                        .rounded(px(8.))
                        .text_size(p.text(12.))
                        .line_height(relative(1.65))
                        .text_color(p.fg_muted)
                        .child(
                            gpui_kit::base::SelectableText::new("error-details", raw.to_owned())
                                .in_paint_order(),
                        ),
                )
            })
    }
}

fn error_title(detail: &str, l: Language) -> &str {
    let msg = detail.to_ascii_lowercase();
    if detail.starts_with("模型响应在完成前中断") {
        l.pick(
            "模型回复中断，内容不完整",
            "Model reply interrupted · Partial response",
        )
    } else if detail.starts_with("网络请求失败") {
        l.pick("模型连接中断", "Model connection lost")
    } else if detail.starts_with("请求超时") {
        l.pick("模型请求超时", "Model request timed out")
    } else if msg.contains("reasoning") && msg.contains("tool") {
        l.pick(
            "模型接口与工具调用不兼容",
            "Model endpoint incompatible with tools",
        )
    } else if msg.contains("insufficient_balance")
        || msg.contains("insufficient balance")
        || msg.contains("余额不足")
    {
        l.pick("模型账户余额不足", "Insufficient model account balance")
    } else if msg.contains("http 401") || msg.contains("http 403") {
        l.pick(
            "请检查密钥和模型访问权限",
            "Check the API key and model access",
        )
    } else if msg.contains("http 429") {
        l.pick(
            "模型请求受限，请检查额度或稍后再试",
            "Model rate or quota limit reached",
        )
    } else if msg.contains("http 400") {
        l.pick("模型未接受这次请求", "Model rejected this request")
    } else if msg.contains("超时") || msg.contains("timeout") {
        l.pick("请求超时", "Request timed out")
    } else if !detail.is_empty() && detail.chars().count() < 40 && !detail.contains('\n') {
        detail
    } else {
        l.pick("回复中断", "Reply interrupted")
    }
}

#[test]
fn interrupted_titles_distinguish_model_transport_from_server_failures() {
    use rust_ops_ai::AiError;
    let l = Language::En;
    assert_eq!(
        error_title(&AiError::Timeout.user_message(), l),
        "Model request timed out"
    );
    assert_eq!(
        error_title(&AiError::Network("fixture".into()).user_message(), l),
        "Model connection lost"
    );
    assert!(error_title(&AiError::IncompleteStream.user_message(), l).contains("Partial"));
    assert!(!error_title("SSH 连接超时", l).contains("Model"));
    assert!(error_title("HTTP 402 insufficient_balance", l).contains("balance"));
    assert!(!error_title("HTTP 429", l).contains("balance"));
}
