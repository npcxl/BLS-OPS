//! Shaped wrapped-text snapshot for the multi-line composer.

use std::ops::Range;

use gpui::{
    point, px, Hsla, Pixels, Point, SharedString, TextRun, UnderlineStyle, Window, WrappedLine,
};

use crate::theme;

/// Maximum visible lines before the composer scrolls internally.
pub(crate) const MAX_VISIBLE_LINES: usize = 8;

/// Shaped multi-line snapshot shared between layout, paint and input handlers.
pub(crate) struct WrappedSnapshot {
    limit: usize,
    pub(crate) text: SharedString,
    pub(crate) lines: Vec<WrappedLine>,
    /// Byte offset of each logical line inside `text`.
    pub(crate) line_starts: Vec<usize>,
    /// First visual line index of each logical paragraph.
    pub(crate) visual_starts: Vec<usize>,
    pub(crate) total_visual_lines: usize,
    pub(crate) line_height: Pixels,
    pub(crate) wrap_width: Pixels,
    pub(crate) content_empty: bool,
}

impl WrappedSnapshot {
    pub(crate) fn shape(
        window: &mut Window,
        text: SharedString,
        font_size: Pixels,
        line_height: Pixels,
        wrap_width: Pixels,
        color: Hsla,
        marked_range: Option<Range<usize>>,
        content_empty: bool,
        syntax: Option<&(String, theme::OpsPalette)>,
    ) -> Self {
        let mut runs = Vec::new();
        match marked_range {
            Some(marked) if !text.is_empty() => {
                let start = marked.start.min(text.len());
                let end = marked.end.min(text.len());
                if start > 0 {
                    runs.push(run(start, color, None));
                }
                if end > start {
                    runs.push(run(
                        end - start,
                        color,
                        Some(UnderlineStyle {
                            color: Some(color),
                            thickness: px(1.0),
                            wavy: false,
                        }),
                    ));
                }
                if text.len() > end {
                    runs.push(run(text.len() - end, color, None));
                }
            }
            _ => match syntax {
                Some((lang, palette)) => runs = code_runs(&text, lang, palette, color),
                None => runs.push(run(text.len(), color, None)),
            },
        }
        if syntax.is_some() {
            for run in &mut runs {
                run.font = theme::mono_font();
            }
        }
        let lines: Vec<WrappedLine> = match window.text_system().shape_text(
            text.clone(),
            font_size,
            &runs,
            Some(wrap_width),
            None,
        ) {
            Ok(lines) => lines.into_iter().collect(),
            Err(error) => {
                log::error!("无法排版多行输入文本: {error}");
                Vec::new()
            }
        };
        let mut line_starts = vec![0usize];
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(index + 1);
            }
        }
        while line_starts.len() < lines.len() {
            line_starts.push(text.len());
        }
        let mut visual_starts = Vec::with_capacity(lines.len());
        let mut total_visual_lines = 0usize;
        for line in &lines {
            visual_starts.push(total_visual_lines);
            total_visual_lines += line.wrap_boundaries.len() + 1;
        }
        let total_visual_lines = total_visual_lines.max(1);
        Self {
            limit: if syntax.is_some() {
                22
            } else {
                MAX_VISIBLE_LINES
            },
            text,
            lines,
            line_starts,
            visual_starts,
            total_visual_lines,
            line_height,
            wrap_width,
            content_empty,
        }
    }

    pub(crate) fn fit_height(&mut self, height: Pixels) {
        self.limit = (f32::from(height) / f32::from(self.line_height).max(1.))
            .floor()
            .max(1.) as usize;
    }

    pub(crate) fn visible_lines(&self) -> usize {
        self.total_visual_lines.clamp(1, self.limit)
    }

    fn paragraph_for(&self, index: usize) -> usize {
        let index = index.min(self.text.len());
        self.line_starts
            .partition_point(|start| *start <= index)
            .saturating_sub(1)
            .min(self.lines.len().saturating_sub(1))
    }

    /// Position relative to the text block's top-left for a byte index.
    pub(crate) fn position_for_index(&self, index: usize) -> Point<Pixels> {
        if self.lines.is_empty() {
            return point(px(0.), px(0.));
        }
        let paragraph = self.paragraph_for(index);
        let start = self.line_starts.get(paragraph).copied().unwrap_or(0);
        let local = index.saturating_sub(start).min(self.lines[paragraph].len());
        let position = self.lines[paragraph]
            .position_for_index(local, self.line_height)
            .unwrap_or_else(|| point(px(0.), px(0.)));
        let y_offset = px(self.visual_starts[paragraph] as f32 * f32::from(self.line_height));
        point(position.x, position.y + y_offset)
    }

    /// Closest byte index for a point relative to the text block's top-left.
    pub(crate) fn index_for_point(&self, local: Point<Pixels>) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let line_height = f32::from(self.line_height);
        let line_index = ((f32::from(local.y).max(0.0)) / line_height) as usize;
        let line_index = line_index.min(self.total_visual_lines.saturating_sub(1));
        let mut paragraph = 0usize;
        for (index, start) in self.visual_starts.iter().enumerate() {
            let count = self.lines[index].wrap_boundaries.len() + 1;
            if line_index >= *start && line_index < start + count {
                paragraph = index;
                break;
            }
            if index + 1 == self.lines.len() {
                paragraph = index;
            }
        }
        let start_byte = self.line_starts.get(paragraph).copied().unwrap_or(0);
        let line_count = self.lines[paragraph].wrap_boundaries.len() + 1;
        let paragraph_top = self.visual_starts[paragraph] as f32 * line_height;
        let y = f32::from(local.y) - paragraph_top;
        let line_len = self.lines[paragraph].len();
        if y >= line_count as f32 * line_height {
            return start_byte + line_len;
        }
        let result = self.lines[paragraph].closest_index_for_position(
            point(local.x.max(px(0.)), px(y.max(0.0))),
            self.line_height,
        );
        let local_index = match result {
            Ok(index) | Err(index) => index,
        };
        start_byte + local_index.min(line_len)
    }

    pub(crate) fn scroll_for_cursor(&self, cursor: &Point<Pixels>, previous: usize) -> usize {
        let visible = self.visible_lines();
        if self.total_visual_lines <= visible {
            return 0;
        }
        let line_height = f32::from(self.line_height).max(1.0);
        let cursor_line = ((f32::from(cursor.y) / line_height).floor() as usize)
            .min(self.total_visual_lines.saturating_sub(1));
        let mut scroll = previous.min(self.total_visual_lines - visible);
        if cursor_line < scroll {
            scroll = cursor_line;
        } else if cursor_line >= scroll + visible {
            scroll = cursor_line + 1 - visible;
        }
        scroll.min(self.total_visual_lines - visible)
    }
}

