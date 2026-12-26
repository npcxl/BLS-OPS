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

/// Computes styled ranges for `code` in the given `language`.
pub fn highlight_code(
    p: &OpsPalette,
    language: &str,
    code: &str,
) -> Vec<(Range<usize>, HighlightStyle)> {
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
            ranges.push((index..end, style(p.syn_comment)));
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
            ranges.push((index..end, style(p.syn_string)));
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
                ranges.push((index..end, style(p.syn_variable)));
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
            ranges.push((index..end, style(p.syn_number)));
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
                    ranges.push((index..end, style(p.syn_variable)));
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
                let color = if keywords.contains(&word.to_ascii_lowercase().as_str()) {
                    Some(p.syn_keyword)
                } else if at_line_start
                    && matches!(
                        lang.as_str(),
                        "sh" | "bash" | "shell" | "zsh" | "nginx" | "conf" | "powershell" | "ps1"
                    )
                {
                    Some(p.syn_keyword)
                } else if is_json_key(lang.as_str(), &code[end..]) {
                    Some(p.syn_variable)
                } else {
                    None
                };
                if let Some(color) = color {
                    ranges.push((index..end, style(color)));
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
                ranges.push((index..end, style(p.syn_variable)));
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

fn keywords_for(lang: &str) -> Vec<&'static str> {
    let common_rust = [
        "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "impl", "trait", "match", "if",
        "else", "for", "while", "loop", "return", "async", "await", "move", "where", "const",
        "static", "type", "self", "super", "crate", "in", "as", "break", "continue", "true",
        "false", "fn",
    ];
    let shell = [
        "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "case", "esac",
        "function", "export", "local", "return", "source", "sudo", "echo", "cd", "set", "unset",
    ];
    let sql = [
        "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create",
        "table", "alter", "drop", "index", "join", "left", "right", "inner", "on", "group", "by",
        "order", "limit", "and", "or", "not", "null", "as",
    ];
    let json = ["true", "false", "null"];
    match lang {
        "rust" | "rs" => common_rust.to_vec(),
        "sh" | "bash" | "shell" | "zsh" | "powershell" | "ps1" => shell.to_vec(),
        "sql" => sql.to_vec(),
        "json" | "jsonc" => json.to_vec(),
        "python" | "py" => vec![
            "def", "class", "import", "from", "return", "if", "elif", "else", "for", "while", "in",
            "with", "as", "try", "except", "finally", "lambda", "True", "False", "None", "and",
            "or", "not", "pass", "raise",
        ],
        "js" | "javascript" | "ts" | "typescript" | "tsx" | "jsx" => vec![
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
        ],
        "go" => vec![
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
        ],
        "yaml" | "yml" | "toml" | "ini" => vec!["true", "false", "null", "yes", "no"],
        _ => Vec::new(),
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
