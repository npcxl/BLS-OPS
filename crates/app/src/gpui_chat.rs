//! Chat center: virtualized message list, native Markdown cards and composer.

mod bubble;
pub(crate) use bubble::Entrance;
mod choices;
mod composer;
mod delivery;
mod dock;
pub(crate) mod evidence;
mod overview;
pub(crate) mod pending;
mod plan;
mod presentation;
pub(crate) mod progress;
mod reply;
mod report;
mod results;
mod ruler;
mod service_delta;
mod service_preview;
mod service_surface;
mod snapshot;
mod stream;
use service_surface::ServiceSurface;
mod suggestions;
mod welcome;
pub(crate) use service_preview::ServicePreview;
mod services;
pub(crate) mod steering;
mod timeline;
pub(crate) use timeline::skill_icon;
mod turn;
pub(crate) mod virtual_rows;
pub(crate) use dock::bouncing_dots;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
pub(crate) use timeline::activity;

use chrono::{Local, TimeZone};
use gpui::prelude::*;
use gpui::{
    div, list, px, relative, AnyElement, App, ClickEvent, ClipboardItem, Context, FontWeight,
    SharedString,
};
use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
use rust_ops_common::ids::MessageId;
use rust_ops_ui::icons::{Icon, IconInk, MotionIcon};
use rust_ops_ui::markdown_gpui::{markdown_with_paths, OpenPath, PathLinks};
use rust_ops_ui::theme::{Language, OpsPalette};
use rust_ops_ui::widgets::{button, icon_button, ButtonKind};

use crate::chat_state::ChatMessageView;
use crate::gpui_app::DesktopApp;
use crate::gpui_picker::Picker;

pub(crate) const WELCOME_WIDTH: f32 = 720.;

/// Immutable view data for one message in the virtualized list.
#[derive(Debug, Clone)]
pub(crate) struct RenderMessage {
    /// Message identifier.
    pub id: MessageId,
    /// `user` or `assistant`.
    pub role: String,
    /// Plain text content (used for copy and change detection).
    pub content: Arc<str>,
    /// Pre-parsed Markdown blocks for assistant replies.
    parts: Arc<Vec<timeline::Part>>,
    /// Precompiled Markdown blocks parallel to `parts` (zero per-frame parsing).
    prepared: Arc<Vec<Option<rust_ops_ui::markdown_gpui::PreparedMarkdown>>>,
    paths: Arc<PathLinks>,
    /// Precomputed last valid typed result indices per turn.
    result_index: results::ResultIndex,
    /// Results bound to the original request and each accepted supplement.
    presentation: presentation::Presentation,
    /// Previous user request content used to compute `presentation`.
    prev_request: Arc<str>,
    /// Lock-free cache for user bubble >5 wrapped lines check: `(wrap_key | bit)`.
    user_long_cache: Arc<AtomicU64>,
    plan: Option<Arc<rust_ops_agent::plan::Plan>>,
    plan_snapshot: Option<Arc<str>>,
    question: Option<Arc<rust_ops_agent::question::Question>>,
    finish: progress::Finish,
    intermediate: progress::IntermediateFailures,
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
    pub steps: Arc<Vec<AgentToolStep>>,
    pub(crate) previews: crate::attachments::sent::Snapshot,
    service_cards: Arc<
        std::collections::HashMap<rust_ops_common::ids::ToolCallId, crate::resources::Snapshot>,
    >,
    history_layout: std::sync::Arc<crate::legacy::cards::Layout>,
}

impl RenderMessage {
    pub(super) fn is_user(&self) -> bool {
        matches!(self.role.as_str(), "user" | "work_request")
    }

    pub(super) fn prepared_text(
        &self,
        part_ix: usize,
    ) -> Option<&rust_ops_ui::markdown_gpui::PreparedMarkdown> {
        self.prepared.get(part_ix).and_then(|slot| slot.as_ref())
    }
}

