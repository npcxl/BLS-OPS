//! Conversation workspaces share the server library, never chat grants or pending actions.
use crate::{Store, WorkspaceRecord};
use anyhow::{ensure, Result};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use rust_ops_common::ids::{MessageId, SessionId, WorkspaceId};
use std::collections::HashMap;

/// A display snapshot, never used to resend or fetch the attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub name: String,
    pub png: Vec<u8>,
}

impl Store {
    pub fn workspaces(&self) -> Result<Vec<WorkspaceRecord>> {
        let db = self.open()?;
        let mut query = db.prepare(
            "SELECT id,name,created_at,updated_at FROM workspaces ORDER BY created_at,rowid",
        )?;
        let mut rows = query.query([])?;
        let mut result = Vec::new();
        while let Some(r) = rows.next()? {
            result.push(WorkspaceRecord {
                id: r.get::<_, String>(0)?.parse()?,
                name: r.get(1)?,
                created_at: r.get(2)?,
                updated_at: r.get(3)?,
            });
        }
        Ok(result)
    }
    pub fn workspace_for_session(&self, id: SessionId) -> Result<Option<WorkspaceRecord>> {
        let db = self.open()?;
        let item=db.query_row("SELECT w.id,w.name,w.created_at,w.updated_at FROM workspaces w JOIN chat_sessions s ON s.workspace_id=w.id WHERE s.id=?",[id.to_string()],|r|Ok((r.get::<_,String>(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        item.map(|(id, name, created_at, updated_at)| {
            Ok(WorkspaceRecord {
                id: id.parse()?,
                name,
                created_at,
                updated_at,
            })
        })
        .transpose()
    }
    pub fn save_workspace(&self, id: Option<WorkspaceId>, name: &str) -> Result<WorkspaceId> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 48 && !name.chars().any(char::is_control),
            "请填写 1 到 48 字的工作区名称"
        );
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = id.unwrap_or_else(WorkspaceId::new);
        let conflict: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id<>? AND name=? COLLATE NOCASE)",
            params![key.to_string(), name],
            |r| r.get(0),
        )?;
        ensure!(!conflict, "已有同名工作区");
        let now = Store::now();
        if id.is_some() {
            ensure!(
                tx.execute(
                    "UPDATE workspaces SET name=?, updated_at=? WHERE id=?",
                    params![name, now, key.to_string()]
                )? == 1,
                "找不到工作区"
            );
        } else {
            tx.execute(
                "INSERT INTO workspaces (id,name,created_at,updated_at) VALUES(?1,?2,?3,?3)",
                params![key.to_string(), name, now],
            )?;
        }
        tx.commit()?;
        Ok(key)
    }
    /// A fork is a new transcript, not a clone of tool receipts, resumable actions or approvals.
    /// For a regeneration the selected user turn will be submitted separately.
    pub fn fork_chat(
        &self,
        workspace: WorkspaceId,
        session: SessionId,
        through: MessageId,
        include: bool,
        compact_through: Option<MessageId>,
    ) -> Result<(SessionId, Option<MessageId>)> {
        self.copy_transcript(
            workspace,
            session,
            Some((through, include)),
            compact_through,
        )?
        .ok_or_else(|| anyhow::anyhow!("没有找到可分支的消息"))
    }

    /// Copy the saved conversation identified by a sidebar row, even when it
    /// is not loaded in the foreground. An empty chat creates no session.
    pub fn fork_session(
        &self,
        workspace: WorkspaceId,
        session: SessionId,
        compact_through: Option<MessageId>,
    ) -> Result<Option<(SessionId, Option<MessageId>)>> {
        self.copy_transcript(workspace, session, None, compact_through)
    }

