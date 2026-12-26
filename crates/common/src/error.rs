//! User-facing application error with redaction-safe display helpers.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::redact::redact_str;

/// Coarse error category understood by the UI and future IPC layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Invalid or missing configuration.
    Configuration,
    /// Operation was denied or requires confirmation.
    Permission,
    /// Connection, DNS or transport failure.
    Network,
    /// Requested resource does not exist.
    NotFound,
    /// Concurrent modification or conflicting state.
    Conflict,
    /// Background task failure.
    Task,
    /// Unexpected internal failure.
    Internal,
}

/// Serializable error payload that never requires the UI to parse strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppError {
    /// Coarse category used for presentation and retry hints.
    pub kind: ErrorKind,
    /// Short, already safe-to-display message.
    pub message: String,
    /// Optional supplementary context; may contain sensitive data before redaction.
    pub detail: Option<String>,
    /// Whether retrying the same operation could succeed.
    pub retryable: bool,
}

impl AppError {
    /// Creates an error with a short message.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: None,
            retryable: false,
        }
    }

    /// Attaches supplementary detail.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Marks the error as safe to retry.
    pub fn retryable(mut self) -> Self {
        self.retryable = true;
        self
    }

    /// Returns a copy whose message and detail have secrets removed.
    pub fn redacted(&self) -> Self {
        Self {
            kind: self.kind,
            message: redact_str(&self.message),
            detail: self.detail.as_deref().map(redact_str),
            retryable: self.retryable,
        }
    }

    /// Formats a single line suitable for a UI error tip.
    pub fn user_message(&self) -> String {
        self.redacted().to_string()
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) if !detail.is_empty() => write!(f, "{}: {detail}", self.message),
            _ => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for AppError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_copy_removes_secrets_from_message_and_detail() {
        let error = AppError::new(ErrorKind::Network, "连接失败 password=hunter2")
            .with_detail("Authorization: Bearer abcdefghijklmnop")
            .retryable();

        let clean = error.redacted();
        assert_eq!(clean.kind, ErrorKind::Network);
        assert!(clean.retryable);
        assert_eq!(clean.message, "连接失败 password=[REDACTED]");
        assert_eq!(clean.detail.as_deref(), Some("Authorization: [REDACTED]"));
        assert!(!clean.user_message().contains("hunter2"));
        assert!(!clean.user_message().contains("abcdefghijklmnop"));
    }

    #[test]
    fn display_includes_detail_when_present() {
        let error = AppError::new(ErrorKind::Task, "执行失败").with_detail("exit status 1");
        assert_eq!(error.to_string(), "执行失败: exit status 1");
    }
}