// Keep identity checks in the model history and recovery receipts only.
// Service and Docker inventories use service_snapshot and remain visible.
fn visible_step(s: &AgentToolStep) -> bool {
    !matches!(
        s.tool.as_str(),
        "server_info" | rust_ops_agent::plan::NAME | rust_ops_agent::question::NAME
    )
}

fn visible_steps(message: &ChatMessageView) -> impl Iterator<Item = &AgentToolStep> {
    message.steps.iter().filter(|s| visible_step(s))
}

#[cfg(test)]
pub(crate) fn build_render_message(message: &ChatMessageView) -> RenderMessage {
    build_render_message_with_request(message, "")
}

pub(crate) fn build_render_message_with_request(
    message: &ChatMessageView,
    prev_request: &str,
) -> RenderMessage {
    let plan = plan::read(&message.steps).map(Arc::new);
    let question = rust_ops_agent::question::Question::from_steps(&message.steps).map(Arc::new);
    let mut steps = visible_steps(message).cloned().collect::<Vec<_>>();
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
    steps.retain(|s| !steering::is_receipt(s));
    let paths = stream::paths(&parts);
    let prepared = Arc::new(stream::compile_parts(&parts, &paths));
    let service_cards: std::collections::HashMap<_, _> =
        steps.iter().filter_map(services::from_step).collect();
    let result_index = results::ResultIndex::compute(&steps, !service_cards.is_empty());
    let presentation = presentation::Presentation::compute(
        prev_request,
        message.id,
        &parts,
        &steps,
        &service_cards,
        &message.history_layout.cards,
    );
    let finish = progress::Finish::assess(&message.steps, plan.as_deref(), question.is_some());
    RenderMessage {
        intermediate: progress::IntermediateFailures::collect(message, finish, &steps, &parts),
        id: message.id,
        history_layout: message.history_layout.clone(),
        role: message.role.clone(),
        content: Arc::from(message.content.as_str()),
        finish,
        plan,
        question,
        plan_snapshot: plan::snapshot(&message.steps).map(Arc::from),
        paths,
        prepared,
        result_index,
        presentation,
        prev_request: Arc::from(prev_request),
        user_long_cache: Arc::new(AtomicU64::new(0)),
        parts: Arc::new(parts),
        model: message.model.clone(),
        created_at: message.created_at,
        streaming: message.streaming,
        cancelled: message.cancelled,
        error: message.error.clone(),
        service_cards: Arc::new(service_cards),
        previews: message.previews.clone(),
        steps: Arc::new(steps),
    }
}

fn prev_user_request(messages: &[ChatMessageView], index: usize) -> &str {
    index
        .checked_sub(1)
        .and_then(|i| messages.get(i))
        .filter(|msg| matches!(msg.role.as_str(), "user" | "work_request"))
        .map_or("", |msg| msg.content.as_str())
}

fn differs(cached: &RenderMessage, message: &ChatMessageView, prev_request: &str) -> bool {
    cached.id != message.id
        || cached.role != message.role
        || cached.content.as_ref() != message.content
        || cached.prev_request.as_ref() != prev_request
        || cached.history_layout != message.history_layout
        || cached.previews != message.previews
        || cached.streaming != message.streaming
        || cached.cancelled != message.cancelled
        || cached.error != message.error
        || cached.model != message.model
        || cached.question.as_deref()
            != rust_ops_agent::question::Question::from_steps(&message.steps).as_ref()
        || cached.plan_snapshot.as_deref() != plan::snapshot(&message.steps)
        // Background identity probes need no redraw during streaming. At rest,
        // a corrected receipt may change the outcome without adding a visible row.
        || (!message.streaming
            && message.steps.iter().any(|s| !visible_step(s))
            && cached.finish != progress::Finish::assess(
                &message.steps, cached.plan.as_deref(), cached.question.is_some()
            ))
        || !cached
            .steps
            .iter()
            .eq(visible_steps(message).filter(|s| !steering::is_receipt(s)))
        || !cached
            .parts
            .iter()
            .filter_map(|part| match part {
                timeline::Part::Supplement(text) => Some(text),
                _ => None,
            })
            .eq(message
                .steps
                .iter()
                .filter(|s| steering::is_receipt(s))
                .map(|s| &s.output))
}

