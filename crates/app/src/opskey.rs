//! OPSKey is local to the native Work client. Only the credential forms below
//! can import a vault item. The agent never gets a lookup or substitution API.
use crate::gpui_app::{run_background, DesktopApp};
use gpui::{prelude::*, AnyWindowHandle, Context, Entity};
use rust_ops_common::{
    events::NoticeLevel,
    opskey::{capture, Found, Kind},
    secrets,
};
use rust_ops_ui::{text_input::TextInput, theme::OpsPalette};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod page;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Item {
    id: Uuid,
    kind: Kind,
    time: i64,
}
impl Item {
    fn reference(&self) -> String {
        format!("opskey://{}", self.id)
    }
}
fn account(id: Uuid) -> String {
    format!("opskey-{id}")
}
pub(crate) struct Vault {
    pub(crate) input: Entity<TextInput>,
    removing: Option<Uuid>,
    pub(crate) busy: bool,
}
impl Vault {
    pub(crate) fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        Self {
            input: cx.new(|cx| {
                TextInput::new("密码、令牌或 API Key", true, p.fg.into(), p.text(13.), cx)
            }),
            removing: None,
            busy: false,
        }
    }
    pub(crate) fn reset(&mut self, cx: &mut Context<DesktopApp>) {
        self.input.update(cx, |i, cx| i.reset_text(cx));
        self.removing = None;
    }
}

fn save(values: Vec<Found>) -> Result<Vec<Item>, ()> {
    let mut items: Vec<Item> = Vec::new();
    for v in values {
        let id = Uuid::new_v4();
        if secrets::save_secret(&account(id), &v.value).is_err() {
            for item in &items {
                let _ = secrets::delete_secret(&account(item.id));
            }
            return Err(());
        }
        items.push(Item {
            id,
            kind: v.kind,
            time: chrono::Utc::now().timestamp(),
        });
    }
    Ok(items)
}

/// For user-entered masked inputs only, before the existing destination-specific
/// credential is stored. No replacement in URLs, shell text, prompts or tool args.
pub(crate) fn form_secret(value: String) -> anyhow::Result<String> {
    let Some(raw) = value.strip_prefix("opskey://") else {
        return Ok(value);
    };
    let id = Uuid::parse_str(raw)
        .ok()
        .filter(|id| id.to_string() == raw)
        .ok_or_else(|| anyhow::anyhow!("OPSKey 引用格式不正确"))?;
    secrets::read_secret(&account(id))
        .map_err(|_| anyhow::anyhow!("OPSKey 在本机不可用，请重新选择凭据"))
}

impl DesktopApp {
    pub(crate) fn opskey_notice(&self, zh: &str, en: &str) {
        let message = if self.lang() == rust_ops_ui::theme::Language::En {
            format!("OPSKey · {en} saved locally")
        } else {
            format!("OPSKey · {zh}已保存到本机凭据库")
        };
        self.runtime.events().notify(NoticeLevel::Success, message);
    }

    /// One-off tests and database requests don't create a saved connection.
    /// Keep a separately removable local item for the user who submitted them.
    pub(crate) fn remember_form_value(&mut self, value: &str, kind: Kind, cx: &mut Context<Self>) {
        if value.is_empty() || value.starts_with("opskey://") {
            return;
        }
        let value = value.to_owned();
        run_background(
            cx,
            async move { save(vec![Found { kind, value }]) },
            move |a, r, _| {
                if let Ok(items) = r {
                    a.config.ui.opskeys.extend(items);
                    a.persist_config();
                    match kind {
                        Kind::Password => a.opskey_notice("数据库密码", "Database password"),
                        _ => a.opskey_notice("测试连接的 API Key", "Test API key"),
                    }
                } else {
                    a.notify_error("OPSKey · 本次连接凭据未能保存到本机。")
                }
            },
        );
    }

    fn store_keys(
        &mut self,
        values: Vec<Found>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        if self.workspace.native.opskey.busy {
            self.notify_error("OPSKey 正在处理凭据，请稍后重试。");
            return;
        }
        self.workspace.native.opskey.busy = true;
        cx.notify();
        run_background(cx, async move { save(values) }, move |a, r, cx| {
            a.workspace.native.opskey.busy = false;
            match r {
                Ok(items) => {
                    let n = items.len();
                    a.config.ui.opskeys.extend(items);
                    a.persist_config();
                    a.opskey_notice(&format!("{n} 项凭据"), &format!("{n} credential(s)"));
                    done(a, cx);
                }
                Err(()) => a.notify_error("OPSKey 无法写入系统凭据库，未发送内容。"),
            }
        });
    }

