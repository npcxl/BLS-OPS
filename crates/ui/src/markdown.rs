//! Markdown parsing for native GPUI rendering (no HTML/WebView).
//!
//! Parsing produces a small block tree and per-block inline spans so the
//! renderer can style headings, lists, quotes, links, bold text and inline
//! code with native GPUI elements.

/// One parsed Markdown block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    /// Heading with level 1-3.
    Heading {
        /// Heading level.
        level: u8,
        /// Raw inline text of the heading.
        text: String,
    },
    /// Bullet list item.
    Bullet(String),
    /// Ordered list item with its literal marker.
    Ordered {
        /// Number marker such as `1.` or `2)`.
        marker: String,
        /// Raw inline text.
        text: String,
    },
    /// Block quote line.
    Quote(String),
    /// Fenced code block.
    Code {
        /// Info string (language) if provided.
        language: String,
        /// Code content.
        code: String,
    },
    /// Pipe table. Header and body cells contain inline Markdown.
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// Plain paragraph (soft line breaks preserved with `\n`).
    Paragraph(String),
    /// Horizontal rule.
    Rule,
    /// Blank spacing line.
    Blank,
}

/// Inline styling span inside a text block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    /// Plain text.
    Text(String),
    /// Strong emphasis `**text**`.
    Bold(String),
    /// Emphasis `*text*`.
    Italic(String),
    /// Inline code `` `code` ``.
    Code(String),
    /// Link `[text](url)`.
    Link {
        /// Visible link label.
        text: String,
        /// Destination URL.
        url: String,
    },
}

fn cells(line: &str) -> Vec<String> {
    let mut text = line.trim();
    text = text.strip_prefix('|').unwrap_or(text);
    let mut fields = Vec::new();
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cell.push('|');
            }
            '|' => {
                fields.push(cell.trim().to_owned());
                cell.clear();
            }
            c => cell.push(c),
        }
    }
    if !text.ends_with('|') || !cell.is_empty() {
        fields.push(cell.trim().to_owned());
    }
    fields
}

fn table_header(line: &str, separator: &str) -> Option<Vec<String>> {
    if !line.contains('|') || !separator.contains('|') || !separator.contains('-') {
        return None;
    }
    let rules = cells(separator);
    if rules.len() < 2
        || !rules.iter().all(|rule| {
            let dashes = rule.trim_matches(':');
            dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
        })
    {
        return None;
    }
    let header = cells(line);
    (header.len() == rules.len()).then_some(header)
}

