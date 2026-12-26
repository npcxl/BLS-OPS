//! Chat center: virtualized message list, native Markdown cards and composer.

mod choices;
pub(crate) mod pending;
mod plan;
mod reply;
mod report;
mod service_delta;
mod services;
mod timeline;
mod turn;
use std::rc::Rc;
pub(crate) use timeline::dots as activity_dots;

use chrono::{Local, TimeZone};
use gpui::prelude::*;
use gpui::{
    div, list, px, relative, AnyElement, App, ClickEvent, ClipboardItem, Context, FontWeight,
    SharedString,
};
use rust_ops_common::events::ServerConnectionState;
use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
use rust_ops_common::ids::MessageId;
use rust_ops_ui::icons::{Icon, IconInk, MotionIcon};
use rust_ops_ui::markdown_gpui::markdown_blocks_view;
use rust_ops_ui::theme::{Language, OpsPalette};
use rust_ops_ui::widgets::{button, ButtonKind};

use crate::chat_state::ChatMessageView;
use crate::gpui_app::DesktopApp;
use crate::gpui_picker::Picker;

pub(crate) const CHAT_MAX_WIDTH: f32 = 864.;
pub(crate) const WELCOME_WIDTH: f32 = 680.;

/// Immutable view data for one message in the virtualized list.
#[derive(Debug, Clone)]
pub(crate) struct RenderMessage {
    /// Message identifier.
    pub id: MessageId,
    /// `user` or `assistant`.
    pub role: String,
    /// Plain text content (used for copy and change detection).
    pub content: Rc<str>,
    /// Pre-parsed Markdown blocks for assistant replies.
    parts: Rc<Vec<timeline::Part>>,
    plan: Option<Rc<rust_ops_agent::plan::Plan>>,
    plan_snapshot: Option<Rc<str>>,
    question: Option<Rc<rust_ops_agent::question::Question>>,
    /// Model label.
    pub model: String,
    /// Creation timestamp in milliseconds.
    pub created_at: i64,
    /// Whether deltas are still arriving.
    pub streaming: bool,
    /// Whether the reply was cancelled.
    pub cancelled: bool,
    /// Failure summary for an inline error card.
    pub error: Option<String>,
    /// Visible agent tool steps.
    pub steps: Rc<Vec<AgentToolStep>>,
    service_cards:
        Rc<std::collections::HashMap<rust_ops_common::ids::ToolCallId, crate::resources::Snapshot>>,
    history_layout: std::sync::Arc<crate::legacy::cards::Layout>,
}

impl RenderMessage {
    fn is_user(&self) -> bool {
        matches!(self.role.as_str(), "user" | "work_request")
    }
}

fn build_render_message(message: &ChatMessageView) -> RenderMessage {
    let plan = plan::read(&message.steps).map(Rc::new);
    let question = rust_ops_agent::question::Question::from_steps(&message.steps).map(Rc::new);
    let steps = message
        .steps
        .iter()
        .filter(|s| {
            s.tool != rust_ops_agent::plan::NAME && s.tool != rust_ops_agent::question::NAME
        })
        .cloned()
        .collect::<Vec<_>>();
    let parts = if matches!(message.role.as_str(), "assistant" | "work_response") {
        let text = question
            .as_ref()
            .and_then(|q| message.content.strip_suffix(&q.transcript()))
            .unwrap_or(&message.content);
        let layout = &message.history_layout;
        if steps.is_empty() && (!layout.cards.is_empty() || !layout.segments.is_empty()) {
            timeline::restored(text, layout)
        } else {
            timeline::parts(text, &steps)
        }
    } else {
        Vec::new()
    };
    RenderMessage {
        id: message.id,
        history_layout: message.history_layout.clone(),
        role: message.role.clone(),
        content: Rc::from(message.content.as_str()),
        plan,
        question,
        plan_snapshot: plan::snapshot(&message.steps).map(Rc::from),
        parts: Rc::new(parts),
        model: message.model.clone(),
        created_at: message.created_at,
        streaming: message.streaming,
        cancelled: message.cancelled,
        error: message.error.clone(),
        service_cards: Rc::new(steps.iter().filter_map(services::from_step).collect()),
        steps: Rc::new(steps),
    }
}

