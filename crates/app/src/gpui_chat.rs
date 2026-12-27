//! Chat center: virtualized message list, native Markdown cards and composer.

mod bubble;
pub(crate) use bubble::Entrance;
mod choices;
mod composer;
mod dock;
pub(crate) mod evidence;
mod suggestions;
pub(crate) use dock::Dock;
pub(crate) mod pending;
mod plan;
mod reply;
mod report;
mod results;
mod ruler;
mod service_delta;
mod service_preview;
pub(crate) use service_preview::ServicePreview;
mod services;
pub(crate) mod steering;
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
use rust_ops_ui::markdown_gpui::{markdown_with_paths, OpenPath, PathLinks};
use rust_ops_ui::theme::{Language, OpsPalette};
use rust_ops_ui::widgets::{button, ButtonKind};

use crate::chat_state::ChatMessageView;
use crate::gpui_app::DesktopApp;
use crate::gpui_picker::Picker;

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
    paths: Rc<PathLinks>,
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
        paths: Rc::new(PathLinks::new(
            parts
                .iter()
                .filter_map(|part| match part {
                    timeline::Part::Text(blocks) => Some(blocks),
                    _ => None,
                })
                .flatten(),
        )),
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
        cx.on_next_frame(window, |app, window, cx| {
            // The first layout after remeasurement can still have unknown row
            // heights. Re-read the final scroll range once, even without a wheel event.
            cx.on_next_frame(window, |a, _, cx| {
                a.following = a.chat_list.is_following_tail();
                cx.notify();
            });
            // Short disclosures and collapsing back to the end can re-engage
            // tail mode during layout without generating a wheel event.
            app.following = app.chat_list.is_following_tail();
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
            .rposition(|message| message.id == message_id)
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
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let lang = self.lang();
        if self.workspace.loading.is_some() && self.chat.messages.is_empty() {
            return div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .h(px(46.))
                        .border_b_1()
                        .border_color(p.hairline)
                        .flex()
                        .items_center()
                        .pl(px(14.))
                        .child(bound_server_pill(self, &p, &lang, cx)),
                )
                .child(self.render_composer(&p, &lang, false, width, window, cx))
                .into_any_element();
        }
        let body: AnyElement = if self.chat.messages.is_empty() {
            self.render_welcome(&p, &lang, width, height, window, cx)
                .into_any_element()
        } else {
            let owner = cx.weak_entity();
            let messages = self.render_messages.clone();
            let list_view = list(self.chat_list.clone(), move |index, window, cx| {
                let item = messages.borrow().get(index).cloned();
                match item {
                    Some(message) if message.role == "work_plan" => {
                        crate::operations::schedule::render(&p, &message, owner.clone(), cx)
                    }
                    Some(message) => {
                        if let Some(a) = owner.upgrade() {
                            let approval = if message.streaming
                                && a.read(cx)
                                    .chat
                                    .current_active()
                                    .is_some_and(|r| r.message_id == message.id)
                            {
                                a.update(cx, |a, cx| a.approval_card(cx))
                            } else {
                                None
                            };
                            render_message_item(
                                &p,
                                lang,
                                &message,
                                index,
                                a.read(cx),
                                owner.clone(),
                                (window, cx.reduce_motion(), approval),
                            )
                        } else {
                            div().into_any_element()
                        }
                    }
                    None => div().into_any_element(),
                }
            })
            .size_full();

            let top = self.chat_list.logical_scroll_top();
            let clipped_top = top.item_ix > 0 || top.offset_in_item > px(1.);
            let clipped_bottom = !self.chat_list.is_scrolled_to_end().unwrap_or_else(|| {
                self.chat_list.max_offset_for_scrollbar().y
                    + self.chat_list.scroll_px_offset_for_scrollbar().y
                    <= px(2.)
            });
            let mut container = div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .overflow_hidden()
                .child(list_view)
                .when(clipped_top, |d| d.child(chat_edge(&p, true)))
                .when(clipped_bottom, |d| d.child(chat_edge(&p, false)))
                .when_some(self.turn_ruler(height, cx), |d, r| d.child(r));
            if clipped_bottom {
                let busy = self.chat.active_in_current();
                let review = self.pending_approval() && !self.stopping_reply();
                let question = self.pending_question().is_some();
                let label = if review {
                    lang.pick("查看待确认操作", "Review pending action")
                } else if question {
                    lang.pick("查看待回答问题", "View question")
                } else {
                    lang.pick("回到最新", "Jump to latest")
                };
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
                                .when(review || question, |b| {
                                    b.text_color(p.warning).border_color(p.warning.opacity(0.4))
                                })
                                .when(busy || question, |b| b.child(label))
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
            .relative()
            .overflow_hidden()
            .when(!self.chat.messages.is_empty(), |el| {
                el.child(
                    div()
                        .h(px(46.))
                        .border_b_1()
                        .border_color(p.hairline)
                        .flex_none()
                        .flex()
                        .items_center()
                        .pl(px(14.))
                        .pr(px(10.))
                        .gap(px(6.))
                        .child(bound_server_pill(self, &p, &lang, cx))
                        .child(div().flex_1())
                        .child(self.task_tools(cx)),
                )
            })
            .child(body)
            .when(self.chat.messages.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .right(px(12.))
                        .child(self.task_tools(cx)),
                )
            });

        if !self.chat.messages.is_empty() {
            column = column.child(self.render_composer(&p, &lang, false, width, window, cx));
        }
        column.into_any_element()
    }

    fn render_welcome(
        &self,
        p: &OpsPalette,
        lang: &Language,
        width: f32,
        height: f32,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = width < 600. * p.scale;
        let database = self.bound_database();
        let suggestions = match &database {
            Some(db) if db.is_redis() => [
                (
                    Icon::Disk,
                    "键数量",
                    "Key count",
                    "查看当前 Redis 数据库的键数量。",
                    "Count keys in this Redis database.",
                ),
                (
                    Icon::History,
                    "有效期",
                    "Time to live",
                    "查看这个 Redis 键的剩余有效期，键名为 ",
                    "Check the remaining TTL for Redis key ",
                ),
                (
                    Icon::Network,
                    "键类型",
                    "Key type",
                    "查看这个 Redis 键的类型，键名为 ",
                    "Show the type of Redis key ",
                ),
            ],
            Some(_) => [
                (
                    Icon::Disk,
                    "查看表",
                    "Tables",
                    "列出当前数据库的表和视图，说明清单是否完整。",
                    "List the tables and views. Flag any incomplete results.",
                ),
                (
                    Icon::File,
                    "查看字段",
                    "Columns",
                    "查看这张表的字段、类型和可空性，表名为 ",
                    "Describe the columns, types and nullability for table ",
                ),
                (
                    Icon::Network,
                    "梳理结构",
                    "Schema",
                    "根据当前库的表和字段梳理业务结构，区分实测与推测。",
                    "Summarize the schema and distinguish observations from guesses.",
                ),
            ],
            None => [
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
            ],
        };
        let selected = self.selected_server.is_some() || database.is_some();
        let title = if let Some(db) = &database {
            db.group_label().1
        } else {
            lang.pick("今天要处理什么？", "What would you like to work on?")
                .to_string()
        };
        let subtitle = if let Some(db) = &database {
            if matches!(
                self.database_access(),
                Some(crate::data_tools::db_chat::Access::Off)
            ) {
                lang.pick(
                    "在右侧 SQL 面板启用只读查询，或直接讨论数据库问题。",
                    "Enable read-only access in SQL or discuss your database.",
                )
            } else if db.is_redis() {
                lang.pick(
                    "可以查询键数量、类型和剩余有效期。",
                    "Check key counts, types and expiry times.",
                )
            } else {
                lang.pick(
                    "可以查看表和字段结构，分析数据库设计。",
                    "Inspect tables and columns, or discuss schema design.",
                )
            }
        } else if selected {
            lang.pick(
                "描述你想在这台服务器上完成的任务。",
                "Describe what you want to do on this server.",
            )
        } else {
            lang.pick(
                "选择或添加服务器，开始运维对话。",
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
                    .child(
                        div()
                            .mb(px(18.))
                            .child(rust_ops_ui::icons::app_mark(p, 48.)),
                    )
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .text_size(p.text(if compact { 24. } else { 30. }))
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
                                .child(if self.servers.is_empty() {
                                    lang.pick("添加服务器", "Add server")
                                } else {
                                    lang.pick("选择服务器", "Choose server")
                                })
                                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                                    this.pick_remote_target(crate::gpui_app::AuxTab::Server, w, cx);
                                })),
                        )
                    })
                    .child(div().h(px((height * 0.05).clamp(20., 62.))))
                    .child(self.render_composer(p, lang, true, width, window, cx))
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
                                            .border_1()
                                            .border_color(p.line)
                                            .bg(p.surface1)
                                            .flex()
                                            .items_center()
                                            .gap(px(7.))
                                            .px(px(if compact { 9. } else { 14. }))
                                            .py(px(5.))
                                            .rounded(px(5.))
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
}