/// Parses markdown text into renderable blocks.
pub fn parse_blocks(text: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_language = String::new();
    let mut code_lines: Vec<&str> = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut quote: Vec<&str> = Vec::new();

    fn flush_paragraph(blocks: &mut Vec<MarkdownBlock>, paragraph: &mut Vec<&str>) {
        if !paragraph.is_empty() {
            blocks.push(MarkdownBlock::Paragraph(paragraph.join("\n")));
            paragraph.clear();
        }
    }
    fn flush_quote(blocks: &mut Vec<MarkdownBlock>, quote: &mut Vec<&str>) {
        if !quote.is_empty() {
            blocks.push(MarkdownBlock::Quote(quote.join("\n")));
            quote.clear();
        }
    }

    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(rest) = line.trim_start().strip_prefix("```") {
            flush_paragraph(&mut blocks, &mut paragraph);
            flush_quote(&mut blocks, &mut quote);
            if in_code {
                blocks.push(MarkdownBlock::Code {
                    language: std::mem::take(&mut code_language),
                    code: code_lines.join("\n"),
                });
                code_lines.clear();
                in_code = false;
            } else {
                in_code = true;
                code_language = rest
                    .trim()
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_owned();
            }
            continue;
        }
        if in_code {
            code_lines.push(line);
            continue;
        }
        let trimmed = line.trim_end();
        let start = trimmed.trim_start();
        if start.is_empty() {
            flush_paragraph(&mut blocks, &mut paragraph);
            flush_quote(&mut blocks, &mut quote);
            if !matches!(blocks.last(), Some(MarkdownBlock::Blank)) {
                blocks.push(MarkdownBlock::Blank);
            }
            continue;
        }
        if let Some(header) = lines.peek().and_then(|sep| table_header(start, sep)) {
            flush_paragraph(&mut blocks, &mut paragraph);
            flush_quote(&mut blocks, &mut quote);
            lines.next();
            let mut rows = Vec::new();
            while let Some(next) = lines.peek() {
                if !next.contains('|') || next.trim_start().starts_with("```") {
                    break;
                }
                let mut row = cells(next);
                if row.len() > header.len() {
                    break;
                }
                row.resize(header.len(), String::new());
                rows.push(row);
                lines.next();
            }
            blocks.push(MarkdownBlock::Table { header, rows });
            continue;
        }
        if is_rule(start) {
            flush_paragraph(&mut blocks, &mut paragraph);
            flush_quote(&mut blocks, &mut quote);
            blocks.push(MarkdownBlock::Rule);
            continue;
        }
        if let Some(rest) = start.strip_prefix("> ") {
            flush_paragraph(&mut blocks, &mut paragraph);
            quote.push(rest);
            continue;
        }
        if start == ">" {
            flush_paragraph(&mut blocks, &mut paragraph);
            quote.push("");
            continue;
        }
        flush_quote(&mut blocks, &mut quote);
        if let Some((level, rest)) = heading(start) {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(MarkdownBlock::Heading {
                level,
                text: rest.to_owned(),
            });
        } else if let Some(rest) = start
            .strip_prefix("- ")
            .or_else(|| start.strip_prefix("* "))
            .or_else(|| start.strip_prefix("+ "))
        {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(MarkdownBlock::Bullet(rest.trim_start().to_owned()));
        } else if let Some((marker, rest)) = ordered_marker(start) {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(MarkdownBlock::Ordered {
                marker: marker.to_owned(),
                text: rest.trim_start().to_owned(),
            });
        } else {
            paragraph.push(trimmed);
        }
    }
    flush_paragraph(&mut blocks, &mut paragraph);
    flush_quote(&mut blocks, &mut quote);
    if in_code {
        blocks.push(MarkdownBlock::Code {
            language: code_language,
            code: code_lines.join("\n"),
        });
    }
    blocks
}

fn heading(line: &str) -> Option<(u8, &str)> {
    for level in (1..=3).rev() {
        let marker = format!("{} ", "#".repeat(level));
        if let Some(rest) = line.strip_prefix(&marker) {
            return Some((level as u8, rest.trim_start()));
        }
    }
    None
}

fn ordered_marker(line: &str) -> Option<(&str, &str)> {
    let digits = line.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = &line[digits..];
    let separator = rest.chars().next()?;
    if separator != '.' && separator != ')' {
        return None;
    }
    let after = &rest[separator.len_utf8()..];
    if !after.starts_with(' ') {
        return None;
    }
    Some((&line[..digits + separator.len_utf8()], after))
}

fn is_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.chars().all(|ch| ch == '-')
            || compact.chars().all(|ch| ch == '*')
            || compact.chars().all(|ch| ch == '_'))
}