impl DesktopApp {
    pub(crate) fn render_center(
        &self,
        width: f32,
        height: f32,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let lang = self.lang();
        let has_messages = !self.chat.messages.is_empty();
        let loading = self.workspace.loading.is_some() && !has_messages;
        let failed = self.chat.load_error.is_some() && self.workspace.loading.is_none();
        let id = self.chat.current_session;
        let retry = |cx: &mut Context<Self>| {
            button(&p, ButtonKind::Secondary)
                .id("retry-history")
                .child(lang.pick("重新加载记录", "Reload history"))
                .on_click(cx.listener(move |a, _: &ClickEvent, window, cx| {
                    if let Some(id) = id.filter(|id| a.chat.current_session == Some(*id)) {
                        a.select_session(id, window, cx);
                    }
                }))
        };
        let header = crate::gpui_views::surfaces::toolbar(&p)
            .justify_end()
            .pl(px(if width < 520. { 12. } else { 18. }))
            .pr(px(10.))
            .gap(px(4.))
            .when(!has_messages && !loading, |bar| bar.border_color(p.content))
            .when(has_messages || loading, |bar| {
                bar.child(crate::gpui_views::surfaces::conversation_heading(
                    &p,
                    crate::display::session_title(lang, &self.chat.current_title),
                    bound_server_pill(self, &p, &lang, cx),
                ))
            })
            .when(has_messages && failed && id.is_some(), |bar| {
                bar.child(retry(cx))
            })
            .when(has_messages, |bar| {
                let label = lang.pick("任务总览", "Task overview");
                bar.when_some(self.change_shortcut(&p, lang, cx), |bar, action| {
                    bar.child(action)
                })
                .child(
                    icon_button(&p)
                        .id("overview")
                        .flex_none()
                        .size(px(28.))
                        .px(px(0.))
                        .justify_center()
                        .rounded(px(6.))
                        .aria_label(label)
                        .tooltip(crate::gpui_chrome::hint(&p, label))
                        .motion_icon(Icon::Tasks, 16., p.icon())
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.show_inspector(crate::gpui_app::AuxTab::Overview, cx)
                        })),
                )
            })
            .child(self.chat_tools(cx));
        if loading || (failed && !has_messages) {
            let hint = if failed {
                lang.pick(
                    "无法读取对话记录，草稿已保留",
                    "Unable to load history. Draft preserved.",
                )
            } else {
                lang.pick("正在加载对话…", "Loading conversation…")
            };
            return div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .child(header)
                .child(rust_ops_ui::motion::enter_stagger(
                    format!("history-load-{id:?}"),
                    0.,
                    110,
                    90,
                    loading && self.motion_enabled(cx),
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .text_size(p.text(13.))
                        .text_color(p.fg_muted)
                        .child(hint)
                        .when(failed && id.is_some(), |d| d.child(retry(cx))),
                ))
                .child(self.render_composer(&p, &lang, false, width, window, cx))
                .into_any_element();
        }
        let body: AnyElement = if self.chat.messages.is_empty() {
            self.render_welcome(&p, &lang, width, height, window, cx)
                .into_any_element()
        } else {
            let owner = cx.weak_entity();
            let messages = self.render_messages.clone();
            let rows = self.chat_rows.clone();
            let list_view = list(self.chat_list.clone(), move |row_ix, window, cx| {
                let row = rows.borrow().get(row_ix).cloned();
                let Some(row) = row else {
                    return div().into_any_element();
                };
                let item = messages.borrow().get(row.msg_ix).cloned();
                match (item, row.kind) {
                    (Some(message), virtual_rows::ChatRowKind::Whole)
                        if message.role == "work_plan" =>
                    {
                        crate::operations::schedule::render(&p, &message, owner.clone(), cx)
                    }
                    (Some(message), virtual_rows::ChatRowKind::Whole) => {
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
                                row.msg_ix,
                                a.read(cx),
                                owner.clone(),
                                (window, cx.reduce_motion(), approval),
                            )
                        } else {
                            div().into_any_element()
                        }
                    }
                    (Some(message), kind) => {
                        if let Some(a) = owner.upgrade() {
                            let approval =
                                if matches!(kind, virtual_rows::ChatRowKind::AssistantTail { .. })
                                    && message.streaming
                                    && a.read(cx)
                                        .chat
                                        .current_active()
                                        .is_some_and(|r| r.message_id == message.id)
                                {
                                    a.update(cx, |a, cx| a.approval_card(cx))
                                } else {
                                    None
                                };
                            virtual_rows::render_split_row(
                                &p,
                                lang,
                                &message,
                                row.msg_ix,
                                &kind,
                                a.read(cx),
                                owner.clone(),
                                cx.reduce_motion(),
                                approval,
                            )
                        } else {
                            div().into_any_element()
                        }
                    }
                    (None, _) => div().into_any_element(),
                }
            })
            .size_full();

            let top = self.chat_list.logical_scroll_top();
            let clipped_top = top.item_ix > 0 || top.offset_in_item > px(1.);
            let clipped_bottom = chat_bottom_clipped(&self.chat_list);
            let measured_list = self.chat_list.clone();
            let mut container = div()
                .on_children_prepainted(move |_, window, _| {
                    // Remeasurement can change the bottom edge without another scroll event.
                    if chat_bottom_clipped(&measured_list) != clipped_bottom {
                        window.request_animation_frame();
                    }
                })
                .id("chat-scroll-wrap")
                .relative()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .overflow_hidden()
                .on_hover(cx.listener(|a, over: &bool, _, cx| {
                    if a.workspace.chat_hovered != *over {
                        a.workspace.chat_hovered = *over;
                        cx.notify();
                    }
                }))
                .child(list_view)
                .when(clipped_top, |d| d.child(chat_edge(&p, true)))
                .when(clipped_bottom, |d| d.child(chat_edge(&p, false)))
                .child(crate::gpui_views::surfaces::hover_scrollbar(
                    "chat-list-scrollbar",
                    &self.chat_list,
                    self.workspace.chat_hovered,
                    &p,
                    self.motion_enabled(cx),
                ))
                .when_some(self.turn_ruler(height, cx), |d, r| d.child(r));
            let jump_presence = rust_ops_ui::motion::sample_presence(
                "chat-jump-to-latest",
                clipped_bottom,
                rust_ops_ui::motion::FAST,
                self.motion_enabled(cx),
                window,
                cx,
            );
            if jump_presence.should_render() {
                container =
                    container.child(self.jump_to_latest(&p, lang, jump_presence.progress, cx));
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
            .child(header)
            .child(rust_ops_ui::motion::settle(
                format!("chat-arrive-{id:?}"),
                self.motion_enabled(cx) && !self.chat.messages.is_empty(),
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(body),
            ));

        if !self.chat.messages.is_empty() {
            column = column
                .when_some(self.queued_bubbles(&p, height, cx), |el, row| el.child(row))
                .child(self.render_composer(&p, &lang, false, width, window, cx));
        }
        column.into_any_element()
    }
}

