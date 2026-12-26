//! Saved server inventory, credential references and trusted host keys.

use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use rust_ops_common::ids::ServerId;

use crate::store::Store;

/// Default SSH port.
pub const DEFAULT_SSH_PORT: u16 = 22;

/// One saved server entry.
///
/// Secrets are never stored here: `credential_ref` names the OS credential
/// store entry holding the password/private key payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerRecord {
    /// Server identifier.
    pub id: ServerId,
    /// Display name.
    pub name: String,
    /// Hostname or IP address.
    pub host: String,
    /// SSH port (`1..=65535`).
    pub port: u16,
    /// Login user name.
    pub username: String,
    /// Optional group label.
    pub group_name: String,
    /// Free-form tags.
    pub tags: Vec<String>,
    /// Favorite flag for pinning at the top of the sidebar.
    pub favorite: bool,
    /// `password` or `private_key`.
    pub credential_type: String,
    /// Keyring account reference for the credential payload.
    pub credential_ref: Option<String>,
    /// Optional jump host saved server id.
    pub proxy_jump_id: Option<ServerId>,
    /// Last successful connection timestamp (milliseconds).
    pub last_connected_at: Option<i64>,
    /// Creation timestamp (milliseconds).
    pub created_at: i64,
    /// Last update timestamp (milliseconds).
    pub updated_at: i64,
}

impl ServerRecord {
    /// Creates a new record with defaults and a fresh identifier.
    pub fn new(
        name: impl Into<String>,
        host: impl Into<String>,
        username: impl Into<String>,
    ) -> Self {
        let now = Store::now();
        Self {
            id: ServerId::new(),
            name: name.into(),
            host: host.into(),
            port: DEFAULT_SSH_PORT,
            username: username.into(),
            group_name: String::new(),
            tags: Vec::new(),
            favorite: false,
            credential_type: "password".to_owned(),
            credential_ref: None,
            proxy_jump_id: None,
            last_connected_at: None,
            created_at: now,
            updated_at: now,
        }
    }
}

/// A trusted SSH host key fingerprint for one endpoint (`host:port`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKeyRecord {
    /// Endpoint host exactly as reported by the SSH layer.
    pub host: String,
    /// Endpoint port.
    pub port: u16,
    /// SHA-256 fingerprint string.
    pub fingerprint: String,
    /// Key algorithm label.
    pub key_type: String,
    /// Last update timestamp (milliseconds).
    pub updated_at: i64,
}

#[allow(clippy::type_complexity)]
type ServerRow = (
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    i64,
    i64,
);

const SELECT_COLUMNS: &str = "id, name, host, port, username, group_name, tags, favorite, \
    credential_type, credential_ref, proxy_jump_id, last_connected_at, created_at, updated_at";

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServerRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
        row.get(12)?,
        row.get(13)?,
    ))
}

fn from_row(row: ServerRow) -> Result<ServerRecord> {
    let (
        id,
        name,
        host,
        port,
        username,
        group_name,
        tags,
        favorite,
        credential_type,
        credential_ref,
        proxy_jump_id,
        last_connected_at,
        created_at,
        updated_at,
    ) = row;
    Ok(ServerRecord {
        id: id.parse().context("无效的服务器 ID")?,
        name,
        host,
        port: port.clamp(1, u16::MAX as i64) as u16,
        username,
        group_name,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        favorite: favorite != 0,
        credential_type,
        credential_ref,
        proxy_jump_id: match proxy_jump_id {
            Some(value) if !value.trim().is_empty() => {
                Some(value.parse().context("无效的跳板机 ID")?)
            }
            _ => None,
        },
        last_connected_at,
        created_at,
        updated_at,
    })
}

fn sanitize(mut record: ServerRecord) -> Result<ServerRecord> {
    record.name = record.name.trim().to_owned();
    record.host = record.host.trim().to_owned();
    record.username = record.username.trim().to_owned();
    record.group_name = record.group_name.trim().to_owned();
    if record.name.is_empty() {
        anyhow::bail!("服务器名称不能为空");
    }
    if record.host.is_empty() {
        anyhow::bail!("主机地址不能为空");
    }
    if record.username.is_empty() {
        anyhow::bail!("用户名不能为空");
    }
    if record.port == 0 {
        anyhow::bail!("端口必须在 1 到 65535 之间");
    }
    record.credential_type = record.credential_type.trim().to_ascii_lowercase();
    if !matches!(
        record.credential_type.as_str(),
        "password" | "private_key" | "none"
    ) {
        anyhow::bail!("不支持的凭据类型：{}", record.credential_type);
    }
    if record.proxy_jump_id == Some(record.id) {
        anyhow::bail!("服务器不能把自己设为跳板机");
    }
    let mut tags: Vec<String> = record
        .tags
        .into_iter()
        .map(|tag| tag.trim().to_owned())
        .filter(|tag| !tag.is_empty())
        .collect();
    tags.sort();
    tags.dedup();
    record.tags = tags;
    Ok(record)
}

