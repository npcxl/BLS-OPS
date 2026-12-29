//! A cluster is one chat, one access mode and one model run. Membership is
//! immutable for that chat. Live SSH handles never enter the saved preferences.
use crate::{
    chat_task::ServerBinding,
    gpui_app::{run_background, DesktopApp},
    gpui_picker::Picker,
    gpui_workspace::TaskGroup,
    server_service::{server_session_key, Inspectors, ServerService, ServerToolExecutor},
};
use gpui::{Context, Window};
use rust_ops_agent::PermissionMode;
use rust_ops_common::{
    events::ServerConnectionState as Connection,
    ids::{MessageId, ServerId, SessionId},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

mod panel;
#[cfg(test)]
mod tests;
mod view;
const MAX_NODES: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Group {
    #[serde(default)]
    pub(crate) folder: SessionId,
    #[serde(default)]
    name: String,
    #[serde(default)]
    number: usize,
    members: Vec<(ServerId, String)>,
    access: String,
}
impl Group {
    fn new(members: Vec<(ServerId, String)>) -> Option<Self> {
        Self::valid(&members).then(|| Self {
            folder: SessionId::new(),
            name: String::new(),
            number: 0,
            members,
            access: PermissionMode::ReadOnly.as_wire().into(),
        })
    }
    pub(crate) fn fork(&self) -> Self {
        Self {
            folder: self.folder,
            name: self.name.clone(),
            number: self.number,
            members: self.members.clone(),
            access: PermissionMode::ReadOnly.as_wire().into(),
        }
    }
    pub(crate) fn set_access(&mut self, mode: PermissionMode) {
        self.access = mode.as_wire().into();
    }
    pub(crate) fn access(&self) -> PermissionMode {
        PermissionMode::from_wire(&self.access)
    }
    pub(crate) fn contains(&self, id: ServerId) -> bool {
        self.members.iter().any(|m| m.0 == id)
    }
    pub(crate) fn invalidate(&mut self, id: ServerId) {
        if let Some(member) = self.members.iter_mut().find(|m| m.0 == id) {
            member.1.clear();
            self.access = PermissionMode::ReadOnly.as_wire().into();
        }
    }
    fn valid(members: &[(ServerId, String)]) -> bool {
        let mut unique = HashSet::new();
        (2..=MAX_NODES).contains(&members.len())
            && members
                .iter()
                .all(|(id, key)| !key.is_empty() && unique.insert(*id))
    }
    fn matches(&self, current: &[(ServerId, String)]) -> bool {
        self.members == current && Self::valid(current)
    }
}

impl crate::config::UiConfig {
    // Older folders had no number. Assign it once per folder, independent of
    // chat order, forks, current workspace and later server name changes.
    pub(crate) fn number_clusters(&mut self) {
        if self.clusters.values().all(|g| g.number != 0) {
            return;
        }
        let mut numbers = std::collections::BTreeMap::new();
        let mut used = HashSet::new();
        for g in self.clusters.values() {
            let entry = numbers.entry(g.folder).or_insert(0);
            if g.number != 0 {
                *entry = g.number;
                used.insert(g.number);
            }
            if let Some(n) = g
                .name
                .strip_prefix("集群 ")
                .or_else(|| g.name.strip_prefix("Cluster "))
            {
                if let Ok(n) = n.parse::<usize>() {
                    used.insert(n);
                }
            }
        }
        let mut next = 1;
        for number in numbers.values_mut().filter(|n| **n == 0) {
            while used.contains(&next) {
                next += 1;
            }
            *number = next;
            next += 1;
        }
        for g in self.clusters.values_mut() {
            g.number = numbers[&g.folder];
        }
    }
}

#[derive(Default)]
pub(crate) struct Selection {
    selected: Vec<ServerId>,
    reviewing: Option<ServerId>,
    creating: bool,
    pub(crate) inspecting: Option<SessionId>,
    error: Option<&'static str>,
}

pub(crate) struct Pinned(Vec<(ServerId, ServerService)>);
impl DesktopApp {
    pub(crate) fn cluster_folder(&self, folder: SessionId) -> Option<&Group> {
        self.chat
            .sessions
            .iter()
            .filter_map(|s| self.config.ui.clusters.get(&s.id))
            .find(|g| g.folder == folder)
    }

    pub(crate) fn cluster_label(&self, group: &Group) -> String {
        if !group.name.is_empty() {
            return group.name.clone();
        }
        format!("{} {}", self.lang().pick("集群", "Cluster"), group.number)
    }

    pub(crate) fn member_names(&self, group: &Group) -> String {
        let names = group
            .node_ids()
            .filter_map(|id| self.servers.iter().find(|s| s.id == id))
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>();
        if names.is_empty() {
            self.lang().pick("集群", "Cluster").into()
        } else {
            names.join(self.lang().pick("、", ", "))
        }
    }

    pub(crate) fn rename_cluster(&mut self, folder: SessionId, name: String) {
        if self.cluster_folder(folder).is_none() {
            return;
        }
        for group in self
            .config
            .ui
            .clusters
            .values_mut()
            .filter(|g| g.folder == folder)
        {
            group.name = name.clone();
        }
        self.persist_config();
    }

    pub(crate) fn cluster(&self) -> Option<&Group> {
        self.config.ui.clusters.get(&self.chat.current_session?)
    }
    fn member_ids(&self, ids: &[ServerId]) -> Option<Vec<(ServerId, String)>> {
        ids.iter()
            .map(|&id| Some((id, self.access_identity(id)?)))
            .collect()
    }
    pub(crate) fn cluster_ready(&self) -> bool {
        self.cluster().is_none_or(|g| {
            let ids: Vec<_> = g.members.iter().map(|m| m.0).collect();
            self.member_ids(&ids).is_some_and(|live| g.matches(&live))
        })
    }

    // Resolve all members before staging a message. Never shrink the group
    // silently, use a newly reconnected channel, or fall back to plain chat.
    pub(crate) fn pin_cluster(&self) -> Option<Pinned> {
        let group = self.cluster()?;
        if self.selected_server.is_some()
            || self.bound_database().is_some()
            || !self.cluster_ready()
        {
            return None;
        }
        let mut pinned = Vec::new();
        for (id, _) in &group.members {
            let server = self.servers.iter().find(|s| s.id == *id)?;
            let Connection::Connected { fingerprint, .. } = self.server_states.get(id)? else {
                return None;
            };
            let sessions = self.server_service.sessions.try_pin(
                &server_session_key(*id),
                &server.host,
                server.port,
                &server.username,
                fingerprint,
            )?;
            pinned.push((
                *id,
                ServerService {
                    sessions,
                    ..self.server_service.clone()
                },
            ));
        }
        Some(Pinned(pinned))
    }

    pub(crate) fn cluster_binding(
        &self,
        pinned: Pinned,
        session: SessionId,
        turn: MessageId,
        planning: bool,
        verify_first: bool,
        mailbox: crate::gpui_chat::steering::Mailbox,
    ) -> ServerBinding {
        let access = self.access();
        let (root, service) = pinned.0[0].clone();
        let approvals = &self.workspace.native.approvals;
        let mut inspectors = Inspectors::new();
        let mut review = planning;
        // One shared policy. Retain mandatory restrictions from every member,
        // but never inherit a host's saved mode, allow list or live approvals.
        let mut rules = self.config.ui.work.policy.clone();
        for (id, _) in &pinned.0 {
            if let Some(extra) = self
                .access_identity(*id)
                .and_then(|identity| self.config.ui.work.by_server.get(&identity))
            {
                rules.deny.extend(extra.policy.deny.clone());
                rules.ask.extend(extra.policy.ask.clone());
                rules.paths.extend(extra.policy.paths.clone());
                rules.review |= extra.policy.review;
                review |= extra.always_review;
            }
        }
        for (i, (id, service)) in pinned.0.into_iter().enumerate() {
            inspectors.insert(
                format!("s{}", i + 1),
                Arc::new(ServerToolExecutor {
                    cluster: false,
                    inspectors: Default::default(),
                    planning: false,
                    rules: rules.clone(),
                    reviewed_files: Default::default(),
                    hints: String::new(),
                    gate: Some(approvals.gate(session, id, turn)),
                    server_id: id,
                    service,
                }),
            );
        }
        ServerBinding {
            cluster: true,
            inspectors,
            planning: review,
            verify_first,
            rules,
            recovery_enabled: false,
            mailbox,
            access,
            gate: approvals.gate(session, root, turn),
            service,
            server_id: root,
        }
    }

    pub(crate) fn open_cluster(&mut self, inspect: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.native.cluster.creating {
            return;
        }
        let session = if inspect {
            self.chat
                .current_session
                .filter(|_| self.cluster().is_some())
        } else {
            None
        };
        let selected = session
            .and_then(|id| self.config.ui.clusters.get(&id))
            .map(|g| g.members.iter().map(|m| m.0).collect())
            .unwrap_or_default();
        self.workspace.native.cluster = Selection {
            selected,
            inspecting: session,
            ..Default::default()
        };
        self.open_picker(Picker::Cluster, w, cx)
    }

    fn create_cluster(&mut self, expected: Group, cx: &mut Context<Self>) {
        let Some(workspace) = self.chat.workspace_id else {
            return;
        };
        let form = &self.workspace.native.cluster;
        if self.workspace.picker != Some(Picker::Cluster)
            || form.creating
            || form.inspecting.is_some()
            || self.deletion.busy
        {
            return;
        }
        if !self
            .member_ids(&form.selected)
            .is_some_and(|live| expected.matches(&live))
        {
            self.workspace.native.cluster.error = Some(self.lang().pick(
                "连接已变化，请重新核对成员。",
                "Connections changed. Review the members.",
            ));
            cx.notify();
            return;
        }
        let store = self.store.clone();
        self.workspace.native.cluster.creating = true;
        run_background(
            cx,
            async move { store.create_session(workspace, None) },
            move |app, result, cx| {
                app.workspace.native.cluster.creating = false;
                let Ok(session) = result else {
                    app.workspace.native.cluster.error = Some(app.lang().pick(
                        "创建集群对话失败，请重试。",
                        "Could not create the cluster chat.",
                    ));
                    return;
                };
                let id = session.id;
                let folder = expected.folder;
                app.config.ui.clusters.insert(id, expected);
                app.config.ui.number_clusters();
                app.persist_config();
                if app.chat.workspace_id != Some(workspace) {
                    return;
                }
                app.chat.sessions.retain(|s| s.id != id);
                app.chat.sessions.insert(0, session);
                if app.workspace.picker != Some(Picker::Cluster) {
                    return;
                }
                app.workspace.picker = None;
                app.workspace.native.page = None;
                app.workspace.expanded = false;
                app.config.ui.right_panel_visible = false;
                app.config.ui.tasks_collapsed = false;
                app.workspace
                    .folded_groups
                    .remove(&TaskGroup::Cluster(folder));
                app.switch_task(id, cx);
                app.chat.apply_loaded_messages(id, Ok(vec![]));
                app.reset_chat_snapshot();
                app.follow_output();
            },
        );
    }
}
