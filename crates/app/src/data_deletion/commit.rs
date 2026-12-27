//! Local workspace transaction. Verify identities before touching any vault
//! entries. Vault changes can't be rolled back; retrying a missing entry is safe.
use super::*;
use rusqlite::{params, TransactionBehavior};
use rust_ops_common::secrets;
use rust_ops_storage::Store;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Issue {
    Changed,
    Connected,
    Storage,
    Secret,
}
impl Issue {
    pub(super) fn message(self, l: Language) -> &'static str {
        match self {
            Self::Changed=>l.pick("所选记录已变更，请重新选择并核对。","Selected records changed. Review your selection again."),
            Self::Connected=>l.pick("所选服务器仍在线，请先断开连接。","Disconnect selected servers before removing them."),
            Self::Storage=>l.pick("本地数据未能写入，请检查磁盘空间并重试。","Could not write local data. Check disk space and retry."),
            Self::Secret=>l.pick("删除未完成，记录已保留。部分凭据可能已移除，请核对后重试。","Deletion incomplete. Records were retained, but some credentials may have been removed. Review and retry."),
        }
    }
}
impl From<rusqlite::Error> for Issue {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}
impl Plan {
    // A saved credential, last login or final reply can advance the persisted
    // timestamp after the list was painted. Pin that revision at review time,
    // not later at confirmation. Revalidate it under the SQLite write lock.
    pub(super) fn review(self, store: &Store) -> Result<Review, Issue> {
        use std::collections::HashMap;
        let mut confirmed = self.clone();
        let mut servers = HashMap::new();
        if self.has(Kind::Server) || self.has(Kind::Ssh) {
            servers.extend(
                store
                    .list_servers()
                    .map_err(|_| Issue::Storage)?
                    .into_iter()
                    .map(|s| (s.id, s)),
            );
        }
        let mut chats = HashMap::new();
        if let Some(ws) = self.items.iter().find_map(|i| match i {
            Item::Chat(c) => Some(c.workspace_id),
            _ => None,
        }) {
            chats.extend(
                store
                    .list_sessions(ws)
                    .map_err(|_| Issue::Storage)?
                    .into_iter()
                    .map(|s| (s.id, s)),
            );
        }
        for item in &mut confirmed.items {
            match item {
                Item::Server(s) | Item::Ssh(s) => {
                    let current = servers.get(&s.id).ok_or(Issue::Changed)?;
                    s.updated_at = current.updated_at;
                    s.last_connected_at = current.last_connected_at;
                    if s != current {
                        return Err(Issue::Changed);
                    }
                }
                Item::Chat(c) => {
                    let current = chats.get(&c.id).ok_or(Issue::Changed)?;
                    c.updated_at = current.updated_at;
                    if c != current {
                        return Err(Issue::Changed);
                    }
                }
                _ => {}
            }
        }
        Ok(Review {
            input: self,
            confirmed,
        })
    }

    pub(super) fn execute(
        &self,
        store: &Store,
        mut erase: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Option<ChatSessionRecord>, Issue> {
        if self.items.is_empty() {
            return Err(Issue::Changed);
        }
        let mut db = store.open().map_err(|_| Issue::Storage)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut accounts = Vec::new();
        let mut blank = None;
        let servers: HashSet<_> = self
            .items
            .iter()
            .filter_map(|i| {
                if let Item::Server(s) = i {
                    Some(s.id)
                } else {
                    None
                }
            })
            .collect();
        let mut seen = HashSet::new();
        for item in &self.items {
            if !seen.insert(item.key()) {
                return Err(Issue::Changed);
            }
            match item {
                Item::Ssh(s) if !item.linked() => {
                    let account = secrets::server_account(&s.id.to_string());
                    if s.credential_ref.as_ref().is_some_and(|v| *v != account) {
                        return Err(Issue::Changed);
                    }
                    accounts.push(account);
                }
                Item::Api(p) if !item.linked() => {
                    let account = p.keyring_account();
                    if p.api_key_ref.as_ref() != Some(&account) {
                        return Err(Issue::Changed);
                    }
                    accounts.push(account);
                }
                Item::Database(p) => accounts.extend(p.local_account()),
                _ => {}
            }
        }
        // No entry can be deleted by name, by a mutable list index or by a
        // credential reference copied from an arbitrary configuration field.
        for item in &self.items {
            let affected=match item {
                Item::Server(s)=>{
                    if (s.credential_type!="none"||s.credential_ref.is_some())&&!seen.contains(&(Kind::Ssh,s.id.as_uuid())) {return Err(Issue::Changed);}
                    tx.execute("DELETE FROM servers WHERE id=? AND updated_at=? AND name=? AND host=? AND port=? AND username=? AND credential_type=? AND credential_ref IS ?",
                     params![s.id.to_string(),s.updated_at,s.name,s.host,s.port,s.username,s.credential_type,s.credential_ref])?
                }
                Item::Ssh(s) if !servers.contains(&s.id)=>{
                    tx.execute("UPDATE servers SET credential_type='none',credential_ref=NULL WHERE id=? AND updated_at=? AND host=? AND port=? AND username=? AND credential_type=? AND credential_ref IS ?",
                     params![s.id.to_string(),s.updated_at,s.host,s.port,s.username,s.credential_type,s.credential_ref])?
                }
                Item::Api(p)=>{
                    tx.execute("UPDATE ai_providers SET api_key_ref=NULL WHERE id=? AND updated_at=? AND base_url=? AND api_key_ref IS ?",params![p.id.to_string(),p.updated_at,p.base_url,p.api_key_ref])?
                }
                Item::Chat(c)=>{
                    let n=tx.execute("DELETE FROM chat_sessions WHERE id=? AND workspace_id=? AND updated_at=? AND title=?",
                        params![c.id.to_string(),c.workspace_id.to_string(),c.updated_at,c.title])?;
                    if self.replace==Some(c.id) {
                        let title=rust_ops_storage::chat::DEFAULT_SESSION_TITLE.to_owned();
                        let now=Store::now();
                        let id=SessionId::new();
                        tx.execute("INSERT INTO chat_sessions(id,workspace_id,title,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",params![id.to_string(),c.workspace_id.to_string(),title,now])?;
                        blank=Some(ChatSessionRecord{id,workspace_id:c.workspace_id,title,created_at:now,updated_at:now});
                    }
                    n
                }
                _=>continue,
            };
            if affected != 1 {
                return Err(Issue::Changed);
            }
        }
        for id in servers {
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM servers WHERE proxy_jump_id=?)",
                [id.to_string()],
                |row| row.get::<_, bool>(0),
            )? {
                return Err(Issue::Changed);
            }
        }
        for account in &accounts {
            erase(account).map_err(|_| Issue::Secret)?;
        }
        tx.commit().map_err(|_| {
            if accounts.is_empty() {
                Issue::Storage
            } else {
                Issue::Secret
            }
        })?;
        Ok(blank)
    }
}
