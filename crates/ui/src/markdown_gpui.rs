//! Native GPUI rendering for parsed Markdown blocks.
//!
//! Markdown, inline styles, code blocks and syntax highlighting are drawn with
//! GPUI elements only; no HTML or WebView is involved.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use gpui::prelude::*;
use gpui::{
    div, px, relative, ClipboardItem, Div, FontStyle, FontWeight, HighlightStyle, SharedString,
    StyledText, UnderlineStyle,
};

use crate::markdown::{inline_document, parse_blocks, InlineKind, MarkdownBlock};
use crate::syntax::highlight_code;
use crate::theme::{mono_font, OpsPalette};

/// Renders Markdown text as native GPUI elements (no HTML/WebView).
pub fn markdown_view(p: &OpsPalette, text: &str) -> Div {
    let blocks = parse_blocks(text);
    markdown_blocks_view(p, &blocks, "复制")
}

/// Renders pre-parsed Markdown blocks; used by the virtualized message list so
/// streaming or scrolling does not re-parse unchanged messages.
pub fn markdown_blocks_view(p: &OpsPalette, blocks: &[MarkdownBlock], copy_label: &str) -> Div {
    let mut column = div().flex().flex_col().w_full().min_w(px(0.));
    let mut previous = None;
    for (index, block) in blocks.iter().enumerate() {
        if matches!(block, MarkdownBlock::Blank) {
            continue;
        }
        if let Some(last) = previous {
            let list_item = |v: &MarkdownBlock| {
                matches!(v, MarkdownBlock::Bullet(_) | MarkdownBlock::Ordered { .. })
            };
            let gap = if list_item(last) && list_item(block) {
                9.
            } else if matches!(last, MarkdownBlock::Heading { .. }) {
                10.
            } else if matches!(block, MarkdownBlock::Heading { .. }) {
                20.
            } else {
                16.
            };
            column = column.child(div().flex_none().h(p.text(gap)));
        }
        previous = Some(block);
        match block {
            MarkdownBlock::Heading { level, text } => {
                let size = match level {
                    1 => 18.0,
                    2 => 15.5,
                    _ => 14.5,
                };
                column = column.child(
                    inline_text(("md", index), p, text, size, p.fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(relative(1.6)),
                );
            }
            MarkdownBlock::Bullet(text) => {
                column = column.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_none()
                                .w(px(16.))
                                .pl(px(5.))
                                .line_height(relative(2.))
                                .text_size(p.text(14.))
                                .text_color(p.fg_subtle)
                                .child("•"),
                        )
                        .child(inline_text(("md", index), p, text, 14., p.fg)),
                );
            }
            MarkdownBlock::Ordered { marker, text } => {
                column = column.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_none()
                                .min_w(px(18.))
                                .line_height(relative(2.))
                                .text_size(p.text(14.))
                                .text_color(p.fg_subtle)
                                .child(marker.clone()),
                        )
                        .child(inline_text(("md", index), p, text, 14., p.fg)),
                );
            }
            MarkdownBlock::Quote(text) => {
                column = column.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .child(div().w(px(2.)).flex_none().rounded_full().bg(p.line_strong))
                        .child(inline_text(("md", index), p, text, 14., p.fg_muted)),
                );
            }
            MarkdownBlock::Code { language, code } => {
                column = column.child(code_block(p, language, code, copy_label));
            }
            MarkdownBlock::Table { header, rows } => {
                column = column.child(table_view(index, p, header, rows));
            }
            MarkdownBlock::Paragraph(text) => {
                column = column.child(inline_text(("md", index), p, text, 14., p.fg));
            }
            MarkdownBlock::Rule => {
                column = column.child(div().h(px(1.)).w_full().bg(p.hairline).my(px(4.)));
            }
            MarkdownBlock::Blank => {
                column = column.child(div().h(px(2.)));
            }
        }
    }
    column
}

