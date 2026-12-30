//! Save preferences only. A live one-shot decision never survives disconnect.
use super::*;
use rust_ops_common::events::ServerConnectionState;
use rust_ops_storage::ServerRecord;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedMode {
    server: ServerId,
    identity: String,
    mode: String,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AccessPreferences {
    tasks: HashMap<SessionId, SavedMode>,
    servers: HashMap<ServerId, SavedMode>,
}

fn identity(server: &ServerRecord, state: &ServerConnectionState) -> Option<String> {
    let ServerConnectionState::Connected {
        fingerprint,
        key_type,
    } = state
    else {
        return None;
    };
    if fingerprint.trim().is_empty() || key_type.is_empty() {
        return None;
    }
    let bytes = serde_json::to_vec(&(
        server.id,
        &server.host,
        server.port,
        &server.username,
        &server.credential_type,
        &server.credential_ref,
        server.proxy_jump_id,
        key_type,
        fingerprint,
    ))
    .ok()?;
    Some(format!("{:x}", Sha256::digest(bytes)))
}
impl AccessPreferences {
    pub(crate) fn forget_chat(&mut self, id: SessionId) {
        self.tasks.remove(&id);
    }
    pub(crate) fn forget_server(&mut self, id: ServerId) {
        self.tasks.retain(|_, v| v.server != id);
        self.servers.remove(&id);
    }
    pub(crate) fn lookup(
        &self,
        session: SessionId,
        server: ServerId,
        identity: &str,
    ) -> PermissionMode {
        self.tasks
            .get(&session)
            .filter(|m| m.server == server)
            .or_else(|| self.servers.get(&server))
            .filter(|m| m.server == server && m.identity == identity)
            .map(|m| PermissionMode::from_wire(&m.mode))
            .unwrap_or(PermissionMode::ReadOnly)
    }
}
impl DesktopApp {
    pub(crate) fn access_identity(&self, id: ServerId) -> Option<String> {
        identity(
            self.servers.iter().find(|s| s.id == id)?,
            self.server_states.get(&id)?,
        )
    }
    pub(crate) fn access_for(&self, server: Option<ServerId>) -> PermissionMode {
        self.chat
            .current_session
            .zip(server)
            .and_then(|(session, id)| {
                self.access_identity(id)
                    .map(|target| self.config.ui.access.lookup(session, id, &target))
            })
            .unwrap_or(PermissionMode::ReadOnly)
    }
    pub(super) fn save_task_access(
        &mut self,
        session: SessionId,
        server: ServerId,
        mode: PermissionMode,
    ) {
        let Some(identity) = self.access_identity(server) else {
            return;
        };
        self.config.ui.access.tasks.insert(
            session,
            SavedMode {
                server,
                identity,
                mode: mode.as_wire().into(),
            },
        );
        self.persist_config();
    }
    pub(super) fn server_access_controls(
        &self,
        session: SessionId,
        server: ServerId,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let l = self.lang();
        let Some(identity) = self.access_identity(server) else {
            return div();
        };
        let pref = &self.config.ui.access;
        let mode = self.access();
        let default = pref
            .servers
            .get(&server)
            .filter(|m| m.identity == identity)
            .map(|m| PermissionMode::from_wire(&m.mode))
            .unwrap_or(PermissionMode::ReadOnly);
        let label = match default {
            PermissionMode::ReadOnly => l.pick("只读", "Read only"),
            PermissionMode::Ask => l.pick("按需确认", "Ask"),
            PermissionMode::Full => l.pick("完全访问", "Full access"),
        };
        let scope=l.pick("选择保存在当前对话。重连后核对服务器身份，地址、账号或主机密钥变化时恢复只读。",
            "Saved for this chat. Changes to the endpoint, account or host key reset access to read only.");
        let default_title = l.pick(
            "此服务器默认权限（对话单独设置优先）",
            "Server default (chat settings take priority)",
        );
        let mut row = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .items_start()
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .child(scope)
            .child(format!("{default_title} · {label}"));
        if mode != default && !self.chat.active_in_current() {
            row = row.child(
                button(&p, ButtonKind::Secondary)
                    .id("save-server-mode")
                    .child(l.pick(
                        "将当前权限设为此服务器默认值",
                        "Set as this server’s default",
                    ))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.chat.current_session.zip(a.selected_server) != Some((session, server))
                            || a.chat.active_in_current()
                            || a.access_identity(server).as_ref() != Some(&identity)
                            || a.access() != mode
                        {
                            return;
                        }
                        a.config.ui.access.servers.insert(
                            server,
                            SavedMode {
                                server,
                                identity: identity.clone(),
                                mode: mode.as_wire().into(),
                            },
                        );
                        a.persist_config();
                        a.retire_stale_turns(cx);
                        cx.notify();
                    })),
            );
        }
        row.child(
            button(&p, ButtonKind::Ghost)
                .id("access-mcp-catalog")
                .child(self.mcp_scope_label(server))
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                    a.open_settings(crate::gpui_app::SettingsTab::Connections, cx)
                })),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_persist_but_never_cross_hosts_or_override_an_explicit_downgrade() {
        let server = ServerId::new();
        let task = SessionId::new();
        let other = SessionId::new();
        let mut pref = AccessPreferences::default();
        let full = SavedMode {
            server,
            identity: "verified".into(),
            mode: "full".into(),
        };
        pref.tasks.insert(task, full.clone());
        let mut pref: AccessPreferences =
            serde_json::from_str(&serde_json::to_string(&pref).unwrap()).unwrap();
        assert_eq!(pref.lookup(task, server, "verified"), PermissionMode::Full);
        assert_eq!(
            pref.lookup(other, server, "verified"),
            PermissionMode::ReadOnly
        );
        assert_eq!(
            pref.lookup(task, server, "changed"),
            PermissionMode::ReadOnly
        );
        assert_eq!(
            pref.lookup(task, ServerId::new(), "verified"),
            PermissionMode::ReadOnly
        );
        pref.servers.insert(server, full);
        pref.tasks.get_mut(&task).unwrap().mode = "read_only".into();
        assert_eq!(
            pref.lookup(task, server, "verified"),
            PermissionMode::ReadOnly
        );
        assert_eq!(pref.lookup(other, server, "verified"), PermissionMode::Full);
        pref.forget_server(server);
        assert!(pref.tasks.is_empty() && pref.servers.is_empty());
    }
    #[test]
    fn binding_needs_a_verified_identical_login() {
        let mut s = ServerRecord::new("demo", "example.invalid", "demo");
        let conn = |fp: &str| ServerConnectionState::Connected {
            fingerprint: fp.into(),
            key_type: "test".into(),
        };
        let original = identity(&s, &conn("one")).unwrap();
        assert!(identity(&s, &ServerConnectionState::Disconnected).is_none());
        assert_ne!(original, identity(&s, &conn("two")).unwrap());
        s.username = "other".into();
        assert_ne!(original, identity(&s, &conn("one")).unwrap());
    }
}