    fn copy_transcript(
        &self,
        workspace: WorkspaceId,
        session: SessionId,
        boundary: Option<(MessageId, bool)>,
        compact_through: Option<MessageId>,
    ) -> Result<Option<(SessionId, Option<MessageId>)>> {
        let marker = compact_through.map(|id| id.to_string());
        let mut copied_marker = None;
        let mut db = self.open()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let source = session.to_string();
        // Resolve the last saved message and copy it in the same snapshot.
        let through = boundary.map(|(id, _)| id.to_string());
        let include = !matches!(boundary, Some((_, false)));
        let Some((title, ts, row)) = tx.query_row(
            "SELECT s.title,m.created_at,m.rowid FROM chat_sessions s JOIN chat_messages m ON m.session_id=s.id
             WHERE s.workspace_id=?1 AND s.id=?2 AND (?3 IS NULL OR m.id=?3)
             AND m.role IN ('user','assistant') ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1",
            params![workspace.to_string(), &source, through],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
        ).optional()? else {
            return Ok(None);
        };
        let fork = SessionId::new();
        let target = fork.to_string();
        let now = Store::now();
        tx.execute("INSERT INTO chat_sessions(id,workspace_id,title,created_at,updated_at) VALUES (?1,?2,?3,?4,?4)",
            params![&target,workspace.to_string(),format!("分支 · {}",title.trim_start_matches("分支 · ").chars().take(64).collect::<String>()),now])?;
        {
            let mut q = tx.prepare(
                "SELECT id FROM chat_messages WHERE session_id=?1 AND role IN ('user','assistant')
                AND (created_at<?2 OR (created_at=?2 AND rowid<=?3)) ORDER BY created_at,rowid",
            )?;
            let mut rows = q.query(params![&source, ts, if include { row } else { row - 1 }])?;
            while let Some(r) = rows.next()? {
                let original: String = r.get(0)?;
                let new_id = MessageId::new();
                if marker.as_ref() == Some(&original) {
                    copied_marker = Some(new_id);
                }
                let new = new_id.to_string();
                tx.execute(
                    "INSERT INTO chat_messages(id,session_id,role,content,model,created_at)
                    SELECT ?,?,role,content,model,created_at FROM chat_messages WHERE id=?",
                    params![new, target, original],
                )?;
                tx.execute(
                    "INSERT INTO chat_attachment_previews(message_id,ordinal,name,png)
                    SELECT ?,ordinal,name,png FROM chat_attachment_previews WHERE message_id=?",
                    params![new, original],
                )?;
            }
        }
        tx.commit()?;
        Ok(Some((fork, copied_marker)))
    }
    pub fn save_previews(&self, message: MessageId, items: &[Preview]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        ensure!(items.len() <= 8, "附件数量过多");
        let mut db = self.open()?;
        let tx = db.transaction()?;
        for (index, item) in items.iter().enumerate() {
            ensure!(
                item.name.len() <= 1024 && item.png.len() <= 65536,
                "附件预览过大"
            );
            tx.execute("INSERT INTO chat_attachment_previews(message_id,ordinal,name,png) VALUES (?,?,?,?)",
                params![message.to_string(),index,item.name,item.png])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn previews(&self, id: SessionId) -> Result<HashMap<MessageId, Vec<Preview>>> {
        let db = self.open()?;
        let mut q=db.prepare("SELECT p.message_id,p.name,p.png FROM chat_attachment_previews p JOIN chat_messages m ON m.id=p.message_id
            WHERE m.session_id=? AND length(p.png)<=65536 AND length(p.name)<=1024
            ORDER BY m.created_at DESC,m.rowid DESC,p.ordinal LIMIT 256")?;
        let mut rows = q.query([id.to_string()])?;
        let mut out = HashMap::new();
        while let Some(r) = rows.next()? {
            out.entry(r.get::<_, String>(0)?.parse()?)
                .or_insert_with(Vec::new)
                .push(Preview {
                    name: r.get(1)?,
                    png: r.get(2)?,
                });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidebar_fork_requires_saved_messages_in_its_workspace() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Store::new(dir.path().join("fork.db"));
        db.init()?;
        let space = db.default_workspace()?.id;
        let other = db.save_workspace(None, "other")?;
        let id = db.create_session(space, None)?.id;
        assert!(db.fork_session(space, id, None)?.is_none());
        db.append_message(id, "work_plan", "do not replay", "")?;
        assert!(db.fork_session(space, id, None)?.is_none());
        db.append_message(id, "user", "saved", "")?;
        assert!(db.fork_session(other, id, None)?.is_none());
        assert!(db.list_sessions(other)?.is_empty());
        assert_eq!(db.list_sessions(space)?.len(), 1);
        let (fork, _) = db.fork_session(space, id, None)?.unwrap();
        db.delete_session(id)?;
        assert!(db.fork_session(space, id, None)?.is_none());
        let copied = db.list_messages(fork)?;
        assert_eq!(copied.len(), 1);
        assert_eq!(copied[0].content, "saved");
        Ok(())
    }

    #[test]
    fn workspace_branch_scopes_history_previews_and_grants() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Store::new(dir.path().join("test.db"));
        db.init()?;
        let a = db.default_workspace()?.id;
        let b = db.save_workspace(None, "A second space")?;
        assert!(db.save_workspace(None, "A SECOND SPACE").is_err());
        db.save_workspace(Some(b), "Renamed")?;
        assert_eq!(db.workspaces()?.len(), 2);
        let session = db.create_session(a, None)?.id;
        let m = db
            .append_request(MessageId::new(), session, "hello", Some("full"))?
            .id;
        db.save_previews(
            m,
            &[Preview {
                name: "photo.png".into(),
                png: vec![],
            }],
        )?;
        db.append_message(session, "work_plan", "pending", "")?;
        let reply = db.append_message(session, "assistant", "first", "test")?;
        db.append_message(session, "user", "later", "")?;
        assert!(db.fork_chat(b, session, m, true, None).is_err());
        let (fork, marker) = db.fork_chat(a, session, reply.id, true, Some(reply.id))?;
        assert_eq!(db.workspace_for_session(fork)?.unwrap().id, a);
        assert!(db.list_sessions(b)?.is_empty());
        let messages = db.list_messages(fork)?;
        assert_eq!(messages.len(), 2);
        assert_ne!(messages[0].id, m);
        assert_eq!(marker, Some(messages[1].id));
        assert_ne!(marker, Some(reply.id));
        assert!(db.request_labels(fork)?.is_empty());
        let (retry, marker) = db.fork_chat(a, session, m, false, Some(reply.id))?;
        assert!(marker.is_none());
        assert!(db.list_messages(retry)?.is_empty());
        db.delete_session(session)?;
        assert_eq!(db.previews(fork)?[&messages[0].id][0].name, "photo.png");
        Ok(())
    }
}
