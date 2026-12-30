//! Fine-grained intra-message virtualization for `gpui::list`.
//!
//! Short messages and user turns remain a single list item (`1:1`), while long
//! assistant replies split across their activity groups, compiled Markdown
//! blocks, and long code-block chunks so scrolling only builds, lays out, and
//! paints what fits inside the viewport.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{div, px, AnyElement, SharedString};
use rust_ops_common::events::{AgentToolStatus, AgentToolStep};
use rust_ops_common::ids::ToolCallId;
use rust_ops_ui::markdown_gpui::{
    render_prepared_block, render_prepared_code_chunk, PreparedBlock,
};
use rust_ops_ui::theme::{Language, OpsPalette};

use super::timeline::{self, Part};
use super::{pending, plan, report, RenderMessage};
use crate::gpui_app::DesktopApp;

/// One virtualized row in `DesktopApp::chat_list`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChatRow {
    pub msg_ix: usize,
    pub kind: ChatRowKind,
}

/// Virtual row payload inside a message.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChatRowKind {
    /// Whole single-row message (user turns, `work_plan`, and short replies).
    Whole,
    /// Top section of a split assistant message: date line, thinking, plan, cluster.
    AssistantHead,
    /// One `Part::Supplement` inside a split assistant message.
    Supplement { part_ix: usize, gap_above: f32 },
    /// One shown `Part::Archive` card inside a split assistant message.
    Archive {
        part_ix: usize,
        card_ix: usize,
        gap_above: f32,
    },
    /// One collapsed/objective `Part::Activity` group plus any inline cards attached to it.
    Activity {
        part_ix: usize,
        end_part_ix: usize,
        step_range: Range<usize>,
        gap_above: f32,
    },
    /// One non-blank precompiled Markdown block (or foldable service-totals table).
    TextBlock {
        part_ix: usize,
        item_ix: usize,
        block_index: usize,
        service_totals_table: bool,
        gap_above: f32,
        gap_scaled: bool,
    },
    /// One chunk of a long (> 32 lines) precompiled fenced code block.
    CodeChunk {
        part_ix: usize,
        item_ix: usize,
        chunk_ix: usize,
        total_chunks: usize,
        gap_above: f32,
        gap_scaled: bool,
    },
    /// Trailing items of a split assistant message (approval, deployment, wait,
    /// databases, question, error/cancelled, footer).
    AssistantTail { has_body: bool },
}

/// Minimal `ListState` update needed after replacing one message's virtual rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RowSync {
    Splice {
        old_range: Range<usize>,
        new_count: usize,
    },
    Remeasure(Range<usize>),
}

/// Bidirectional index between message indices (`render_messages`) and virtual
/// row indices (`chat_list`).
#[derive(Debug, Default)]
pub(crate) struct ChatRowIndex {
    rows: Vec<ChatRow>,
    ranges: Vec<Range<usize>>,
}

impl ChatRowIndex {
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn get(&self, row_ix: usize) -> Option<&ChatRow> {
        self.rows.get(row_ix)
    }

    pub(crate) fn message_range(&self, msg_ix: usize) -> Option<Range<usize>> {
        self.ranges.get(msg_ix).cloned()
    }

    /// Maps a `chat_list` row index back to `(msg_ix, row_offset_within_message)`.
    pub(crate) fn row_to_message(&self, row_ix: usize) -> Option<(usize, usize)> {
        if let Some(row) = self.rows.get(row_ix) {
            let start = self.ranges.get(row.msg_ix)?.start;
            return Some((row.msg_ix, row_ix.saturating_sub(start)));
        }
        // When scrolled to the sentinel end (`row_ix == rows.len()`), point to the last message.
        if row_ix >= self.rows.len() && !self.ranges.is_empty() {
            let last_msg = self.ranges.len() - 1;
            let len = self.ranges[last_msg].len();
            return Some((last_msg, len.saturating_sub(1)));
        }
        None
    }

