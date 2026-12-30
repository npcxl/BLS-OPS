//! Lightweight, dependency-free syntax highlighting for fenced code blocks.
//!
//! It is intentionally token-based and forgiving: unknown languages simply
//! fall back to strings/numbers/comments so command output never breaks.

use std::ops::Range;

use gpui::HighlightStyle;

use crate::theme::OpsPalette;

fn style(color: gpui::Rgba) -> HighlightStyle {
    HighlightStyle {
        color: Some(color.into()),
        ..Default::default()
    }
}

/// Palette-independent syntax token category so fenced code blocks can be
/// tokenized once and restyled cheaply across theme changes and scroll frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxToken {
    Comment,
    String,
    Variable,
    Number,
    Keyword,
}

impl SyntaxToken {
    /// Resolves this token category against the active palette.
    pub fn style(self, p: &OpsPalette) -> HighlightStyle {
        match self {
            Self::Comment => style(p.syn_comment),
            Self::String => style(p.syn_string),
            Self::Variable => style(p.syn_variable),
            Self::Number => style(p.syn_number),
            Self::Keyword => style(p.syn_keyword),
        }
    }
}

/// Converts precomputed syntax tokens into GPUI highlight ranges for `p`.
pub fn styles_for_tokens(
    p: &OpsPalette,
    tokens: &[(Range<usize>, SyntaxToken)],
) -> Vec<(Range<usize>, HighlightStyle)> {
    tokens
        .iter()
        .map(|(range, token)| (range.clone(), token.style(p)))
        .collect()
}

/// Extracts and rebases precomputed syntax tokens intersecting `slice`.
pub fn slice_tokens(
    tokens: &[(Range<usize>, SyntaxToken)],
    slice: Range<usize>,
) -> Vec<(Range<usize>, SyntaxToken)> {
    if slice.start >= slice.end || tokens.is_empty() {
        return Vec::new();
    }
    let start_ix = tokens.partition_point(|(r, _)| r.end <= slice.start);
    let mut out = Vec::new();
    for (range, token) in &tokens[start_ix..] {
        if range.start >= slice.end {
            break;
        }
        let s = range.start.max(slice.start) - slice.start;
        let e = range.end.min(slice.end) - slice.start;
        if s < e {
            out.push((s..e, *token));
        }
    }
    out
}

/// Computes styled ranges for `code` in the given `language`.
pub fn highlight_code(
    p: &OpsPalette,
    language: &str,
    code: &str,
) -> Vec<(Range<usize>, HighlightStyle)> {
    styles_for_tokens(p, &tokenize_code(language, code))
}

