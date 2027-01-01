//! Read-only drill-down into the same immutable snapshots used by the conversation.
use super::*;
use crate::gpui_app::AuxTab;
use rust_ops_common::ids::{ServerId, ToolCallId};
use rust_ops_ui::{theme::mono_font, widgets::icon_button};

const PAGE: usize = 32;
type Key = (MessageId, ToolCallId);

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct View {
    turn: Option<MessageId>,
    focus: Option<Key>,
    review: bool,
    extra: usize,
}

pub(super) fn needs_review(status: AgentToolStatus, live: bool) -> bool {
    match status {
        AgentToolStatus::Running => !live,
        AgentToolStatus::Succeeded => false,
        AgentToolStatus::Failed | AgentToolStatus::Unapproved | AgentToolStatus::Blocked => true,
    }
}

impl View {
    fn rows(
        self,
        messages: &[RenderMessage],
    ) -> impl Iterator<Item = (&RenderMessage, &AgentToolStep)> {
        messages
            .iter()
            .rev()
            .filter(move |m| self.turn.is_none_or(|id| id == m.id))
            .flat_map(|m| m.steps.iter().rev().map(move |step| (m, step)))
    }
    fn selected(self, messages: &[RenderMessage]) -> Option<(&RenderMessage, &AgentToolStep)> {
        let key = self.focus?;
        self.rows(messages).find(|(m, s)| (m.id, s.step_id) == key)
    }
    fn matches(self, m: &RenderMessage, s: &AgentToolStep) -> bool {
        !self.review || needs_review(s.status, m.streaming)
    }
}

