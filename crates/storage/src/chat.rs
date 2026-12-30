//! Workspaces, chat sessions and ordered chat messages.

use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use rust_ops_common::ids::{MessageId, SessionId, WorkspaceId};

use crate::store::Store;
use rust_ops_common::events::AgentToolStep;

/// Default workspace name created on first launch.
pub const DEFAULT_WORKSPACE_NAME: &str = "默认工作区";
/// Default title of a fresh chat session; replaced by the first user message.
pub const DEFAULT_SESSION_TITLE: &str = "新对话";

/// A workspace groups sessions and (later) servers/memories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    /// Workspace identifier.
    pub id: WorkspaceId,
    /// Display name.
    pub name: String,
    /// Creation timestamp (milliseconds).
    pub created_at: i64,
    /// Last update timestamp (milliseconds).
    pub updated_at: i64,
}

/// One chat conversation inside a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSessionRecord {
    /// Session identifier.
    pub id: SessionId,
    /// Owning workspace.
    pub workspace_id: WorkspaceId,
    /// Display title; auto-derived from the first user message.
    pub title: String,
    /// Creation timestamp (milliseconds).
    pub created_at: i64,
    /// Last activity timestamp (milliseconds).
    pub updated_at: i64,
}

/// One persisted chat message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessageRecord {
    /// Message identifier.
    pub id: MessageId,
    /// Owning session.
    pub session_id: SessionId,
    /// `user` or `assistant`.
    pub role: String,
    /// Message body.
    pub content: String,
    /// Model that produced an assistant message (empty for user messages).
    pub model: String,
    /// Creation timestamp (milliseconds).
    pub created_at: i64,
}

/// One recent visible message per conversation. No draft, command output or
/// attached file content is included in search results.
#[derive(Debug)]
pub struct MessageHit {
    pub session: SessionId,
    pub message: MessageId,
    pub excerpt: String,
}

impl Store {
    /// Search the active workspace using the session and chronological message
    /// indexes. Return a bounded snippet instead of loading every conversation.
    pub fn search_chat_messages(
        &self,
        workspace: WorkspaceId,
        query: &str,
    ) -> Result<Vec<MessageHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.open()?;
        let mut stmt = db.prepare(
            "SELECT s.id, m.id,
                substr(m.content, max(1, instr(lower(m.content), lower(?2)) - 16), 144),
                instr(lower(m.content), lower(?2)) > 17
             FROM chat_sessions s
             JOIN chat_messages m ON m.rowid = (
                SELECT h.rowid FROM chat_messages h
                WHERE h.session_id = s.id AND h.role IN ('user','assistant')
                  AND instr(lower(h.content), lower(?2)) > 0
                  AND (instr(h.content, ?3) = 0 OR
                       instr(lower(h.content), lower(?2)) + length(?2) <= instr(h.content, ?3))
                ORDER BY h.created_at DESC, h.rowid DESC LIMIT 1
             )
             WHERE s.workspace_id = ?1
             ORDER BY s.updated_at DESC, s.rowid DESC LIMIT 80",
        )?;
        let boundary = "\n\n--- 附件 · ";
        let mut rows = stmt.query(params![workspace.to_string(), query, boundary])?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next()? {
            let raw: String = row.get(2)?;
            let text = raw
                .split(boundary)
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            hits.push(MessageHit {
                session: row.get::<_, String>(0)?.parse()?,
                message: row.get::<_, String>(1)?.parse()?,
                excerpt: if row.get::<_, bool>(3)? {
                    format!("…{text}")
                } else {
                    text
                },
            });
        }
        Ok(hits)
    }
}

