//! Recognize explicit credential input before it enters chat, history or a queue.
//! Never infer credentials from arbitrary unlabelled prose.
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

fn re(s: &str) -> Regex {
    Regex::new(s).expect("OPSKey pattern")
}
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"-----BEGIN ([A-Z0-9 ]*PRIVATE KEY)-----[\s\S]*?-----END ([A-Z0-9 ]*PRIVATE KEY)-----")
});
static URL: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)[a-z][a-z0-9+.-]*://[^/\s:@]*:([^/\s@]+)@"));
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[A-Za-z0-9_-]{35}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+)",
    )
});
static COOKIE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?im)^[ \t]*(?:cookie|set-cookie)[ \t]*:[ \t]*([^\r\n]+)"));
static LABELED: LazyLock<Regex> = LazyLock::new(|| {
    re(r#"(?ix)
    (?:
      (?:\b(?:[a-z0-9]+_)*(?:pgpassword|password|passwd|passphrase|pwd|token|secret|api[\x20_-]?key|access[\x20_-]?key(?:[\x20_-]?id)?|private[\x20_-]?key|secret[\x20_-]?key|access[\x20_-]?token|refresh[\x20_-]?token|client[\x20_-]?secret|authorization|cookie)\b
        |密码|密钥|秘钥|口令|令牌|授权码|访问密钥|私钥|api[\x20_-]?key|token)
      ["']?[\x20\t]*(?:[:=：]|是|为|is\b)[\x20\t]*(?:\r?\n[\x20\t]*)?(?:(?:bearer|basic)[\x20\t]+)?
      |(?:\b(?:bearer|basic)|--(?:password|token|api-key)|密码|密钥|秘钥|令牌|口令|api[\x20_-]?key)[\x20\t]+
    )
    ("(?:[^"\\\r\n]|\\.)*"|'[^'\r\n]*'|`[^`\r\n]*`|[^\s,;，；。"'`]+)"#)
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    Password,
    Token,
    PrivateKey,
    Secret,
}

/// Intentionally neither Debug nor Serialize.
pub struct Found {
    pub kind: Kind,
    pub value: String,
}
pub struct Capture {
    pub cleaned: String,
    pub secrets: Vec<Found>,
}
#[derive(Debug)]
pub struct Ambiguous;

fn placeholder(s: &str) -> bool {
    s == "⟦OPSKey⟧"
        || s.strip_prefix("opskey://")
            .is_some_and(|v| uuid::Uuid::parse_str(v).is_ok())
        || s == "[REDACTED]"
        || s.starts_with("${") && s.ends_with('}')
        || s.starts_with("{{") && s.ends_with("}}")
        || s.starts_with('<') && s.ends_with('>')
        || s.chars().all(|c| matches!(c, '*' | '•' | '…'))
}

fn matches(input: &str) -> Result<Vec<(Range<usize>, Kind)>, Ambiguous> {
    let mut spans = Vec::new();
    static OPEN_QUOTE: LazyLock<Regex> = LazyLock::new(|| {
        re(
            r#"(?i)(?:pgpassword|password|passwd|pwd|passphrase|secret|token|api[ _-]?key|authorization|cookie|密码|口令|密钥|令牌|授权码)["']?\s*(?:[:=：]|是|为)\s*(?:"[^"\r\n]*|'[^'\r\n]*)(?:\r?\n|$)"#,
        )
    });
    if OPEN_QUOTE.is_match(input) {
        return Err(Ambiguous);
    }
    if input.contains("PRIVATE KEY-----") {
        for cap in PRIVATE.captures_iter(input) {
            if cap[1] != cap[2] {
                return Err(Ambiguous);
            }
            spans.push((cap.get(0).unwrap().range(), Kind::PrivateKey));
        }
        if input.matches("PRIVATE KEY-----").count() != spans.len() * 2 {
            return Err(Ambiguous);
        }
    }
    for cap in URL.captures_iter(input) {
        spans.push((cap.get(1).unwrap().range(), Kind::Password));
    }
    for cap in COOKIE.captures_iter(input) {
        spans.push((cap.get(1).unwrap().range(), Kind::Token));
    }
    for cap in LABELED.captures_iter(input) {
        let m = cap.get(1).unwrap();
        if input[m.start()..].starts_with("-----BEGIN ") {
            continue;
        }
        if m.as_str().starts_with("什么") && input[..m.start()].ends_with('是') {
            continue;
        }
        let label = input[cap.get(0).unwrap().start()..m.start()].to_ascii_lowercase();
        let kind = if ["password", "passwd", "pwd", "passphrase", "密码", "口令"]
            .iter()
            .any(|s| label.contains(s))
        {
            Kind::Password
        } else {
            Kind::Token
        };
        spans.push((m.range(), kind));
    }
    static UNQUOTED: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)\b(?:password|passwd|passphrase|token|access[_-]?key)\s+([a-z0-9_./+@!$=-]{6,})")
    });
    for cap in UNQUOTED.captures_iter(input) {
        let m = cap.get(1).unwrap();
        if m.as_str().bytes().any(|b| !b.is_ascii_alphabetic()) {
            let kind = if cap[0].to_ascii_lowercase().starts_with("pass") {
                Kind::Password
            } else {
                Kind::Token
            };
            spans.push((m.range(), kind));
        }
    }
    for m in TOKEN.find_iter(input) {
        if input[..m.start()]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        spans.push((m.range(), Kind::Token))
    }
    spans.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    let mut result: Vec<(Range<usize>, Kind)> = vec![];
    for (span, kind) in spans {
        if let Some((last, _)) = result.last() {
            if span.start < last.end {
                if span.end > last.end {
                    return Err(Ambiguous);
                }
                continue;
            }
        }
        if !placeholder(&input[span.clone()]) {
            result.push((span, kind))
        }
    }
    Ok(result)
}

