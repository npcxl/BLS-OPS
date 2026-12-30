//! Live authority belongs to the original chat, not whichever tab is visible.
//! No transport, credential, or approval is persisted in this snapshot.
use super::*;
use crate::workflow::Options;
use rust_ops_agent::rules::Policy;

#[derive(Clone, PartialEq)]
pub(crate) struct TargetPolicy {
    server: ServerId,
    identity: Option<String>,
    rules: Policy,
    review: bool,
}

impl TargetPolicy {
    fn new(server: ServerId, identity: Option<String>, work: &Options) -> Self {
        let review = work.always_review
            || identity
                .as_ref()
                .and_then(|i| work.by_server.get(i))
                .is_some_and(|v| v.always_review);
        Self {
            server,
            rules: work.rules_for_identity(identity.as_deref()),
            identity,
            review,
        }
    }
}

pub(super) struct Authority {
    mode: PermissionMode,
    cluster: bool,
    targets: Vec<TargetPolicy>,
}

impl Authority {
    fn valid(
        &self,
        current: Option<PermissionMode>,
        mut target: impl FnMut(ServerId) -> TargetPolicy,
    ) -> bool {
        current == Some(self.mode)
            && !self.targets.is_empty()
            && self
                .targets
                .iter()
                .all(|saved| saved.identity.is_some() && *saved == target(saved.server))
    }

    fn matches(&self, app: &DesktopApp, session: SessionId) -> bool {
        let current = if self.cluster {
            app.config
                .ui
                .clusters
                .get(&session)
                .filter(|g| g.node_ids().eq(self.targets.iter().map(|t| t.server)))
                .map(|g| g.access())
        } else {
            self.targets
                .first()
                .filter(|t| {
                    app.config.ui.targets.get(&session) == Some(&t.server)
                        && !app.config.ui.database_targets.contains_key(&session)
                        && !app.config.ui.clusters.contains_key(&session)
                })
                .and_then(|t| {
                    t.identity
                        .as_ref()
                        .map(|identity| app.config.ui.access.lookup(session, t.server, identity))
                })
        };
        self.valid(current, |id| app.target_policy(id))
    }
}

impl DesktopApp {
    pub(super) fn approval_is_current(&self, request: &Request) -> bool {
        self.workspace
            .native
            .approvals
            .authorities
            .get(&request.run)
            .is_some_and(|auth| {
                auth.targets.iter().any(|t| t.server == request.server)
                    && auth.matches(self, request.session)
            })
    }

    pub(crate) fn target_policy(&self, server: ServerId) -> TargetPolicy {
        TargetPolicy::new(server, self.access_identity(server), &self.config.ui.work)
    }

    pub(crate) fn bind_turn_policy(
        &mut self,
        run: MessageId,
        binding: &crate::chat_task::ServerBinding,
    ) {
        let mut targets = vec![self.target_policy(binding.server_id)];
        if binding.cluster {
            if let Some(group) = self.cluster() {
                targets = group.node_ids().map(|id| self.target_policy(id)).collect();
            }
        } else {
            targets.extend(
                binding
                    .inspectors
                    .values()
                    .map(|node| self.target_policy(node.server_id)),
            );
        }
        self.workspace.native.approvals.authorities.insert(
            run,
            Authority {
                targets,
                cluster: binding.cluster,
                mode: binding.access,
            },
        );
    }

    pub(crate) fn retire_stale_turns(&mut self, cx: &mut Context<Self>) {
        let stopped: Vec<_> = self
            .chat
            .running_replies()
            .filter_map(|r| {
                let auth = self
                    .workspace
                    .native
                    .approvals
                    .authorities
                    .get(&r.message_id)?;
                (!auth.matches(self, r.session_id)).then_some(r.task_id)
            })
            .collect();
        if stopped.is_empty() {
            return;
        }
        for id in stopped {
            self.cancel_task(id, cx);
        }
        self.runtime.events().notify(rust_ops_common::events::NoticeLevel::Info, self.lang().pick(
            "权限、规则或连接已变化。正在停止受影响的任务，请核实已发出的操作。",
            "Access, rules or connection changed. Stopping affected tasks. Check any operations already sent.",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_turn_compares_every_target_and_ignores_unrelated_settings() {
        let a = ServerId::new();
        let b = ServerId::new();
        let mut work = Options::default();
        let make = |id, w: &Options| {
            TargetPolicy::new(id, Some(if id == a { "a" } else { "b" }.into()), w)
        };
        let mode = Some(PermissionMode::Full);
        let auth = Authority {
            mode: mode.unwrap(),
            cluster: false,
            targets: vec![make(a, &work), make(b, &work)],
        };
        work.budget = 500;
        work.by_server
            .entry("other".into())
            .or_default()
            .policy
            .paths
            .push("/protected".into());
        assert!(auth.valid(mode, |id| make(id, &work)));
        assert!(!auth.valid(Some(PermissionMode::ReadOnly), |id| make(id, &work)));
        assert!(!auth.valid(mode, |id| TargetPolicy::new(id, None, &work)));
        assert!(!auth.valid(mode, |id| TargetPolicy::new(
            id,
            Some("replacement".into()),
            &work
        )));
        work.by_server.entry("b".into()).or_default().always_review = true;
        assert!(!auth.valid(mode, |id| make(id, &work)));
        work.by_server.clear();
        assert!(auth.valid(mode, |id| make(id, &work)));
        work.policy.deny.push("deploy".into());
        assert!(!auth.valid(mode, |id| make(id, &work)));
    }
}
