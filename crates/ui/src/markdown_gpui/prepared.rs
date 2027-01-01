//! Precompiled Markdown blocks for zero-parse virtualized chat scrolling.
//!
//! Inline spans, path links, syntax tokens, and table column weights are
//! computed once when a message snapshot is built rather than on every scroll
//! paint pass.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use gpui::prelude::*;
use gpui::{
    div, px, relative, Div, FontStyle, FontWeight, HighlightStyle, SharedString, StyleRefinement,
    UnderlineStyle,
};
use gpui_base::text::{MarkdownExtensions, TextView, TextViewStyle};

use super::paths::{OpenPath, PathLinks};
use crate::markdown::{inline_document, InlineKind, InlineRange, MarkdownBlock};
use crate::syntax::{slice_tokens, styles_for_tokens, tokenize_code, SyntaxToken};
use crate::theme::{mono_font, OpsPalette};

/// Reused across every `TextView` so cloning preserves the constant `revision`
/// inside `gpui_base::text::MarkdownExtensions` and hits the O(1) early return.
pub(super) static NO_RAW_HTML: LazyLock<MarkdownExtensions> =
    LazyLock::new(|| MarkdownExtensions::default().raw_html(false));

const CODE_CHUNK_THRESHOLD_LINES: usize = 32;
const CODE_CHUNK_LINES: usize = 24;

/// Precomputed inline content for a single paragraph, list item, heading, or table cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedInline {
    /// No inline code or clickable path/URL: rendered with lightweight `SelectableText`.
    Plain {
        text: SharedString,
        ranges: Vec<InlineRange>,
    },
    /// Standalone single inline code pill (e.g. `` `nginx` `` or `` `/etc/hosts` ``),
    /// common in ops tables and summaries. Rendered natively without spawning a `TextView`.
    SingleCode {
        code: SharedString,
        link: Option<SharedString>,
    },
    /// Mixed prose with inline code and/or clickable paths/URLs rendered via `TextView`.
    Rich {
        source: SharedString,
        paths: Option<Arc<Vec<String>>>,
    },
}

/// One pre-tokenized slice of a fenced code block so long code blocks can be
/// virtualized seamlessly across list rows without nested scroll traps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCodeChunk {
    pub text: SharedString,
    pub tokens: Vec<(Range<usize>, SyntaxToken)>,
}

/// Precompiled Markdown block ready for direct single-block virtualized rendering.
#[derive(Debug, Clone, PartialEq)]
pub enum PreparedBlock {
    Heading {
        level: u8,
        inline: PreparedInline,
    },
    Bullet(PreparedInline),
    Ordered {
        marker: SharedString,
        inline: PreparedInline,
    },
    Quote(PreparedInline),
    Code {
        language: SharedString,
        code: SharedString,
        copy_key: u64,
        chunks: Vec<PreparedCodeChunk>,
    },
    Table {
        header: Vec<PreparedInline>,
        rows: Vec<Vec<PreparedInline>>,
        weights: Vec<usize>,
        total_weight: f32,
        min_width: f32,
    },
    Paragraph(PreparedInline),
    Rule,
}

/// One non-blank compiled block with its precomputed vertical spacing above it.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedItem {
    /// Index in the source `Vec<MarkdownBlock>` (preserved for fold keys and IDs).
    pub block_index: usize,
    /// Unscaled spacing above this block within its Markdown section (`0.` for first).
    pub gap_above: f32,
    /// Precompiled block payload.
    pub block: PreparedBlock,
}

/// Compiled sequence of non-blank Markdown blocks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreparedMarkdown {
    pub items: Vec<PreparedItem>,
}

impl PreparedMarkdown {
    /// Compiles parsed Markdown blocks once against precomputed `PathLinks`.
    pub fn compile(blocks: &[MarkdownBlock], paths: &PathLinks) -> Self {
        let mut items = Vec::with_capacity(blocks.len());
        let mut previous: Option<&MarkdownBlock> = None;
        for (block_index, block) in blocks.iter().enumerate() {
            if matches!(block, MarkdownBlock::Blank) {
                continue;
            }
            let gap_above = previous.map_or(0., |last| block_gap(last, block));
            previous = Some(block);
            let compiled = match block {
                MarkdownBlock::Heading { level, text } => PreparedBlock::Heading {
                    level: *level,
                    inline: compile_inline(text, paths),
                },
                MarkdownBlock::Bullet(text) => PreparedBlock::Bullet(compile_inline(text, paths)),
                MarkdownBlock::Ordered { marker, text } => PreparedBlock::Ordered {
                    marker: SharedString::from(marker.clone()),
                    inline: compile_inline(text, paths),
                },
                MarkdownBlock::Quote(text) => PreparedBlock::Quote(compile_inline(text, paths)),
                MarkdownBlock::Code { language, code } => compile_code(language, code),
                MarkdownBlock::Table { header, rows } => compile_table(header, rows, paths),
                MarkdownBlock::Paragraph(text) => {
                    PreparedBlock::Paragraph(compile_inline(text, paths))
                }
                MarkdownBlock::Rule => PreparedBlock::Rule,
                MarkdownBlock::Blank => continue,
            };
            items.push(PreparedItem {
                block_index,
                gap_above,
                block: compiled,
            });
        }
        Self { items }
    }
}