pub fn capture(input: &str) -> Result<Option<Capture>, Ambiguous> {
    let spans = matches(input)?;
    if spans.is_empty() {
        return Ok(None);
    }
    if spans.len() > 32 {
        return Err(Ambiguous);
    }
    let mut secrets: Vec<Found> = vec![];
    let mut cleaned = String::new();
    let mut end = 0;
    for (r, kind) in spans {
        let raw = &input[r.clone()];
        let value = if raw.starts_with('"') {
            serde_json::from_str::<String>(raw).map_err(|_| Ambiguous)?
        } else if raw.starts_with(['\'', '`']) {
            raw[1..raw.len() - 1].to_owned()
        } else {
            raw.to_owned()
        };
        if value.is_empty() || placeholder(&value) {
            continue;
        }
        if value.contains('\0') || value.len() > 65536 {
            return Err(Ambiguous);
        }
        cleaned.push_str(&input[end..r.start]);
        if raw.starts_with('"') {
            cleaned.push_str(r#""⟦OPSKey⟧""#);
        } else {
            cleaned.push_str("⟦OPSKey⟧");
        }
        if !secrets.iter().any(|s| s.value == value) {
            secrets.push(Found { kind, value })
        }
        end = r.end;
    }
    if secrets.is_empty() {
        return Ok(None);
    }
    cleaned.push_str(&input[end..]);
    // The user may repeat a value without its label later in the same message.
    for s in &secrets {
        if s.value.len() >= 4 && !"⟦OPSKey⟧".contains(&s.value) {
            cleaned = cleaned.replace(&s.value, "⟦OPSKey⟧")
        }
    }
    Ok(Some(Capture { cleaned, secrets }))
}

/// Last check for older messages, retrieved content and tool results.
/// Never promote historical or machine-generated text into credentials.
pub fn mask(input: &str) -> String {
    match matches(input) {
        Ok(spans) => {
            let mut s = String::new();
            let mut i = 0;
            for (r, _) in spans {
                s.push_str(&input[i..r.start]);
                if input[r.clone()].starts_with('"') {
                    s.push_str("\"[REDACTED]\"")
                } else {
                    s.push_str("[REDACTED]")
                };
                i = r.end
            }
            s.push_str(&input[i..]);
            s
        }
        Err(_) => "[REDACTED]".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_credentials_without_persisting_values_in_text() {
        let raw = "部署，密码是local-test-42，API Key: sk-test-only-12345678\nAuthorization: Bearer other.example.secret\nPGPASSWORD='a b c'\n测试 local-test-42";
        let p = capture(raw).unwrap().unwrap();
        assert_eq!(p.secrets.len(), 4);
        for v in p.secrets {
            assert!(!p.cleaned.contains(&v.value))
        }
        assert!(capture(&p.cleaned).unwrap().is_none());
        assert!(p.cleaned.contains("部署"));
    }
    #[test]
    fn structured_and_multiline() {
        for (s, v) in [
            (r#"{"password":"a,b c"}"#, "a,b c"),
            ("postgres://bob:xyz@host:32/app", "xyz"),
            (
                "密钥：-----BEGIN OPENSSH PRIVATE KEY-----\n123\n-----END OPENSSH PRIVATE KEY-----",
                "-----BEGIN OPENSSH PRIVATE KEY-----\n123\n-----END OPENSSH PRIVATE KEY-----",
            ),
            (
                "ghp_abcdefghijklmnopqrstuvwxyz",
                "ghp_abcdefghijklmnopqrstuvwxyz",
            ),
            ("Cookie: abc=test; other=data", "abc=test; other=data"),
            ("password sample1!", "sample1!"),
            ("token是abc123", "abc123"),
            ("密码：\nPass-42", "Pass-42"),
        ] {
            let p = capture(s).unwrap().unwrap();
            assert_eq!(p.secrets[0].value, v);
            assert!(capture(&p.cleaned).unwrap().is_none(), "{s}");
            assert!(!mask(s).contains(v));
        }
        assert!(capture("密码=\"some text").is_err());
        assert!(capture("-----BEGIN OPENSSH PRIVATE KEY-----\nABC").is_err());
    }
    #[test]
    fn ordinary_text_not_a_credential() {
        for t in [
            "修改服务器密码",
            "密码是什么？",
            "打开模型密钥",
            "查看 token 用量",
            "task-abcdefghijklmnopqrstuvwxyz",
            "token=[REDACTED]",
            "password=******",
            "git@github.com:org/project.git",
        ] {
            assert!(capture(t).unwrap().is_none(), "{t}");
        }
    }
}