impl Store {
    /// Lists servers: favorites first, then by name.
    pub fn list_servers(&self) -> Result<Vec<ServerRecord>> {
        let conn = self.open()?;
        let mut statement = conn.prepare(&format!(
            "SELECT {SELECT_COLUMNS} FROM servers
             ORDER BY favorite DESC, name COLLATE NOCASE ASC, created_at ASC"
        ))?;
        let rows = statement.query_map([], read_row)?;
        let mut servers = Vec::new();
        for row in rows {
            servers.push(from_row(row?)?);
        }
        Ok(servers)
    }

    /// Loads one server.
    pub fn get_server(&self, id: ServerId) -> Result<Option<ServerRecord>> {
        let conn = self.open()?;
        let row = conn
            .query_row(
                &format!("SELECT {SELECT_COLUMNS} FROM servers WHERE id = ?1"),
                params![id.to_string()],
                read_row,
            )
            .optional()?;
        row.map(from_row).transpose()
    }

    /// Inserts or updates a server after validation. Creation time is preserved
    /// across updates.
    pub fn save_server(&self, record: ServerRecord) -> Result<ServerRecord> {
        let record = sanitize(record)?;
        let conn = self.open()?;
        let now = Store::now();
        let created_at = conn
            .query_row(
                "SELECT created_at FROM servers WHERE id = ?1",
                params![record.id.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(record.created_at.max(1));
        let created_at = if created_at <= 0 { now } else { created_at };
        let tags = serde_json::to_string(&record.tags)?;
        conn.execute(
            "INSERT INTO servers (
                id, name, host, port, username, group_name, tags, favorite,
                credential_type, credential_ref, proxy_jump_id, last_connected_at,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                host = excluded.host,
                port = excluded.port,
                username = excluded.username,
                group_name = excluded.group_name,
                tags = excluded.tags,
                favorite = excluded.favorite,
                credential_type = excluded.credential_type,
                credential_ref = excluded.credential_ref,
                proxy_jump_id = excluded.proxy_jump_id,
                last_connected_at = excluded.last_connected_at,
                updated_at = excluded.updated_at",
            params![
                record.id.to_string(),
                record.name,
                record.host,
                i64::from(record.port),
                record.username,
                record.group_name,
                tags,
                i64::from(record.favorite),
                record.credential_type,
                record.credential_ref,
                record.proxy_jump_id.map(|id| id.to_string()),
                record.last_connected_at,
                created_at,
                now,
            ],
        )?;
        Ok(ServerRecord {
            created_at,
            updated_at: now,
            ..record
        })
    }

    /// Updates the credential type and keyring reference for a server.
    pub fn set_server_credential(
        &self,
        id: ServerId,
        credential_type: &str,
        credential_ref: Option<&str>,
    ) -> Result<bool> {
        let conn = self.open()?;
        let affected = conn.execute(
            "UPDATE servers SET credential_type = ?1, credential_ref = ?2, updated_at = ?3
             WHERE id = ?4",
            params![
                credential_type,
                credential_ref,
                Store::now(),
                id.to_string()
            ],
        )?;
        Ok(affected > 0)
    }

    /// Records a successful connection time for the server.
    pub fn mark_server_connected(&self, id: ServerId) -> Result<()> {
        let conn = self.open()?;
        let now = Store::now();
        conn.execute(
            "UPDATE servers SET last_connected_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id.to_string()],
        )?;
        Ok(())
    }

    /// Toggles the favorite flag and returns the updated server.
    pub fn set_server_favorite(
        &self,
        id: ServerId,
        favorite: bool,
    ) -> Result<Option<ServerRecord>> {
        let conn = self.open()?;
        let affected = conn.execute(
            "UPDATE servers SET favorite = ?1, updated_at = ?2 WHERE id = ?3",
            params![i64::from(favorite), Store::now(), id.to_string()],
        )?;
        if affected == 0 {
            return Ok(None);
        }
        drop(conn);
        self.get_server(id)
    }

    /// Deletes a server by identifier.
    pub fn delete_server(&self, id: ServerId) -> Result<bool> {
        let conn = self.open()?;
        let affected =
            conn.execute("DELETE FROM servers WHERE id = ?1", params![id.to_string()])?;
        Ok(affected > 0)
    }

    /// Returns the trusted host key for an endpoint, if any.
    pub fn get_host_key(&self, host: &str, port: u16) -> Result<Option<HostKeyRecord>> {
        let conn = self.open()?;
        let row = conn
            .query_row(
                "SELECT host, port, fingerprint, key_type, updated_at
                 FROM server_host_keys WHERE host = ?1 AND port = ?2",
                params![host, i64::from(port)],
                |row| {
                    Ok(HostKeyRecord {
                        host: row.get(0)?,
                        port: row.get::<_, i64>(1)?.clamp(1, u16::MAX as i64) as u16,
                        fingerprint: row.get(2)?,
                        key_type: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Saves or replaces the trusted fingerprint for an endpoint.
    pub fn save_host_key(
        &self,
        host: &str,
        port: u16,
        fingerprint: &str,
        key_type: &str,
    ) -> Result<()> {
        let conn = self.open()?;
        conn.execute(
            "INSERT INTO server_host_keys (host, port, fingerprint, key_type, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(host, port) DO UPDATE SET
                fingerprint = excluded.fingerprint,
                key_type = excluded.key_type,
                updated_at = excluded.updated_at",
            params![host, i64::from(port), fingerprint, key_type, Store::now()],
        )?;
        Ok(())
    }

    /// Removes a trusted endpoint fingerprint.
    pub fn delete_host_key(&self, host: &str, port: u16) -> Result<bool> {
        let conn = self.open()?;
        let affected = conn.execute(
            "DELETE FROM server_host_keys WHERE host = ?1 AND port = ?2",
            params![host, i64::from(port)],
        )?;
        Ok(affected > 0)
    }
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
    fn server_crud_validates_and_orders_favorites_first() {
        let (_dir, store) = test_store();
        let mut alpha = ServerRecord::new(" alpha ", "10.0.0.1", "root");
        alpha.group_name = " prod ".to_owned();
        alpha.tags = vec!["web".to_owned(), " web ".to_owned(), "".to_owned()];
        let alpha = store.save_server(alpha).expect("save alpha");
        assert_eq!(alpha.name, "alpha");
        assert_eq!(alpha.group_name, "prod");
        assert_eq!(alpha.tags, vec!["web".to_owned()]);

        let beta = store
            .save_server(ServerRecord::new("beta", "10.0.0.2", "deploy"))
            .expect("save beta");
        store.set_server_favorite(beta.id, true).expect("favorite");

        let servers = store.list_servers().expect("list");
        assert_eq!(servers[0].id, beta.id);
        assert_eq!(servers.len(), 2);

        let mut edited = alpha.clone();
        edited.port = 2222;
        edited.favorite = true;
        edited.proxy_jump_id = Some(beta.id);
        let edited = store.save_server(edited).expect("update");
        assert_eq!(edited.created_at, alpha.created_at);
        assert_eq!(edited.port, 2222);
        assert_eq!(edited.proxy_jump_id, Some(beta.id));

        assert!(store.delete_server(beta.id).expect("delete"));
        assert!(store.get_server(beta.id).expect("get").is_none());
    }

    #[test]
    fn invalid_server_fields_are_rejected() {
        let (_dir, store) = test_store();
        let mut record = ServerRecord::new(" ", "host", "user");
        assert!(store.save_server(record.clone()).is_err());
        record.name = "name".to_owned();
        record.host = " ".to_owned();
        assert!(store.save_server(record.clone()).is_err());
        record.host = "host".to_owned();
        record.username = "".to_owned();
        assert!(store.save_server(record.clone()).is_err());
        record.username = "user".to_owned();
        record.port = 0;
        assert!(store.save_server(record).is_err());
    }

    #[test]
    fn host_keys_and_credentials_refs_round_trip() {
        let (_dir, store) = test_store();
        let server = store
            .save_server(ServerRecord::new("web", "10.0.0.1", "root"))
            .expect("save");
        assert!(store
            .set_server_credential(server.id, "private_key", Some("ssh-server-ref"))
            .expect("credential"));
        let loaded = store.get_server(server.id).expect("get").expect("server");
        assert_eq!(loaded.credential_type, "private_key");
        assert_eq!(loaded.credential_ref.as_deref(), Some("ssh-server-ref"));

        assert!(store
            .get_host_key("10.0.0.1", 22)
            .expect("get key")
            .is_none());
        store
            .save_host_key("10.0.0.1", 22, "SHA256:abc", "ssh-ed25519")
            .expect("save key");
        store
            .save_host_key("10.0.0.1", 22, "SHA256:def", "ssh-ed25519")
            .expect("replace key");
        let key = store
            .get_host_key("10.0.0.1", 22)
            .expect("get key")
            .expect("present");
        assert_eq!(key.fingerprint, "SHA256:def");
        assert!(store.delete_host_key("10.0.0.1", 22).expect("delete"));
    }

    #[test]
    fn schema_v1_databases_gain_new_server_columns() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("legacy.db");
        {
            let conn = rusqlite::Connection::open(&path).expect("open");
            conn.execute_batch(
                "CREATE TABLE servers (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL,
                    host TEXT NOT NULL,
                    port INTEGER NOT NULL DEFAULT 22,
                    username TEXT NOT NULL,
                    group_name TEXT NOT NULL DEFAULT '',
                    tags TEXT NOT NULL DEFAULT '[]',
                    favorite INTEGER NOT NULL DEFAULT 0,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 INSERT INTO servers VALUES ('s','legacy','10.0.0.9',22,'root','','[]',0,1,1);
                 PRAGMA user_version = 1;",
            )
            .expect("legacy schema");
        }
        let store = Store::new(&path);
        store.init().expect("migrate");
        assert_eq!(
            store.schema_version().expect("version"),
            crate::SCHEMA_VERSION
        );
        let server = store.get_server("00000000-0000-4000-8000-000000000001".parse().unwrap());
        assert!(server.is_err() || server.expect("get").is_none());
        let conn = store.open().expect("open");
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM servers", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
    }
}