    /// Return true while saving, or on unsafe input. Resume only in the same
    /// session and scope, and never overwrite edits made during a keyring prompt.
    pub(crate) fn protect_input(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> bool {
        let captured = match capture(text) {
            Ok(None) => return false,
            Err(_) => {
                self.notify_error(
                    "OPSKey 无法确认凭据边界，未发送。请在设置中单独添加，或将密码用双引号括起。",
                );
                return true;
            }
            Ok(Some(p)) => p,
        };
        let session = self.chat.current_session;
        let scope = self.send_scope();
        let active = self.chat.current_active().map(|a| a.message_id);
        let files = session.map(|id| self.draft_file_keys(id));
        self.store_keys(captured.secrets, cx, move |a, cx| {
            if session != a.chat.current_session
                || scope != a.send_scope()
                || active != a.chat.current_active().map(|m| m.message_id)
                || files != session.map(|id| a.draft_file_keys(id))
            {
                a.notify_error("OPSKey 已保存，任务或目标已变化，未自动发送。");
                return;
            }
            done(a, captured.cleaned, cx);
        });
        true
    }

    pub(crate) fn protect_composer(
        &mut self,
        window: Option<AnyWindowHandle>,
        queue: Option<bool>,
        cx: &mut Context<Self>,
    ) -> bool {
        let original = self.composer.read(cx).text();
        if original.trim().eq_ignore_ascii_case("/opskey") {
            self.composer.update(cx, |i, cx| i.reset_text(cx));
            self.open_settings(crate::gpui_app::SettingsTab::OpsKey, cx);
            return true;
        }
        let snapshot = original.clone();
        self.protect_input(&original, cx, move |a, clean, cx| {
            if a.composer.read(cx).text() != snapshot {
                return;
            }
            let only = only_credentials(&clean);
            a.composer.update(cx, |i, cx| {
                i.reset_text(cx);
                if !only {
                    i.restore_draft(clean, cx)
                }
            });
            if only || a.settings_open || a.workspace.picker.is_some() || a.workspace.menu.is_some()
            {
                return;
            }
            if let Some(steer) = queue {
                a.queue_chat_prepared(steer, cx);
            } else {
                // Re-enter the ordinary send path, including connection, scope,
                // attachment readiness, confirmation and schedule handling.
                if let Some(handle) = window {
                    let expected = a.composer.read(cx).text();
                    let session = a.chat.current_session;
                    let scope = a.send_scope();
                    cx.spawn(async move |weak, cx| {
                        let _ = handle.update(cx, |_, w, cx| {
                            let _ = weak.update(cx, |a, cx| {
                                if !a.settings_open
                                    && a.chat.current_session == session
                                    && a.send_scope() == scope
                                    && a.composer.read(cx).text() == expected
                                {
                                    a.send_message(w, cx)
                                }
                            });
                        });
                    })
                    .detach();
                }
            }
        })
    }
}
fn only_credentials(s: &str) -> bool {
    s.lines().all(|line| {
        let Some((name, tail)) = line.trim().split_once("⟦OPSKey⟧") else {
            return line.trim().is_empty();
        };
        tail.trim_matches([' ', '，', '。', ';', '；', '"', '}'])
            .is_empty()
            && matches!(
                name.trim_matches([' ', ':', '：', '=', '是', '为', '"', '{'])
                    .to_ascii_lowercase()
                    .as_str(),
                "" | "密码"
                    | "密钥"
                    | "秘钥"
                    | "令牌"
                    | "口令"
                    | "授权码"
                    | "password"
                    | "pwd"
                    | "token"
                    | "api key"
                    | "api_key"
                    | "apikey"
                    | "bearer"
                    | "authorization: bearer"
                    | "authorization: basic"
                    | "cookie"
                    | "pgpassword"
                    | "passwd"
                    | "passphrase"
                    | "私钥"
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_text_or_foreign_accounts_are_resolved() {
        assert!(form_secret("opskey://ai-provider-any".into()).is_err());
        assert!(form_secret("opskey://../anything".into()).is_err());
        assert_eq!(
            form_secret("prefix opskey://some text".into()).unwrap(),
            "prefix opskey://some text"
        );
        assert!(only_credentials("密码是⟦OPSKey⟧"));
        assert!(only_credentials(r#"{"password":"⟦OPSKey⟧"}"#));
        assert!(!only_credentials("请检查部署，密码：⟦OPSKey⟧"));
    }
    #[cfg(windows)]
    #[test]
    fn long_private_key_roundtrip_and_cleanup() {
        let value = "测试专用🔒".repeat(900);
        let items = save(vec![Found {
            kind: Kind::PrivateKey,
            value: value.clone(),
        }])
        .unwrap();
        let id = items[0].id;
        struct Clean(Uuid);
        impl Drop for Clean {
            fn drop(&mut self) {
                let _ = secrets::delete_secret(&account(self.0));
            }
        }
        let _clean = Clean(id);
        let metadata = serde_json::to_string(&items).unwrap();
        assert!(!metadata.contains("测试专用"));
        assert!(form_secret(items[0].reference()).is_ok_and(|v| v == value));
        secrets::save_secret(&account(id), "changed").unwrap();
        assert!(form_secret(items[0].reference()).is_ok_and(|v| v == "changed"));
        secrets::delete_secret(&account(id)).unwrap();
        assert!(form_secret(items[0].reference()).is_err());
    }
}