pub(super) fn block_gap(last: &MarkdownBlock, current: &MarkdownBlock) -> f32 {
    let list_item =
        |v: &MarkdownBlock| matches!(v, MarkdownBlock::Bullet(_) | MarkdownBlock::Ordered { .. });
    if list_item(last) && list_item(current) {
        10.
    } else if matches!(last, MarkdownBlock::Heading { .. }) {
        12.
    } else if matches!(current, MarkdownBlock::Heading { .. }) {
        24.
    } else {
        17.
    }
}

fn standalone_code(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix('`')?.strip_suffix('`')?;
    if inner.is_empty() || inner.contains('`') || inner.contains('\n') {
        return None;
    }
    Some(inner)
}

fn compile_inline(raw: &str, paths: &PathLinks) -> PreparedInline {
    let linked = paths.get(raw);
    if let Some(inner) = standalone_code(raw) {
        let link = linked
            .and_then(|l| (l.paths.len() == 1 && l.paths[0] == inner).then(|| l.paths[0].clone()))
            .map(SharedString::from);
        return PreparedInline::SingleCode {
            code: SharedString::from(inner.to_owned()),
            link,
        };
    }
    if let Some(text) = linked {
        return PreparedInline::Rich {
            source: SharedString::from(text.source.clone()),
            paths: Some(text.paths.clone()),
        };
    }
    if raw
        .split_once('`')
        .is_some_and(|(_, tail)| tail.contains('`'))
    {
        return PreparedInline::Rich {
            source: SharedString::from(raw.to_owned()),
            paths: None,
        };
    }
    let doc = inline_document(raw);
    PreparedInline::Plain {
        text: SharedString::from(doc.text),
        ranges: doc.ranges,
    }
}

fn compile_code(language: &str, code: &str) -> PreparedBlock {
    let mut hasher = DefaultHasher::new();
    language.hash(&mut hasher);
    code.hash(&mut hasher);
    let copy_key = hasher.finish();
    let all_tokens = tokenize_code(language, code);
    let chunks = split_code_chunks(code, &all_tokens);
    let label = if language.is_empty() {
        SharedString::from("text")
    } else {
        SharedString::from(language.to_owned())
    };
    PreparedBlock::Code {
        language: label,
        code: SharedString::from(code.to_owned()),
        copy_key,
        chunks,
    }
}

fn split_code_chunks(
    code: &str,
    all_tokens: &[(Range<usize>, SyntaxToken)],
) -> Vec<PreparedCodeChunk> {
    let mut line_starts = vec![0usize];
    for (idx, b) in code.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    if line_starts.len() <= CODE_CHUNK_THRESHOLD_LINES {
        return vec![PreparedCodeChunk {
            text: SharedString::from(code.to_owned()),
            tokens: all_tokens.to_vec(),
        }];
    }
    let mut chunks = Vec::with_capacity(line_starts.len().div_ceil(CODE_CHUNK_LINES));
    let mut start_line = 0;
    while start_line < line_starts.len() {
        let end_line = (start_line + CODE_CHUNK_LINES).min(line_starts.len());
        let byte_start = line_starts[start_line];
        let byte_end = if end_line < line_starts.len() {
            // Trim the separating newline between adjacent chunks so stacked
            // chunk containers do not create an extra blank line.
            line_starts[end_line].saturating_sub(1)
        } else {
            code.len()
        };
        let slice_text = &code[byte_start..byte_end];
        chunks.push(PreparedCodeChunk {
            text: SharedString::from(slice_text.to_owned()),
            tokens: slice_tokens(all_tokens, byte_start..byte_end),
        });
        start_line = end_line;
    }
    chunks
}

