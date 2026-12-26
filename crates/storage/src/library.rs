//! Local projections for the original Extreme memory and MCP management pages.
use crate::Store;
use anyhow::{ensure, Result};
use rusqlite::params;

#[derive(Clone, Debug)]
pub struct Memory {
    pub id: String,
    pub title: String,
    pub content: String,
    pub updated: i64,
}

pub enum MemoryAction {
    List,
    Save {
        existing: Option<(String, i64)>,
        title: String,
        content: String,
    },
    Delete(String, i64),
}

#[derive(Debug)]
pub struct ConnectionSummary {
    pub name: String,
    pub transport: String,
    pub tools: usize,
}

impl Store {
    /// Manual entries only. Server and conversation records keep their original scope.
    pub fn user_memories(&self, action: MemoryAction) -> Result<Vec<Memory>> {
        let mut db = self.open()?;
        let tx = db.transaction()?;
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            ["extreme_memories"],
            |r| r.get::<_, bool>(0),
        )? {
            if matches!(action, MemoryAction::List) {
                return Ok(Vec::new());
            }
            tx.execute_batch("CREATE TABLE extreme_memories(
                id TEXT PRIMARY KEY NOT NULL, scope TEXT NOT NULL, server_id TEXT, workspace_id TEXT,
                content TEXT NOT NULL, source TEXT NOT NULL, updated_at INTEGER NOT NULL, title TEXT NOT NULL DEFAULT ''
            )")?;
        }
        match action {
            MemoryAction::List => {}
            MemoryAction::Save {
                existing,
                title,
                content,
            } => {
                let title = title.trim();
                let content = content.trim();
                ensure!(
                    !content.is_empty()
                        && content.chars().count() <= 800
                        && title.chars().count() <= 120,
                    "invalid length"
                );
                let text = format!("{title} {content}").to_lowercase();
                ensure!(
                    ![
                        "password",
                        "passwd",
                        "api_key",
                        "api-key",
                        "api key",
                        "secret",
                        "private key",
                        "authorization:",
                        "密码",
                        "密钥",
                        "私钥",
                        "口令",
                        "token=",
                        "bearer "
                    ]
                    .iter()
                    .any(|word| text.contains(word)),
                    "sensitive"
                );
                if let Some((id, updated)) = existing {
                    ensure!(tx.execute("UPDATE extreme_memories SET title=?1,content=?2,updated_at=max(updated_at+1,?3)
                        WHERE id=?4 AND scope='global' AND source='user' AND updated_at=?5",params![title,content,Self::now(),id,updated])?==1,"changed");
                } else {
                    tx.execute(
                        "INSERT INTO extreme_memories(id,scope,title,content,source,updated_at)
                        VALUES(lower(hex(randomblob(16))),'global',?1,?2,'user',?3)",
                        params![title, content, Self::now()],
                    )?;
                }
            }
            MemoryAction::Delete(id, updated) => {
                ensure!(tx.execute("DELETE FROM extreme_memories WHERE scope='global' AND source='user' AND id=?1 AND updated_at=?2",params![id,updated])?==1,"changed");
            }
        }
        let rows = {
            let mut stmt=tx.prepare("SELECT id,title,content,updated_at FROM extreme_memories WHERE scope='global' AND source='user' ORDER BY updated_at DESC,id LIMIT 2000")?;
            let result = stmt
                .query_map([], |r| {
                    Ok(Memory {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        content: r.get(2)?,
                        updated: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            result
        };
        tx.commit()?;
        Ok(rows)
    }

    pub fn mcp_summaries(&self) -> Result<Vec<ConnectionSummary>> {
        let db = self.open()?;
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            ["mcp_servers"],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(Vec::new());
        }
        let mut stmt=db.prepare("SELECT json_extract(payload_json,'$.name'),json_extract(payload_json,'$.transport'),
            coalesce(json_array_length(payload_json,'$.tools'),0) FROM mcp_servers ORDER BY updated_at DESC")?;
        let rows = stmt
            .query_map([], |row| {
                Ok(ConnectionSummary {
                    name: row.get(0)?,
                    transport: row.get(1)?,
                    tools: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_edits_check_revision_and_never_include_server_records() {
        let dir = tempfile::tempdir().unwrap();
        let db = Store::new(dir.path().join("test.db"));
        db.init().unwrap();
        let save = |existing| {
            db.user_memories(MemoryAction::Save {
                existing,
                title: "note".into(),
                content: "hello".into(),
            })
        };
        let m = save(None).unwrap().remove(0);
        db.open().unwrap().execute("INSERT INTO extreme_memories VALUES('s','server','id',NULL,'specific','user',0,'')",[]).unwrap();
        let current = save(Some((m.id.clone(), m.updated))).unwrap().remove(0);
        assert!(db
            .user_memories(MemoryAction::Delete(m.id, m.updated))
            .is_err());
        assert!(db
            .user_memories(MemoryAction::Delete(current.id, current.updated))
            .unwrap()
            .is_empty());
        assert_eq!(
            db.open()
                .unwrap()
                .query_row("SELECT count(*) FROM extreme_memories", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(db
            .user_memories(MemoryAction::Save {
                existing: None,
                title: "".into(),
                content: "password".into()
            })
            .is_err());
    }
}