/// Parses inline Markdown markers into styled spans.
pub fn parse_inline(text: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let mut rest = text;

    fn flush(spans: &mut Vec<InlineSpan>, plain: &mut String) {
        if !plain.is_empty() {
            let previous = std::mem::take(plain);
            if let Some(InlineSpan::Text(existing)) = spans.last_mut() {
                existing.push_str(&previous);
            } else {
                spans.push(InlineSpan::Text(previous));
            }
        }
    }

    while let Some(ch) = rest.chars().next() {
        if ch == '`' {
            if let Some(end) = rest[1..].find('`') {
                let code = &rest[1..1 + end];
                if !code.is_empty() {
                    flush(&mut spans, &mut plain);
                    spans.push(InlineSpan::Code(code.to_owned()));
                    rest = &rest[end + 2..];
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("**").or_else(|| rest.strip_prefix("__")) {
            let marker = &rest[..2];
            if let Some(end) = after.find(marker) {
                let bold = &after[..end];
                if !bold.is_empty() && !bold.starts_with(char::is_whitespace) {
                    flush(&mut spans, &mut plain);
                    spans.push(InlineSpan::Bold(strip_inline_plain(bold)));
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        if ch == '*' && !rest.starts_with("**") {
            if let Some(end) = rest[1..].find('*') {
                let italic = &rest[1..1 + end];
                if !italic.is_empty() && !italic.starts_with(char::is_whitespace) {
                    flush(&mut spans, &mut plain);
                    spans.push(InlineSpan::Italic(strip_inline_plain(italic)));
                    rest = &rest[end + 2..];
                    continue;
                }
            }
        }
        if ch == '[' {
            if let Some(label_end) = rest[1..].find("](") {
                let label = &rest[1..1 + label_end];
                let after_label = &rest[1 + label_end + 2..];
                if let Some(url_end) = after_label.find(')') {
                    let url = &after_label[..url_end];
                    if !label.is_empty() && !url.is_empty() && !url.contains('\n') {
                        flush(&mut spans, &mut plain);
                        spans.push(InlineSpan::Link {
                            text: label.to_owned(),
                            url: url.to_owned(),
                        });
                        rest = &after_label[url_end + 1..];
                        continue;
                    }
                }
            }
        }
        plain.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    flush(&mut spans, &mut plain);
    spans
}

fn strip_inline_plain(text: &str) -> String {
    text.replace("**", "").replace("__", "").replace('`', "")
}

/// Flattens inline spans into a single string plus byte ranges for each style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineRange {
    /// Styled range in the flattened string.
    pub range: std::ops::Range<usize>,
    /// Style kind.
    pub kind: InlineKind,
}

/// Inline style kinds used by the GPUI renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineKind {
    /// Strong emphasis.
    Bold,
    /// Emphasis.
    Italic,
    /// Inline code.
    Code,
    /// Link.
    Link,
}

/// Flattened inline document ready for `StyledText`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineDocument {
    /// Plain text with markers removed.
    pub text: String,
    /// Styled byte ranges into `text`.
    pub ranges: Vec<InlineRange>,
}

/// Flattens inline spans into an [`InlineDocument`].
pub fn inline_document(text: &str) -> InlineDocument {
    let mut document = InlineDocument {
        text: String::new(),
        ranges: Vec::new(),
    };
    for span in parse_inline(text) {
        let (content, kind) = match span {
            InlineSpan::Text(value) => {
                document.text.push_str(&value);
                continue;
            }
            InlineSpan::Bold(value) => (value, InlineKind::Bold),
            InlineSpan::Italic(value) => (value, InlineKind::Italic),
            InlineSpan::Code(value) => (value, InlineKind::Code),
            InlineSpan::Link { text, .. } => (text, InlineKind::Link),
        };
        let start = document.text.len();
        document.text.push_str(&content);
        let end = document.text.len();
        if start < end {
            document.ranges.push(InlineRange {
                range: start..end,
                kind,
            });
        }
    }
    document
}

/// Removes inline markers for plain-text contexts such as window titles.
pub fn plain_text(text: &str) -> String {
    inline_document(text).text
}

#[cfg(test)]
mod tests {
    #[test]
    fn table_in_chat_preserves_inline_markup_and_surrounding_text() {
        let blocks = parse_blocks("前文\n| 项目 | 结果 |\n| :--- | ---: |\n| A\\|B | `ok` |\n后文");
        assert_eq!(blocks.len(), 3);
        let MarkdownBlock::Table { header, rows } = &blocks[1] else {
            panic!("table expected")
        };
        assert_eq!(header, &["项目", "结果"]);
        assert_eq!(rows[0], ["A|B", "`ok`"]);
        assert!(matches!(
            parse_blocks("```\nA|B\n---|---\n```").as_slice(),
            [MarkdownBlock::Code { .. }]
        ));
        assert!(!matches!(
            parse_blocks("a | b\n---|---|---").first(),
            Some(MarkdownBlock::Table { .. })
        ));
    }
    use super::*;

    #[test]
    fn parses_headings_lists_quotes_code_and_rules() {
        let blocks = parse_blocks(
            "# 标题\n\n- 列表 `code` **重点**\n\n1. 第一步\n2. 第二步\n\n> 提示\n> 第二行\n\n```bash\nsystemctl status nginx\n```\n\n---",
        );
        assert_eq!(
            blocks[0],
            MarkdownBlock::Heading {
                level: 1,
                text: "标题".to_owned()
            }
        );
        assert_eq!(blocks[1], MarkdownBlock::Blank);
        assert_eq!(
            blocks[2],
            MarkdownBlock::Bullet("列表 `code` **重点**".to_owned())
        );
        assert_eq!(blocks[3], MarkdownBlock::Blank);
        assert_eq!(
            blocks[4],
            MarkdownBlock::Ordered {
                marker: "1.".to_owned(),
                text: "第一步".to_owned()
            }
        );
        assert_eq!(
            blocks[5],
            MarkdownBlock::Ordered {
                marker: "2.".to_owned(),
                text: "第二步".to_owned()
            }
        );
        assert_eq!(blocks[6], MarkdownBlock::Blank);
        assert_eq!(blocks[7], MarkdownBlock::Quote("提示\n第二行".to_owned()));
        assert_eq!(blocks[8], MarkdownBlock::Blank);
        assert_eq!(
            blocks[9],
            MarkdownBlock::Code {
                language: "bash".to_owned(),
                code: "systemctl status nginx".to_owned()
            }
        );
        assert_eq!(blocks[10], MarkdownBlock::Blank);
        assert_eq!(blocks[11], MarkdownBlock::Rule);
    }

    #[test]
    fn groups_paragraph_lines_and_keeps_unclosed_code() {
        let blocks = parse_blocks("第一行\n第二行\n\n```\nunclosed");
        assert_eq!(
            blocks[0],
            MarkdownBlock::Paragraph("第一行\n第二行".to_owned())
        );
        assert_eq!(blocks[1], MarkdownBlock::Blank);
        assert_eq!(
            blocks[2],
            MarkdownBlock::Code {
                language: String::new(),
                code: "unclosed".to_owned()
            }
        );
    }

    #[test]
    fn parses_inline_spans_and_flattens_ranges() {
        let spans = parse_inline(
            "运行 `systemctl restart nginx` 并查看 **状态** 与 [文档](https://example.com)",
        );
        assert!(spans.contains(&InlineSpan::Code("systemctl restart nginx".to_owned())));
        assert!(spans.contains(&InlineSpan::Bold("状态".to_owned())));
        assert!(spans.contains(&InlineSpan::Link {
            text: "文档".to_owned(),
            url: "https://example.com".to_owned()
        }));

        let doc = inline_document("a **b** `c`");
        assert_eq!(doc.text, "a b c");
        assert_eq!(
            doc.ranges,
            vec![
                InlineRange {
                    range: 2..3,
                    kind: InlineKind::Bold
                },
                InlineRange {
                    range: 4..5,
                    kind: InlineKind::Code
                }
            ]
        );
    }

    #[test]
    fn leaves_unmatched_markers_as_plain_text() {
        assert_eq!(
            parse_inline("a ** b ` c [d]("),
            vec![InlineSpan::Text("a ** b ` c [d](".to_owned())]
        );
        assert_eq!(plain_text("**ok** `x`"), "ok x");
    }
}
