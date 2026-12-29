//! Explicit, local-only deletion. One review snapshot feeds both the UI and
//! the worker. No search text, row positions or wildcard deletes are used.
mod commit;
mod page;
#[cfg(test)]
mod tests;

use crate::{
    data_tools::Profile,
    gpui_app::{run_background, DesktopApp},
    work_git::Grant,
};
use gpui::Context;
use rust_ops_common::{
    events::ServerConnectionState,
    ids::{ServerId, SessionId},
};
use rust_ops_storage::{AiProviderRecord, ChatSessionRecord, ServerRecord};
use rust_ops_ui::theme::Language;
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Kind {
    Server,
    Ssh,
    Api,
    Chat,
    Database,
    Git,
}
type Key = (Kind, Uuid);

#[derive(Default)]
pub(crate) struct Deletion {
    selected: HashSet<Key>,
    expanded: Option<Kind>,
    offset: usize,
    review: Option<Review>,
    review_details: Option<Kind>,
    checking: Option<Uuid>,
    pub(crate) busy: bool,
    notice: Option<(String, bool)>,
}

#[derive(Clone, PartialEq)]
enum Item {
    Server(ServerRecord),
    Ssh(ServerRecord),
    Api(AiProviderRecord),
    Chat(ChatSessionRecord),
    Database(Profile),
    Git(Grant),
}
impl Item {
    fn key(&self) -> Key {
        match self {
            Self::Server(s) => (Kind::Server, s.id.as_uuid()),
            Self::Ssh(s) => (Kind::Ssh, s.id.as_uuid()),
            Self::Api(p) => (Kind::Api, p.id.as_uuid()),
            Self::Chat(c) => (Kind::Chat, c.id.as_uuid()),
            Self::Database(p) => (Kind::Database, p.group_label().0),
            Self::Git(g) => (Kind::Git, g.id),
        }
    }
    fn owner(&self) -> Option<ServerId> {
        match self {
            Self::Ssh(s) => Some(s.id),
            Self::Git(g) => Some(g.server),
            _ => None,
        }
    }
    fn included(&self, chosen: &HashSet<Key>) -> bool {
        self.owner()
            .is_some_and(|id| chosen.contains(&(Kind::Server, id.as_uuid())))
    }
    fn selected(&self, chosen: &HashSet<Key>) -> bool {
        self.included(chosen) || chosen.contains(&self.key())
    }
    fn linked(&self) -> bool {
        match self {
            Self::Api(p) => p.api_key_ref.as_deref() == Some(crate::legacy::IMPORTED),
            Self::Ssh(s) => s.credential_ref.as_deref() == Some(crate::legacy::IMPORTED),
            Self::Database(p) => p.linked_password(),
            _ => false,
        }
    }
}
#[derive(Clone, PartialEq)]
struct Plan {
    items: Vec<Item>,
    // Replacing the current conversation with a blank local draft avoids
    // switching to, or refreshing, a different conversation's remote target.
    replace: Option<SessionId>,
}
struct Review {
    input: Plan,
    confirmed: Plan,
}
impl Plan {
    fn from_selection(items: &[Item], selected: &HashSet<Key>, current: Option<SessionId>) -> Self {
        let items: Vec<_> = items
            .iter()
            .filter(|i| i.selected(selected))
            .cloned()
            .collect();
        let replace =
            current.filter(|id| items.iter().any(|i| i.key() == (Kind::Chat, id.as_uuid())));
        Self { items, replace }
    }
    fn removes(&self, kind: Kind, id: Uuid) -> bool {
        self.items.iter().any(|i| i.key() == (kind, id))
    }
    fn has(&self, kind: Kind) -> bool {
        self.items.iter().any(|i| i.key().0 == kind)
    }
}

impl DesktopApp {
    fn deletion_inventory(&self) -> Vec<Item> {
        let mut rows = Vec::new();
        for s in &self.servers {
            rows.push(Item::Server(s.clone()));
            if s.credential_type != "none" || s.credential_ref.is_some() {
                rows.push(Item::Ssh(s.clone()));
            }
        }
        rows.extend(
            self.providers
                .iter()
                .filter(|p| p.api_key_ref.is_some())
                .cloned()
                .map(Item::Api),
        );
        rows.extend(
            self.chat
                .sessions
                .iter()
                .filter(|c| Some(c.workspace_id) == self.chat.workspace_id)
                .cloned()
                .map(Item::Chat),
        );
        rows.extend(
            self.config
                .ui
                .database_profiles
                .iter()
                .cloned()
                .map(Item::Database),
        );
        rows.extend(self.config.ui.git_grants.iter().cloned().map(Item::Git));
        rows
    }

