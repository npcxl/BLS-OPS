//! Tokenize pipelines and model literal redirects as independent writes.
pub(super) fn split_segments(input: &str) -> Result<Vec<Vec<String>>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut token = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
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
                return Err("不允许命令替换（反引号）".to_owned());
            } else if active == '"' && ch == '$' && chars.get(index + 1) == Some(&'(') {
                return Err("不允许命令替换 $(...)".to_owned());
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
                    token.push(chars[index]);
                    has_token = true;
                    index += 1;
                } else {
                    return Err("命令以未完成的转义结束".to_owned());
                }
            }
            '`' => return Err("不允许命令替换（反引号）".to_owned()),
            '$' if chars.get(index + 1) == Some(&'(') => {
                return Err("不允许命令替换 $(...)".to_owned());
            }
            '>' => {
                let append = chars.get(index + 1) == Some(&'>');
                // Keep descriptor duplication (`2>&1`) and discarding to
                // `/dev/null` read-only; any real file write is rejected.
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
                while cursor < chars.len() && chars[cursor].is_whitespace() && chars[cursor] != '\n'
                {
                    cursor += 1;
                }
                let target: String = chars[cursor..].iter().take(9).collect();
                let after = chars.get(cursor + 9).copied();
                if target == "/dev/null"
                    && after.is_none_or(|ch| ch.is_whitespace() || matches!(ch, ';' | '|' | '&'))
                {
                    if has_token && token.chars().all(|c| c.is_ascii_digit()) {
                        token.clear();
                        has_token = false;
                    } else {
                        flush_token(&mut token, &mut has_token, &mut current);
                    }
                    index = cursor + 9;
                    continue;
                }
                // Classify a literal file target separately. Never lose the remainder
                // of a compound command just because the first step writes a log.
                let start = cursor;
                while cursor < chars.len()
                    && (chars[cursor].is_ascii_alphanumeric() || "/-._".contains(chars[cursor]))
                {
                    cursor += 1
                }
                if cursor == start
                    || chars
                        .get(cursor)
                        .is_some_and(|c| !c.is_whitespace() && !";|&".contains(*c))
                {
                    return Err("无法确定重定向写入的目标，请核对路径。".into());
                }
                let path: String = chars[start..cursor].iter().collect();
                if path.split('/').any(|s| s == "..") {
                    return Err("重定向路径包含上级目录。".into());
                }
                segments.push(vec!["tee".into(), path]);
                if has_token && token.chars().all(|c| c.is_ascii_digit()) {
                    token.clear();
                    has_token = false
                } else {
                    flush_token(&mut token, &mut has_token, &mut current)
                }
                index = cursor;
                continue;
            }
            '<' if chars.get(index + 1) == Some(&'<') => {
                return Err("不允许 heredoc 或 here-string 重定向".to_owned());
            }
            '<' if chars.get(index + 1) == Some(&'(') => {
                return Err("不允许进程替换 <(...)".to_owned());
            }
            '<' => {
                // Input redirection only reads; tokenise the target as a normal
                // argument for classification purposes.
                flush_token(&mut token, &mut has_token, &mut current);
                index += 1;
            }
            ';' | '\n' => {
                flush_token(&mut token, &mut has_token, &mut current);
                push_segment(&mut current, &mut segments);
                index += 1;
            }
            '&' => {
                if chars.get(index + 1) == Some(&'&') {
                    flush_token(&mut token, &mut has_token, &mut current);
                    push_segment(&mut current, &mut segments);
                    index += 2;
                } else {
                    return Err("不允许后台执行（&）".to_owned());
                }
            }
            '|' => {
                flush_token(&mut token, &mut has_token, &mut current);
                push_segment(&mut current, &mut segments);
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
    push_segment(&mut current, &mut segments);
    Ok(segments)
}