pub(super) fn output(m: &RenderMessage, s: &AgentToolStep) -> String {
    match m.service_cards.get(&s.step_id) {
        Some(data) => data
            .items
            .iter()
            .map(|r| r.evidence.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        None => s.output.clone(),
    }
}

// A stored step can point to a receipt, never to a recoverable diff. Do not
// infer writes from commands, model prose or records without a bound server.
fn file_receipts(
    messages: &[ChatMessageView],
    server: ServerId,
) -> impl Iterator<Item = (MessageId, &AgentToolStep)> {
    messages
        .iter()
        .rev()
        .filter(|m| m.role == "assistant")
        .flat_map(|m| m.steps.iter().rev().map(move |s| (m.id, s)))
        .filter(move |(_, s)| {
            matches!(s.tool.as_str(), "write_file" | "edit_file")
                && s.status == AgentToolStatus::Succeeded
                && s.context.as_ref().is_some_and(|c| c.server == server)
        })
}

impl DesktopApp {
    pub(crate) fn file_receipt_links(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let session = self.chat.current_session?;
        let server = self.panel_server()?;
        let mut rows = file_receipts(&self.chat.messages, server)
            .take(10)
            .peekable();
        rows.peek()?;
        let p = self.palette();
        let l = self.lang();
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.pick("最近的写入记录", "Recent file writes")),
            )
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick(
                        "点击查看执行回执。逐行差异只保留到本次退出。",
                        "Open a record to see its output. Line diffs are kept until the app exits.",
                    )),
            );
        for (turn, step) in rows {
            let id = step.step_id;
            body = body.child(
                button(&p, ButtonKind::Ghost)
                    .id(format!("change-receipt-{turn}-{id}"))
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .gap(px(7.))
                    .motion_icon(Icon::File, 14., p.icon())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(p.text(12.))
                            .child(step.summary.clone()),
                    )
                    .child(Icon::Next.tinted(13., p.fg_muted))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.chat.current_session == Some(session)
                            && a.panel_server() == Some(server)
                        {
                            a.inspect_turn(turn, Some(id), false, cx)
                        }
                    })),
            );
        }
        Some(body)
    }

    pub(super) fn inspect_turn(
        &mut self,
        turn: MessageId,
        step: Option<ToolCallId>,
        review: bool,
        cx: &mut Context<Self>,
    ) {
        if !self
            .chat
            .messages
            .iter()
            .any(|m| m.id == turn && step.is_none_or(|id| m.steps.iter().any(|s| s.step_id == id)))
        {
            return;
        }
        self.workspace.evidence = View {
            turn: Some(turn),
            focus: step.map(|id| (turn, id)),
            review,
            ..View::default()
        };
        self.show_inspector(AuxTab::Output, cx)
    }

    pub(crate) fn render_output(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let view = self.workspace.evidence;
        let session = self.chat.current_session;
        let choose = |next: View| {
            cx.listener(move |a, _: &ClickEvent, _, cx| {
                if a.chat.current_session == session && a.workspace.evidence == view {
                    a.workspace.evidence = next;
                    cx.notify()
                }
            })
        };
        let messages = self.render_messages.borrow();
        let panel = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .gap(px(10.))
            .text_size(p.text(12.5));
        let mut bar = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .gap(px(5.))
            .items_center();
        if let Some((msg, key)) = view.focus {
            bar = bar.child(
                button(&p, ButtonKind::Ghost)
                    .id("output-back")
                    .motion_icon(Icon::Back, 14., p.icon())
                    .child(if view.turn.is_some() {
                        l.pick("本轮操作", "This turn")
                    } else {
                        l.pick("对话操作", "Conversation")
                    })
                    .on_click(choose(View {
                        focus: None,
                        ..view
                    })),
            );
            let Some((m, s)) = view.selected(&messages) else {
                return panel
                    .child(bar)
                    .child(l.pick(
                        "这条操作记录已不可用。",
                        "This record is no longer available.",
                    ))
                    .into_any_element();
            };
            let (icon, title) = timeline::kind(&s.tool, l);
            let (color, status) = timeline::status(s, m.streaming, self.approval_for(key), &p, l);
            let locate = l.pick("定位本轮回复", "Locate reply");
            bar =
                bar.child(div().flex_1()).child(
                    icon_button(&p)
                        .id("output-locate")
                        .aria_label(locate)
                        .tooltip(crate::gpui_chrome::hint(&p, locate))
                        .motion_icon(Icon::Chat, 14., p.icon())
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.chat.current_session != session || a.workspace.evidence != view {
                                return;
                            }
                            if let Some(i) = a.chat.messages.iter().position(|m| {
                                m.id == msg && m.steps.iter().any(|s| s.step_id == key)
                            }) {
                                a.workspace.expanded = false;
                                a.jump_to_message(i, px(0.));
                                cx.notify();
                            }
                        })),
                );
            let text = SharedString::from(output(m, s));
            if !text.is_empty() {
                let copy = text.clone();
                bar = bar.child(
                    icon_button(&p)
                        .id(format!("copy-output-{msg}-{key}"))
                        .aria_label(l.pick("复制输出", "Copy output"))
                        .motion_icon(Icon::Copy, 14., p.icon())
                        .child(l.pick("复制", "Copy"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.chat.current_session == session && a.workspace.evidence == view {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()));
                            }
                        })),
                );
            }
            let mut meta = div()
                .flex_none()
                .w_full()
                .rounded(px(10.))
                .border_1()
                .border_color(p.hairline)
                .bg(p.surface2)
                .px(px(11.))
                .py(px(9.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(icon.tinted(14., p.fg_muted))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.fg)
                                .child(title),
                        )
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(color.opacity(0.12))
                                .text_size(p.text(11.))
                                .text_color(color)
                                .child(status),
                        )
                        .child(div().flex_1())
                        .when_some(s.elapsed_ms, |d, ms| {
                            d.child(
                                div()
                                    .text_size(p.text(11.5))
                                    .text_color(p.fg_subtle)
                                    .child(timeline::elapsed(ms)),
                            )
                        }),
                );
            if let Some(context) = &s.context {
                if let Some((_, phase)) = &context.phase {
                    meta = meta.child(
                        div()
                            .text_size(p.text(11.5))
                            .text_color(p.fg_subtle)
                            .child(phase.clone()),
                    );
                }
            }
            meta = meta.child(
                div()
                    .font(mono_font())
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(s.summary.clone()),
            );
            let mut detail = div()
                .id(format!("output-detail-{msg}-{key}"))
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(meta);
            if let Some(grid) = results::database_detail(s, &p, l) {
                detail = detail.child(grid);
            } else if text.is_empty() {
                detail = detail.child(
                    div()
                        .px(px(4.))
                        .text_color(p.fg_subtle)
                        .child(l.pick("暂无输出记录", "No output recorded")),
                );
            } else {
                detail = detail.child(
                    div()
                        .id(format!("output-body-{msg}-{key}"))
                        .flex_none()
                        .w_full()
                        .overflow_x_scroll()
                        .bg(p.code_bg)
                        .border_1()
                        .border_color(p.hairline)
                        .rounded(px(10.))
                        .p(px(11.))
                        .text_size(p.text(12.))
                        .line_height(gpui::relative(1.55))
                        .font(mono_font())
                        .child(text),
                );
            }
            return panel.child(bar).child(detail).into_any_element();
        }
        let (total, issues) = view
            .rows(&messages)
            .fold((0usize, 0usize), |(n, i), (m, s)| {
                (n + 1, i + usize::from(needs_review(s.status, m.streaming)))
            });
        let scope = if view.turn.is_some() {
            l.pick("本轮", "This turn")
        } else {
            l.pick("全部", "All")
        };
        let mut track = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(p.surface2);
        for (review, title) in [
            (false, format!("{scope} {total}")),
            (
                true,
                if issues > 0 {
                    format!("{} {issues}", l.pick("异常", "Issues"))
                } else {
                    l.pick("异常", "Issues").to_owned()
                },
            ),
        ] {
            let active = view.review == review;
            track = track.child(
                div()
                    .id(format!("output-filter-{review}"))
                    .h(px(24.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(p.text(11.5))
                    .text_color(if active { p.fg } else { p.fg_muted })
                    .when(active, |d| d.bg(p.content).font_weight(FontWeight::MEDIUM))
                    .when(!active, |d| d.hover(move |s| s.text_color(p.fg)))
                    .child(title)
                    .on_click(choose(View {
                        review,
                        extra: 0,
                        ..view
                    })),
            );
        }
        let server = self.panel_server();
        let changes = self.changed_paths().len();
        let label = l.pick("文件变更", "File changes");
        bar = bar.child(track).child(div().flex_1()).child(
            button(&p, ButtonKind::Ghost)
                .id("output-changes")
                .h(px(26.))
                .px(px(7.))
                .py(px(0.))
                .gap(px(5.))
                .flex_none()
                .text_size(p.text(12.))
                .motion_icon(Icon::Diff, 14., p.icon())
                .child(label)
                .when(changes > 0, |b| {
                    b.child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(changes.to_string()),
                    )
                })
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if a.chat.current_session == session && a.panel_server() == server {
                        a.show_inspector(AuxTab::Changes, cx)
                    }
                })),
        );
        if view.turn.is_some() {
            bar = bar.child(
                button(&p, ButtonKind::Ghost)
                    .id("output-all")
                    .h(px(26.))
                    .px(px(8.))
                    .py(px(0.))
                    .text_size(p.text(12.))
                    .child(l.pick("全部记录", "All turns"))
                    .on_click(choose(View::default())),
            );
        }
        let mut list = div()
            .id(format!(
                "output-list-{session:?}-{:?}-{}",
                view.turn, view.review
            ))
            .min_h(px(0.))
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(5.));
        let count = if view.review { issues } else { total };
        if count == 0 {
            list = list.child(
                div()
                    .p(px(10.))
                    .text_color(p.fg_muted)
                    .child(if view.review {
                        l.pick(
                            "当前范围没有失败、受限、未获批准或未完成的操作。",
                            "No failed, blocked, unapproved or unfinished actions in this view.",
                        )
                    } else {
                        l.pick("当前范围暂无操作记录。", "No actions in this view.")
                    }),
            );
        }
        let limit = PAGE + view.extra;
        for (m, s) in view
            .rows(&messages)
            .filter(|(m, s)| view.matches(m, s))
            .take(limit)
        {
            let (icon, title) = timeline::kind(&s.tool, l);
            let succeeded = s.status == AgentToolStatus::Succeeded;
            let (color, status) =
                timeline::status(s, m.streaming, self.approval_for(s.step_id), &p, l);
            let key = (m.id, s.step_id);
            list = list.child(
                div()
                    .id(format!("record-{}-{}", key.0, key.1))
                    .w_full()
                    .flex_none()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.hairline)
                    .bg(p.surface1)
                    .px(px(10.))
                    .py(px(8.))
                    .cursor_pointer()
                    .hover(move |b| b.bg(p.hover).border_color(p.line))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(if succeeded {
                                Icon::Check.tinted(14., p.fg_subtle)
                            } else {
                                icon.tinted(14., color)
                            })
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(p.text(12.))
                                    .text_color(p.fg)
                                    .child(title),
                            )
                            .when(!succeeded, |r| {
                                r.child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(color.opacity(0.12))
                                        .text_size(p.text(10.5))
                                        .text_color(color)
                                        .child(status),
                                )
                            })
                            .child(div().flex_1())
                            .when_some(s.elapsed_ms, |r, ms| {
                                r.child(
                                    div()
                                        .text_size(p.text(11.))
                                        .text_color(p.fg_subtle)
                                        .child(timeline::elapsed(ms)),
                                )
                            })
                            .when(!self.config.ui.hide_timestamps, |r| {
                                r.child(
                                    div()
                                        .text_size(p.text(11.))
                                        .text_color(p.fg_subtle)
                                        .child(reply::clock(m.created_at)),
                                )
                            })
                            .child(Icon::Next.tinted(12., p.fg_subtle)),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .font(mono_font())
                            .text_size(p.text(11.5))
                            .text_color(p.fg_muted)
                            .child(s.summary.clone()),
                    )
                    .on_click(choose(View {
                        focus: Some(key),
                        ..view
                    })),
            );
        }
        if count > limit {
            list = list.child(
                button(&p, ButtonKind::Ghost)
                    .id("output-more")
                    .flex_none()
                    .child(l.pick("查看更多", "Show more"))
                    .on_click(choose(View {
                        extra: view.extra + PAGE,
                        ..view
                    })),
            );
        }
        panel.child(bar).child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentToolStatus::*;

    fn action(status: AgentToolStatus, output: &str) -> AgentToolStep {
        AgentToolStep {
            step_id: ToolCallId::new(),
            tool: "run_command".into(),
            summary: "同一项检查".into(),
            output: output.into(),
            status,
            context: None,
            content_offset: 0,
            elapsed_ms: None,
        }
    }

    fn turn(streaming: bool, steps: Vec<AgentToolStep>) -> RenderMessage {
        build_render_message(&source(streaming, steps))
    }

    fn source(streaming: bool, steps: Vec<AgentToolStep>) -> ChatMessageView {
        ChatMessageView {
            id: MessageId::new(),
            role: "assistant".into(),
            content: String::new(),
            model: String::new(),
            created_at: 0,
            streaming,
            cancelled: false,
            error: None,
            steps,
            sent_access: None,
            previews: Default::default(),
            history_layout: Default::default(),
        }
    }

    #[test]
    fn receipt_links_only_show_successful_file_tools_on_the_current_host() {
        let a = ServerId::new();
        let b = ServerId::new();
        let step = |tool: &str, server, status| {
            let mut s = action(status, "");
            s.tool = tool.to_owned();
            s.context = Some(rust_ops_common::events::StepContext {
                server,
                batch: 1,
                phase: None,
                read_only: Some(false),
                skill_id: None,
                deployment: None,
            });
            s
        };
        let mut unbound = step("edit_file", a, Succeeded);
        unbound.context = None;
        let messages = [
            source(
                false,
                vec![
                    step("write_file", a, Succeeded),
                    step("run_command", a, Succeeded),
                    unbound,
                ],
            ),
            source(
                false,
                vec![
                    step("read_file", a, Succeeded),
                    step("edit_file", b, Succeeded),
                    step("write_file", a, Failed),
                    step("edit_file", a, Unapproved),
                    step("edit_file", a, Succeeded),
                ],
            ),
        ];
        assert_eq!(
            file_receipts(&messages, a)
                .map(|(m, s)| (m, s.tool.as_str()))
                .collect::<Vec<_>>(),
            [
                (messages[1].id, "edit_file"),
                (messages[0].id, "write_file")
            ]
        );
        assert_eq!(file_receipts(&messages, b).count(), 1);
    }

    #[test]
    fn server_identity_is_background_only_in_live_and_reopened_turns() {
        let mut check = action(Running, "");
        check.tool = "server_info".into();
        let mut raw = source(true, vec![check]);
        let live = build_render_message(&raw);
        assert!(live.steps.is_empty() && live.parts.is_empty());
        raw.steps[0].status = Succeeded;
        raw.steps[0].output = "identity receipt".into();
        assert!(!differs(&live, &raw, ""));
        let mut inventory = action(Succeeded, "");
        inventory.tool = "service_snapshot".into();
        let command = action(Succeeded, "ok");
        raw.steps.extend([command.clone(), inventory.clone()]);
        assert!(differs(&live, &raw, ""));
        raw.streaming = false;
        let history = build_render_message(&raw);
        assert_eq!(history.steps.as_slice(), &[command, inventory]);
        assert!(!differs(&history, &raw, ""));
        assert_eq!(raw.steps[0].output, "identity receipt");
    }

    #[test]
    fn pinned_step_keeps_its_identity_across_updates_and_never_falls_back_to_another_turn() {
        let mut first = action(Running, "");
        let old = turn(true, vec![first.clone(), action(Succeeded, "other")]);
        let newer = turn(false, vec![action(Succeeded, "newest")]);
        let view = View {
            turn: Some(old.id),
            focus: Some((old.id, first.step_id)),
            ..Default::default()
        };
        let mut messages = [old, newer];
        assert_eq!(view.selected(&messages).unwrap().1.status, Running);
        first.output = "original".into();
        first.status = Succeeded;
        messages[0].steps = Arc::new(vec![first.clone(), action(Succeeded, "later")]);
        let (m, s) = view.selected(&messages).unwrap();
        assert_eq!(output(m, s), "original");
        // Even the same tool id cannot substitute a different message.
        messages[1].steps = Arc::new(vec![first]);
        assert!(view.selected(&messages[1..]).is_none());
        assert!(view.selected(&[]).is_none());
    }

    #[test]
    fn review_separates_policy_outcomes_and_lost_results_from_running_actions() {
        let messages = [
            turn(
                false,
                vec![
                    action(Failed, ""),
                    action(Unapproved, ""),
                    action(Blocked, ""),
                    action(Running, ""),
                    action(Succeeded, ""),
                ],
            ),
            turn(true, vec![action(Running, ""), action(Failed, "")]),
        ];
        let view = View {
            turn: Some(messages[0].id),
            review: true,
            ..Default::default()
        };
        let filtered = |v: View| {
            v.rows(&messages)
                .filter(|(m, s)| v.matches(m, s))
                .map(|(_, s)| s.status)
                .collect::<Vec<_>>()
        };
        assert_eq!(filtered(view), [Running, Blocked, Unapproved, Failed]);
        assert_eq!(
            filtered(View { turn: None, ..view }),
            [Failed, Running, Blocked, Unapproved, Failed]
        );
        assert_eq!(filtered(View::default()).len(), 7);
    }

    #[test]
    fn plan_and_question_are_not_counted_as_executed_tools() {
        let mut plan = action(Succeeded, "");
        plan.tool = rust_ops_agent::plan::NAME.into();
        let mut ask = action(Succeeded, "");
        ask.tool = rust_ops_agent::question::NAME.into();
        let m = turn(false, vec![plan, ask, action(Succeeded, "")]);
        assert_eq!(m.steps.len(), 1);
        assert_eq!(m.steps[0].tool, "run_command");
    }
}
