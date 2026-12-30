//! Database file handle, schema and migrations.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::Connection;

/// Current schema version stored in `PRAGMA user_version`.
pub const SCHEMA_VERSION: u32 = 3;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL,
    title TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (workspace_id) REFERENCES workspaces (id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_chat_sessions_workspace
    ON chat_sessions (workspace_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS chat_messages (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    model TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES chat_sessions (id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_chat_messages_session
    ON chat_messages (session_id, created_at);

-- Display-only provenance. This table never restores a permission grant.
CREATE TABLE IF NOT EXISTS chat_request_access (
    message_id TEXT PRIMARY KEY NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    mode TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_attachment_previews (
    message_id TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    name TEXT NOT NULL,
    png BLOB NOT NULL,
    PRIMARY KEY(message_id,ordinal)
);

CREATE TABLE IF NOT EXISTS chat_message_steps (
    message_id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL,
    steps_json TEXT NOT NULL DEFAULT '[]',
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (message_id) REFERENCES chat_messages (id) ON DELETE CASCADE,
    FOREIGN KEY (session_id) REFERENCES chat_sessions (id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_chat_message_steps_session
    ON chat_message_steps (session_id);

CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    host TEXT NOT NULL,
    port INTEGER NOT NULL DEFAULT 22,
    username TEXT NOT NULL,
    group_name TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL DEFAULT '[]',
    favorite INTEGER NOT NULL DEFAULT 0,
    credential_type TEXT NOT NULL DEFAULT 'password',
    credential_ref TEXT,
    proxy_jump_id TEXT,
    last_connected_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS server_host_keys (
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    key_type TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (host, port)
);

-- Short-lived observations only. No command, arguments, output or access grant.
-- Additive cache, safe to lose or ignore with an older version of this client.
CREATE TABLE IF NOT EXISTS server_tool_observations (
    server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    scope BLOB NOT NULL,
    tool TEXT NOT NULL,
    path TEXT,
    version TEXT,
    missing INTEGER NOT NULL,
    observed_at INTEGER NOT NULL,
    PRIMARY KEY(server_id, scope, tool)
);

CREATE TABLE IF NOT EXISTS ai_providers (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    base_url TEXT NOT NULL,
    model TEXT NOT NULL,
    api_key_ref TEXT,
    allow_insecure_http INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
"#;

/// Path-based SQLite store. Cheap to clone and share across threads.
#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    /// Creates a store bound to `path` (the file is created by [`Self::init`]).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Database file location.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Current wall-clock timestamp in milliseconds.
    pub fn now() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    /// Opens a connection with foreign keys enabled and a bounded busy timeout.
    pub fn open(&self) -> Result<Connection> {
        let conn = Connection::open(&self.path)
            .with_context(|| format!("无法打开数据库 {}", self.path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(conn)
    }

    /// Creates the parent directory, applies the schema and upgrades the
    /// database in place when the stored version is older.
    pub fn init(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("无法创建数据库目录 {}", parent.display()))?;
        }
        let conn = self.open()?;
        let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            anyhow::bail!(
                "数据库版本 {version} 高于当前支持的版本 {SCHEMA_VERSION}，请使用更新的应用打开"
            );
        }
        // WAL is persistent. Set it once, before migrations, never on every read.
        if !self.path.to_string_lossy().starts_with(r"\\") {
            // Some file systems only support the original rollback journal.
            let _ = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0));
        }
        conn.execute_batch(SCHEMA_SQL)?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS mcp_servers(id TEXT PRIMARY KEY NOT NULL,payload_json TEXT NOT NULL,updated_at INTEGER NOT NULL)")?;
        if version < 2 {
            ensure_column(
                &conn,
                "servers",
                "credential_type",
                "TEXT NOT NULL DEFAULT 'password'",
            )?;
            ensure_column(&conn, "servers", "credential_ref", "TEXT")?;
            ensure_column(&conn, "servers", "proxy_jump_id", "TEXT")?;
            ensure_column(&conn, "servers", "last_connected_at", "INTEGER")?;
        }
        if version < SCHEMA_VERSION {
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(())
    }

    /// Returns the stored schema version.
    pub fn schema_version(&self) -> Result<u32> {
        let conn = self.open()?;
        Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }
}

fn ensure_column(conn: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    let mut statement = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|name| name == column);
    drop(statement);
    if !exists {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_is_idempotent_and_sets_schema_version() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::new(dir.path().join("nested").join("rust-ops.db"));
        store.init().expect("first init");
        assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
        assert_eq!(
            store
                .open()
                .unwrap()
                .query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
        store.init().expect("second init");
        assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
    }

    #[test]
    fn newer_database_version_is_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::new(dir.path().join("rust-ops.db"));
        store.init().expect("init");
        store
            .open()
            .expect("open")
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .expect("bump version");
        assert!(store.init().is_err());
    }
}
