//! Explicit selections belong to a single chat. Unpinned chats follow the
//! configured default. A removed provider must never silently reroute a turn.
use crate::gpui_app::DesktopApp;
use gpui::Context;
use rust_ops_common::ids::ProviderId;
use rust_ops_storage::AiProviderRecord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Choice {
    pub provider: ProviderId,
    pub model: String,
}
pub(crate) fn valid_model(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
        && !s.contains("://")
        && rust_ops_common::redact::redact_str(s) == s
}
fn resolve(
    choice: Option<&Choice>,
    providers: &[AiProviderRecord],
    default: Option<&AiProviderRecord>,
) -> Option<AiProviderRecord> {
    if let Some(choice) = choice {
        let mut p = providers
            .iter()
            .find(|p| p.id == choice.provider && p.enabled)?
            .clone();
        if !valid_model(&choice.model) {
            return None;
        }
        p.model.clone_from(&choice.model);
        return Some(p);
    }
    default.filter(|d| d.enabled).cloned()
}
impl DesktopApp {
    pub(crate) fn chat_choice(&self) -> Option<&Choice> {
        self.chat
            .current_session
            .and_then(|id| self.config.ui.chat_models.get(&id))
    }
    pub(crate) fn chat_provider(&self) -> Option<AiProviderRecord> {
        resolve(
            self.chat_choice(),
            &self.providers,
            self.default_provider.as_ref(),
        )
    }
    pub(crate) fn use_model(&mut self, id: ProviderId, model: String, cx: &mut Context<Self>) {
        let Some(session) = self.chat.current_session else {
            return;
        };
        if !self.providers.iter().any(|p| p.id == id && p.enabled) || !valid_model(&model) {
            self.notify_error("所选服务商或型号不可用，请重新选择。");
            return;
        }
        self.config.ui.chat_models.insert(
            session,
            Choice {
                provider: id,
                model,
            },
        );
        self.persist_config();
        cx.notify();
    }
    pub(crate) fn follow_default_model(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.chat.current_session {
            self.config.ui.chat_models.remove(&key);
            self.persist_config();
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_overrides_never_mutate_defaults_or_fall_through_to_another_account() {
        let mut p = AiProviderRecord {
            id: ProviderId::new(),
            name: "test".into(),
            base_url: "http://127.0.0.1:1".into(),
            model: "default".into(),
            api_key_ref: None,
            allow_insecure_http: true,
            enabled: true,
            is_default: true,
            created_at: 0,
            updated_at: 0,
        };
        let choice = Choice {
            provider: p.id,
            model: "vendor/chat:free".into(),
        };
        assert_eq!(
            resolve(Some(&choice), &[p.clone()], Some(&p))
                .unwrap()
                .model,
            choice.model
        );
        assert_eq!(resolve(None, &[], Some(&p)).unwrap().model, "default");
        assert!(resolve(Some(&choice), &[], Some(&p)).is_none());
        p.enabled = false;
        assert!(resolve(Some(&choice), &[p.clone()], Some(&p)).is_none());
        assert!(!valid_model("a\nbad"));
    }
}