fn differs(cached: &RenderMessage, message: &ChatMessageView) -> bool {
    cached.content.as_ref() != message.content
        || cached.history_layout != message.history_layout
        || cached.streaming != message.streaming
        || cached.cancelled != message.cancelled
        || cached.error != message.error
        || cached.model != message.model
        || cached.question.as_deref()
            != rust_ops_agent::question::Question::from_steps(&message.steps).as_ref()
        || cached.plan_snapshot.as_deref() != plan::snapshot(&message.steps)
        || !cached.steps.iter().eq(message.steps.iter().filter(|s| {
            s.tool != rust_ops_agent::plan::NAME && s.tool != rust_ops_agent::question::NAME
        }))
}

impl DesktopApp {
    // A disclosure can grow by several screens. Preserve the reader's top
    // anchor so the newly revealed rows appear directly below the click.
    fn resize_disclosure(&mut self, i: usize, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.chat_list.pause_following_tail();
        self.chat_list.remeasure_items(i..i + 1);
        cx.on_next_frame(window, |app, _, cx| {
            // Short disclosures and collapsing back to the end can re-engage
            // tail mode during layout without generating a wheel event.
            let following = app.chat_list.is_following_tail();
            app.following = following;
            cx.notify();
        });
    }

    /// Fully rebuilds the render snapshot after switching sessions or deleting.
    pub(crate) fn reset_chat_snapshot(&mut self) {
        self.snapshot_session = self.chat.current_session;
        let mut guard = self.render_messages.borrow_mut();
        guard.clear();
        for message in &self.chat.messages {
            guard.push(build_render_message(message));
        }
        let count = guard.len();
        drop(guard);
        self.chat_list.reset(count);
        self.chat_list.set_follow_mode(gpui::FollowMode::Tail);
        self.following = true;
    }

    /// Reconciles the snapshot after a completed/failed reply without yanking
    /// the viewport when the user intentionally scrolled up.
    pub(crate) fn sync_chat_after_completion(&mut self) {
        if self.snapshot_session != self.chat.current_session {
            self.reset_chat_snapshot();
            return;
        }
        let message_count = self.chat.messages.len();
        let snapshot_count = self.render_messages.borrow().len();
        if message_count != snapshot_count {
            self.reset_chat_snapshot();
            return;
        }
        let mut changed: Option<(usize, usize)> = None;
        {
            let mut guard = self.render_messages.borrow_mut();
            for (index, message) in self.chat.messages.iter().enumerate() {
                if differs(&guard[index], message) {
                    guard[index] = build_render_message(message);
                    changed = Some(match changed {
                        Some((start, end)) => (start.min(index), end.max(index + 1)),
                        None => (index, index + 1),
                    });
                }
            }
        }
        if let Some((start, end)) = changed {
            self.chat_list.remeasure_items(start..end);
        }
    }

    /// Updates one streaming message entry in place.
    pub(crate) fn sync_message_snapshot(&mut self, message_id: MessageId) {
        if self.snapshot_session != self.chat.current_session {
            self.reset_chat_snapshot();
            return;
        }
        let Some(index) = self
            .chat
            .messages
            .iter()
            .position(|message| message.id == message_id)
        else {
            return;
        };
        let mut guard = self.render_messages.borrow_mut();
        if index >= guard.len() {
            drop(guard);
            self.sync_chat_after_completion();
            return;
        }
        let message = &self.chat.messages[index];
        if !differs(&guard[index], message) {
            return;
        }
        guard[index] = build_render_message(message);
        drop(guard);
        self.chat_list.remeasure_items(index..index + 1);
    }

