//! Chat center: virtualized message list, native Markdown cards and composer.

mod reply;
use std::rc::Rc;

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
use rust_ops_ui::markdown::MarkdownBlock;
use rust_ops_ui::markdown_gpui::markdown_blocks_view;
use rust_ops_ui::theme::{mono_font, Language, OpsPalette};
use rust_ops_ui::widgets::{badge, button, ButtonKind};

use crate::chat_state::ChatMessageView;
use crate::gpui_app::DesktopApp;
use crate::gpui_picker::Picker;

pub(crate) const CHAT_MAX_WIDTH: f32 = 800.;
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
    pub blocks: Rc<Vec<MarkdownBlock>>,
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
    pub steps: Vec<AgentToolStep>,
}

impl RenderMessage {
    fn is_user(&self) -> bool {
        matches!(self.role.as_str(), "user" | "work_request")
    }
}

fn build_render_message(message: &ChatMessageView) -> RenderMessage {
    let blocks = if message.error.is_some() {
        Vec::new()
    } else if message.role == "assistant" {
        rust_ops_ui::markdown::parse_blocks(&message.content)
    } else {
        Vec::new()
    };
    RenderMessage {
        id: message.id,
        role: message.role.clone(),
        content: Rc::from(message.content.as_str()),
        blocks: Rc::new(blocks),
        model: message.model.clone(),
        created_at: message.created_at,
        streaming: message.streaming,
        cancelled: message.cancelled,
        error: message.error.clone(),
        steps: message.steps.clone(),
    }
}

fn differs(cached: &RenderMessage, message: &ChatMessageView) -> bool {
    cached.content.as_ref() != message.content
        || cached.streaming != message.streaming
        || cached.cancelled != message.cancelled
        || cached.error != message.error
        || cached.model != message.model
        || cached.steps != message.steps
}