pub(crate) fn chat_bottom_clipped(list: &gpui::ListState) -> bool {
    // Following pins the next layout to the tail, but pausing it doesn't
    // necessarily move the viewport. Measure what is still below the fold.
    if list.is_following_tail() || list.item_count() == 0 {
        return false;
    }
    let viewport = list.viewport_bounds();
    if viewport.size.height <= px(0.) {
        return false;
    }
    let remaining = match list.bounds_for_item(list.item_count() - 1) {
        Some(last) => last.bottom() - viewport.bottom(),
        None => list.max_offset_for_scrollbar().y + list.scroll_px_offset_for_scrollbar().y,
    };
    remaining > px(2.)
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
    let database = app.bound_database();
    let database_id = database.as_ref().map(|db| db.group_label().0);
    let connection = server.and_then(|s| app.server_states.get(&s.id));
    let (state, color) = crate::gpui_server_view::connection_status(connection, *lang, p);
    let target_chip = div()
        .id("bound-server")
        .flex_none()
        .max_w_full()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(7.))
        .rounded(px(6.))
        .text_color(p.fg_muted)
        .cursor_pointer()
        .hover(move |s| s.bg(p.hover))
        .text_size(p.text(12.5))
        .when_some(database.as_ref(), |row, db| {
            row.tooltip(crate::gpui_chrome::hint(p, &db.chat_label().1))
                .child(db.badge(p))
                .child(
                    div()
                        .max_w(px(160.))
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.fg)
                        .child(db.display_name()),
                )
        })
        .when_some(server, |row, s| {
            let connecting = matches!(
                connection,
                Some(rust_ops_common::events::ServerConnectionState::Connecting)
            );
            row.tooltip(crate::gpui_chrome::hint(
                p,
                &format!("{}@{}:{} · {state}", s.username, s.host, s.port),
            ))
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if connecting {
                        rust_ops_ui::motion::pulse_dot(
                            format!("bound-conn-{}", s.id),
                            6.,
                            color,
                            app.motion_enabled(cx),
                        )
                    } else {
                        crate::gpui_server_view::connection_icon(connection)
                            .tinted(14., color)
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .max_w(px(160.))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(s.name.clone()),
            )
        })
        .when(app.cluster().is_some(), |row| {
            row.child(Icon::Cluster.tinted(
                14.,
                if app.cluster_ready() {
                    p.fg_muted
                } else {
                    p.warning
                },
            ))
            .tooltip(crate::gpui_chrome::hint(p, &app.cluster_title()))
            .child(
                div()
                    .max_w(px(220.))
                    .min_w_0()
                    .truncate()
                    .child(app.cluster_title()),
            )
            .child(Icon::Down.tinted(12., p.fg_muted))
        })
        .when(
            server.is_none() && database.is_none() && app.cluster().is_none(),
            |row| {
                row.child(Icon::Chat.tinted(14., p.fg_muted)).child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.fg_muted)
                        .child(lang.pick("普通对话", "Chat")),
                )
            },
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            if let Some(id) = database_id {
                if this
                    .bound_database()
                    .is_some_and(|db| db.group_label().0 == id)
                {
                    this.show_inspector(crate::gpui_app::AuxTab::Sql, cx);
                }
            } else {
                this.open_picker(Picker::Servers, window, cx);
            }
        }));
    target_chip.into_any_element()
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
        let mut body = div().w_full().min_w(px(0.)).flex().flex_col().gap(px(10.));
        if app.has_thinking_note(message.id) {
            body = body.child(virtual_rows::render_thinking_disclosure(
                p,
                lang,
                message.id,
                app,
                owner.clone(),
            ));
        }
        let reviewing_plan = message.streaming && approval.is_some() && app.pending_plan_review();
        if let Some(plan) = message.plan.as_ref().filter(|_| !reviewing_plan) {
            body = body.child(plan::panel(app, owner.clone(), message, plan, reduce));
        }
        body = body.child(view.render().when_some(approval, |d, c| d.child(c)));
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
    let message_id = message.id;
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
                            a.message_menu(message_id, text, whole, point, cx);
                        }
                    });
                });
            });
        })
        .on_mouse_down(gpui::MouseButton::Right, move |e, w, cx| {
            cx.stop_propagation();
            let chosen = gpui_kit::base::TextSelection::selected_text(w, cx);
            let _ = owner.update(cx, |a, cx| {
                a.message_menu(message_id, chosen, payload.clone(), e.position, cx)
            });
        })
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(app.workspace.reading.outer()))
                .px(px(app.workspace.reading.inset))
                .pt(px(if message.error.is_some() { 6. } else { 9. }))
                .pb(px(if message.error.is_some() {
                    6.
                } else if message.role == "user" {
                    3.
                } else {
                    12.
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
