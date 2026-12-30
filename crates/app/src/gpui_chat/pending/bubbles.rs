use super::{Action, Pending, State};
use crate::gpui_app::DesktopApp;
use crate::gpui_chat::{bubble, timeline};
use gpui::{div, prelude::*, px, relative, AnyElement, ClickEvent, Context, Div, SharedString};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::{Language, OpsPalette},
    widgets::{button, icon_button, ButtonKind},
};

fn queue_height(available: f32) -> f32 {
    (available * 0.28).clamp(84., 220.)
}

fn bubble_text(item: &Pending, l: Language) -> String {
    if item.message_file {
        return format!(
            "message.txt · {} · {}",
            l.pick("仅模型", "Model only"),
            item.preview
        );
    }
    let trimmed = item.preview.trim();
    if !trimmed.is_empty() {
        trimmed.to_owned()
    } else if let Some(files) = &item.files {
        let count = files.sent_previews().len().max(1);
        format!(
            "{count} {}",
            l.pick(
                "个附件",
                if count == 1 {
                    "attachment"
                } else {
                    "attachments"
                }
            )
        )
    } else {
        String::new()
    }
}

pub(crate) fn applied(text: &str, p: &OpsPalette) -> Div {
    div().w_full().flex().justify_end().pt(px(4.)).child(
        div()
            .max_w(relative(bubble::MAX_FRACTION))
            .min_w(px(0.))
            .px(px(14.))
            .py(px(9.))
            .rounded(px(11.))
            .bg(p.surface2)
            .border_1()
            .border_color(p.hairline)
            .text_size(p.text(13.5))
            .line_height(relative(1.6))
            .text_color(p.fg)
            .child(text.to_owned()),
    )
}

impl DesktopApp {
    pub(in crate::gpui_chat) fn queued_bubbles(
        &self,
        p: &OpsPalette,
        height: f32,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.chat.current_session?;
        let queue = self
            .workspace
            .pending
            .get(&session)
            .filter(|q| !q.is_empty())?;
        let l = self.lang();
        let active = self.chat.current_active().map(|m| m.message_id);
        let can_steer = self.steer_target().is_some();
        let waiting_approval = self.workspace.native.approvals.waiting(session);
        let editing_queue = queue.iter().any(|e| e.editor.is_some());
        let scope = self.send_scope();
        let composer_empty = self.composer.read(cx).is_empty();

        let mut list = div()
            .id("queued-bubbles")
            .w_full()
            .max_w(px(self.workspace.reading.outer()))
            .px(px(self.workspace.reading.inset))
            .max_h(px(queue_height(height)))
            .min_h(px(0.))
            .min_w_0()
            .overflow_x_hidden()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(6.))
            .pb(px(4.));