    /// Appends newly created messages (user turn + assistant placeholder).
    pub(crate) fn sync_chat_appended(&mut self) {
        if self.snapshot_session != self.chat.current_session {
            self.reset_chat_snapshot();
            return;
        }
        let old_len = self.render_messages.borrow().len();
        let new_len = self.chat.messages.len();
        if new_len < old_len {
            self.reset_chat_snapshot();
            return;
        }
        if new_len == old_len {
            self.sync_chat_after_completion();
            return;
        }
        {
            let mut guard = self.render_messages.borrow_mut();
            for message in &self.chat.messages[old_len..] {
                guard.push(build_render_message(message));
            }
        }
        let added = new_len - old_len;
        self.chat_list.splice(old_len..old_len, added);
        if old_len > 0 {
            self.chat_list.remeasure_items(old_len - 1..old_len);
        }
        if self.chat_list.is_following_tail() {
            self.chat_list.scroll_to_end();
        }
    }

    pub(crate) fn render_center(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let lang = self.lang();
        let body: AnyElement = if self.chat.messages.is_empty() {
            self.render_welcome(&p, &lang, width, height, cx)
                .into_any_element()
        } else {
            let owner = cx.weak_entity();
            let messages = self.render_messages.clone();
            let list_view = list(self.chat_list.clone(), move |index, _window, cx| {
                let item = messages.borrow().get(index).cloned();
                match item {
                    Some(message) if message.role == "work_plan" => {
                        crate::operations::schedule::render(&p, &message, owner.clone(), cx)
                    }
                    Some(message) => {
                        if let Some(a) = owner.upgrade() {
                            render_message_item(
                                &p,
                                lang,
                                &message,
                                index,
                                a.read(cx),
                                owner.clone(),
                                cx.reduce_motion(),
                            )
                        } else {
                            div().into_any_element()
                        }
                    }
                    None => div().into_any_element(),
                }
            })
            .size_full();

            let mut container = div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(list_view);
            if (!self.following || !self.chat_list.is_following_tail())
                && !self.chat_list.is_scrolled_to_end().unwrap_or_else(|| {
                    let remaining = self.chat_list.max_offset_for_scrollbar().y
                        + self.chat_list.scroll_px_offset_for_scrollbar().y;
                    remaining <= px(2.)
                })
            {
                let busy = self.chat.active_in_current();
                let label = lang.pick("回到最新", "Jump to latest");
                container = container.child(
                    div()
                        .absolute()
                        .bottom(px(9.))
                        .left(px(0.))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .id("scroll-to-bottom")
                                .occlude()
                                .aria_label(label)
                                .tooltip(crate::gpui_chrome::hint(&p, label))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .h(px(34.))
                                .min_w(px(34.))
                                .px(px(if busy { 11. } else { 7. }))
                                .rounded_full()
                                .border_1()
                                .border_color(p.hairline)
                                .bg(p.content)
                                .shadow_md()
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.surface2))
                                .text_size(p.text(12.))
                                .text_color(p.fg_muted)
                                .motion_icon(Icon::ArrowDown, 16., p.icon())
                                .when(busy, |b| b.child(label))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.follow_output();
                                    cx.notify()
                                })),
                        ),
                );
            }
            container.into_any_element()
        };

        let mut column = div()
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    this.workspace_menu_at(e.position, cx);
                }),
            )
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .bg(p.content)
            .relative()
            .overflow_hidden()
            .when(self.chat.messages.is_empty(), |el| {
                el.child(crate::gpui_chrome::welcome_art(&p))
            })
            .child(body);

        if !self.chat.messages.is_empty() {
            column = column
                .when_some(self.approval_card(cx), |el, card| el.child(card))
                .child(self.render_composer(&p, &lang, false, width, cx));
        }
        column.into_any_element()
    }

    fn render_welcome(
        &self,
        p: &OpsPalette,
        lang: &Language,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = width < 600. * p.scale;
        let suggestions = [
            (
                Icon::Disk,
                "磁盘空间",
                "Disk usage",
                "检查服务器磁盘空间，列出使用率较高的分区。",
                "Check server disk usage and list the busiest partitions.",
            ),
            (
                Icon::Pulse,
                "服务状态",
                "Services",
                "查看服务运行状态，标出异常并说明依据。",
                "Check service health and explain any issues you find.",
            ),
            (
                Icon::Network,
                "端口占用",
                "Ports",
                "检查服务器监听端口及对应进程。",
                "Show listening ports and their corresponding processes.",
            ),
        ];
        let selected = self.selected_server.is_some();
        let title = lang.pick("下一步，交给超能。", "What's next? Leave it to Extreme.");
        let subtitle = if selected {
            lang.pick(
                "描述你想在这台服务器上完成的任务。",
                "Describe what you want to do on this server.",
            )
        } else {
            lang.pick(
                "选择或添加一台服务器，开始你的第一个超能运维任务。",
                "Choose or add a server to start your first task.",
            )
        };
        let top = if height <= 650. {
            20.
        } else {
            (height * 0.14).clamp(24., 140.)
        };
        div()
            .id("welcome-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(24.))
            .pt(px(top))
            .pb(px(26.))
            .child(
                div()
                    .w_full()
                    .max_w(px(WELCOME_WIDTH))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .text_size(p.text(if compact {
                                26.
                            } else {
                                (width * 0.044).clamp(30., 40.)
                            }))
                            .line_height(relative(1.35))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center()
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_size(p.text(15.))
                            .text_color(p.fg_subtle)
                            .text_center()
                            .child(subtitle),
                    )
                    .when(!selected, |el| {
                        el.child(
                            button(p, ButtonKind::Secondary)
                                .id("welcome-new-task")
                                .mt(px(16.))
                                .gap(px(6.))
                                .px(px(16.))
                                .h(px(32.))
                                .rounded(px(8.))
                                .motion_icon(Icon::Plus, 14., p.icon())
                                .child(lang.pick("新建任务", "New task"))
                                .on_click(
                                    cx.listener(|this, _: &ClickEvent, w, cx| this.new_chat(w, cx)),
                                ),
                        )
                    })
                    .child(div().h(px((height * 0.05).clamp(20., 62.))))
                    .child(self.render_composer(p, lang, true, width, cx))
                    .child(
                        div()
                            .w_full()
                            .mt(px(12.))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(px(9.))
                            .children(
                                suggestions
                                    .into_iter()
                                    .filter(|_| !self.config.ui.hide_suggestions)
                                    .map(|(icon, zh, en, zh_prompt, en_prompt)| {
                                        let prompt = lang.pick(zh_prompt, en_prompt).to_owned();
                                        div()
                                            .id(SharedString::from(format!("suggest-{en}")))
                                            .active(|s| s.opacity(0.68))
                                            .flex()
                                            .items_center()
                                            .gap(px(7.))
                                            .px(px(if compact { 9. } else { 14. }))
                                            .py(px(5.))
                                            .rounded(px(8.))
                                            .text_size(p.text(13.))
                                            .text_color(p.fg_muted)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.ai_soft).text_color(p.ai))
                                            .motion_icon(icon, 15., p.icon())
                                            .child(lang.pick(zh, en))
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, window, cx| {
                                                    this.composer.update(cx, |input, cx| {
                                                        input.set_text(prompt.clone(), window, cx)
                                                    });
                                                    this.focus_composer(window, cx);
                                                    cx.notify();
                                                },
                                            ))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_composer(
        &self,
        p: &OpsPalette,
        lang: &Language,
        large: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let connection = self.reconnect_controls(cx);
        if self.connecting() {
            return div()
                .w_full()
                .flex()
                .flex_col()
                .px(px(26.))
                .pb(px(16.))
                .when_some(connection, |el, status| {
                    el.child(status.rounded(px(12.)).bg(p.hover))
                })
                .when(self.chat.active_in_current(), |el| {
                    el.child(
                        button(p, ButtonKind::Ghost)
                            .id("stop-while-offline")
                            .child(lang.pick("停止任务", "Stop task"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.stop_reply(cx))),
                    )
                });
        }
        let compact = width < 580. * p.scale;
        let model = self
            .chat_provider()
            .as_ref()
            .map(|v| v.model.clone())
            .unwrap_or_else(|| {
                if self.chat_choice().is_some() {
                    lang.pick("重新选择模型", "Reselect model")
                } else {
                    lang.pick("配置模型", "Set up model")
                }
                .to_owned()
            });
        let model_button = div()
            .id("composer-model")
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w(px(0.))
            .max_w(px(if width < 405. {
                84.
            } else if compact {
                140.
            } else {
                215.
            }))
            .tooltip(crate::gpui_chrome::hint(p, &model))
            .rounded(px(8.))
            .py(px(6.))
            .px(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .text_size(p.text(13.))
            .when_some(self.chat_provider(), |el, v| {
                el.child(crate::brands::ai(&v.base_url, &v.model, 20.))
            })
            .child(div().truncate().min_w(px(0.)).child(model))
            .motion_icon(Icon::Down, 12., p.icon())
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                if this.providers.iter().any(|v| v.enabled) {
                    this.open_picker(Picker::Models, w, cx);
                } else {
                    this.open_settings(crate::gpui_app::SettingsTab::Model, cx);
                }
            }));
        let active = self.chat.active_in_current();
        let ready = self.workspace.has_draft && !self.waiting_for_files();
        let changes = self.changed_file_count();
        let action = if active {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_none()
                .when(ready, |row| {
                    row.child(
                        button(p, ButtonKind::Secondary)
                            .id("queue-chat")
                            .rounded_full()
                            .text_size(p.text(12.))
                            .child(lang.pick("排队", "Queue"))
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, w, cx| a.send_message(w, cx)),
                            ),
                    )
                })
                .child(
                    div()
                        .id("stop-generate")
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .rounded_full()
                        .bg(p.fg)
                        .hover(|s| s.opacity(0.82))
                        .tooltip(crate::gpui_chrome::hint(p, lang.pick("停止任务", "Stop")))
                        .child(div().size(px(7.)).rounded(px(1.)).bg(p.content))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.stop_reply(cx))),
                )
                .into_any_element()
        } else {
            div()
                .id(if large { "send-welcome" } else { "send-docked" })
                .tooltip(crate::gpui_chrome::hint(
                    p,
                    if self.offline() {
                        lang.pick("连接服务器并发送", "Connect and send")
                    } else {
                        lang.pick("发送", "Send")
                    },
                ))
                .size(px(24.))
                .rounded_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(if ready { p.accent } else { p.fg.opacity(0.08) })
                .when(ready, |b| {
                    b.cursor_pointer().hover(move |s| s.opacity(0.84))
                })
                .active(|s| s.opacity(0.65))
                .map(|b| {
                    if ready {
                        b.motion_icon(Icon::Send, 15., IconInk::solid(p.on_accent))
                    } else {
                        b.child(Icon::Send.tinted(15., p.fg_muted))
                    }
                })
                .on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.send_message(window, cx)),
                )
                .into_any_element()
        };
        let controls = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(if compact { 3. } else { 8. }))
            .text_size(p.text(12.5))
            .text_color(p.fg_muted)
            .child(
                rust_ops_ui::widgets::icon_button(p)
                    .id("add-text")
                    .px(px(4.))
                    .motion_icon(Icon::Plus, 18., p.icon())
                    .aria_label(lang.pick("附件、任务和工具", "Attachments, tasks and tools"))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.compose_menu_at(w.mouse_position(), cx)
                    })),
            )
            .child(model_button)
            .child(div().flex_1())
            .child(self.composer_options(p, width < 500. * p.scale, cx))
            .child(action);
        let card =
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(17.))
                .bg(if p.dark {
                    p.surface1
                } else {
                    gpui::rgb(0xf9f9f9)
                })
                .border_1()
                .border_color(p.fg.opacity(0.105))
                .on_drop(cx.listener(|a, paths: &gpui::ExternalPaths, _, cx| {
                    a.attach_dropped_text(paths, cx)
                }))
                .shadow_sm()
                .child(
                    div()
                        .id("composer-area")
                        .w_full()
                        .px(px(13.))
                        .pt(px(13.))
                        .min_h(px(54.))
                        .cursor_text()
                        .child(self.composer.clone())
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.focus_composer(window, cx)
                        })),
                )
                .when(
                    self.workspace.error.is_some()
                        || self
                            .chat
                            .current_session
                            .is_some_and(|id| self.workspace.attachments.contains_key(&id)),
                    |el| el.child(div().px(px(12.)).child(self.composer_notices(p, cx))),
                )
                .child(div().px(px(12.)).pb(px(10.)).child(controls));
        div()
            .w_full()
            .flex()
            .justify_center()
            .flex_none()
            .when(!large, |el| {
                el.px(px(if width < 520. { 14. } else { 31. }))
                    .pt(px(8.))
                    .pb(px(10.))
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(CHAT_MAX_WIDTH))
                    .flex()
                    .flex_col()
                    .items_center()
                    .when_some(connection, |el, status| el.child(status))
                    .when_some(self.pending_bar(p, cx), |el, row| el.child(row))
                    .when_some(self.answer_bar(p, cx), |d, bar| d.child(bar))
                    .when_some(self.live_plan(cx), |el, row| el.child(row))
                    .when(changes > 0, |d| {
                        d.child(
                            rust_ops_ui::widgets::icon_button(p)
                                .id("composer-changes")
                                .w_full()
                                .h(px(40.))
                                .mb(px(5.))
                                .px(px(18.))
                                .rounded(px(11.))
                                .bg(p.fg.opacity(0.025))
                                .border_1()
                                .border_color(p.hairline)
                                .motion_icon(Icon::Down, 12., p.icon())
                                .child(format!(
                                    "{}  {}",
                                    lang.pick("变更文件", "Changed files"),
                                    changes
                                ))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.show_inspector(crate::gpui_app::AuxTab::Changes, cx)
                                })),
                        )
                    })
                    .child(card),
            )
    }
}

