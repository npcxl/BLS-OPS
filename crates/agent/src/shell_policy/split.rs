//! Tokenize pipelines, model literal redirects as independent writes,
//! and safely extract command substitutions and heredocs for inspection.

#[derive(Debug, Default)]
pub(super) struct ParsedCommand {
    pub segments: Vec<Vec<String>>,
    pub substitutions: Vec<String>,
    pub has_heredoc: bool,
}

pub(super) fn split_command(input: &str) -> Result<ParsedCommand, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut parsed = ParsedCommand::default();
    let mut current = Vec::new();
    let mut token = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut pending_heredocs: Vec<String> = Vec::new();
    let mut index = 0;

    let flush_token = |token: &mut String, has_token: &mut bool, current: &mut Vec<String>| {
        if *has_token {
            current.push(token.clone());
            token.clear();
            *has_token = false;
        }
    };
    let push_segment = |current: &mut Vec<String>, segments: &mut Vec<Vec<String>>| {
        if !current.is_empty() {
            segments.push(std::mem::take(current));
        }
    };

    while index < chars.len() {
        let ch = chars[index];
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            } else if ch == '\\' && active == '"' {
                index += 1;
                if index < chars.len() {
                    token.push(chars[index]);
                } else {
                    return Err("命令以未完成的转义结束".to_owned());
                }
            } else if active == '"' && ch == '`' {
                let (inner, next) = read_backtick(&chars, index)?;
                parsed.substitutions.push(inner);
                index = next;
                has_token = true;
                continue;
            } else if active == '"' && ch == '$' && chars.get(index + 1) == Some(&'(') {
                let (inner, next) = read_command_sub(&chars, index)?;
                parsed.substitutions.push(inner);
                index = next;
                has_token = true;
                continue;
            } else {
                token.push(ch);
            }
            has_token = true;
            index += 1;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                has_token = true;
                index += 1;
            }
            '\\' => {
                index += 1;
                if index < chars.len() {
                    if chars[index] != '\n' {
                        token.push(chars[index]);
                        has_token = true;
                    }
                    index += 1;
                } else {
                    return Err("命令以未完成的转义结束".to_owned());
                }
            }
            '#' if !has_token => {
                while index < chars.len() && chars[index] != '\n' {
                    index += 1;
                }
            }
            '`' => {
                let (inner, next) = read_backtick(&chars, index)?;
                parsed.substitutions.push(inner);
                has_token = true;
                index = next;
            }
            '$' if chars.get(index + 1) == Some(&'(') && chars.get(index + 2) != Some(&'(') => {
                let (inner, next) = read_command_sub(&chars, index)?;
                parsed.substitutions.push(inner);
                has_token = true;
                index = next;
            }
            '&' if chars.get(index + 1) == Some(&'>') => {
                let append = chars.get(index + 2) == Some(&'>');
                let cursor = index + 2 + usize::from(append);
                flush_token(&mut token, &mut has_token, &mut current);
                index = parse_redirect_target(&chars, cursor, &mut parsed.segments)?;
            }
            '>' => {
                let append = chars.get(index + 1) == Some(&'>');
                let mut cursor = index + 1 + usize::from(append);
                if chars.get(cursor) == Some(&'&') {
                    cursor += 1;
                    let start = cursor;
                    while cursor < chars.len()
                        && (chars[cursor].is_ascii_digit() || chars[cursor] == '-')
                    {
                        cursor += 1;
                    }
                    if cursor == start {
                        return Err("不允许输出重定向到文件描述符".to_owned());
                    }
                    if has_token && token.chars().all(|c| c.is_ascii_digit()) {
                        token.clear();
                        has_token = false;
                    } else {
                        flush_token(&mut token, &mut has_token, &mut current);
                    }
                    index = cursor;
                    continue;
                }
                if has_token && token.chars().all(|c| c.is_ascii_digit()) {
                    token.clear();
                    has_token = false;
                } else {
                    flush_token(&mut token, &mut has_token, &mut current);
                }
                index = parse_redirect_target(&chars, cursor, &mut parsed.segments)?;
            }
            '<' if chars.get(index + 1) == Some(&'<') && chars.get(index + 2) == Some(&'<') => {
                flush_token(&mut token, &mut has_token, &mut current);
                parsed.has_heredoc = true;
                index += 3;
            }
            '<' if chars.get(index + 1) == Some(&'<') => {
                flush_token(&mut token, &mut has_token, &mut current);
                parsed.has_heredoc = true;
                let mut cursor = index + 2;
                if chars.get(cursor) == Some(&'-') {
                    cursor += 1;
                }
                while cursor < chars.len() && chars[cursor].is_whitespace() && chars[cursor] != '\n'
                {
                    cursor += 1;
                }
                let (delim, next) = read_heredoc_delim(&chars, cursor)?;
                pending_heredocs.push(delim);
                index = next;
            }
            '<' if chars.get(index + 1) == Some(&'(') => {
                return Err("不允许进程替换 <(...)".to_owned());
            }
            '<' => {
                flush_token(&mut token, &mut has_token, &mut current);
                index += 1;
            }
            ';' => {
                flush_token(&mut token, &mut has_token, &mut current);
                push_segment(&mut current, &mut parsed.segments);
                index += 1;
            }
            '\n' => {
                flush_token(&mut token, &mut has_token, &mut current);
                push_segment(&mut current, &mut parsed.segments);
                index += 1;
                if !pending_heredocs.is_empty() {
                    let delims = std::mem::take(&mut pending_heredocs);
                    for delim in delims {
                        index = skip_heredoc_body(&chars, index, &delim);
                    }
                }
            }
            '&' => {
                if chars.get(index + 1) == Some(&'&') {
                    flush_token(&mut token, &mut has_token, &mut current);
                    push_segment(&mut current, &mut parsed.segments);
                    index += 2;
                } else {
                    return Err("不允许后台执行（&）".to_owned());
                }
            }
            '|' => {
                flush_token(&mut token, &mut has_token, &mut current);
                push_segment(&mut current, &mut parsed.segments);
                index += if matches!(chars.get(index + 1), Some('|' | '&')) {
                    2
                } else {
                    1
                };
            }
            c if c.is_whitespace() => {
                flush_token(&mut token, &mut has_token, &mut current);
                index += 1;
            }
            _ => {
                token.push(ch);
                has_token = true;
                index += 1;
            }
        }
    }
    if quote.is_some() {
        return Err("命令包含未闭合的引号".to_owned());
    }
    flush_token(&mut token, &mut has_token, &mut current);
    push_segment(&mut current, &mut parsed.segments);
    Ok(parsed)
}