        for (index, item) in queue.iter().enumerate() {
            let id = item.id;
            let offered = item.offered.is_some();
            let needs_attention = item.needs_review() || item.scope != scope;
            let editing = item.editor.is_some();
            let group = format!("q-bubble-{id}");

            let control = |label: &'static str, action: Action| {
                button(p, ButtonKind::Ghost)
                    .id(format!("q-{id}-{label}"))
                    .h(px(24.))
                    .px(px(6.))
                    .py(px(0.))
                    .rounded(px(6.))
                    .text_size(p.text(11.5))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.queue_action(session, id, action, w, cx)
                    }))
            };
            let icon_action =
                |name: &'static str, action: Action, icon: Icon, hint: &'static str| {
                    icon_button(p)
                        .id(format!("q-{id}-{name}"))
                        .size(px(24.))
                        .p(px(0.))
                        .justify_center()
                        .rounded(px(6.))
                        .tooltip(crate::gpui_chrome::hint(p, hint))
                        .aria_label(hint)
                        .motion_icon(icon, 14., p.icon())
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.queue_action(session, id, action, w, cx)
                        }))
                };

            let media_strip = item.files.as_ref().and_then(|files| {
                let previews = files.sent_previews();
                if previews.is_empty() {
                    return None;
                }
                let snap = crate::attachments::sent::snapshot(&previews);
                crate::attachments::sent::render(
                    "",
                    &snap,
                    p,
                    l,
                    Some((
                        cx.entity().downgrade(),
                        crate::attachments::viewer::Source::Queued(id, files),
                    )),
                )
                .1
            });

            let bubble_border = if needs_attention {
                p.warning.opacity(0.55)
            } else {
                p.hairline
            };

            let bubble =
                if let Some(input) = item.editor.as_ref() {
                    let material_count = input.read(cx).materials().len();
                    div()
                        .id(format!("queue-editor-{id}"))
                        .w_full()
                        .min_w(px(0.))
                        .px(px(13.))
                        .py(px(10.))
                        .rounded(px(11.))
                        .bg(p.surface1)
                        .border_1()
                        .border_color(p.accent.opacity(0.55))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .when(material_count > 0, |d| {
                            d.child(div().text_size(p.text(11.)).text_color(p.fg_muted).child(
                                format!(
                                    "{} · {material_count}",
                                    l.pick("保留引用和粘贴文本", "Kept quotes and pasted text")
                                ),
                            ))
                        })
                        .child(input.clone())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(6.))
                                .child(
                                    control("discard", Action::Discard)
                                        .child(l.pick("取消", "Cancel")),
                                )
                                .child(
                                    button(p, ButtonKind::Primary)
                                        .id(format!("q-{id}-save"))
                                        .h(px(24.))
                                        .px(px(10.))
                                        .py(px(0.))
                                        .rounded(px(6.))
                                        .text_size(p.text(12.))
                                        .child(l.pick("保存", "Save"))
                                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                            a.queue_action(session, id, Action::Save, w, cx)
                                        })),
                                ),
                        )
                } else {
                    let body = bubble_text(item, l);
                    div()
                        .id(format!("queue-preview-{id}"))
                        .tooltip(crate::gpui_chrome::hint(p, &body))
                        .max_w(relative(bubble::MAX_FRACTION))
                        .min_w(px(0.))
                        .px(px(14.))
                        .py(px(9.))
                        .rounded(px(11.))
                        .bg(p.surface2)
                        .border_1()
                        .border_color(bubble_border)
                        .text_size(p.text(13.5))
                        .line_height(relative(1.6))
                        .text_color(p.fg)
                        .child(div().min_w_0().truncate().child(body))
                };

            let (status_color, status_text): (gpui::Rgba, SharedString) = if offered {
                let messages = self.render_messages.borrow();
                let running = messages
                    .last()
                    .filter(|m| m.streaming && active == Some(m.id) && item.after == m.id)
                    .and_then(|m| {
                        m.steps.iter().rev().find(|step| {
                            step.status == rust_ops_common::events::AgentToolStatus::Running
                        })
                    });
                let status = if waiting_approval {
                    l.pick(
                        "等待审批 · 补充尚未送达",
                        "Awaiting approval · Update pending",
                    )
                    .into()
                } else if let Some(step) = running {
                    let task = step
                        .context
                        .as_ref()
                        .and_then(|ctx| ctx.phase.as_ref())
                        .map(|(_, title)| title.as_str())
                        .unwrap_or_else(|| timeline::kind(&step.tool, l).1);
                    format!(
                        "{} · {task}",
                        l.pick("等待当前步骤结束", "Waiting for current step")
                    )
                    .into()
                } else {
                    l.pick(
                        "等待模型读取补充",
                        "Waiting for the model to read your update",
                    )
                    .into()
                };
                (p.ai, status)
            } else if item.state == State::Expired {
                (
                    p.warning,
                    SharedString::from(l.pick("60 秒内未接收 · 已暂停", "Expired after 60s")),
                )
            } else if let State::Paused(reason) = item.state {
                (p.warning, SharedString::from(reason.label(l)))
            } else if item.scope != scope {
                (
                    p.warning,
                    SharedString::from(l.pick("目标或权限已变更", "Target or access changed")),
                )
            } else if editing_queue {
                (
                    p.fg_muted,
                    SharedString::from(l.pick("等待编辑完成", "Waiting for edits")),
                )
            } else if waiting_approval {
                (
                    p.fg_muted,
                    l.pick("已排队 · 等待审批", "Queued · awaiting approval")
                        .into(),
                )
            } else if matches!(item.state, State::Ready | State::Scheduled) {
                (
                    p.accent,
                    SharedString::from(self.hold(session, item).unwrap_or_else(|| {
                        if !composer_empty {
                            l.pick("请先处理输入框草稿", "Finish your draft first")
                        } else if index > 0 {
                            l.pick("排队中", "Queued")
                        } else {
                            l.pick("准备发送…", "Sending next…")
                        }
                    })),
                )
            } else if active.is_some() && (item.files.is_some() || item.message_file) {
                (
                    p.fg_muted,
                    if item.files.is_some() {
                        l.pick("含附件 · 下轮发送", "Attachments · next turn")
                    } else {
                        l.pick("长文本 · 下轮发送", "Long text · next turn")
                    }
                    .into(),
                )
            } else if active.is_some() && item.requests_plan {
                (
                    p.accent,
                    SharedString::from(
                        l.pick("排队中 · 下轮先审阅计划", "Queued · Review plan first"),
                    ),
                )
            } else if active.is_some() {
                (
                    p.accent,
                    if queue.len() > 1 {
                        SharedString::from(format!("{} #{}", l.pick("排队中", "Queued"), index + 1))
                    } else {
                        SharedString::from(l.pick("排队中 · 结束后发送", "Queued · next"))
                    },
                )
            } else {
                (
                    p.accent,
                    SharedString::from(
                        self.hold(session, item)
                            .unwrap_or(l.pick("准备发送", "Ready to send")),
                    ),
                )
            };

            let can_send_next = index == 0
                && matches!(item.state, State::Expired)
                && self.hold(session, item).is_none()
                && composer_empty;
            let show_steer =
                can_steer && item.can_append() && active == Some(item.after) && item.scope == scope;

            let mut actions = div().flex_none().flex().items_center().gap(px(2.)).when(
                !needs_attention && !offered && !editing,
                |a| {
                    a.opacity(0.68)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                },
            );

            if !editing {
                if !offered {
                    if show_steer {
                        actions = actions.child(icon_action(
                            "steer",
                            Action::Steer,
                            Icon::Plus,
                            l.pick("立即追加", "Append now"),
                        ));
                    }
                    if can_send_next {
                        actions = actions.child(icon_action(
                            "send-next",
                            Action::SendNext,
                            Icon::Send,
                            l.pick("发送", "Send"),
                        ));
                    }
                    if active.is_none() {
                        actions = actions.child(icon_action(
                            "draft",
                            Action::Restore,
                            Icon::Undo,
                            l.pick("移回输入框", "Restore to composer"),
                        ));
                    }
                    if index > 0
                        && queue[index - 1].offered.is_none()
                        && queue[index - 1].after == item.after
                    {
                        actions = actions.child(icon_action(
                            "earlier",
                            Action::Earlier,
                            Icon::Up,
                            l.pick("上移", "Move up"),
                        ));
                    }
                    actions = actions.child(icon_action(
                        "edit",
                        Action::Edit,
                        Icon::Compose,
                        l.pick("编辑消息", "Edit message"),
                    ));
                }
                actions = actions.child(icon_action(
                    "cancel",
                    Action::Cancel,
                    Icon::Close,
                    if offered {
                        l.pick("撤回追加", "Withdraw")
                    } else {
                        l.pick("取消发送", "Cancel queued")
                    },
                ));
            }

            let status = div()
                .id(format!("queue-status-{id}"))
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(p.text(11.5))
                .text_color(if needs_attention {
                    p.warning
                } else {
                    p.fg_muted
                })
                .flex_1()
                .min_w_0()
                .tooltip(crate::gpui_chrome::hint(p, &status_text))
                .child(
                    if needs_attention {
                        Icon::Info
                    } else if offered {
                        Icon::Send
                    } else {
                        Icon::Clock
                    }
                    .tinted(12., status_color),
                )
                .child(div().min_w_0().truncate().child(status_text));

            // Pausing changes the actions and the row height in one frame.
            // Scroll the containing list, never shrink its children into each other.
            let mut item_col = div()
                .id(format!("pending-turn-{id}"))
                .w_full()
                .min_w_0()
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(4.))
                .group(group)
                .when_some(media_strip, |d, m| d.child(m))
                .child(bubble);
            if !editing {
                item_col = item_col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .min_h(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(status)
                        .child(actions),
                );
            }
            list = list.child(rust_ops_ui::motion::enter_slide(
                format!("pending-in-{id}"),
                0.,
                6.,
                std::time::Duration::from_millis(140),
                self.motion_enabled(cx),
                div().w_full().min_w_0().flex_none().child(item_col),
            ));
        }

        Some(
            div()
                .w_full()
                .flex()
                .justify_center()
                .flex_none()
                .child(list)
                .into_any_element(),
        )
    }
}

#[test]
fn queued_items_scroll_in_a_bounded_region_even_after_stop() {
    assert_eq!(queue_height(300.), 84.);
    assert!(queue_height(600.) < 180.);
    assert_eq!(queue_height(1400.), 220.);
}