fn table_view(index: usize, p: &OpsPalette, header: &[String], rows: &[Vec<String>]) -> Div {
    // Limit the influence of long paths on column widths and leave room for prose.
    let mut weights = vec![6usize; header.len()];
    for row in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)) {
        for (weight, cell) in weights.iter_mut().zip(row) {
            let units = cell
                .chars()
                .take(48)
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum::<usize>();
            *weight = (*weight).max(units.min(42));
        }
    }
    let total = weights.iter().sum::<usize>().max(1) as f32;
    let line = |cells: &[String], heading: bool, row: usize| {
        div()
            .w_full()
            .flex()
            .items_stretch()
            .when(!heading, |b| b.border_t_1().border_color(p.hairline))
            .children(
                cells
                    .iter()
                    .zip(&weights)
                    .enumerate()
                    .map(|(col, (cell, weight))| {
                        div()
                            .w(relative(*weight as f32 / total))
                            .min_w(px(0.))
                            .px(px(11.))
                            .py(px(6.))
                            .when(heading, |b| b.font_weight(FontWeight::SEMIBOLD))
                            .child(
                                inline_text(
                                    format!("cell-{index}-{row}-{col}"),
                                    p,
                                    cell,
                                    if heading { 12. } else { 13.5 },
                                    if heading { p.fg_muted } else { p.fg },
                                )
                                .line_height(relative(1.52)),
                            )
                    }),
            )
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(10.))
        .border_1()
        .border_color(p.line)
        .overflow_hidden()
        .bg(p.fg.opacity(0.022))
        .child(line(header, true, 0).bg(p.content))
        .children(
            rows.iter()
                .enumerate()
                .map(|(i, row)| line(row, false, i + 1)),
        )
}

fn inline_text(
    id: impl Into<gpui::ElementId>,
    p: &OpsPalette,
    raw: &str,
    base: f32,
    color: gpui::Rgba,
) -> Div {
    let doc = inline_document(raw);
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();

    for range in &doc.ranges {
        match range.kind {
            InlineKind::Bold => highlights.push((
                range.range.clone(),
                HighlightStyle {
                    font_weight: Some(FontWeight::BOLD),
                    color: Some(color.into()),
                    ..Default::default()
                },
            )),
            InlineKind::Italic => highlights.push((
                range.range.clone(),
                HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
            )),
            InlineKind::Code => {
                highlights.push((
                    range.range.clone(),
                    HighlightStyle {
                        color: Some(p.fg.into()),
                        background_color: Some(p.code_inline.into()),
                        ..Default::default()
                    },
                ));
            }
            InlineKind::Link => highlights.push((
                range.range.clone(),
                HighlightStyle {
                    color: Some(p.ai.into()),
                    underline: Some(UnderlineStyle {
                        color: Some(p.ai.into()),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            )),
        }
    }

    let text = gpui_base::SelectableText::new(id, doc.text)
        .in_paint_order()
        .highlights(highlights);
    div()
        .w_full()
        .min_w(px(0.))
        .text_size(p.text(base))
        .line_height(relative(2.0))
        .text_color(color)
        .child(text)
}

fn code_block(p: &OpsPalette, language: &str, code: &str, copy_label: &str) -> Div {
    let mut hasher = DefaultHasher::new();
    language.hash(&mut hasher);
    code.hash(&mut hasher);
    let key = hasher.finish();

    let payload = code.to_owned();
    let header =
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(p.hairline)
            .child(div().text_size(p.text(11.)).text_color(p.fg_subtle).child(
                if language.is_empty() {
                    "text".to_owned()
                } else {
                    language.to_owned()
                },
            ))
            .child(
                div()
                    .id(SharedString::from(format!("copy-code-{key}")))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded_md()
                    .text_size(p.text(11.))
                    .text_color(p.fg_muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover).text_color(p.fg))
                    .child(copy_label.to_owned())
                    .on_click(move |_: &gpui::ClickEvent, _window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(payload.clone()));
                    }),
            );

    let ranges = highlight_code(p, language, code);
    let mut text = StyledText::new(code.to_owned());
    if !ranges.is_empty() {
        text = text.with_highlights(ranges);
    }

    div()
        .w_full()
        .rounded_lg()
        .bg(p.code_bg)
        .border_1()
        .border_color(p.line)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .font(mono_font())
                .text_size(p.text(12.5))
                .line_height(relative(1.6))
                .text_color(p.fg)
                .child(text),
        )
}
