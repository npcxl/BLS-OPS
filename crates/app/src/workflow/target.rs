//! Keep manual actions bound to the same verified login and policy as Work.
//! Scheduled inspection is resolved separately; it has no selected chat.
use super::{DesktopApp, Options, Policy};
use rust_ops_agent::{Decision, PermissionMode, ToolInvocation};
use rust_ops_common::ids::{ServerId, SessionId};

fn add_restrictions(rules: &mut Policy, extra: &Policy) {
    rules.deny.extend(extra.deny.iter().cloned());
    rules.ask.extend(extra.ask.iter().cloned());
    rules.paths.extend(extra.paths.iter().cloned());
    rules.review |= extra.review;
}
impl Options {
    pub(crate) fn rules_for_identity(&self, identity: Option<&str>) -> Policy {
        let Some(extra) = identity.and_then(|i| self.by_server.get(i)) else {
            return self.policy.clone();
        };
        let mut rules = extra.policy.clone();
        add_restrictions(&mut rules, &self.policy);
        rules
    }
    fn inspection_rules(&self, identity: &str) -> Policy {
        let mut rules = self.rules_for_identity(Some(identity));
        // No unattended task inherits a user's affirmative exception.
        rules.allow.clear();
        rules
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct PanelPolicy {
    pub(crate) owner: (SessionId, ServerId),
    identity: String,
    pub(crate) mode: PermissionMode,
    pub(crate) rules: Policy,
}

impl DesktopApp {
    /// A command validated for one login must not be replayed after reconnect.
    pub(crate) fn pinned_work_service(
        &self,
        id: ServerId,
    ) -> Option<crate::server_service::ServerService> {
        let server = self.servers.iter().find(|s| s.id == id)?;
        let rust_ops_common::events::ServerConnectionState::Connected { fingerprint, .. } =
            self.server_states.get(&id)?
        else {
            return None;
        };
        let sessions = self.server_service.sessions.try_pin(
            &crate::server_service::server_session_key(id),
            &server.host,
            server.port,
            &server.username,
            fingerprint,
        )?;
        Some(crate::server_service::ServerService {
            sessions,
            ..self.server_service.clone()
        })
    }
    pub(crate) fn inspection_rules(&self, server: ServerId) -> Option<Policy> {
        let identity = self.access_identity(server)?;
        Some(self.config.ui.work.inspection_rules(&identity))
    }

    pub(crate) fn panel_policy(&self, owner: (SessionId, ServerId)) -> Option<PanelPolicy> {
        if self.file_target() != Some(owner) {
            return None;
        }
        let identity = self.access_identity(owner.1)?;
        let rules = if let Some(group) = self.cluster() {
            // Same restrictions as cluster_binding, without selecting another
            // node's saved access or per-server allow exceptions.
            if !group.contains(owner.1) || !self.cluster_ready() {
                return None;
            }
            let mut rules = self.config.ui.work.policy.clone();
            for node in group.node_ids() {
                let key = self.access_identity(node)?;
                if let Some(extra) = self.config.ui.work.by_server.get(&key) {
                    add_restrictions(&mut rules, &extra.policy);
                }
            }
            rules
        } else {
            if self.selected_server != Some(owner.1) {
                return None;
            }
            self.effective_rules()
        };
        Some(PanelPolicy {
            owner,
            identity,
            mode: self.access(),
            rules,
        })
    }
}

impl PanelPolicy {
    /// Policy needs the *actual* SFTP target, never contents or credentials.
    pub(crate) fn file_change(&self, path: &str, existing: bool) -> Decision {
        if !path.starts_with('/')
            || path[1..]
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
            || path.chars().any(char::is_control)
        {
            return Decision::Deny("远程路径无效，请刷新目录后重试。".into());
        }
        self.rules.evaluate(
            self.mode,
            &ToolInvocation::FileChange {
                path: path.into(),
                old: existing.then(String::new),
                text: String::new(),
            },
        )
    }
    /// Called only by the existing explicit SFTP confirmation buttons.
    /// Diff/target confirmation satisfies Ask, but never a denial.
    pub(crate) fn confirmed_file(&self, path: &str, existing: bool) -> Result<(), String> {
        match self.file_change(path, existing) {
            Decision::Deny(reason) => Err(reason),
            Decision::Allow | Decision::Confirm(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::Override;
    fn panel(mode: PermissionMode, rules: Policy) -> PanelPolicy {
        PanelPolicy {
            owner: (SessionId::new(), ServerId::new()),
            identity: "host-a".into(),
            mode,
            rules,
        }
    }
    #[test]
    fn target_specific_rules_never_erase_global_restrictions() {
        let mut opts = Options::default();
        opts.policy.deny.push("systemctl stop".into());
        opts.policy.paths.push("/etc".into());
        opts.policy.allow.push("global".into());
        let mut extra = Override::default();
        extra.policy.ask.push("docker restart".into());
        extra.policy.allow.push("private".into());
        opts.by_server.insert("host-b".into(), extra);
        let local = opts.rules_for_identity(Some("host-b"));
        assert_eq!(local.deny, opts.policy.deny);
        assert_eq!(local.paths, opts.policy.paths);
        assert_eq!(local.allow, ["private"]);
        let task = opts.inspection_rules("host-b");
        assert_eq!(task.ask, ["docker restart"]);
        assert!(task.allow.is_empty());
        assert_eq!(task.deny, opts.policy.deny);
        assert!(opts.inspection_rules("host-a").ask.is_empty());
        assert_eq!(opts.rules_for_identity(None), opts.policy);
    }
    #[test]
    fn explicit_file_review_is_not_permission_to_bypass_read_only() {
        let mut p = panel(PermissionMode::ReadOnly, Policy::default());
        p.rules.paths.push("/srv/production".into());
        let path = "/srv/production/app.yaml";
        for existing in [true, false] {
            assert!(p.confirmed_file(path, existing).is_err());
        }
        p.mode = PermissionMode::Full;
        assert!(matches!(p.file_change(path, true), Decision::Confirm(_)));
        assert!(p.confirmed_file(path, true).is_ok());
        assert!(p.confirmed_file("/srv/../etc/secret", false).is_err());
        p.mode = PermissionMode::Ask;
        assert!(matches!(
            p.file_change("/tmp/a", false),
            Decision::Confirm(_)
        ));
    }
}