/// Tokenizes `code` into palette-independent sorted, non-overlapping byte ranges.
pub fn tokenize_code(language: &str, code: &str) -> Vec<(Range<usize>, SyntaxToken)> {
    let lang = language.trim().to_ascii_lowercase();
    let hash_comments = matches!(
        lang.as_str(),
        "" | "sh"
            | "bash"
            | "shell"
            | "zsh"
            | "yaml"
            | "yml"
            | "toml"
            | "nginx"
            | "conf"
            | "dockerfile"
            | "docker"
            | "ini"
            | "python"
            | "py"
            | "rb"
            | "ruby"
            | "ps1"
            | "powershell"
    );
    let slash_comments = matches!(
        lang.as_str(),
        "rust"
            | "rs"
            | "js"
            | "javascript"
            | "ts"
            | "typescript"
            | "tsx"
            | "jsx"
            | "go"
            | "c"
            | "cpp"
            | "c++"
            | "java"
            | "kotlin"
            | "swift"
            | "csharp"
            | "cs"
    );
    let dash_comments = matches!(lang.as_str(), "sql" | "lua");
    let keywords = keywords_for(&lang);

    let mut ranges = Vec::new();
    let bytes = code.as_bytes();
    let mut index = 0usize;
    let mut at_line_start = true;

    while index < bytes.len() {
        let rest = &code[index..];
        let ch = rest.chars().next().expect("non-empty slice");

        if ch == '\n' {
            at_line_start = true;
            index += 1;
            continue;
        }
        if ch.is_whitespace() {
            if ch != ' ' && ch != '\t' {
                at_line_start = true;
            }
            index += ch.len_utf8();
            continue;
        }

        if (hash_comments && ch == '#')
            || (slash_comments && rest.starts_with("//"))
            || (dash_comments && rest.starts_with("--"))
        {
            let end = rest
                .find('\n')
                .map(|offset| index + offset)
                .unwrap_or(code.len());
            ranges.push((index..end, SyntaxToken::Comment));
            index = end;
            continue;
        }

        if ch == '"' || ch == '\'' {
            let quote = ch;
            let mut end = index + quote.len_utf8();
            let mut escaped = false;
            while end < code.len() {
                let next = code[end..].chars().next().expect("char");
                end += next.len_utf8();
                if escaped {
                    escaped = false;
                    continue;
                }
                if next == '\\' && quote == '"' {
                    escaped = true;
                    continue;
                }
                if next == quote {
                    break;
                }
                if next == '\n' {
                    break;
                }
            }
            ranges.push((index..end, SyntaxToken::String));
            index = end;
            at_line_start = false;
            continue;
        }

        if ch == '$' && rest.len() > 1 {
            let mut end = index + 1;
            let mut braced = false;
            if code[end..].starts_with('{') {
                braced = true;
                end += 1;
            }
            while end < code.len() {
                let next = code[end..].chars().next().expect("char");
                let allowed = next.is_ascii_alphanumeric() || next == '_';
                if braced {
                    if next == '}' {
                        end += 1;
                        break;
                    }
                    if !allowed && next != ':' && next != '-' {
                        break;
                    }
                } else if !allowed {
                    break;
                }
                end += next.len_utf8();
            }
            if end > index + 1 {
                ranges.push((index..end, SyntaxToken::Variable));
                index = end;
                at_line_start = false;
                continue;
            }
        }

        if ch.is_ascii_digit() {
            let mut end = index + ch.len_utf8();
            while end < code.len() {
                let next = code[end..].chars().next().expect("char");
                if next.is_ascii_alphanumeric() || next == '.' || next == '_' {
                    end += next.len_utf8();
                } else {
                    break;
                }
            }
            ranges.push((index..end, SyntaxToken::Number));
            index = end;
            at_line_start = false;
            continue;
        }

        if ch.is_ascii_alphabetic() || ch == '_' || ch == '-' || ch == '/' {
            if (ch == '-' && rest.starts_with("--")) || ch == '/' {
                let mut end = index;
                while end < code.len() {
                    let next = code[end..].chars().next().expect("char");
                    if next.is_alphanumeric() || matches!(next, '-' | '_' | '/' | '.') {
                        end += next.len_utf8();
                    } else {
                        break;
                    }
                }
                if end > index {
                    ranges.push((index..end, SyntaxToken::Variable));
                    index = end;
                    at_line_start = false;
                    continue;
                }
            } else if ch != '-' {
                let mut end = index;
                while end < code.len() {
                    let next = code[end..].chars().next().expect("char");
                    if next.is_alphanumeric() || next == '_' || next == '-' {
                        end += next.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &code[index..end];
                let token = if keywords.contains(&word.to_ascii_lowercase().as_str()) {
                    Some(SyntaxToken::Keyword)
                } else if at_line_start
                    && matches!(
                        lang.as_str(),
                        "sh" | "bash" | "shell" | "zsh" | "nginx" | "conf" | "powershell" | "ps1"
                    )
                {
                    Some(SyntaxToken::Keyword)
                } else if is_json_key(lang.as_str(), &code[end..]) {
                    Some(SyntaxToken::Variable)
                } else {
                    None
                };
                if let Some(token) = token {
                    ranges.push((index..end, token));
                }
                index = end;
                at_line_start = false;
                continue;
            }
        }

        if ch == '-' && rest.len() > 1 {
            let mut end = index + 1;
            while end < code.len() {
                let next = code[end..].chars().next().expect("char");
                if next.is_ascii_alphanumeric() || next == '-' || next == '_' {
                    end += next.len_utf8();
                } else {
                    break;
                }
            }
            if end > index + 1 {
                ranges.push((index..end, SyntaxToken::Variable));
                index = end;
                at_line_start = false;
                continue;
            }
        }

        index += ch.len_utf8();
        at_line_start = false;
    }
    ranges
}

fn is_json_key(lang: &str, rest: &str) -> bool {
    if lang != "json" && lang != "jsonc" {
        return false;
    }
    let trimmed = rest.trim_start();
    trimmed.starts_with(':') || trimmed.starts_with("\":")
}

fn keywords_for(lang: &str) -> &'static [&'static str] {
    const RUST: &[&str] = &[
        "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "match", "if",
        "else", "for", "while", "loop", "return", "async", "await", "move", "where", "const",
        "static", "type", "self", "super", "crate", "in", "as", "break", "continue", "true",
        "false",
    ];
    const SHELL: &[&str] = &[
        "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "case", "esac",
        "function", "export", "local", "return", "source", "sudo", "echo", "cd", "set", "unset",
    ];
    const SQL: &[&str] = &[
        "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create",
        "table", "alter", "drop", "index", "join", "left", "right", "inner", "on", "group", "by",
        "order", "limit", "and", "or", "not", "null", "as",
    ];
    const JSON: &[&str] = &["true", "false", "null"];
    const PYTHON: &[&str] = &[
        "def", "class", "import", "from", "return", "if", "elif", "else", "for", "while", "in",
        "with", "as", "try", "except", "finally", "lambda", "true", "false", "none", "and", "or",
        "not", "pass", "raise",
    ];
    const JS: &[&str] = &[
        "function",
        "const",
        "let",
        "var",
        "return",
        "if",
        "else",
        "for",
        "while",
        "import",
        "from",
        "export",
        "default",
        "class",
        "new",
        "async",
        "await",
        "try",
        "catch",
        "true",
        "false",
        "null",
        "undefined",
        "interface",
        "type",
    ];
    const GO: &[&str] = &[
        "func",
        "package",
        "import",
        "var",
        "const",
        "type",
        "struct",
        "interface",
        "return",
        "if",
        "else",
        "for",
        "range",
        "go",
        "defer",
        "chan",
        "select",
        "switch",
        "case",
        "true",
        "false",
        "nil",
    ];
    const CONFIG: &[&str] = &["true", "false", "null", "yes", "no"];
    match lang {
        "rust" | "rs" => RUST,
        "sh" | "bash" | "shell" | "zsh" | "powershell" | "ps1" => SHELL,
        "sql" => SQL,
        "json" | "jsonc" => JSON,
        "python" | "py" => PYTHON,
        "js" | "javascript" | "ts" | "typescript" | "tsx" | "jsx" => JS,
        "go" => GO,
        "yaml" | "yml" | "toml" | "ini" => CONFIG,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_commands_strings_and_comments() {
        let p = OpsPalette::dark();
        let code = "# comment\nsystemctl restart \"nginx\" --now\n";
        let ranges = highlight_code(&p, "bash", code);
        assert!(ranges
            .iter()
            .any(|(range, _)| &code[range.clone()] == "# comment"));
        assert!(ranges
            .iter()
            .any(|(range, _)| &code[range.clone()] == "systemctl"));
        assert!(ranges
            .iter()
            .any(|(range, _)| &code[range.clone()] == "\"nginx\""));
        assert!(ranges
            .iter()
            .any(|(range, _)| &code[range.clone()] == "--now"));
    }

    #[test]
    fn ranges_are_sorted_non_overlapping_and_on_char_boundaries() {
        let p = OpsPalette::light();
        let code = "fn main() {\n    let msg = \"你好\"; // ok\n    println!(\"$\");\n}\n";
        let ranges = highlight_code(&p, "rust", code);
        let mut last_end = 0;
        for (range, _) in &ranges {
            assert!(range.start < range.end);
            assert!(range.start >= last_end, "ranges overlap or are unsorted");
            assert!(code.is_char_boundary(range.start));
            assert!(code.is_char_boundary(range.end));
            last_end = range.end;
        }
        assert!(ranges.iter().any(|(range, _)| &code[range.clone()] == "fn"));
        assert!(ranges
            .iter()
            .any(|(range, _)| &code[range.clone()] == "\"你好\""));
        assert!(ranges
            .iter()
            .any(|(range, _)| &code[range.clone()] == "// ok"));
    }
}
