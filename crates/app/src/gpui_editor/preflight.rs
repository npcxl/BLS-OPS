//! Cheap local validation, never a remote execution of unreviewed content.
//! Nginx includes can be fragments: do not attempt to run a standalone
//! "nginx -t" on them, resolve includes, load modules or evaluate scripts.
pub(super) fn nginx(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    name == "nginx.conf"
        || (path.contains("/nginx/")
            && (name.ends_with(".conf")
                || path.contains("/sites-available/")
                || path.contains("/sites-enabled/")))
}

pub(super) fn check(path: &str, text: &str) -> Result<Option<&'static str>, String> {
    let text = text.trim_start_matches('\u{feff}');
    if path.to_ascii_lowercase().ends_with(".json") {
        serde_json::from_str::<serde_json::Value>(text).map_err(|e| {
            format!(
                "预检未通过 · JSON 第 {} 行第 {} 列语法错误。",
                e.line(),
                e.column()
            )
        })?;
        return Ok(Some("JSON 语法预检通过"));
    }
    if nginx(path) {
        structure(text)?;
        return Ok(Some(
            "Nginx 本地结构预检通过 · 未验证模块和引用文件，部署时仍需 nginx -t",
        ));
    }
    Ok(None)
}
fn structure(text: &str) -> Result<(), String> {
    let mut stack = Vec::new();
    let mut quote = None;
    let mut escape = false;
    let mut directive = None;
    let mut variable = false;
    let mut dollar = false;
    let error = |n: usize, reason: &str| format!("预检未通过 · Nginx 第 {n} 行{reason}。");
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        for ch in line.chars() {
            if escape {
                escape = false;
                dollar = false;
                continue;
            }
            if ch == '\\' {
                escape = true;
                directive.get_or_insert(n);
                continue;
            }
            if let Some(q) = quote {
                if ch == q {
                    quote = None;
                }
                continue;
            }
            if variable {
                if ch == '}' {
                    variable = false;
                }
                continue;
            }
            if dollar && ch == '{' {
                variable = true;
                dollar = false;
                continue;
            }
            dollar = ch == '$';
            match ch {
                '#' => break,
                '"' | '\'' => {
                    quote = Some(ch);
                    directive.get_or_insert(n);
                }
                '{' => {
                    if directive.take().is_none() {
                        return Err(error(n, "缺少块名称"));
                    }
                    stack.push(n);
                }
                '}' => {
                    if let Some(line) = directive {
                        return Err(error(line, "指令末尾缺少分号"));
                    }
                    if stack.pop().is_none() {
                        return Err(error(n, "多出右花括号"));
                    }
                }
                ';' => {
                    directive = None;
                }
                _ if !ch.is_whitespace() => {
                    directive.get_or_insert(n);
                }
                _ => {}
            }
        }
        dollar = false;
        escape = false;
    }
    if quote.is_some() || variable {
        return Err(error(directive.unwrap_or(1), "引号或变量未闭合"));
    }
    if let Some(n) = directive {
        return Err(error(n, "指令末尾缺少分号"));
    }
    if let Some(n) = stack.last() {
        return Err(error(*n, "缺少右花括号"));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_comments_quoted_braces_and_fragments() {
        let path = "/etc/nginx/sites-enabled/example";
        assert!(check(
            path,
            "server {# }\nlisten 80;\nset $v \"#{;\";\nreturn 200 ${host}; }"
        )
        .unwrap()
        .is_some());
        assert!(check(path, "server {\nlisten 80\n}")
            .unwrap_err()
            .contains("第 2 行"));
        assert!(check(path, "server {").is_err());
        assert!(check(path, "server {return 200 'test;}").is_err());
        assert!(check(path, "}").is_err());
        assert!(check("/etc/other.conf", "x=1").unwrap().is_none());
    }
    #[test]
    fn strict_json_is_local_and_reports_only_location() {
        let err = check("config.json", "{\"a\":private}").unwrap_err();
        assert!(!err.contains("private"));
        assert!(check("config.json", "\u{feff}{\"a\":1}").unwrap().is_some());
    }
}