impl DesktopApp {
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
            let timestamps = !self.config.ui.hide_timestamps;
            let compact_steps = self.config.ui.compact_steps;
            let list_view = list(self.chat_list.clone(), move |index, _window, cx| {
                let item = messages.borrow().get(index).cloned();
                let (expanded, elapsed) = item
                    .as_ref()
                    .and_then(|m| {
                        owner.upgrade().map(|app| {
                            let state = &app.read(cx).workspace;
                            (
                                state.expanded_steps.contains(&m.id),
                                state.reply_durations.get(&m.id).copied(),
                            )
                        })
                    })
                    .unwrap_or_default();
                match item {
                    Some(message) if message.role == "work_plan" => {
                        crate::operations::schedule::render(&p, &message, owner.clone(), cx)
                    }
                    Some(message) => render_message_item(
                        &p,
                        lang,
                        &message,
                        timestamps,
                        compact_steps,
                        expanded,
                        elapsed,
                        owner.clone(),
                    ),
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
            if !self.following {
                container = container.child(
                    div().absolute().bottom(px(12.)).right(px(26.)).child(
                        button(&p, ButtonKind::Secondary)
                            .id("scroll-to-bottom")
                            .shadow_md()
                            .child(if self.chat.active_in_current() {
                                lang.pick("回到底部 · 继续跟随", "Jump to bottom · follow")
                            } else {
                                lang.pick("回到底部", "Jump to bottom")
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.follow_output();
                                cx.notify();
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
            .default_provider
            .as_ref()
            .map(|v| v.model.clone())
            .unwrap_or_else(|| lang.pick("配置模型", "Set up model").to_owned());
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
            .text_size(p.text(14.))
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
        let ready = self.workspace.has_draft;
        let changes = self.changed_file_count();
        let action = if active {
            button(p, ButtonKind::Secondary)
                .id("stop-generate")
                .flex_none()
                .text_color(p.danger)
                .child(lang.pick("停止", "Stop"))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop_reply(cx)))
                .into_any_element()
        } else {
            div()
                .id(if large { "send-welcome" } else { "send-docked" })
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
            .child(self.composer_options(p, compact, cx))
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
                .border_color(p.fg.opacity(0.24))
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
            .when(!large, |el| el.px(px(31.)).pt(px(8.)).pb(px(14.)))
            .child(
                div()
                    .w_full()
                    .max_w(px(CHAT_MAX_WIDTH))
                    .flex()
                    .flex_col()
                    .items_center()
                    .when_some(connection, |el, status| el.child(status))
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
        .when_some(server, |row, s| {
            row.tooltip(crate::gpui_chrome::hint(p, state))
                .child(
                    div()
                        .min_w(px(0.))
                        .max_w(px(155.))
                        .truncate()
                        .text_size(p.text(14.))
                        .font_weight(FontWeight::BOLD)
                        .child(s.name.clone()),
                )
                .child(
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .font(mono_font())
                        .text_size(p.text(11.5))
                        .text_color(p.fg_muted)
                        .child(format!("{}@{}:{}", s.username, s.host, s.port)),
                )
                .when(
                    !matches!(
                        app.server_states.get(&s.id),
                        Some(ServerConnectionState::Connected { .. })
                    ),
                    |row| row.child(div().size(px(6.)).rounded_full().bg(color)),
                )
        })
        .when(server.is_none(), |row| {
            row.motion_icon(Icon::Server, 15., p.icon())
                .child(lang.pick("选择服务器", "Select server"))
        })
        .when(server.is_none(), |b| {
            b.child(Icon::Down.tinted(12., p.fg_subtle))
        })
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.open_picker(Picker::Servers, window, cx);
        }))
        .into_any_element()
}

fn tail_lines(text: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

fn render_message_item(
    p: &OpsPalette,
    lang: Language,
    message: &RenderMessage,
    timestamps: bool,
    compact_steps: bool,
    expanded: bool,
    elapsed: Option<u64>,
    owner: gpui::WeakEntity<DesktopApp>,
) -> AnyElement {
    let inner = if message.is_user() {
        div().w_full().flex().justify_end().child(
            div()
                .max_w(relative(0.86))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(16.))
                .rounded_tr(px(5.))
                .bg(p.user_bubble)
                .text_size(p.text(15.))
                .line_height(relative(1.62))
                .text_color(p.fg)
                .child(message.content.to_string()),
        )
    } else {
        let mut body = div().w_full().flex().flex_col().gap(px(10.));
        if !message.steps.is_empty() {
            body = body.child(reply::steps(
                p,
                lang,
                message,
                compact_steps,
                expanded,
                owner.clone(),
            ));
        }
        if let Some(error) = &message.error {
            body =
                body.child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded_lg()
                        .bg(p.danger.opacity(0.08))
                        .border_1()
                        .border_color(p.danger.opacity(0.28))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(p.text(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.danger)
                                .child(lang.pick("回复失败", "Reply failed")),
                        )
                        .child(
                            div()
                                .text_size(p.text(13.))
                                .line_height(relative(1.55))
                                .text_color(p.fg)
                                .child(error.clone()),
                        )
                        .child(div().text_size(p.text(12.)).text_color(p.fg_subtle).child(
                            lang.pick(
                                "未写入会话历史，可在修正后重新发送。",
                                "Not saved to chat history. Adjust the setup and send again.",
                            ),
                        )),
                );
        } else if message.content.is_empty() && message.streaming {
            body = body.child(
                div()
                    .text_size(p.text(13.))
                    .text_color(p.fg_muted)
                    .child(lang.pick("正在生成回复…", "Generating reply…")),
            );
        } else {
            body = body.child(markdown_blocks_view(
                p,
                &message.blocks,
                lang.pick("复制", "Copy"),
            ));
            if message.streaming {
                body = body.child(div().text_size(p.text(13.)).text_color(p.ai).child("▍"));
            }
        }
        if message.cancelled {
            body = body.child(div().text_size(p.text(12.)).text_color(p.fg_subtle).child(
                lang.pick(
                    "已停止，当前内容仅保留在界面中，未保存到历史记录。",
                    "Stopped. Partial text stays on screen and is not saved to history.",
                ),
            ));
        }
        body.child(reply::footer(
            p,
            lang,
            message,
            timestamps,
            owner.clone(),
            elapsed,
        ))
    };

    let payload = message.content.clone();
    div()
        .w_full()
        .on_mouse_down(gpui::MouseButton::Right, move |e, _, cx| {
            cx.stop_propagation();
            let _ = owner.update(cx, |a, cx| {
                a.message_menu(payload.to_string(), e.position, cx)
            });
        })
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(CHAT_MAX_WIDTH))
                .px(px(24.))
                .py(px(14.))
                .child(inner),
        )
        .into_any_element()
}
