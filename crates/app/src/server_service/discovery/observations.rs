//! Small, disposable server profile. Rows never authorize execution and
//! are unreachable after connection replacement or endpoint edits.
use super::*;
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

// A lookup that completes after a mutation or reconnect belongs to the
// previous environment, even if both happened in the same millisecond.
// This guard also invalidates rows immediately when SQLite is busy.
static EPOCHS: LazyLock<Mutex<HashMap<ServerId, uuid::Uuid>>> = LazyLock::new(Mutex::default);

fn epoch(id: ServerId) -> uuid::Uuid {
    let mut values = EPOCHS.lock().unwrap_or_else(|e| e.into_inner());
    if values.len() >= 1024 && !values.contains_key(&id) {
        // Only disposable observations become cold if this limit is reached.
        values.clear();
    }
    *values.entry(id).or_insert_with(uuid::Uuid::new_v4)
}

const MISS_TTL: i64 = 30_000;
const PATH_TTL: i64 = 15 * 60_000;
const MAX_TOOLS: usize = 64;

#[derive(Clone)]
pub(super) struct Scope {
    pub id: ServerId,
    pub digest: [u8; 32],
    epoch: uuid::Uuid,
}

impl Scope {
    pub(super) fn new(server: &ServerRecord, fingerprint: &str) -> Option<Self> {
        if fingerprint.is_empty() {
            return None;
        }
        // Only the unmodified non-interactive SSH shell qualifies. Environment
        // prefixes, sudo, cwd changes, absolute paths and container invocations
        // are excluded at parsing time and never inherit these observations.
        let epoch = epoch(server.id);
        let fields = serde_json::to_vec(&(
            "ssh-exec-v2",
            epoch,
            server.id,
            &server.host,
            server.port,
            &server.username,
            server.proxy_jump_id,
            fingerprint,
            server.last_connected_at?,
            server.updated_at,
        ))
        .ok()?;
        Some(Self {
            id: server.id,
            digest: Sha256::digest(fields).into(),
            epoch,
        })
    }

    pub(super) fn current(&self) -> bool {
        EPOCHS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.id)
            == Some(&self.epoch)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub tool: String,
    pub path: Option<String>,
    pub version: Option<String>,
    pub missing: bool,
    pub observed_at: i64,
}

impl Entry {
    pub(super) fn lookup(tool: &str, answer: &ExecOutput) -> Option<Self> {
        if !evidence::simple_name(tool) || !answer.stderr.trim().is_empty() {
            return None;
        }
        let missing = evidence::absent(answer);
        let path = answer.stdout.trim();
        if !missing
            && (answer.exit_code != Some(0) || answer.truncated || !evidence::tool_path(tool, path))
        {
            return None;
        }
        Some(Self {
            tool: tool.to_owned(),
            path: (!missing).then(|| path.to_owned()),
            version: None,
            missing,
            observed_at: Store::now(),
        })
    }

    fn valid(&self, now: i64) -> bool {
        let ttl = if self.missing { MISS_TTL } else { PATH_TTL };
        let age = now.saturating_sub(self.observed_at);
        (0..ttl).contains(&age)
            && evidence::simple_name(&self.tool)
            && if self.missing {
                self.path.is_none() && self.version.is_none()
            } else {
                self.path
                    .as_deref()
                    .is_some_and(|p| evidence::tool_path(&self.tool, p))
                    && self.version.as_deref().is_none_or(evidence::valid_version)
            }
    }
}

fn connection(store: &Store) -> Result<rusqlite::Connection> {
    let conn = store.open()?;
    conn.busy_timeout(Duration::from_millis(60))?;
    Ok(conn)
}

pub(super) fn list(store: &Store, scope: &Scope, now: i64) -> Result<Vec<Entry>> {
    let conn = connection(store)?;
    let mut query = conn.prepare(
        "SELECT tool,path,version,missing,observed_at FROM server_tool_observations
         WHERE server_id=?1 AND scope=?2 AND observed_at BETWEEN ?3 AND ?4
         ORDER BY observed_at DESC LIMIT ?5",
    )?;
    let rows = query.query_map(
        params![
            scope.id.to_string(),
            scope.digest.as_slice(),
            now.saturating_sub(PATH_TTL),
            now,
            MAX_TOOLS as i64
        ],
        |row| {
            Ok(Entry {
                tool: row.get(0)?,
                path: row.get(1)?,
                version: row.get(2)?,
                missing: row.get(3)?,
                observed_at: row.get(4)?,
            })
        },
    )?;
    let entries = rows
        .filter_map(Result::ok)
        .filter(|entry| entry.valid(now))
        .collect();
    Ok(if scope.current() { entries } else { Vec::new() })
}

pub(super) fn save(store: &Store, scope: &Scope, name: &str, row: Option<&Entry>) -> Result<()> {
    let mut conn = connection(store)?;
    let now = Store::now();
    let id = scope.id.to_string();
    let key = scope.digest.as_slice();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if !scope.current() {
        return Ok(());
    }
    tx.execute("DELETE FROM server_tool_observations WHERE server_id=?1
            AND (scope!=?2 OR observed_at>?3 OR observed_at<=?4 OR (missing=1 AND observed_at<=?5))",
        params![id, key, now, now - PATH_TTL, now - MISS_TTL])?;
    if let Some(entry) = row.filter(|e| e.tool == name && e.valid(now)) {
        tx.execute(
            "INSERT INTO server_tool_observations(server_id,scope,tool,path,version,missing,observed_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(server_id,scope,tool) DO UPDATE SET path=excluded.path,version=excluded.version,
             missing=excluded.missing,observed_at=excluded.observed_at WHERE excluded.observed_at >= observed_at",
             params![id, key, name, entry.path, entry.version, entry.missing, entry.observed_at])?;
        tx.execute(
            "DELETE FROM server_tool_observations WHERE rowid IN
             (SELECT rowid FROM server_tool_observations WHERE server_id=?1 ORDER BY observed_at DESC,rowid DESC LIMIT -1 OFFSET ?2)",
             params![id, MAX_TOOLS as i64])?;
    } else {
        tx.execute(
            "DELETE FROM server_tool_observations WHERE server_id=?1 AND scope=?2 AND tool=?3",
            params![id, key, name],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn forget(server: ServerId) {
    EPOCHS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&server);
}

pub(super) async fn invalidate(store: Store, server: ServerId) {
    forget(server);
    let _ = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut conn = connection(&store)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // A newer task can have already initialized its own scope.
        if EPOCHS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&server)
        {
            return Ok(());
        }
        tx.execute(
            "DELETE FROM server_tool_observations WHERE server_id=?1",
            [server.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    })
    .await;
}