// Keep the IME composition path above independent of syntax spans.
fn code_runs(text: &str, lang: &str, palette: &theme::OpsPalette, color: Hsla) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut offset = 0;
    for (span, style) in crate::syntax::highlight_code(palette, lang, text) {
        if span.start > offset {
            runs.push(run(span.start - offset, color, None));
        }
        runs.push(run(span.len(), style.color.unwrap_or(color), None));
        offset = span.end;
    }
    if offset < text.len() || runs.is_empty() {
        runs.push(run(text.len() - offset, color, None));
    }
    runs
}

fn run(len: usize, color: Hsla, underline: Option<UnderlineStyle>) -> TextRun {
    TextRun {
        len,
        font: theme::ui_font(),
        color,
        background_color: None,
        underline,
        strikethrough: None,
    }
}

pub(crate) fn clamp_utf8_range(text: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start.min(text.len());
    let mut end = range.end.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    if end < start {
        end = start;
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_highlights_preserve_utf8_offsets_and_line_breaks() {
        let text = "# 中文注释\nserver { listen 80; }\n";
        for p in [theme::OpsPalette::light(), theme::OpsPalette::dark()] {
            let runs = code_runs(text, "conf", &p, p.fg.into());
            assert_eq!(runs[0].color, Hsla::from(p.syn_comment));
            assert!(runs.iter().any(|run| run.color == Hsla::from(p.syn_number)));
            let mut offset = 0;
            for run in runs {
                offset += run.len;
                assert!(text.is_char_boundary(offset));
            }
            assert_eq!(offset, text.len());
            assert_eq!(code_runs("", "rs", &p, p.fg.into())[0].len, 0);
        }
    }
}
