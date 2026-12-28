//! Read-only drill-down into the same immutable snapshots used by the conversation.
use super::*;
use crate::gpui_app::AuxTab;
use rust_ops_common::ids::ToolCallId;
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

impl DesktopApp {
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
            let mut detail = div()
                .id(format!("output-detail-{msg}-{key}"))
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(7.))
                        .child(icon.tinted(15., p.fg_muted))
                        .child(title)
                        .child(div().text_color(color).child(status))
                        .when_some(s.elapsed_ms, |d, ms| {
                            d.child(div().text_color(p.fg_muted).child(timeline::elapsed(ms)))
                        }),
                );
            if let Some(context) = &s.context {
                if let Some((_, phase)) = &context.phase {
                    detail = detail.child(
                        div()
                            .flex_none()
                            .text_color(p.fg_muted)
                            .child(phase.clone()),
                    );
                }
            }
            detail = detail.child(div().flex_none().child(s.summary.clone()));
            if let Some(grid) = results::database_detail(s, &p, l) {
                detail = detail.child(grid);
            } else if text.is_empty() {
                detail = detail.child(
                    div()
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
                        .rounded_md()
                        .p(px(10.))
                        .text_size(p.text(12.))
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
        for (review, title) in [
            (false, format!("{scope} {total}")),
            (true, format!("{} {issues}", l.pick("待核对", "Review"))),
        ] {
            let active = view.review == review;
            bar = bar.child(
                button(
                    &p,
                    if active {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(format!("output-filter-{review}"))
                .child(title)
                .on_click(choose(View {
                    review,
                    extra: 0,
                    ..view
                })),
            );
        }
        if view.turn.is_some() {
            bar = bar.child(div().flex_1()).child(
                button(&p, ButtonKind::Ghost)
                    .id("output-all")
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
            .gap(px(3.));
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
            let (color, status) =
                timeline::status(s, m.streaming, self.approval_for(s.step_id), &p, l);
            let key = (m.id, s.step_id);
            list = list.child(
                div()
                    .id(format!("record-{}-{}", key.0, key.1))
                    .w_full()
                    .flex_none()
                    .rounded_md()
                    .px(px(8.))
                    .py(px(9.))
                    .cursor_pointer()
                    .hover(move |b| b.bg(p.hover))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon.tinted(14., p.fg_muted))
                            .child(title)
                            .child(div().text_color(color).child(status))
                            .child(div().flex_1())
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
            history_layout: Default::default(),
        }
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
        assert!(!differs(&live, &raw));
        let mut inventory = action(Succeeded, "");
        inventory.tool = "service_snapshot".into();
        let command = action(Succeeded, "ok");
        raw.steps.extend([command.clone(), inventory.clone()]);
        assert!(differs(&live, &raw));
        raw.streaming = false;
        let history = build_render_message(&raw);
        assert_eq!(history.steps.as_slice(), &[command, inventory]);
        assert!(!differs(&history, &raw));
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
        messages[0].steps = Rc::new(vec![first.clone(), action(Succeeded, "later")]);
        let (m, s) = view.selected(&messages).unwrap();
        assert_eq!(output(m, s), "original");
        // Even the same tool id cannot substitute a different message.
        messages[1].steps = Rc::new(vec![first]);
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