pub(super) fn split_segments(input: &str) -> Result<Vec<Vec<String>>, String> {
    let parsed = split_command(input)?;
    if !parsed.substitutions.is_empty() || parsed.has_heredoc {
        return Err("包含复合 shell 展开或 heredoc".to_owned());
    }
    Ok(parsed.segments)
}

fn parse_redirect_target(
    chars: &[char],
    mut cursor: usize,
    segments: &mut Vec<Vec<String>>,
) -> Result<usize, String> {
    while cursor < chars.len() && chars[cursor].is_whitespace() && chars[cursor] != '\n' {
        cursor += 1;
    }
    let quoted = matches!(chars.get(cursor), Some('\'' | '"')).then(|| {
        let q = chars[cursor];
        cursor += 1;
        q
    });
    let start = cursor;
    let mut path = String::new();
    while cursor < chars.len() {
        let c = chars[cursor];
        if let Some(q) = quoted {
            if c == q {
                cursor += 1;
                break;
            }
            path.push(c);
            cursor += 1;
        } else if c.is_ascii_alphanumeric() || "/-._~:+@".contains(c) {
            path.push(c);
            cursor += 1;
        } else {
            break;
        }
    }
    if path == "/dev/null"
        && chars
            .get(cursor)
            .is_none_or(|c| c.is_whitespace() || matches!(c, ';' | '|' | '&'))
    {
        return Ok(cursor);
    }
    if cursor == start
        || chars
            .get(cursor)
            .is_some_and(|c| !c.is_whitespace() && !";|&".contains(*c))
        || path.contains(['$', '`', '\\', '*', '?', '['])
    {
        return Err("无法确定重定向写入的目标，请核对路径。".into());
    }
    if path.split('/').any(|s| s == "..") {
        return Err("重定向路径包含上级目录。".into());
    }
    segments.push(vec!["tee".into(), path]);
    Ok(cursor)
}

fn read_command_sub(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let mut i = start + 2;
    let mut depth = 1usize;
    let mut quote: Option<char> = None;
    let mut out = String::new();
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' && i + 1 < chars.len() {
                out.push(c);
                i += 1;
                out.push(chars[i]);
                i += 1;
                continue;
            }
            out.push(c);
            i += 1;
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                out.push(c);
                i += 1;
            }
            '\\' if i + 1 < chars.len() => {
                out.push(c);
                i += 1;
                out.push(chars[i]);
                i += 1;
            }
            '(' => {
                depth += 1;
                out.push(c);
                i += 1;
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok((out, i + 1));
                }
                out.push(c);
                i += 1;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    Err("命令替换 $(...) 未闭合".to_owned())
}

fn read_backtick(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let mut i = start + 1;
    let mut out = String::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            i += 1;
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if c == '`' {
            return Ok((out, i + 1));
        }
        out.push(c);
        i += 1;
    }
    Err("反引号命令替换未闭合".to_owned())
}

fn read_heredoc_delim(chars: &[char], mut cursor: usize) -> Result<(String, usize), String> {
    let mut delim = String::new();
    let mut quote: Option<char> = None;
    while cursor < chars.len() {
        let c = chars[cursor];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                delim.push(c);
            }
            cursor += 1;
        } else if matches!(c, '\'' | '"') {
            quote = Some(c);
            cursor += 1;
        } else if c == '\\' && cursor + 1 < chars.len() {
            cursor += 1;
            delim.push(chars[cursor]);
            cursor += 1;
        } else if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '>' | '<') {
            break;
        } else {
            delim.push(c);
            cursor += 1;
        }
    }
    if delim.is_empty() {
        return Err("heredoc 缺少结束标记".to_owned());
    }
    Ok((delim, cursor))
}

fn skip_heredoc_body(chars: &[char], mut cursor: usize, delim: &str) -> usize {
    while cursor < chars.len() {
        let line_start = cursor;
        while cursor < chars.len() && chars[cursor] != '\n' {
            cursor += 1;
        }
        let line: String = chars[line_start..cursor].iter().collect();
        if cursor < chars.len() && chars[cursor] == '\n' {
            cursor += 1;
        }
        if line.trim_start_matches('\t').trim_end_matches('\r') == delim {
            break;
        }
    }
    cursor
}
