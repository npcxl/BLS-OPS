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
mod reply;
mod report;
mod results;
mod ruler;
mod service_delta;
mod service_preview;
mod suggestions;
mod welcome;
pub(crate) use service_preview::ServicePreview;
mod services;
pub(crate) mod steering;
mod timeline;
mod turn;
pub(crate) use dock::bouncing_dots;
use std::rc::Rc;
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
    pub(crate) previews: crate::attachments::sent::Snapshot,
    service_cards:
        Rc<std::collections::HashMap<rust_ops_common::ids::ToolCallId, crate::resources::Snapshot>>,
    history_layout: std::sync::Arc<crate::legacy::cards::Layout>,
}

impl RenderMessage {
    fn is_user(&self) -> bool {
        matches!(self.role.as_str(), "user" | "work_request")
    }
}

// Keep identity checks in the model history and recovery receipts only.
// Service and Docker inventories use service_snapshot and remain visible.
fn visible_steps(message: &ChatMessageView) -> impl Iterator<Item = &AgentToolStep> {
    message.steps.iter().filter(|s| {
        !matches!(
            s.tool.as_str(),
            "server_info" | rust_ops_agent::plan::NAME | rust_ops_agent::question::NAME
        )
    })
}

fn build_render_message(message: &ChatMessageView) -> RenderMessage {
    let plan = plan::read(&message.steps).map(Rc::new);
    let question = rust_ops_agent::question::Question::from_steps(&message.steps).map(Rc::new);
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
        previews: message.previews.clone(),
        steps: Rc::new(steps),
    }
}

fn differs(cached: &RenderMessage, message: &ChatMessageView) -> bool {
    cached.content.as_ref() != message.content
        || cached.history_layout != message.history_layout
        || cached.previews != message.previews
        || cached.streaming != message.streaming
        || cached.cancelled != message.cancelled
        || cached.error != message.error
        || cached.model != message.model
        || cached.question.as_deref()
            != rust_ops_agent::question::Question::from_steps(&message.steps).as_ref()
        || cached.plan_snapshot.as_deref() != plan::snapshot(&message.steps)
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
        let has_messages = !self.chat.messages.is_empty();
        let loading = self.workspace.loading.is_some() && !has_messages;
        let header = div()
            .h(px(42.))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .pl(px(12.))
            .pr(px(10.))
            .gap(px(4.))
            .when(has_messages || loading, |bar| {
                bar.border_b_1()
                    .border_color(p.hairline)
                    .child(bound_server_pill(self, &p, &lang, cx))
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
        if loading {
            return div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .flex()
                .flex_col()
                .justify_between()
                .child(header)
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
            let at_end = self.chat_list.is_scrolled_to_end().unwrap_or_else(|| {
                self.chat_list.max_offset_for_scrollbar().y
                    + self.chat_list.scroll_px_offset_for_scrollbar().y
                    <= px(2.)
            });
            let max_scroll: f32 = self.chat_list.max_offset_for_scrollbar().y.into();
            let clipped_bottom =
                !at_end || (max_scroll > 2. && !self.chat_list.is_following_tail());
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
                container = container.child(self.jump_to_latest(&p, lang, cx));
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
            .child(body);

        if !self.chat.messages.is_empty() {
            column = column
                .when_some(self.queued_bubbles(&p, height, cx), |el, row| el.child(row))
                .child(self.render_composer(&p, &lang, false, width, window, cx));
        }
        column.into_any_element()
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
    let database = app.bound_database();
    let database_id = database.as_ref().map(|db| db.group_label().0);
    let connection = server.and_then(|s| app.server_states.get(&s.id));
    let (state, color) = crate::gpui_server_view::connection_status(connection, *lang, p);
    let target_chip = div()
        .id("bound-server")
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(8.))
        .rounded(px(7.))
        .bg(p.surface2)
        .border_1()
        .border_color(p.hairline)
        .cursor_pointer()
        .hover(move |s| s.bg(p.hover).border_color(p.line))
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
            row.tooltip(crate::gpui_chrome::hint(
                p,
                &format!("{}@{}:{} · {state}", s.username, s.host, s.port),
            ))
            .child(crate::gpui_server_view::connection_icon(connection).tinted(14., color))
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
            row.child(Icon::Network.tinted(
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
            .child(Icon::Down.tinted(11., p.fg_muted))
        })
        .when(
            server.is_none() && database.is_none() && app.cluster().is_none(),
            |row| {
                row.child(Icon::Chat.tinted(13.5, p.fg_muted)).child(
                    div()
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
    div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(target_chip)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_size(p.text(13.5))
                .text_color(p.fg)
                .child(crate::display::session_title(
                    *lang,
                    &app.chat.current_title,
                )),
        )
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
        let mut body = div().w_full().min_w(px(0.)).flex().flex_col().gap(px(10.));
        if let Some(note) = app.thinking_note(message.id) {
            let id = message.id;
            let parent = owner.clone();
            let expanded = app.workspace.work.expanded.contains(&id);
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .id(format!("thinking-{id}"))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .self_start()
                            .px(px(4.))
                            .py(px(2.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.hover).text_color(p.fg))
                            .text_size(p.text(12.5))
                            .text_color(p.fg_muted)
                            .child(
                                if expanded { Icon::Down } else { Icon::Next }
                                    .tinted(12., p.fg_subtle),
                            )
                            .child(lang.pick("思考过程", "Thought process"))
                            .on_click(move |_, _, cx| {
                                let _ = parent.update(cx, |a, cx| {
                                    let set = &mut a.workspace.work.expanded;
                                    if !set.remove(&id) {
                                        set.insert(id);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .when(expanded, |d| {
                        d.child(
                            div()
                                .border_l_2()
                                .border_color(p.hairline)
                                .pl(px(12.))
                                .py(px(2.))
                                .text_size(p.text(12.5))
                                .line_height(gpui::relative(1.6))
                                .text_color(p.fg_muted)
                                .child(note),
                        )
                    }),
            );
        }
        let reviewing_plan = message.streaming && approval.is_some() && app.pending_plan_review();
        if let Some(plan) = message.plan.as_ref().filter(|_| !reviewing_plan) {
            body = body.child(plan::panel(
                app,
                owner.clone(),
                message.id,
                plan,
                message.streaming,
                reduce,
            ));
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
                .pt(px(if message.error.is_some() { 6. } else { 12. }))
                .pb(px(if message.error.is_some() {
                    6.
                } else if message.role == "user" {
                    10.
                } else {
                    20.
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