impl Store {
    /// Returns the first workspace, creating the default workspace if none
    /// exists yet.
    pub fn default_workspace(&self) -> Result<WorkspaceRecord> {
        let conn = self.open()?;
        let existing = conn
            .query_row(
                "SELECT id, name, created_at, updated_at FROM workspaces
                 ORDER BY created_at ASC, rowid ASC LIMIT 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;

        if let Some((id, name, created_at, updated_at)) = existing {
            let id = id.parse::<WorkspaceId>().context("无效的工作区 ID")?;
            return Ok(WorkspaceRecord {
                id,
                name,
                created_at,
                updated_at,
            });
        }

        let now = Store::now();
        let id = WorkspaceId::new();
        conn.execute(
            "INSERT INTO workspaces (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![id.to_string(), DEFAULT_WORKSPACE_NAME, now],
        )?;
        Ok(WorkspaceRecord {
            id,
            name: DEFAULT_WORKSPACE_NAME.to_owned(),
            created_at: now,
            updated_at: now,
        })
    }

    /// Creates a session. An empty title falls back to the default title.
    pub fn create_session(
        &self,
        workspace_id: WorkspaceId,
        title: Option<&str>,
    ) -> Result<ChatSessionRecord> {
        let now = Store::now();
        let id = SessionId::new();
        let title = title
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_SESSION_TITLE);
        let conn = self.open()?;
        conn.execute(
            "INSERT INTO chat_sessions (id, workspace_id, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![id.to_string(), workspace_id.to_string(), title, now],
        )?;
        Ok(ChatSessionRecord {
            id,
            workspace_id,
            title: title.to_owned(),
            created_at: now,
            updated_at: now,
        })
    }

