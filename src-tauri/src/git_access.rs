//! Git grants are scoped to one trusted SSH account and one repository.
//! Never resolve a keyring account supplied by the model or by the WebView.
mod operation;
pub(crate) use operation::{push_verified, schema, Operation};

use crate::{keyring, ssh::ExecOutput, state::AppState};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Grant {
    pub id: String,
    pub server_id: String,
    pub repository: String,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_key_path: Option<String>,
    pub allow_push: bool,
    pub endpoint: (String, u16, String, String),
}

impl Grant {
    pub fn valid(&self, conn: &Connection) -> bool {
        endpoint(conn, &self.server_id).is_ok_and(|e| e == self.endpoint)
            && operation::valid_repository(&self.repository)
            && match &self.ssh_key_path {
                Some(path) => {
                    self.repository.starts_with("git@")
                        && self.username == "git"
                        && valid_key_path(path)
                }
                None => self.repository.starts_with("https://"),
            }
    }

    pub fn matches_session(&self, conn: &Connection, session: &str) -> bool {
        self.valid(conn)
            && conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM ssh_sessions WHERE id=?1 AND server_id=?2
             AND server_host=?3 AND server_port=?4 AND username=?5 AND status='connected')",
                    rusqlite::params![
                        session,
                        self.server_id,
                        self.endpoint.0,
                        self.endpoint.1,
                        self.endpoint.2
                    ],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap_or(false)
    }
}

pub(crate) fn endpoint(
    conn: &Connection,
    server_id: &str,
) -> Result<(String, u16, String, String), String> {
    conn.query_row(
        "SELECT s.host,s.port,s.username,k.fingerprint FROM servers s
         JOIN known_hosts k ON k.host=s.host AND k.port=s.port
         WHERE s.id=?1 AND k.status='confirmed' AND k.fingerprint<>''",
        [server_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .map_err(|_| "git_trust".to_string())
}

pub(crate) fn list(conn: &Connection, server: Option<&str>) -> Result<Vec<Grant>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id,server_id,repository,scope FROM git_grants
                  WHERE ?1 IS NULL OR server_id=?1 ORDER BY repository",
        )
        .map_err(|_| "git_storage")?;
    let rows = stmt
        .query_map([server], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|_| "git_storage")?;
    rows.map(|row| {
        let (id, server_id, repository, scope) = row.map_err(|_| "git_storage")?;
        let grant: Grant = serde_json::from_str(&scope).map_err(|_| "git_storage")?;
        if grant.id != id
            || grant.server_id != server_id
            || grant.repository != repository
            || uuid::Uuid::parse_str(&id).is_err()
        {
            return Err("git_storage".into());
        }
        Ok(grant)
    })
    .collect()
}

pub(crate) fn available(input: &crate::agent::AgentInput) -> Vec<Grant> {
    if input.child_run {
        return vec![];
    }
    let (Some(db), Some(server)) = (&input.db, &input.server_id) else {
        return vec![];
    };
    let Ok(conn) = db.open() else { return vec![] };
    list(&conn, Some(server))
        .unwrap_or_default()
        .into_iter()
        .filter(|g| g.matches_session(&conn, &input.session_id))
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Draft {
    pub id: Option<String>,
    pub server_id: String,
    pub repository: String,
    pub username: String,
    #[serde(default)]
    pub ssh_key_path: Option<String>,
    #[serde(default)]
    pub token: String,
    pub allow_push: bool,
}

// The remote SSH client interprets this in GIT_SSH_COMMAND. Accept only
// literal POSIX paths, never options, shell syntax or SSH expansion tokens.
fn valid_key_path(path: &str) -> bool {
    path.len() <= 512
        && path.starts_with('/')
        && path.contains("/.ssh/")
        && path[1..].split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        })
        && !path.ends_with(".pub")
        && !matches!(
            path.rsplit('/').next(),
            Some("authorized_keys" | "known_hosts" | "config")
        )
}

impl Draft {
    fn validate(&self) -> Result<(), String> {
        if self.ssh_key_path.is_some() || self.repository.starts_with("git@") {
            if self.username != "git"
                || !self.token.is_empty()
                || !self.ssh_key_path.as_deref().is_some_and(valid_key_path)
                || !operation::valid_ssh_repository(&self.repository)
            {
                return Err("git_ssh_input".into());
            }
            return Ok(());
        }
        if !operation::valid_repository(&self.repository) {
            return Err("git_url".into());
        }
        if self.username.is_empty()
            || self.username.len() > 128
            || !self
                .username
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
            || self.token.is_empty()
            || self.token.len() > 1024
            || !self.token.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err("git_input".into());
        }
        Ok(())
    }
}