    /// Finds the exact virtual row for an `Activity` disclosure containing `step_id`.
    pub(crate) fn activity_row_for_step(
        &self,
        msg_ix: usize,
        steps: &[AgentToolStep],
        step_id: ToolCallId,
    ) -> Option<usize> {
        let range = self.ranges.get(msg_ix)?;
        if range.len() <= 1 {
            return Some(range.start);
        }
        let step_ix = steps.iter().position(|s| s.step_id == step_id)?;
        for row_ix in range.clone() {
            if let ChatRowKind::Activity { step_range, .. } = &self.rows[row_ix].kind {
                if step_range.contains(&step_ix) {
                    return Some(row_ix);
                }
            }
        }
        None
    }

    pub(crate) fn rebuild(
        &mut self,
        messages: &[RenderMessage],
        waiting: &impl Fn(&AgentToolStep) -> bool,
    ) {
        self.rows.clear();
        self.ranges.clear();
        self.ranges.reserve(messages.len());
        for (msg_ix, message) in messages.iter().enumerate() {
            let start = self.rows.len();
            push_message_rows(msg_ix, message, waiting, &mut self.rows);
            self.ranges.push(start..self.rows.len());
        }
    }

    pub(crate) fn append(
        &mut self,
        start_msg_ix: usize,
        added: &[RenderMessage],
        waiting: &impl Fn(&AgentToolStep) -> bool,
    ) -> usize {
        let before = self.rows.len();
        for (offset, message) in added.iter().enumerate() {
            let msg_ix = start_msg_ix + offset;
            let start = self.rows.len();
            push_message_rows(msg_ix, message, waiting, &mut self.rows);
            self.ranges.push(start..self.rows.len());
        }
        self.rows.len() - before
    }

    /// Replaces message `msg_ix`'s rows while preserving any unchanged leading
    /// prefix so streaming updates never jump a reader scrolled into earlier
    /// paragraphs of the same message.
    pub(crate) fn replace_message(
        &mut self,
        msg_ix: usize,
        message: &RenderMessage,
        text_only: bool,
        waiting: &impl Fn(&AgentToolStep) -> bool,
    ) -> RowSync {
        let mut new_rows = Vec::new();
        push_message_rows(msg_ix, message, waiting, &mut new_rows);
        let old_range = self.ranges[msg_ix].clone();
        let old_slice = &self.rows[old_range.clone()];

        if old_slice == new_rows.as_slice() {
            if text_only && new_rows.len() >= 3 {
                if let Some(rel) = new_rows.iter().rposition(|row| {
                    matches!(
                        row.kind,
                        ChatRowKind::TextBlock { .. } | ChatRowKind::CodeChunk { .. }
                    )
                }) {
                    return RowSync::Remeasure((old_range.start + rel)..old_range.end);
                }
            }
            return RowSync::Remeasure(old_range);
        }

        let prefix = old_slice
            .iter()
            .zip(new_rows.iter())
            .take_while(|(a, b)| a == b)
            .count();

        if new_rows.len() == old_range.len() {
            for (dst, src) in self.rows[old_range.start + prefix..old_range.end]
                .iter_mut()
                .zip(new_rows.into_iter().skip(prefix))
            {
                *dst = src;
            }
            return RowSync::Remeasure((old_range.start + prefix)..old_range.end);
        }

        let splice_start = old_range.start + prefix;
        let splice_old = splice_start..old_range.end;
        let new_tail_count = new_rows.len() - prefix;
        let new_msg_len = new_rows.len();
        let delta = new_msg_len as isize - old_range.len() as isize;

        self.rows
            .splice(splice_old.clone(), new_rows.into_iter().skip(prefix));
        self.ranges[msg_ix] = old_range.start..(old_range.start + new_msg_len);
        for range in &mut self.ranges[msg_ix + 1..] {
            range.start = (range.start as isize + delta) as usize;
            range.end = (range.end as isize + delta) as usize;
        }
        RowSync::Splice {
            old_range: splice_old,
            new_count: new_tail_count,
        }
    }

    pub(crate) fn truncate_messages(&mut self, keep_messages: usize) -> Option<Range<usize>> {
        if keep_messages >= self.ranges.len() {
            return None;
        }
        let old_row_len = self.rows.len();
        let new_row_len = self.ranges[keep_messages].start;
        self.ranges.truncate(keep_messages);
        self.rows.truncate(new_row_len);
        Some(new_row_len..old_row_len)
    }
}