    /// Lists sessions newest-active first.
    pub fn list_sessions(&self, workspace_id: WorkspaceId) -> Result<Vec<ChatSessionRecord>> {
        let conn = self.open()?;
        let mut statement = conn.prepare(
            "SELECT id, workspace_id, title, created_at, updated_at FROM chat_sessions
             WHERE workspace_id = ?1 ORDER BY updated_at DESC, rowid DESC",
        )?;
        let rows = statement.query_map(params![workspace_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let mut sessions = Vec::new();
        for row in rows {
            let (id, workspace, title, created_at, updated_at) = row?;
            sessions.push(ChatSessionRecord {
                id: id.parse().context("无效的会话 ID")?,
                workspace_id: workspace.parse().context("无效的工作区 ID")?,
                title,
                created_at,
                updated_at,
            });
        }
        Ok(sessions)
    }

    /// Renames a session to a non-empty trimmed title.
    pub fn rename_session(&self, id: SessionId, title: &str) -> Result<bool> {
        let title = title.trim();
        if title.is_empty() {
            anyhow::bail!("会话标题不能为空");
        }
        let conn = self.open()?;
        let affected = conn.execute(
            "UPDATE chat_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, Store::now(), id.to_string()],
        )?;
        Ok(affected > 0)
    }

    /// Deletes a session and all its messages (explicit cascade).
    pub fn delete_session(&self, id: SessionId) -> Result<bool> {
        let conn = self.open()?;
        conn.execute(
            "DELETE FROM chat_messages WHERE session_id = ?1",
            params![id.to_string()],
        )?;
        let affected = conn.execute(
            "DELETE FROM chat_sessions WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(affected > 0)
    }

    /// Loads all messages of a session in chronological order.
    pub fn list_messages(&self, session_id: SessionId) -> Result<Vec<ChatMessageRecord>> {
        let conn = self.open()?;
        let mut statement = conn.prepare(
            "SELECT id, session_id, role, content, model, created_at FROM chat_messages
             WHERE session_id = ?1 ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = statement.query_map(params![session_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut messages = Vec::new();
        for row in rows {
            let (id, session, role, content, model, created_at) = row?;
            messages.push(ChatMessageRecord {
                id: id.parse().context("无效的消息 ID")?,
                session_id: session.parse().context("无效的会话 ID")?,
                role,
                content,
                model,
                created_at,
            });
        }
        Ok(messages)
    }

    /// Appends a message with a freshly generated identifier.
    pub fn append_message(
        &self,
        session_id: SessionId,
        role: &str,
        content: &str,
        model: &str,
    ) -> Result<ChatMessageRecord> {
        self.append_message_with_id(MessageId::new(), session_id, role, content, model)
    }

    /// Appends a message with a caller-provided identifier (used for streamed
    /// assistant replies whose ID is already known by the UI).
    pub fn append_message_with_id(
        &self,
        id: MessageId,
        session_id: SessionId,
        role: &str,
        content: &str,
        model: &str,
    ) -> Result<ChatMessageRecord> {
        self.append_record(id, session_id, role, content, model, None)
    }

    /// Store the sent message and the permission label observed at dispatch atomically.
    pub fn append_request(
        &self,
        id: MessageId,
        session_id: SessionId,
        content: &str,
        access: Option<&str>,
    ) -> Result<ChatMessageRecord> {
        self.append_record(id, session_id, "user", content, "", access)
    }

    /// History labels only. Never use these to authorize an operation.
    pub fn request_labels(
        &self,
        session_id: SessionId,
    ) -> Result<std::collections::HashMap<MessageId, String>> {
        let conn = self.open()?;
        let mut stmt=conn.prepare("SELECT m.id, a.mode FROM chat_messages m JOIN chat_request_access a ON a.message_id=m.id WHERE m.session_id=?1 AND m.role='user'")?;
        let rows = stmt.query_map([session_id.to_string()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut labels = std::collections::HashMap::new();
        for row in rows {
            let (id, label) = row?;
            if let Ok(id) = id.parse() {
                labels.insert(id, label);
            }
        }
        Ok(labels)
    }

    fn append_record(
        &self,
        id: MessageId,
        session_id: SessionId,
        role: &str,
        content: &str,
        model: &str,
        access: Option<&str>,
    ) -> Result<ChatMessageRecord> {
        let role = role.trim();
        if role.is_empty() {
            anyhow::bail!("消息角色不能为空");
        }
        let now = Store::now();
        let mut db = self.open()?;
        let conn = db.transaction()?;
        conn.execute(
            "INSERT INTO chat_messages (id, session_id, role, content, model, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id.to_string(),
                session_id.to_string(),
                role,
                content,
                model,
                now
            ],
        )?;
        conn.execute(
            "UPDATE chat_sessions SET updated_at = ?1 WHERE id = ?2",
            params![now, session_id.to_string()],
        )?;
        if role == "user" {
            self.auto_title(&conn, session_id, content)?;
        }
        if let Some(mode) = access {
            conn.execute(
                "INSERT INTO chat_request_access (message_id, mode) VALUES (?1,?2)",
                params![id.to_string(), mode],
            )?;
        }
        conn.commit()?;
        Ok(ChatMessageRecord {
            id,
            session_id,
            role: role.to_owned(),
            content: content.to_owned(),
            model: model.to_owned(),
            created_at: now,
        })
    }

    /// Persists the visible agent tool steps for one assistant message.
    pub fn save_message_steps(
        &self,
        message_id: MessageId,
        session_id: SessionId,
        steps: &[AgentToolStep],
    ) -> Result<()> {
        let conn = self.open()?;
        let payload = serde_json::to_string(steps)?;
        conn.execute(
            "INSERT INTO chat_message_steps (message_id, session_id, steps_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(message_id) DO UPDATE SET
                steps_json = excluded.steps_json,
                updated_at = excluded.updated_at",
            params![
                message_id.to_string(),
                session_id.to_string(),
                payload,
                Store::now()
            ],
        )?;
        Ok(())
    }

    /// Resolve one lost terminal event. Bind both halves of the receipt to its
    /// original session and avoid loading the entire conversation during resync.
    pub fn reply_receipt(
        &self,
        session: SessionId,
        id: MessageId,
    ) -> Result<Option<(ChatMessageRecord, Vec<AgentToolStep>)>> {
        let conn = self.open()?;
        let row = conn.query_row(
            "SELECT m.role, m.content, m.model, m.created_at, t.steps_json
             FROM chat_messages m LEFT JOIN chat_message_steps t
             ON t.session_id=m.session_id AND t.message_id=m.id
             WHERE m.session_id=?1 AND m.id=?2 AND m.role IN ('assistant','work_failed','work_stopped')",
            params![session.to_string(), id.to_string()],
            |r| Ok((ChatMessageRecord {id,session_id:session,role:r.get(0)?,content:r.get(1)?,
                model:r.get(2)?,created_at:r.get(3)?}, r.get::<_, Option<String>>(4)?)),
        ).optional()?;
        row.map(|(record, raw)| {
            let steps = raw
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?
                .unwrap_or_default();
            Ok((record, steps))
        })
        .transpose()
    }

    /// Loads persisted agent tool steps for all messages of a session.
    pub fn list_message_steps(
        &self,
        session_id: SessionId,
    ) -> Result<std::collections::HashMap<MessageId, Vec<AgentToolStep>>> {
        let conn = self.open()?;
        let mut statement = conn.prepare(
            "SELECT message_id, steps_json FROM chat_message_steps WHERE session_id = ?1",
        )?;
        let rows = statement.query_map(params![session_id.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut map = std::collections::HashMap::new();
        for row in rows {
            let (id, payload) = row?;
            let Ok(message_id) = id.parse::<MessageId>() else {
                continue;
            };
            let steps: Vec<AgentToolStep> = serde_json::from_str(&payload).unwrap_or_default();
            map.insert(message_id, steps);
        }
        Ok(map)
    }

    fn auto_title(
        &self,
        conn: &rusqlite::Connection,
        session_id: SessionId,
        content: &str,
    ) -> Result<()> {
        let current: Option<String> = conn
            .query_row(
                "SELECT title FROM chat_sessions WHERE id = ?1",
                params![session_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(current) = current else {
            return Ok(());
        };
        let is_default =
            current.trim().is_empty() || current == DEFAULT_SESSION_TITLE || current == "New chat";
        if !is_default {
            return Ok(());
        }
        let title = derive_title(content);
        if title.is_empty() {
            return Ok(());
        }
        conn.execute(
            "UPDATE chat_sessions SET title = ?1 WHERE id = ?2",
            params![title, session_id.to_string()],
        )?;
        Ok(())
    }
}

fn derive_title(content: &str) -> String {
    let first_line = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut title: String = first_line.chars().take(28).collect();
    if first_line.chars().count() > 28 {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::new(dir.path().join("rust-ops.db"));
        store.init().expect("init");
        (dir, store)
    }

    #[test]
    fn message_search_is_scoped_literal_and_returns_latest_visible_hit() -> Result<()> {
        let (_dir, store) = test_store();
        let w = store.default_workspace()?.id;
        let first = store.create_session(w, None)?.id;
        let second = store.create_session(w, None)?.id;
        store.append_message(first, "user", "check abc100%_发布", "")?;
        let latest = store.append_message(first, "assistant", "中文".repeat(70).as_str(), "")?;
        let hit = store.append_message(
            first,
            "assistant",
            &format!(
                "{} ABC100%_发布\n\n--- 附件 · a ---\nsecret",
                "字".repeat(30)
            ),
            "",
        )?;
        store.append_message(second, "tool", "abc100%_发布", "")?;
        store.append_message(
            second,
            "user",
            "abc100X_发布\n\n--- 附件 · b ---\nabc100%_发布",
            "",
        )?;
        let hits = store.search_chat_messages(w, " abc100%_发布 ")?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message, hit.id);
        assert!(hits[0].excerpt.starts_with('…'));
        assert!(!hits[0].excerpt.contains("secret"));
        assert_eq!(store.search_chat_messages(w, "中文")?[0].message, latest.id);
        assert!(store.search_chat_messages(w, "secret")?.is_empty());
        assert!(store
            .search_chat_messages(WorkspaceId::new(), "发布")?
            .is_empty());
        assert!(store.search_chat_messages(w, "   ")?.is_empty());
        Ok(())
    }

    #[test]
    fn default_workspace_is_created_once() {
        let (_dir, store) = test_store();
        let first = store.default_workspace().expect("workspace");
        let second = store.default_workspace().expect("workspace");
        assert_eq!(first.id, second.id);
        assert_eq!(first.name, DEFAULT_WORKSPACE_NAME);
    }

    #[test]
    fn sessions_and_messages_round_trip_with_auto_title() {
        let (_dir, store) = test_store();
        let workspace = store.default_workspace().expect("workspace");
        let old = store
            .create_session(workspace.id, None)
            .expect("create old");
        let new = store
            .create_session(workspace.id, Some("已命名"))
            .expect("create new");
        assert_eq!(old.title, DEFAULT_SESSION_TITLE);

        store
            .append_message(old.id, "user", "检查 nginx 配置\n第二行", "")
            .expect("append user");
        let reply = store
            .append_message(old.id, "assistant", "好的", "test-model")
            .expect("append assistant");
        assert_eq!(reply.model, "test-model");

        let messages = store.list_messages(old.id).expect("messages");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "user");
        assert_eq!(messages[1].content, "好的");

        let sessions = store.list_sessions(workspace.id).expect("sessions");
        assert_eq!(sessions.len(), 2);
        assert!(sessions
            .iter()
            .any(|session| session.title == "检查 nginx 配置"));
        assert!(sessions.iter().any(|session| session.title == "已命名"));
        assert!(sessions.iter().any(|session| session.id == new.id));
    }

    #[test]
    fn rename_and_delete_session_remove_messages() {
        let (_dir, store) = test_store();
        let workspace = store.default_workspace().expect("workspace");
        let session = store.create_session(workspace.id, None).expect("create");
        store
            .append_message(session.id, "user", "hello", "")
            .expect("append");
        assert!(store.rename_session(session.id, "   ").is_err());
        assert!(store.rename_session(session.id, "重命名").expect("rename"));
        assert!(store.delete_session(session.id).expect("delete"));
        assert!(store
            .list_messages(session.id)
            .expect("messages")
            .is_empty());
        assert!(store
            .list_sessions(workspace.id)
            .expect("sessions")
            .is_empty());
    }

    #[test]
    fn message_steps_round_trip_and_cascade_with_message() {
        use rust_ops_common::events::AgentToolStatus;
        use rust_ops_common::ids::ToolCallId;
        let (_dir, store) = test_store();
        let workspace = store.default_workspace().expect("workspace");
        let session = store.create_session(workspace.id, None).expect("create");
        let message_id = MessageId::new();
        store
            .append_message_with_id(message_id, session.id, "assistant", "done", "m")
            .expect("append");
        let steps = vec![AgentToolStep {
            context: None,
            content_offset: 0,
            elapsed_ms: None,
            step_id: ToolCallId::new(),
            tool: "run_command".to_owned(),
            summary: "ps aux".to_owned(),
            status: AgentToolStatus::Succeeded,
            output: "ok".to_owned(),
        }];
        store
            .save_message_steps(message_id, session.id, &steps)
            .expect("save steps");
        let loaded = store.list_message_steps(session.id).expect("list");
        assert_eq!(loaded.get(&message_id), Some(&steps));
        store.delete_session(session.id).expect("delete");
        let remaining = store.list_message_steps(session.id).expect("list");
        assert!(remaining.is_empty());
    }

    #[test]
    fn append_with_known_message_id_is_ordered() {
        let (_dir, store) = test_store();
        let workspace = store.default_workspace().expect("workspace");
        let session = store.create_session(workspace.id, None).expect("create");
        let reply_id = MessageId::new();
        store
            .append_message_with_id(reply_id, session.id, "assistant", "done", "m")
            .expect("append");
        let messages = store.list_messages(session.id).expect("messages");
        assert_eq!(messages[0].id, reply_id);
    }
}