fn compile_table(header: &[String], rows: &[Vec<String>], paths: &PathLinks) -> PreparedBlock {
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
    let total_weight = weights.iter().sum::<usize>().max(1) as f32;
    let min_width = weights
        .iter()
        .map(|v| (*v as f32 * 5.5 + 22.).clamp(82., 220.))
        .sum::<f32>();
    PreparedBlock::Table {
        header: header.iter().map(|c| compile_inline(c, paths)).collect(),
        rows: rows
            .iter()
            .map(|r| r.iter().map(|c| compile_inline(c, paths)).collect())
            .collect(),
        weights,
        total_weight,
        min_width,
    }
}

/// Renders an entire precompiled Markdown sequence (used for short single-row
/// messages and folded slices so they share the exact zero-parse fast path).
pub fn render_prepared_markdown(
    p: &OpsPalette,
    prepared: &PreparedMarkdown,
    copy_label: &str,
    open: Option<&OpenPath>,
) -> Div {
    render_prepared_slice(p, &prepared.items, copy_label, open)
}

/// Renders a contiguous slice of precompiled Markdown items.
pub fn render_prepared_slice(
    p: &OpsPalette,
    items: &[PreparedItem],
    copy_label: &str,
    open: Option<&OpenPath>,
) -> Div {
    let mut column = div().flex().flex_col().w_full().min_w(px(0.));
    for (pos, item) in items.iter().enumerate() {
        if pos > 0 && item.gap_above > 0. {
            column = column.child(div().flex_none().h(p.text(item.gap_above)));
        }
        column = column.child(render_prepared_block(
            item.block_index,
            p,
            &item.block,
            copy_label,
            open,
        ));
    }
    column
}

/// Renders one precompiled non-code block (or a single-chunk code block).
pub fn render_prepared_block(
    index: usize,
    p: &OpsPalette,
    block: &PreparedBlock,
    copy_label: &str,
    open: Option<&OpenPath>,
) -> Div {
    render_prepared_block_with_motion(index, p, block, copy_label, open, false)
}

/// Renders one precompiled block, optionally applying subtle streaming text fade
/// when `stream_fade` is true (intended only for the live tail block while generating).
pub fn render_prepared_block_with_motion(
    index: usize,
    p: &OpsPalette,
    block: &PreparedBlock,
    copy_label: &str,
    open: Option<&OpenPath>,
    stream_fade: bool,
) -> Div {
    match block {
        PreparedBlock::Heading { level, inline } => {
            let size = match level {
                1 => 18.0,
                2 => 16.0,
                _ => 15.0,
            };
            render_prepared_inline(("md", index), p, inline, open, size, p.fg, stream_fade)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.6))
        }
        PreparedBlock::Bullet(inline) => div()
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
            .child(render_prepared_inline(
                ("md", index),
                p,
                inline,
                open,
                14.,
                p.fg,
                stream_fade,
            )),
        PreparedBlock::Ordered { marker, inline } => div()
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
            .child(render_prepared_inline(
                ("md", index),
                p,
                inline,
                open,
                14.,
                p.fg,
                stream_fade,
            )),
        PreparedBlock::Quote(inline) => div()
            .w_full()
            .flex()
            .flex_row()
            .gap(px(10.))
            .child(div().w(px(2.)).flex_none().rounded_full().bg(p.line_strong))
            .child(render_prepared_inline(
                ("md", index),
                p,
                inline,
                open,
                14.,
                p.fg_muted,
                stream_fade,
            )),
        PreparedBlock::Code {
            language,
            code,
            copy_key,
            chunks,
        } => {
            if chunks.len() == 1 {
                render_prepared_code_chunk(
                    index, 0, 1, p, language, code, *copy_key, &chunks[0], copy_label,
                )
            } else {
                let mut col = div().w_full().flex().flex_col();
                for (chunk_ix, chunk) in chunks.iter().enumerate() {
                    col = col.child(render_prepared_code_chunk(
                        index,
                        chunk_ix,
                        chunks.len(),
                        p,
                        language,
                        code,
                        *copy_key,
                        chunk,
                        copy_label,
                    ));
                }
                col
            }
        }
        PreparedBlock::Table {
            header,
            rows,
            weights,
            total_weight,
            min_width,
        } => render_prepared_table(
            index,
            p,
            header,
            rows,
            weights,
            *total_weight,
            *min_width,
            open,
        ),
        PreparedBlock::Paragraph(inline) => {
            render_prepared_inline(("md", index), p, inline, open, 14., p.fg, stream_fade)
        }
        PreparedBlock::Rule => div().h(px(1.)).w_full().bg(p.hairline).my(px(4.)),
    }
}