pub(crate) fn bound_server_pill(
    app: &DesktopApp,
    p: &OpsPalette,
    lang: &Language,
    cx: &Context<DesktopApp>,
) -> AnyElement {
    let server = app
        .selected_server
        .and_then(|id| app.servers.iter().find(|s| s.id == id));
    let (state, color) = match server.and_then(|s| app.server_states.get(&s.id)) {
        Some(ServerConnectionState::Connected { .. }) => {
            (lang.pick("已连接", "Connected"), p.success)
        }
        Some(ServerConnectionState::Connecting) => (lang.pick("连接中", "Connecting"), p.ai),
        Some(
            ServerConnectionState::HostKeyUnknown { .. }
            | ServerConnectionState::HostKeyChanged { .. },
        ) => (lang.pick("待确认指纹", "Key pending"), p.warning),
        Some(ServerConnectionState::Failed { .. }) => (lang.pick("连接失败", "Failed"), p.danger),
        _ => (lang.pick("未连接", "Offline"), p.fg_subtle),
    };
    div()
        .id("bound-server")
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(6.))
        .py(px(6.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(p.hover))
        .text_size(p.text(13.))
        .when_some(server, |row, s| {
            row.tooltip(crate::gpui_chrome::hint(
                p,
                &format!("{}@{}:{} · {state}", s.username, s.host, s.port),
            ))
            .child(
                div()
                    .max_w(px(144.))
                    .truncate()
                    .text_color(p.fg_muted)
                    .child(s.name.clone()),
            )
            .child(div().size(px(5.)).rounded_full().bg(color))
        })
        .when(server.is_none(), |row| {
            row.child(
                div().text_color(p.fg_muted).child(
                    app.chat
                        .current_session
                        .and_then(|id| app.config.ui.database_targets.get(&id))
                        .and_then(|id| {
                            app.config
                                .ui
                                .database_profiles
                                .iter()
                                .map(|d| d.group_label())
                                .find(|(key, _)| key == id)
                        })
                        .map(|(_, label)| label)
                        .unwrap_or_else(|| "Work".to_owned()),
                ),
            )
        })
        .child(div().text_color(p.fg_subtle).child("/"))
        .child(
            div()
                .min_w(px(0.))
                .max_w(px(310.))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(crate::display::session_title(
                    *lang,
                    &app.chat.current_title,
                )),
        )
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.open_picker(Picker::Servers, window, cx);
        }))
        .into_any_element()
}