fn push_message_rows(
    msg_ix: usize,
    m: &RenderMessage,
    waiting: &impl Fn(&AgentToolStep) -> bool,
    out: &mut Vec<ChatRow>,
) {
    if m.is_user() || m.role == "work_plan" {
        out.push(ChatRow {
            msg_ix,
            kind: ChatRowKind::Whole,
        });
        return;
    }

    let mut body = Vec::new();
    let mut rendered_until = 0usize;
    let showing_services = m.presentation.service.is_some();
    let check_totals = showing_services && m.service_kinds.len() >= 2;
    let mut has_long_code = false;

    for (part_ix, part) in m.parts.iter().enumerate() {
        if part_ix < rendered_until {
            continue;
        }
        let part_gap = if body.is_empty() { 0. } else { 14. };
        match part {
            Part::Supplement(_) => {
                body.push(ChatRowKind::Supplement {
                    part_ix,
                    gap_above: part_gap,
                });
            }
            Part::Archive(card_ix) => {
                let key = format!("archive-{}-{card_ix}", m.id);
                if m.presentation.service.as_ref() == Some(&key) {
                    body.push(ChatRowKind::Archive {
                        part_ix,
                        card_ix: *card_ix,
                        gap_above: part_gap,
                    });
                }
            }
            Part::Activity(range) => {
                let (step_range, n) =
                    timeline::objective(&m.parts[part_ix + 1..], &m.steps, range, |s| {
                        m.streaming && s.status == AgentToolStatus::Running && waiting(s)
                    });
                rendered_until = part_ix + n;
                body.push(ChatRowKind::Activity {
                    part_ix,
                    end_part_ix: rendered_until,
                    step_range,
                    gap_above: part_gap,
                });
            }
            Part::Text(raw_blocks) => {
                let Some(prep) = m.prepared_text(part_ix) else {
                    continue;
                };
                for (item_ix, item) in prep.items.iter().enumerate() {
                    let (gap_above, gap_scaled) = if item_ix == 0 {
                        (part_gap, false)
                    } else {
                        (item.gap_above, true)
                    };
                    if let PreparedBlock::Code { chunks, .. } = &item.block {
                        if chunks.len() > 1 {
                            has_long_code = true;
                            for chunk_ix in 0..chunks.len() {
                                body.push(ChatRowKind::CodeChunk {
                                    part_ix,
                                    item_ix,
                                    chunk_ix,
                                    total_chunks: chunks.len(),
                                    gap_above: if chunk_ix == 0 { gap_above } else { 0. },
                                    gap_scaled: chunk_ix == 0 && gap_scaled,
                                });
                            }
                            continue;
                        }
                    }
                    let service_totals_table = check_totals
                        && raw_blocks
                            .get(item.block_index)
                            .is_some_and(|raw| report::service_totals(raw, &m.service_kinds));
                    body.push(ChatRowKind::TextBlock {
                        part_ix,
                        item_ix,
                        block_index: item.block_index,
                        service_totals_table,
                        gap_above,
                        gap_scaled,
                    });
                }
            }
        }
    }

    // Keep short, step-free replies as a single 1:1 row so small histories pay
    // zero virtualization overhead.
    if body.len() <= 2 && m.steps.is_empty() && !has_long_code {
        out.push(ChatRow {
            msg_ix,
            kind: ChatRowKind::Whole,
        });
        return;
    }

    let has_body = !body.is_empty();
    out.push(ChatRow {
        msg_ix,
        kind: ChatRowKind::AssistantHead,
    });
    for kind in body {
        out.push(ChatRow { msg_ix, kind });
    }
    out.push(ChatRow {
        msg_ix,
        kind: ChatRowKind::AssistantTail { has_body },
    });
}