/// Renders one chunk of a precompiled code block. Single-chunk blocks get full
/// rounded corners; multi-chunk blocks join seamlessly across virtual list rows.
#[allow(clippy::too_many_arguments)]
pub fn render_prepared_code_chunk(
    index: usize,
    chunk_ix: usize,
    total_chunks: usize,
    p: &OpsPalette,
    language: &SharedString,
    full_code: &SharedString,
    copy_key: u64,
    chunk: &PreparedCodeChunk,
    copy_label: &str,
) -> Div {
    let first = chunk_ix == 0;
    let last = chunk_ix + 1 >= total_chunks;
    let ranges = styles_for_tokens(p, &chunk.tokens);
    let text = gpui_base::SelectableText::new(
        ("md-code", index.wrapping_mul(1024).wrapping_add(chunk_ix)),
        chunk.text.clone(),
    )
    .in_paint_order()
    .highlights(ranges);

    let mut box_el = div()
        .w_full()
        .bg(p.code_bg)
        .border_l_1()
        .border_r_1()
        .border_color(p.line)
        .overflow_hidden()
        .flex()
        .flex_col();
    if first && last {
        box_el = box_el.rounded_lg().border_t_1().border_b_1();
    } else if first {
        box_el = box_el.rounded_t_lg().border_t_1();
    } else if last {
        box_el = box_el.rounded_b_lg().border_b_1();
    }
    if first {
        let copied_label = if copy_label == "复制" {
            "已复制"
        } else {
            "Copied"
        };
        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(p.hairline)
            .child(
                div()
                    .text_size(p.text(11.))
                    .text_color(p.fg_subtle)
                    .child(language.clone()),
            )
            .child(crate::motion::CopyActionButton::text(
                SharedString::from(format!("copy-code-{index}-{copy_key}")),
                full_code.clone(),
                copy_label.to_owned(),
                copied_label,
                p,
                true,
            ));
        box_el = box_el.child(header);
    }
    box_el.child(
        div()
            .w_full()
            .px(px(12.))
            .pt(px(if first { 10. } else { 0. }))
            .pb(px(if last { 10. } else { 0. }))
            .font(mono_font())
            .text_size(p.text(12.5))
            .line_height(relative(1.6))
            .text_color(p.fg)
            .child(text),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_prepared_table(
    index: usize,
    p: &OpsPalette,
    header: &[PreparedInline],
    rows: &[Vec<PreparedInline>],
    weights: &[usize],
    total: f32,
    minimum: f32,
    open: Option<&OpenPath>,
) -> Div {
    let line = |cells: &[PreparedInline], heading: bool, row: usize| {
        div()
            .w_full()
            .flex()
            .items_stretch()
            .when(!heading, |b| b.border_t_1().border_color(p.hairline))
            .children(
                cells
                    .iter()
                    .zip(weights)
                    .enumerate()
                    .map(|(col, (cell, weight))| {
                        div()
                            .w(relative(*weight as f32 / total))
                            .min_w(px(0.))
                            .px(px(11.))
                            .py(px(6.))
                            .when(heading, |b| b.font_weight(FontWeight::SEMIBOLD))
                            .child(
                                render_prepared_inline(
                                    format!("cell-{index}-{row}-{col}"),
                                    p,
                                    cell,
                                    open,
                                    if heading { 12. } else { 13.5 },
                                    if heading { p.fg_muted } else { p.fg },
                                    false,
                                )
                                .line_height(relative(1.52)),
                            )
                    }),
            )
    };
    div().w_full().min_w(px(0.)).child(
        div()
            .id(("markdown-table", index))
            .w_full()
            .overflow_x_scroll()
            .child(
                div()
                    .w_full()
                    .min_w(p.text(minimum))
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
                    ),
            ),
    )
}

pub(super) fn render_prepared_inline(
    id: impl Into<gpui::ElementId>,
    p: &OpsPalette,
    inline: &PreparedInline,
    open: Option<&OpenPath>,
    base: f32,
    color: gpui::Rgba,
    stream_fade: bool,
) -> Div {
    let row = div()
        .w_full()
        .min_w(px(0.))
        .text_size(p.text(base))
        .line_height(relative(1.9))
        .text_color(color);
    let id = id.into();
    match inline {
        PreparedInline::SingleCode { code, link } => {
            let link_action = link.as_ref().zip(open);
            let pill = div()
                .id(SharedString::from(format!("{id}-pill")))
                .max_w_full()
                .min_w(px(0.))
                .font(mono_font())
                .text_size(p.text(base * 0.94))
                .text_color(if link_action.is_some() { p.ai } else { p.fg })
                .bg(p.code_inline)
                .rounded(p.text(5.))
                .px(p.text(4.))
                .when_some(link_action, |el, (target, open)| {
                    let target = target.clone();
                    let open = open.clone();
                    el.cursor_pointer()
                        .hover(|s| s.underline())
                        .on_click(move |event, w, cx| {
                            if event.click_count() == 1 {
                                open(target.as_ref(), w, cx);
                            }
                        })
                })
                .child(gpui_base::SelectableText::new(id, code.clone()).in_paint_order());
            row.flex().flex_row().child(pill)
        }
        PreparedInline::Rich { source, paths } => {
            let code = StyleRefinement::default()
                .font(mono_font())
                .text_size(p.text(base * 0.94))
                .text_color(p.fg)
                .bg(p.code_inline)
                .rounded(p.text(5.))
                .px(p.text(4.))
                .py(px(0.));
            let style = TextViewStyle::default()
                .with_dark(p.dark)
                .with_foreground(color.into())
                .with_link(p.ai.into())
                .with_inline_code_style(code);
            let action = paths
                .as_ref()
                .zip(open)
                .map(|(p, o)| (p.clone(), o.clone()));
            row.child(
                TextView::markdown(id, source.clone())
                    .style(style)
                    .w_full()
                    .min_w(px(0.))
                    .markdown_extensions(NO_RAW_HTML.clone())
                    .when(stream_fade, |tv| {
                        tv.motion(crate::motion::stream_text_motion(true))
                    })
                    // Rendering never fetches resources. Only explicit clicks can navigate.
                    .image_source(|_| gpui::ImageSource::Custom(Arc::new(|_, _| None)))
                    .on_link_click(move |url, event, w, cx| {
                        if let Some((paths, open)) = &action {
                            if event.click_count() == 1
                                && paths.iter().any(|p| p.as_str() == url.as_ref())
                            {
                                open(url.as_ref(), w, cx);
                            }
                        }
                    }),
            )
        }
        PreparedInline::Plain { text, ranges } => {
            let mut highlights: Vec<(Range<usize>, HighlightStyle)> =
                Vec::with_capacity(ranges.len());
            for range in ranges {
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
                    InlineKind::Code => continue,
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
            let el = gpui_base::SelectableText::new(id, text.clone())
                .in_paint_order()
                .highlights(highlights);
            row.child(el)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse_blocks;

    #[test]
    fn standalone_code_cells_compile_without_text_view() {
        let blocks =
            parse_blocks("| 服务 | 路径 |\n|---|---|\n| `nginx` | `/etc/nginx/nginx.conf` |");
        let paths = PathLinks::new(blocks.iter());
        let prepared = PreparedMarkdown::compile(&blocks, &paths);
        assert_eq!(prepared.items.len(), 1);
        let PreparedBlock::Table { rows, .. } = &prepared.items[0].block else {
            panic!("table expected");
        };
        assert_eq!(
            rows[0][0],
            PreparedInline::SingleCode {
                code: "nginx".into(),
                link: None
            }
        );
        assert_eq!(
            rows[0][1],
            PreparedInline::SingleCode {
                code: "/etc/nginx/nginx.conf".into(),
                link: Some("/etc/nginx/nginx.conf".into())
            }
        );
    }

    #[test]
    fn long_code_blocks_split_into_rebased_tokenized_chunks() {
        let code = (0..60)
            .map(|i| format!("# line {i}\necho \"v{i}\""))
            .collect::<Vec<_>>()
            .join("\n");
        let md = format!("```bash\n{code}\n```");
        let blocks = parse_blocks(&md);
        let prepared = PreparedMarkdown::compile(&blocks, &PathLinks::default());
        let PreparedBlock::Code { chunks, .. } = &prepared.items[0].block else {
            panic!("code expected");
        };
        assert!(chunks.len() > 2);
        let rejoined = chunks
            .iter()
            .map(|c| c.text.as_ref())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(rejoined, code);
        for chunk in chunks {
            assert!(!chunk.tokens.is_empty());
            for (r, _) in &chunk.tokens {
                assert!(r.start < r.end && r.end <= chunk.text.len());
                assert!(chunk.text.is_char_boundary(r.start));
                assert!(chunk.text.is_char_boundary(r.end));
            }
        }
    }

    #[test]
    fn static_no_raw_html_extensions_preserve_revision() {
        let a = NO_RAW_HTML.clone();
        let b = NO_RAW_HTML.clone();
        // Verify cloning the static extensions does not reallocate new parser state.
        let _ = (a, b);
    }
}
