//! Best-effort secret redaction for log lines and user-facing error text.
//!
//! The redactor is intentionally conservative: known credential shapes
//! (private keys, URL userinfo, bearer tokens, `key=value` pairs and common
//! provider token prefixes) are replaced with `[REDACTED]`. Redaction is
//! idempotent so already-redacted text passes through unchanged.

use std::sync::LazyLock;

use regex::Regex;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("redaction pattern must compile")
}

static PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
});

static URL_CREDENTIALS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"([A-Za-z][A-Za-z0-9+.\-]*://)([^/\s:@]+)(?::[^/\s@]*)?@"));

static JSON_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r#"(?i)("(?:password|passwd|pwd|passphrase|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|authorization|cookie)"\s*:\s*)"(?:[^"\\]|\\.)*""#,
    )
});

static KEY_VALUE_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r#"(?i)\b(password|passwd|pwd|passphrase|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|authorization|cookie)\b(\s*[:=]\s*)(?:"[^"]*"|'[^']*'|[^\s,;]+)"#,
    )
});

static AUTH_SCHEME: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(?:bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}"));

static TOKEN_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,})\b",
    )
});

/// Returns a copy of `input` with recognized secrets replaced by `[REDACTED]`.
pub fn redact_str(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }

    let mut output = PRIVATE_KEY
        .replace_all(input, "[REDACTED PRIVATE KEY]")
        .into_owned();
    output = URL_CREDENTIALS
        .replace_all(&output, "${1}[REDACTED]@")
        .into_owned();
    output = AUTH_SCHEME.replace_all(&output, "[REDACTED]").into_owned();
    output = JSON_SECRET
        .replace_all(&output, "${1}\"[REDACTED]\"")
        .into_owned();
    output = KEY_VALUE_SECRET
        .replace_all(&output, "${1}${2}[REDACTED]")
        .into_owned();
    output = TOKEN_PREFIX.replace_all(&output, "[REDACTED]").into_owned();
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_key_value_credentials() {
        assert_eq!(
            redact_str("login failed password=hunter2 token: abc123"),
            "login failed password=[REDACTED] token: [REDACTED]"
        );
        assert_eq!(
            redact_str("export API_KEY='top-secret-value'"),
            "export API_KEY=[REDACTED]"
        );
    }

    #[test]
    fn redacts_json_credentials() {
        assert_eq!(
            redact_str(r#"{"api_key": "sk-1234567890abcdef", "name": "prod"}"#),
            r#"{"api_key": "[REDACTED]", "name": "prod"}"#
        );
    }

    #[test]
    fn redacts_url_userinfo_and_auth_headers() {
        assert_eq!(
            redact_str("postgres://admin:secret@db.example.com:5432/app"),
            "postgres://[REDACTED]@db.example.com:5432/app"
        );
        assert_eq!(
            redact_str("Authorization: Bearer abcdefghijklmnop"),
            "Authorization: [REDACTED]"
        );
    }

    #[test]
    fn redacts_private_keys_and_provider_tokens() {
        let key =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\nBBBB\n-----END OPENSSH PRIVATE KEY-----";
        let message = format!("key loaded:\n{key}\ndone");
        let cleaned = redact_str(&message);
        assert_eq!(cleaned, "key loaded:\n[REDACTED PRIVATE KEY]\ndone");

        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        assert_eq!(redact_str(token), "[REDACTED]");
        assert_eq!(redact_str("key sk-proj-abcdefghijklmnop"), "key [REDACTED]");
    }

    #[test]
    fn leaves_ordinary_text_untouched_and_is_idempotent() {
        let ordinary = "已连接服务器 10.0.0.8，用户 root，输出 200 OK";
        assert_eq!(redact_str(ordinary), ordinary);
        let once = redact_str("password=hunter2 Bearer abcdefghijklmnop");
        assert_eq!(redact_str(&once), once);
    }
}