/// Renders one split assistant row inside the shared centered message shell
/// with selection popup, context menu, and search highlighting intact.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_split_row(
    p: &OpsPalette,
    lang: Language,
    message: &RenderMessage,
    msg_ix: usize,
    kind: &ChatRowKind,
    app: &DesktopApp,
    owner: gpui::WeakEntity<DesktopApp>,
    reduce: bool,
    approval: Option<AnyElement>,
) -> AnyElement {
    let view = timeline::Timeline {
        p,
        lang,
        message,
        index: msg_ix,
        app,
        owner: owner.clone(),
        reduce,
    };

    let (row_id, inner): (SharedString, gpui::Div) = match kind {
        ChatRowKind::AssistantHead => {
            let pt = if message.error.is_some() { 6. } else { 9. };
            let date_line = view.date_line();
            let has_thinking = app.has_thinking_note(message.id);
            let reviewing_plan = message.streaming
                && app
                    .chat
                    .current_active()
                    .is_some_and(|r| r.message_id == message.id)
                && app.pending_approval()
                && app.pending_plan_review();
            let plan_panel = message
                .plan
                .as_ref()
                .filter(|_| !reviewing_plan)
                .map(|pl| plan::panel(app, owner.clone(), message, pl, reduce));
            let cluster = app.cluster_progress(&message.steps, message.streaming);
            let id = SharedString::from(format!("msg-head-{}", message.id));
            if date_line.is_none() && !has_thinking && plan_panel.is_none() && cluster.is_none() {
                (id, div().w_full().h(px(pt)))
            } else {
                let pb = if cluster.is_some() { 14. } else { 10. };
                let mut col = div()
                    .w_full()
                    .min_w(px(0.))
                    .pt(px(pt))
                    .pb(px(pb))
                    .flex()
                    .flex_col()
                    .gap(px(10.));
                if let Some(line) = date_line {
                    col = col.child(line);
                }
                if has_thinking {
                    col = col.child(render_thinking_disclosure(
                        p,
                        lang,
                        message.id,
                        app,
                        owner.clone(),
                    ));
                }
                if let Some(panel) = plan_panel {
                    col = col.child(panel);
                }
                if let Some(nodes) = cluster {
                    col = col.child(nodes);
                }
                (id, col)
            }
        }
        ChatRowKind::Supplement { part_ix, gap_above } => {
            let content = match message.parts.get(*part_ix) {
                Some(Part::Supplement(text)) => {
                    pending::applied_supplements(std::slice::from_ref(text), p, lang)
                }
                _ => div(),
            };
            (
                SharedString::from(format!("msg-sup-{}-{part_ix}", message.id)),
                with_top_gap(content, *gap_above, false, p),
            )
        }
        ChatRowKind::Archive {
            part_ix,
            card_ix,
            gap_above,
        } => {
            let content = if let Some(snapshot) = message.history_layout.cards.get(*card_ix) {
                let key = format!("archive-{}-{card_ix}", message.id);
                view.requested_services(view.presentation(), key, snapshot, true)
            } else {
                div()
            };
            (
                SharedString::from(format!("msg-arc-{}-{part_ix}", message.id)),
                with_top_gap(content, *gap_above, false, p),
            )
        }
        ChatRowKind::Activity {
            part_ix,
            end_part_ix,
            step_range,
            gap_above,
        } => {
            let mut col = div().w_full().min_w(px(0.)).flex().flex_col().gap(px(14.));
            if let (Some(group), Some(sections)) = (
                message.steps.get(step_range.clone()),
                message.parts.get(*part_ix..*end_part_ix),
            ) {
                if !group.is_empty() {
                    col = col.child(view.group(group, sections));
                    let pres = view.presentation();
                    if let Some(card) =
                        view.result_card(step_range.clone(), &message.result_index, pres.deployment)
                    {
                        col = col.child(card);
                    }
                    if let Some(key) = pres.service.as_ref() {
                        for step in group {
                            if step.step_id.to_string() != *key {
                                continue;
                            }
                            if let Some(snapshot) = message.service_cards.get(&step.step_id) {
                                col = col.child(view.requested_services(
                                    pres,
                                    key.clone(),
                                    snapshot,
                                    false,
                                ));
                            }
                        }
                    }
                }
            }
            (
                SharedString::from(format!("msg-act-{}-{part_ix}", message.id)),
                with_top_gap(col, *gap_above, false, p),
            )
        }
        ChatRowKind::TextBlock {
            part_ix,
            item_ix,
            block_index,
            service_totals_table,
            gap_above,
            gap_scaled,
        } => {
            let copy = lang.pick("复制", "Copy");
            let open = view.path_handler();
            let stream_tail = message.streaming
                && app.config.ui.interface_motion
                && !reduce
                && *part_ix + 1 == message.parts.len();
            let content = message
                .prepared_text(*part_ix)
                .and_then(|prep| {
                    let is_last = stream_tail && *item_ix + 1 == prep.items.len();
                    prep.items.get(*item_ix).map(|item| (item, is_last))
                })
                .map_or_else(div, |(item, is_last)| {
                    if *service_totals_table {
                        let id = format!("summary-{}-{part_ix}-{block_index}", message.id);
                        let expanded = app.workspace.expanded_services.contains(&id);
                        div()
                            .w_full()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(view.service_totals_toggle(id.clone(), expanded))
                            .when(expanded, |d| {
                                d.child(div().id(format!("table-{id}")).child(
                                    render_prepared_block(
                                        item.block_index,
                                        p,
                                        &item.block,
                                        copy,
                                        open.as_ref(),
                                    ),
                                ))
                            })
                    } else {
                        rust_ops_ui::markdown_gpui::render_prepared_block_with_motion(
                            item.block_index,
                            p,
                            &item.block,
                            copy,
                            open.as_ref(),
                            is_last,
                        )
                    }
                });
            (
                SharedString::from(format!("msg-txt-{}-{part_ix}-{item_ix}", message.id)),
                with_top_gap(content, *gap_above, *gap_scaled, p),
            )
        }
        ChatRowKind::CodeChunk {
            part_ix,
            item_ix,
            chunk_ix,
            total_chunks,
            gap_above,
            gap_scaled,
        } => {
            let copy = lang.pick("复制", "Copy");
            let content = message
                .prepared_text(*part_ix)
                .and_then(|prep| prep.items.get(*item_ix))
                .and_then(|item| match &item.block {
                    PreparedBlock::Code {
                        language,
                        code,
                        copy_key,
                        chunks,
                    } => chunks.get(*chunk_ix).map(|chunk| {
                        render_prepared_code_chunk(
                            item.block_index,
                            *chunk_ix,
                            *total_chunks,
                            p,
                            language,
                            code,
                            *copy_key,
                            chunk,
                            copy,
                        )
                    }),
                    _ => None,
                })
                .unwrap_or_else(div);
            (
                SharedString::from(format!(
                    "msg-code-{}-{part_ix}-{item_ix}-{chunk_ix}",
                    message.id
                )),
                with_top_gap(content, *gap_above, *gap_scaled, p),
            )
        }
        ChatRowKind::AssistantTail { has_body } => {
            let pb = if message.error.is_some() { 6. } else { 12. };
            let pres = view.presentation();
            let deployment = (pres.deployment && !message.streaming && message.question.is_none())
                .then(|| view.deployment_card())
                .flatten();
            let wait = view.wait_indicator();
            let databases = (message.role == "work_databases").then(|| view.database_card());
            let question = message
                .question
                .as_ref()
                .filter(|_| !message.streaming && !message.cancelled && message.error.is_none())
                .map(|q| view.question_card(q));
            let interrupted =
                (message.cancelled || message.error.is_some()).then(|| view.interrupted());
            let footer = (!message.streaming
                && (!message.content.is_empty()
                    || !message.steps.is_empty()
                    || (message.error.is_none() && !message.cancelled)))
                .then(|| view.footer());

            let has_timeline_tail = deployment.is_some() || wait.is_some() || approval.is_some();
            let has_any = has_timeline_tail
                || databases.is_some()
                || question.is_some()
                || interrupted.is_some()
                || footer.is_some();
            let id = SharedString::from(format!("msg-tail-{}", message.id));
            if !has_any {
                (id, div().w_full().h(px(pb)))
            } else {
                let pt = if !*has_body {
                    0.
                } else if has_timeline_tail {
                    14.
                } else {
                    10.
                };
                let mut col = div()
                    .w_full()
                    .min_w(px(0.))
                    .pt(px(pt))
                    .pb(px(pb))
                    .flex()
                    .flex_col()
                    .gap(px(10.));
                if let Some(card) = deployment {
                    col = col.child(card);
                }
                if let Some(line) = wait {
                    col = col.child(line);
                }
                if let Some(card) = approval {
                    col = col.child(card);
                }
                if let Some(card) = databases {
                    col = col.child(card);
                }
                if let Some(card) = question {
                    col = col.child(card);
                }
                if let Some(card) = interrupted {
                    col = col.child(card);
                }
                if let Some(bar) = footer {
                    col = col.child(bar);
                }
                (id, col)
            }
        }
        ChatRowKind::Whole => (
            SharedString::from(format!("msg-whole-{}", message.id)),
            div(),
        ),
    };

    wrap_message_shell(p, message, app, owner, row_id, inner)
}