pub(crate) fn save(conn: &mut Connection, draft: Draft) -> Result<Grant, String> {
    draft.validate()?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| "git_storage")?;
    let endpoint = endpoint(&tx, &draft.server_id)?;
    let old = tx
        .query_row(
            "SELECT id FROM git_grants WHERE server_id=? AND repository=?",
            [&draft.server_id, &draft.repository],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(|_| "git_storage")?;
    if old != draft.id {
        return Err("git_duplicate".into());
    }
    let grant = Grant {
        id: uuid::Uuid::new_v4().to_string(),
        server_id: draft.server_id,
        repository: draft.repository,
        username: draft.username,
        ssh_key_path: draft.ssh_key_path,
        allow_push: draft.allow_push,
        endpoint,
    };
    let scope = serde_json::to_string(&grant).map_err(|_| "git_storage")?;
    tx.execute(
        "INSERT OR REPLACE INTO git_grants(id,server_id,repository,scope) VALUES (?,?,?,?)",
        [&grant.id, &grant.server_id, &grant.repository, &scope],
    )
    .map_err(|_| "git_storage")?;
    // SSH grants bind the remote path only, with an empty token. A restored or edited
    // database must never be able to redirect a credential to a new host.
    let secret = serde_json::to_string(&(&grant, draft.token)).map_err(|_| "git_storage")?;
    keyring::save_git_secret(&grant.id, &secret).map_err(|_| "git_vault")?;
    if tx.commit().is_err() {
        let _ = keyring::delete_git_secret(&grant.id);
        return Err("git_storage".into());
    }
    if let Some(id) = old {
        keyring::delete_git_secret(&id).map_err(|_| "git_cleanup")?;
    }
    Ok(grant)
}

pub(crate) fn remove(conn: &mut Connection, id: &str) -> Result<Grant, String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| "git_storage")?;
    let grant = list(&tx, None)?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or("git_missing")?;
    tx.execute("DELETE FROM git_grants WHERE id=?", [id])
        .map_err(|_| "git_storage")?;
    keyring::delete_git_secret(id).map_err(|_| "git_vault")?;
    tx.commit().map_err(|_| "git_storage")?;
    Ok(grant)
}

fn credentials(
    state: &AppState,
    id: &str,
    session: &str,
    op: &Operation,
    endpoint: &(String, u16, String, String),
) -> Result<(String, Option<String>), String> {
    let conn = state.db.open().map_err(|_| "git_storage")?;
    let grant = list(&conn, None)?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or("git_missing")?;
    if !grant.matches_session(&conn, session)
        || &grant.endpoint != endpoint
        || !op.authorized(&grant)
    {
        return Err("git_denied".into());
    }
    let data = keyring::read_git_secret(&grant.id).map_err(|_| "git_vault")?;
    let (bound, token): (Grant, String) = serde_json::from_str(&data).map_err(|_| "git_vault")?;
    if bound != grant {
        return Err("git_denied".into());
    }
    if let Some(path) = grant.ssh_key_path {
        if !token.is_empty() {
            return Err("git_denied".into());
        }
        return Ok((path, None));
    }
    if token.is_empty() {
        return Err("git_denied".into());
    }
    let auth = STANDARD.encode(format!("{}:{token}", grant.username));
    Ok((auth, Some(token)))
}

pub(crate) async fn execute(
    state: &AppState,
    id: &str,
    session: &str,
    op: &Operation,
    timeout: Duration,
) -> Result<ExecOutput, String> {
    let ssh = state.ssh.get(session).await.map_err(|_| "git_offline")?;
    let (auth, token) = credentials(state, id, session, op, &ssh.endpoint)?;
    let mut result = ssh
        .exec_private(&op.script(), timeout, format!("{auth}\n").into_bytes())
        .await
        .map_err(|_| "git_transport")?;
    for stream in [&mut result.stdout, &mut result.stderr] {
        *stream = stream.replace(&auth, "***");
        if let Some(token) = &token {
            *stream = stream.replace(token, "***");
        }
    }
    Ok(result)
}

#[cfg(test)]
pub(crate) mod tests;