fn render_message_item(
    p: &OpsPalette,
    lang: Language,
    message: &RenderMessage,
    index: usize,
    app: &DesktopApp,
    owner: gpui::WeakEntity<DesktopApp>,
    reduce: bool,
) -> AnyElement {
    let view = timeline::Timeline {
        p,
        lang,
        message,
        index,
        app,
        owner: owner.clone(),
        reduce,
    };
    let inner = if message.is_user() {
        let mut user = view.user();
        if message.role == "user"
            && !app.chat.active_in_current()
            && app.chat.messages.last().is_some_and(|m| m.id == message.id)
        {
            user = user.child(view.orphaned());
        } else if message.role == "user"
            && app
                .chat
                .messages
                .get(index + 1)
                .is_some_and(|next| next.role == "user")
        {
            user = user.child(
                div()
                    .text_size(p.text(11.5))
                    .text_color(p.fg_subtle)
                    .child(lang.pick("没有保存的回复", "No reply recorded")),
            );
        }
        user
    } else {
        let mut body = view.render();
        if let Some(plan) = message.plan.as_ref().filter(|_| !message.streaming) {
            body = body.child(plan::panel(app, owner.clone(), message.id, plan, false));
        }
        if message.role == "work_databases" {
            body = body.child(view.database_card());
        }
        if let Some(question) = message
            .question
            .as_ref()
            .filter(|_| !message.streaming && !message.cancelled && message.error.is_none())
        {
            body = body.child(view.question_card(question));
        }
        if message.cancelled || message.error.is_some() {
            body = body.child(view.interrupted());
        }
        if !message.streaming
            && (!message.content.is_empty()
                || !message.steps.is_empty()
                || (message.error.is_none() && !message.cancelled))
        {
            body = body.child(view.footer())
        }
        body
    };
    let selected = owner.clone();
    let payload = message.content.clone();
    div()
        .w_full()
        .id(format!("conversation-message-{}", message.id))
        .on_mouse_up(gpui::MouseButton::Left, move |e, w, cx| {
            let point = e.position;
            let owner = selected.clone();
            w.defer(cx, move |w, cx| {
                let text = gpui_kit::base::TextSelection::selected_text(w, cx);
                if !text.trim().is_empty() {
                    let _ = owner.update(cx, |a, cx| a.message_menu(text, point, cx));
                }
            })
        })
        .on_mouse_down(gpui::MouseButton::Right, move |e, w, cx| {
            cx.stop_propagation();
            let chosen = gpui_kit::base::TextSelection::selected_text(w, cx);
            let _ = owner.update(cx, |a, cx| {
                a.message_menu(
                    if chosen.is_empty() {
                        payload.to_string()
                    } else {
                        chosen
                    },
                    e.position,
                    cx,
                )
            });
        })
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(CHAT_MAX_WIDTH + 56.))
                .px(px(28.))
                .py(px(if message.error.is_some() { 6. } else { 11. }))
                .min_w(px(0.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when_some(view.date_line(), |d, line| d.child(line))
                .child(inner),
        )
        .into_any_element()
}