// Match the paper under the timeline. The fades have no hitbox and leave
// the ruler, text selection and return-to-latest control interactive.
fn chat_edge(p: &OpsPalette, top: bool) -> gpui::Div {
    use gpui::{linear_color_stop, linear_gradient};
    div()
        .absolute()
        .left(px(0.))
        .w_full()
        .when(top, |d| d.top(px(0.)).h(px(28.)))
        .when(!top, |d| d.bottom(px(0.)).h(px(24.)))
        .bg(linear_gradient(
            if top { 180. } else { 0. },
            linear_color_stop(p.content, 0.),
            linear_color_stop(p.content.opacity(0.), 1.),
        ))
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
        .text_size(p.text(14.))
        .child(Icon::Server.tinted(16., p.fg_muted))
        .when_some(server, |row, s| {
            row.tooltip(crate::gpui_chrome::hint(
                p,
                &format!("{}@{}:{} · {state}", s.username, s.host, s.port),
            ))
            .child(
                div()
                    .max_w(px(180.))
                    .truncate()
                    .text_color(p.fg_muted)
                    .child(s.name.clone()),
            )
            .when(color != p.fg_subtle && color != p.success, |d| {
                d.child(div().size(px(5.)).rounded_full().bg(color))
            })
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
        .child(Icon::Next.symbol(11., p.fg_subtle))
        .child(
            div()
                .min_w(px(0.))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(p.text(15.))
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
    frame: (&mut gpui::Window, bool, Option<AnyElement>),
) -> AnyElement {
    let (window, reduce, approval) = frame;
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
        let mut user = view.user(window);
        if message.role == "user"
            && !app.chat.active_in_current()
            && app.chat.messages.last().is_some_and(|m| m.id == message.id)
        {
            user = user.child(view.orphaned());
        }
        user
    } else {
        let mut body = view.render().when_some(approval, |d, c| d.child(c));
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
    let session = app.chat.current_session;
    let payload = message.content.clone();
    let whole = payload.clone();
    div()
        .w_full()
        .id(format!("conversation-message-{}", message.id))
        .when(app.message_search.highlighted(message.id), |d| {
            d.bg(p.accent_soft)
        })
        .on_mouse_up(gpui::MouseButton::Left, move |e, w, cx| {
            if !gpui_kit::base::TextSelection::has_selection(w, cx) {
                return;
            }
            let point = e.position;
            let owner = selected.clone();
            let whole = whole.clone();
            // Rich paragraphs and plain runs project their selected ranges at
            // paint time. Wait for the final drag position before snapshotting.
            w.refresh();
            w.on_next_frame(move |w, _| {
                w.on_next_frame(move |w, cx| {
                    let text = gpui_kit::base::TextSelection::selected_text(w, cx);
                    if text.trim().is_empty() {
                        return;
                    }
                    let _ = owner.update(cx, |a, cx| {
                        if a.chat.current_session == session
                            && a.workspace.menu.is_none()
                            && !a.settings_open
                            && a.workspace.picker.is_none()
                        {
                            a.message_menu(text, whole, point, cx);
                        }
                    });
                });
            });
        })
        .on_mouse_down(gpui::MouseButton::Right, move |e, w, cx| {
            cx.stop_propagation();
            let chosen = gpui_kit::base::TextSelection::selected_text(w, cx);
            let _ = owner.update(cx, |a, cx| {
                a.message_menu(chosen, payload.clone(), e.position, cx)
            });
        })
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(app.workspace.reading.outer()))
                .px(px(app.workspace.reading.inset))
                .pt(px(if message.error.is_some() { 6. } else { 11. }))
                .pb(px(if message.error.is_some() {
                    6.
                } else if message.role == "user" {
                    11.
                } else {
                    24.
                }))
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