pub(super) fn render_thinking_disclosure(
    p: &OpsPalette,
    lang: Language,
    id: rust_ops_common::ids::MessageId,
    app: &DesktopApp,
    owner: gpui::WeakEntity<DesktopApp>,
) -> gpui::Div {
    let expanded = app.workspace.work.expanded.contains(&id);
    let note = expanded.then(|| app.thinking_note(id)).flatten();
    let motion = app.config.ui.interface_motion;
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
                .child(rust_ops_ui::motion::AnimatedChevron::new(
                    format!("think-ch-{id}"),
                    expanded,
                    12.,
                    p.fg_subtle,
                    motion,
                ))
                .child(lang.pick("思考过程", "Thought process"))
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |a, cx| {
                        let set = &mut a.workspace.work.expanded;
                        if !set.remove(&id) {
                            set.insert(id);
                        }
                        if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                            a.resize_disclosure(i, window, cx);
                        }
                        cx.notify();
                    });
                }),
        )
        .when_some(note, |d, text| {
            d.child(rust_ops_ui::motion::enter_slide(
                format!("think-open-{id}"),
                0.,
                -4.,
                rust_ops_ui::motion::FAST,
                motion,
                div()
                    .border_l_2()
                    .border_color(p.hairline)
                    .pl(px(12.))
                    .py(px(2.))
                    .text_size(p.text(12.5))
                    .line_height(gpui::relative(1.6))
                    .text_color(p.fg_muted)
                    .child(text),
            ))
        })
}

