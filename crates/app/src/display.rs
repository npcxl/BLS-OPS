//! Localized display helpers for stored default names and session titles.

use rust_ops_storage::chat::{DEFAULT_SESSION_TITLE, DEFAULT_WORKSPACE_NAME};
use rust_ops_ui::theme::Language;

/// Displays a session title, localizing the stored default placeholder.
pub(crate) fn session_title(lang: Language, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == DEFAULT_SESSION_TITLE {
        lang.pick("新对话", "New chat").to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Displays a workspace name, localizing the stored default placeholder.
pub(crate) fn workspace_name(lang: Language, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == DEFAULT_WORKSPACE_NAME {
        lang.pick("默认工作区", "Default workspace").to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_names_follow_interface_language() {
        assert_eq!(session_title(Language::Zh, DEFAULT_SESSION_TITLE), "新对话");
        assert_eq!(
            session_title(Language::En, DEFAULT_SESSION_TITLE),
            "New chat"
        );
        assert_eq!(session_title(Language::En, "Nginx 排查"), "Nginx 排查");
        assert_eq!(
            workspace_name(Language::Zh, DEFAULT_WORKSPACE_NAME),
            "默认工作区"
        );
        assert_eq!(
            workspace_name(Language::En, DEFAULT_WORKSPACE_NAME),
            "Default workspace"
        );
    }
}