    fn deletion_block(&self, plan: &Plan) -> Option<&'static str> {
        let l = self.lang();
        if plan.items.is_empty() {
            return Some(l.pick("请选择要删除的数据。", "Select data to delete."));
        }
        if self.workspace.loading.is_some()
            || self.server_busy
            || self.chat.any_active()
            || self.chat.sessions.iter().any(|s| self.scheduling(s.id))
        {
            return Some(l.pick(
                "请等待正在进行的任务或保存完成。",
                "Wait for active tasks and saves to finish.",
            ));
        }
        if (plan.has(Kind::Chat) || plan.has(Kind::Database))
            && self.workspace.native.data.sql_busy_for_deletion()
        {
            return Some(l.pick(
                "请等数据库查询和连接保存完成。",
                "Wait for database queries and saves to finish.",
            ));
        }
        for item in &plan.items {
            match item {
                Item::Server(s) | Item::Ssh(s) => {
                    if self.workspace.native.health.is_reconnecting(s.id)
                        || matches!(
                            self.server_states.get(&s.id),
                            Some(
                                ServerConnectionState::Connected { .. }
                                    | ServerConnectionState::Connecting
                                    | ServerConnectionState::HostKeyUnknown { .. }
                                    | ServerConnectionState::HostKeyChanged { .. }
                            )
                        )
                    {
                        return Some(l.pick(
                            "请先断开所选服务器的 SSH 连接或取消重连。",
                            "Disconnect selected servers or cancel reconnection first.",
                        ));
                    }
                    if matches!(item, Item::Server(_))
                        && self.workspace.native.jobs.requires_server(s.id)
                    {
                        return Some(l.pick(
                            "请先暂停或处理所选服务器上仍在运行的自动化任务和值守。",
                            "Pause active jobs and watches for selected servers first.",
                        ));
                    }
                    if self.workspace.editors.has_drafts(None, Some(s.id)) {
                        return Some(draft_warning(l));
                    }
                }
                Item::Chat(c) => {
                    if self.workspace.editors.has_drafts(Some(c.id), None) {
                        return Some(draft_warning(l));
                    }
                    if self
                        .workspace
                        .pending
                        .get(&c.id)
                        .is_some_and(|q| !q.is_empty())
                    {
                        return Some(l.pick(
                            "请先处理所选对话的发送队列。",
                            "Resolve queued messages in the selected chats first.",
                        ));
                    }
                }
                _ => {}
            }
        }
        if self.servers.iter().any(|s| {
            s.proxy_jump_id
                .is_some_and(|id| plan.removes(Kind::Server, id.as_uuid()))
                && !plan.removes(Kind::Server, s.id.as_uuid())
        }) {
            return Some(l.pick(
                "其他服务器仍使用所选跳板机，请先修改跳板配置。",
                "Another server still uses a selected jump host. Update its settings first.",
            ));
        }
        None
    }
    fn review_deletion(&mut self, cx: &mut Context<Self>) {
        if self.deletion.busy || self.deletion.checking.is_some() || self.deletion.review.is_some()
        {
            return;
        }
        let plan = Plan::from_selection(
            &self.deletion_inventory(),
            &self.deletion.selected,
            self.chat.current_session,
        );
        self.deletion.notice = None;
        if let Some(msg) = self.deletion_block(&plan) {
            self.deletion.notice = Some((msg.into(), true));
        } else {
            let ticket = Uuid::new_v4();
            self.deletion.checking = Some(ticket);
            let store = self.store.clone();
            run_background(
                cx,
                async move { plan.review(&store) },
                move |app, result, _| {
                    if app.deletion.checking != Some(ticket) {
                        return;
                    }
                    app.deletion.checking = None;
                    match result {
                        Ok(review) => {
                            app.deletion.review_details = None;
                            app.deletion.review = Some(review);
                        }
                        Err(error) => {
                            app.deletion.notice = Some((error.message(app.lang()).into(), true))
                        }
                    }
                },
            );
        }
        cx.notify();
    }
    fn confirm_deletion(&mut self, cx: &mut Context<Self>) {
        if self.deletion.busy
            || !self.settings_open
            || self.settings_tab != crate::gpui_app::SettingsTab::DataDeletion
        {
            return;
        }
        let Some(Review {
            input,
            confirmed: plan,
        }) = self.deletion.review.take()
        else {
            return;
        };
        let l = self.lang();
        let live = Plan::from_selection(
            &self.deletion_inventory(),
            &self.deletion.selected,
            self.chat.current_session,
        );
        if input != live {
            self.deletion = Deletion {
                notice: Some((commit::Issue::Changed.message(l).into(), true)),
                ..Default::default()
            };
            cx.notify();
            return;
        }
        if let Some(msg) = self.deletion_block(&plan) {
            self.deletion.notice = Some((msg.into(), true));
            cx.notify();
            return;
        }
        self.deletion.busy = true;
        let store = self.store.clone();
        let service = self.server_service.clone();
        run_background(
            cx,
            async move {
                for item in &plan.items {
                    if let Item::Server(s) | Item::Ssh(s) = item {
                        if service.is_connected(s.id).await {
                            return Err(commit::Issue::Connected);
                        }
                    }
                }
                let blank = plan.execute(&store, rust_ops_common::secrets::delete_secret)?;
                Ok((plan, blank))
            },
            move |app, result, cx| match result {
                Err(issue) => {
                    app.deletion = Deletion {
                        notice: Some((issue.message(l).into(), true)),
                        ..Default::default()
                    };
                }
                Ok((plan, blank)) => app.finish_deletion(plan, blank, cx),
            },
        );
        cx.notify();
    }
    fn finish_deletion(
        &mut self,
        plan: Plan,
        blank: Option<ChatSessionRecord>,
        cx: &mut Context<Self>,
    ) {
        let mut db = HashSet::new();
        let mut chats = HashSet::new();
        let mut servers = HashSet::new();
        for item in &plan.items {
            match item {
                Item::Server(s) => {
                    servers.insert(s.id);
                    self.workspace.native.health.stop(s.id);
                    self.workspace.logs.remove_server(s.id);
                    self.workspace.editors.forget_server(s.id);
                    self.server_checks.remove(&s.id);
                    self.server_states.remove(&s.id);
                    if self.selected_server == Some(s.id) {
                        self.bind_target(None, cx);
                    }
                }
                Item::Ssh(s) => {
                    if let Some(record) = self.servers.iter_mut().find(|v| v.id == s.id) {
                        record.credential_type = "none".into();
                        record.credential_ref = None;
                    }
                    if self.editing_server == Some(s.id) {
                        self.form_server_password
                            .update(cx, |i, cx| i.reset_text(cx));
                        self.form_server_passphrase
                            .update(cx, |i, cx| i.reset_text(cx));
                        self.form_server_key.update(cx, |i, cx| i.reset_text(cx));
                        self.workspace.key_path = None;
                        self.editing_server = None;
                        self.server_form_visible = false;
                    }
                }
                Item::Api(p) => {
                    for record in self
                        .providers
                        .iter_mut()
                        .chain(self.default_provider.iter_mut())
                        .filter(|v| v.id == p.id)
                    {
                        record.api_key_ref = None;
                    }
                    if self.editing_provider == Some(p.id) {
                        self.form_api_key.update(cx, |i, cx| i.reset_text(cx));
                    }
                }
                Item::Chat(c) => {
                    chats.insert(c.id);
                    self.forget_deleted_session(c.id, cx);
                }
                Item::Database(p) => {
                    db.insert(p.group_label().0);
                }
                Item::Git(g) => self.config.ui.git_grants.retain(|v| v.id != g.id),
            }
        }
        self.servers.retain(|s| !servers.contains(&s.id));
        self.config.ui.targets.retain(|_, id| !servers.contains(id));
        for id in &servers {
            for group in self.config.ui.clusters.values_mut() {
                group.invalidate(*id)
            }
        }
        for id in &servers {
            self.config.ui.access.forget_server(*id);
        }
        self.config
            .ui
            .database_profiles
            .retain(|p| !db.contains(&p.group_label().0));
        self.config
            .ui
            .database_targets
            .retain(|_, id| !db.contains(id));
        let palette = self.palette();
        self.workspace
            .native
            .data
            .forget_local_sql(&db, &chats, &palette, cx);
        if !chats.is_empty() {
            self.message_search = Default::default();
        }
        if let Some(blank) = blank {
            let id = blank.id;
            self.chat.sessions.insert(0, blank);
            if self.chat.current_session.is_none() {
                self.switch_task(id, cx);
                self.chat.apply_loaded_messages(id, Ok(Vec::new()));
                self.reset_chat_snapshot();
                self.follow_output();
            }
        }
        let count = plan.items.len();
        let replaced = plan.replace.is_some();
        let receipt = self.config_writer.save_confirmed(&self.config);
        run_background(
            cx,
            async move { receipt.recv().await == Ok(true) },
            move |app, saved, _| {
                let msg=match app.lang(){
                Language::Zh if saved && replaced=>format!("已清理 {count} 项本地数据，并打开了一个空白对话。"),
                Language::En if saved && replaced=>format!("Removed {count} local items and opened an empty chat."),
                Language::Zh if saved=>format!("已清理 {count} 项本地数据。"),
                Language::En if saved=>format!("Removed {count} local items."),
                l=>l.pick("部分数据已删除，但配置未能写入。请检查磁盘空间并重新核对。","Some data was removed, but settings could not be saved. Check disk space and review again.").into(),
            };
                app.deletion = Deletion {
                    notice: Some((msg, !saved)),
                    ..Default::default()
                };
            },
        );
    }
}
fn draft_warning(l: Language) -> &'static str {
    l.pick(
        "所选项目有文件草稿，请先保存或关闭编辑页。",
        "Save or close file drafts for the selected items first.",
    )
}