fn with_top_gap(el: gpui::Div, gap_above: f32, scaled: bool, p: &OpsPalette) -> gpui::Div {
    if gap_above <= 0. {
        el
    } else if scaled {
        el.pt(p.text(gap_above))
    } else {
        el.pt(px(gap_above))
    }
}

fn wrap_message_shell(
    p: &OpsPalette,
    message: &RenderMessage,
    app: &DesktopApp,
    owner: gpui::WeakEntity<DesktopApp>,
    row_id: SharedString,
    inner: gpui::Div,
) -> AnyElement {
    let selected = owner.clone();
    let message_id = message.id;
    let session = app.chat.current_session;
    let payload = message.content.clone();
    let whole = payload.clone();
    div()
        .w_full()
        .id(row_id)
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
                .min_w(px(0.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(inner),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpui_chat::build_render_message;
    use rust_ops_common::events::StepContext;
    use rust_ops_common::ids::{ServerId, SessionId};

    fn make_assistant(content: &str, step_count: usize) -> RenderMessage {
        let mut state = crate::chat_state::ChatState::default();
        state.current_session = Some(SessionId::new());
        state.begin_assistant_message("fixture".into()).unwrap();
        let mut msg = state.messages.pop().unwrap();
        msg.streaming = false;
        msg.content = content.to_owned();
        let host = ServerId::new();
        for i in 0..step_count {
            msg.steps.push(AgentToolStep {
                step_id: ToolCallId::new(),
                context: Some(StepContext {
                    server: host,
                    phase: Some((i, format!("阶段 {i}"))),
                    batch: i,
                    skill_id: None,
                    read_only: Some(true),
                    deployment: None,
                }),
                tool: "run_command".into(),
                summary: format!("check {i}"),
                output: "ok".into(),
                status: AgentToolStatus::Succeeded,
                elapsed_ms: Some(10),
                content_offset: 0,
            });
        }
        build_render_message(&msg)
    }

    fn make_user(content: &str) -> RenderMessage {
        let mut state = crate::chat_state::ChatState::default();
        state.current_session = Some(SessionId::new());
        state.stage_user_message(content).unwrap();
        let msg = state.messages.pop().unwrap();
        build_render_message(&msg)
    }

    #[test]
    fn short_messages_remain_single_rows_while_long_replies_virtualize() {
        let short_user = make_user("查看状态");
        let short_reply = make_assistant("一切正常。", 0);
        let long_reply = make_assistant(
            "# 巡检报告\n\n第一段说明。\n\n- 项一 `nginx`\n- 项二 `/etc/hosts`\n- 项三 `docker`",
            12,
        );
        let mut index = ChatRowIndex::default();
        index.rebuild(&[short_user, short_reply, long_reply], &|_| false);

        assert_eq!(index.message_range(0), Some(0..1));
        assert_eq!(index.message_range(1), Some(1..2));
        let long_range = index.message_range(2).unwrap();
        // Head + 12 activity rows + 5 markdown block rows + Tail = 19 rows
        assert_eq!(long_range.len(), 19);
        assert_eq!(index.row_to_message(0), Some((0, 0)));
        assert_eq!(index.row_to_message(1), Some((1, 0)));
        assert_eq!(index.row_to_message(long_range.start + 5), Some((2, 5)));
    }

    #[test]
    fn streaming_append_preserves_unchanged_prefix_when_splicing() {
        let mut state = crate::chat_state::ChatState::default();
        state.current_session = Some(SessionId::new());
        state.begin_assistant_message("fixture".into()).unwrap();
        let mut msg = state.messages.pop().unwrap();
        msg.content = "段落一\n\n段落二\n\n段落三".into();
        let first = build_render_message(&msg);

        let mut index = ChatRowIndex::default();
        index.rebuild(&[first], &|_| false);
        let before_len = index.len();
        assert_eq!(before_len, 5); // Head + 3 paragraphs + Tail

        // Growing the last paragraph in place remeasures only the tail text + Tail.
        msg.content.push_str(" 继续输出");
        let same_shape = build_render_message(&msg);
        let sync = index.replace_message(0, &same_shape, true, &|_| false);
        assert_eq!(sync, RowSync::Remeasure(3..5));

        // Adding a fourth paragraph preserves Head + 3 earlier paragraphs (0..4)
        // and only splices from index 4 (the old Tail) onward.
        msg.content.push_str("\n\n段落四");
        let grown = build_render_message(&msg);
        let sync = index.replace_message(0, &grown, true, &|_| false);
        assert_eq!(
            sync,
            RowSync::Splice {
                old_range: 4..5,
                new_count: 2,
            }
        );
        assert_eq!(index.len(), 6);
    }

    #[test]
    fn long_code_blocks_expand_into_multiple_virtual_code_chunk_rows() {
        let code = (0..65)
            .map(|i| format!("echo line_{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let reply = make_assistant(&format!("```sh\n{code}\n```"), 0);
        let mut index = ChatRowIndex::default();
        index.rebuild(&[reply], &|_| false);
        let range = index.message_range(0).unwrap();
        assert!(range.len() >= 5); // Head + >=3 CodeChunks + Tail
        let code_chunks = (range.start..range.end)
            .filter(|&i| matches!(index.get(i).unwrap().kind, ChatRowKind::CodeChunk { .. }))
            .count();
        assert!(code_chunks >= 3);
    }

    #[test]
    fn activity_lookup_and_tail_truncation_preserve_earlier_ranges() {
        let user = make_user("开始");
        let reply = make_assistant("总结报告\n\n第一点\n\n第二点", 4);
        let step_id = reply.steps[2].step_id;
        let tail_user = make_user("继续");
        let tail_reply = make_assistant("排队中", 0);

        let mut index = ChatRowIndex::default();
        index.rebuild(&[user, reply.clone()], &|_| false);
        let reply_range = index.message_range(1).unwrap();
        let row = index
            .activity_row_for_step(1, &reply.steps, step_id)
            .unwrap();
        assert!(reply_range.contains(&row));
        assert!(matches!(
            index.get(row).unwrap().kind,
            ChatRowKind::Activity { .. }
        ));

        let before = index.len();
        let added = index.append(2, &[tail_user, tail_reply], &|_| false);
        assert_eq!(added, 2);
        assert_eq!(index.truncate_messages(2), Some(before..before + 2));
        assert_eq!(index.len(), before);
        assert_eq!(index.message_range(1), Some(reply_range));
    }
}
