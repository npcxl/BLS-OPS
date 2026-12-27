//! One-way import of a desktop Work snapshot. No task registry, live session,
//! approval, credential value or execution capability crosses this boundary.
pub(crate) mod archive;
pub(crate) mod cards;
mod history;
mod links;
#[cfg(test)]
mod tests;

use crate::{
    config::{AppConfig, ConfigStore},
    data_tools::Profile,
};
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use rust_ops_common::{
    ids::{ProviderId, ServerId, SessionId, WorkspaceId},
    paths::AppPaths,
};
use rust_ops_storage::Store;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

pub(crate) use links::database_password;
pub(crate) use links::{provider_key, server_credential, IMPORTED};

fn source_path() -> Option<PathBuf> {
    if !cfg!(windows) || std::env::var_os(AppPaths::DATA_DIR_ENV).is_some_and(|v| !v.is_empty()) {
        return None;
    }
    Some(
        dirs::data_local_dir()?
            .join("ops-workbench")
            .join("ops-workbench.sqlite3"),
    )
}

fn source(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(350))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN DEFERRED")?;
    Ok(db)
}

pub(crate) fn on_start(
    store: &Store,
    space: WorkspaceId,
    cfg: &ConfigStore,
    config: &mut AppConfig,
) -> Result<Option<Report>> {
    let Some(path) = source_path() else {
        return Ok(None);
    };
    let report = migrate(&path, store, space, cfg, config)?;
    cards::restore(&path, store, space)?;
    Ok(report)
}

#[derive(Default, Serialize, Deserialize)]
struct Pending {
    targets: HashMap<SessionId, ServerId>,
    databases: HashMap<SessionId, Uuid>,
    profiles: Vec<Profile>,
    report: Report,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Report {
    servers: usize,
    providers: usize,
    databases: usize,
    sessions: usize,
    messages: usize,
    skipped: usize,
}
impl Report {
    pub(crate) fn english_summary(&self) -> String {
        format!("Imported {} chats, {} messages, {} servers, {} databases and {} model providers. Skipped {}.",self.sessions,self.messages,self.servers,self.databases,self.providers,self.skipped)
    }
    pub(crate) fn summary(&self) -> String {
        format!(
            "从旧版导入 {} 个会话、{} 条消息、{} 台服务器、{} 个数据库连接和 {} 个模型配置{}",
            self.sessions,
            self.messages,
            self.servers,
            self.databases,
            self.providers,
            if self.skipped == 0 {
                String::new()
            } else {
                format!("，跳过 {} 项", self.skipped)
            }
        )
    }
}

// Import the SQLite rows together. If the second, atomic UI configuration write
// is interrupted, only retry the bindings on the next launch. Never reinsert a
// server or conversation deliberately removed from the native profile.
fn migrate(
    path: &Path,
    store: &Store,
    space: WorkspaceId,
    cfg: &ConfigStore,
    config: &mut AppConfig,
) -> Result<Option<Report>> {
    let mut db = store.open()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS work_import (id INTEGER PRIMARY KEY CHECK(id=1),pending TEXT)",
    )?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let state = tx
        .query_row("SELECT pending FROM work_import WHERE id=1", [], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()?;
    if matches!(state, Some(None)) {
        return Ok(None);
    }
    if state.is_none() && !path.try_exists()? {
        return Ok(None);
    }
    if cfg.path().try_exists()? {
        // Do not replace an unreadable, corrupt or newer profile with defaults.
        let saved: AppConfig = serde_json::from_slice(&std::fs::read(cfg.path())?)?;
        ensure!(
            saved.schema_version <= config.schema_version,
            "请先更新 BLS-OPS Work"
        );
    }
    let pending: Pending = if let Some(Some(json)) = state {
        serde_json::from_str(&json)?
    } else {
        let old = source(path)?;
        let mut p = Pending::default();
        let servers = servers(&old, &tx, &mut p.report)?;
        providers(&old, &tx, &mut p.report)?;
        p.profiles = Profile::from_work(&old, &mut p.report.skipped)?;
        p.profiles.retain(|v| {
            !config
                .ui
                .database_profiles
                .iter()
                .any(|e| e.chat_label().0 == v.chat_label().0)
        });
        p.report.databases = p.profiles.len();
        history::import(&old, &tx, space, &servers, &mut p)?;
        if p.report.servers + p.report.providers + p.report.databases + p.report.sessions == 0 {
            ensure!(p.report.skipped == 0, "旧版数据无法导入");
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO work_import(id,pending) VALUES(1,?)",
            [serde_json::to_string(&p)?],
        )?;
        p
    };
    tx.commit()?;
    let mut next = config.clone();
    for (session, server) in pending.targets {
        next.ui.targets.entry(session).or_insert(server);
    }
    for (session, profile) in pending.databases {
        next.ui.database_targets.entry(session).or_insert(profile);
    }
    for entry in pending.profiles {
        if !next
            .ui
            .database_profiles
            .iter()
            .any(|p| p.chat_label().0 == entry.chat_label().0)
        {
            next.ui.database_profiles.push(entry);
        }
    }
    next.ui.import_report = Some(pending.report.clone());
    cfg.save(&next)?;
    *config = next;
    db.execute("UPDATE work_import SET pending=NULL WHERE id=1", [])?;
    Ok(Some(pending.report))
}

pub(crate) fn table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
        [name],
        |r| r.get(0),
    )?)
}

fn servers(old: &Connection, db: &Connection, report: &mut Report) -> Result<HashSet<ServerId>> {
    let mut imported = HashSet::new();
    if !table(old, "servers")? {
        return Ok(imported);
    }
    let mut stmt=old.prepare("SELECT s.id,s.name,s.host,s.port,s.username,COALESCE(g.name,''),s.tags,s.favorite,
        c.type,c.secret_ref,s.proxy_jump_id,s.last_connected_at,s.created_at,s.updated_at
        FROM servers s LEFT JOIN credentials c ON c.id=s.credential_id LEFT JOIN server_groups g ON g.id=s.group_id")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let jump: Option<String> = r.get(10)?;
        let host: String = r.get(2)?;
        let port: i64 = r.get(3)?;
        let user: String = r.get(4)?;
        let Ok(key) = id.parse::<ServerId>() else {
            report.skipped += 1;
            continue;
        };
        if !(1..=65535).contains(&port)
            || host.trim().is_empty()
            || user.trim().is_empty()
            || jump
                .as_ref()
                .is_some_and(|j| j.parse::<ServerId>().is_err())
        {
            report.skipped += 1;
            continue;
        }
        let kind = r.get::<_, Option<String>>(8)?.unwrap_or_default();
        let linked = matches!(kind.as_str(), "password" | "private_key")
            && r.get::<_, Option<String>>(9)?
                .is_some_and(|s| links::ssh_ref(&s, false));
        let inserted=db.execute("INSERT INTO servers(id,name,host,port,username,group_name,tags,favorite,credential_type,credential_ref,proxy_jump_id,last_connected_at,created_at,updated_at)
            VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING",
            params![id,r.get::<_,String>(1)?,host,port,user,r.get::<_,String>(5)?,r.get::<_,Option<String>>(6)?.unwrap_or_default(),r.get::<_,bool>(7)?,
            if linked {kind.as_str()}else{"none"},linked.then_some(IMPORTED),jump,r.get::<_,Option<i64>>(11)?,r.get::<_,i64>(12)?,r.get::<_,i64>(13)?])?;
        if inserted == 1 {
            imported.insert(key);
        }
    }
    report.servers = imported.len();
    if table(old, "known_hosts")? {
        let mut stmt = old.prepare(
            "SELECT host,port,MIN(fingerprint),MIN(fingerprint_type) FROM known_hosts
          GROUP BY host,port HAVING COUNT(DISTINCT fingerprint)=1 AND MIN(status='confirmed')=1",
        )?;
        let mut keys = stmt.query([])?;
        while let Some(r) = keys.next()? {
            let host: String = r.get(0)?;
            let port: i64 = r.get(1)?;
            let hash: String = r.get(2)?;
            if !hash.strip_prefix("SHA256:").is_some_and(|v| {
                v.len() == 43
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
            }) {
                continue;
            }
            let mut owners = db.prepare("SELECT id FROM servers WHERE host=? AND port=?")?;
            let ids = owners
                .query_map(params![host, port], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if ids.is_empty()
                || !ids
                    .iter()
                    .all(|id| id.parse().is_ok_and(|key| imported.contains(&key)))
            {
                continue;
            }
            db.execute("INSERT INTO server_host_keys(host,port,fingerprint,key_type,updated_at) VALUES(?,?,?,?,?) ON CONFLICT(host,port) DO NOTHING",params![host,port,hash,r.get::<_,String>(3)?,Store::now()])?;
        }
    }
    Ok(imported)
}

fn providers(old: &Connection, db: &Connection, report: &mut Report) -> Result<()> {
    if !table(old, "ai_providers")? {
        return Ok(());
    }
    let has_native: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM ai_providers)", [], |r| {
        r.get(0)
    })?;
    let mut stmt=old.prepare("SELECT id,name,base_url,model,api_key_ref,allow_insecure_http,enabled,is_default,created_at,updated_at,provider_kind FROM ai_providers ORDER BY is_default DESC")?;
    let mut rows = stmt.query([])?;
    let mut picked = has_native;
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let base: String = r.get(2)?;
        let allow: bool = r.get(5)?;
        if id.parse::<ProviderId>().is_err()
            || r.get::<_, String>(10)? != "openai_compatible"
            || !links::valid_endpoint(&base, allow)
        {
            report.skipped += 1;
            continue;
        }
        let linked = r.get::<_, Option<String>>(4)? == Some(format!("ai-provider:{id}"));
        let enabled = linked && r.get::<_, bool>(6)?;
        let default = enabled && !picked && r.get::<_, bool>(7)?;
        let n=db.execute("INSERT INTO ai_providers(id,name,base_url,model,api_key_ref,allow_insecure_http,enabled,is_default,created_at,updated_at)
             VALUES (?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING",
             params![id,r.get::<_,String>(1)?,base,r.get::<_,String>(3)?,linked.then_some(IMPORTED),allow,enabled,default,r.get::<_,i64>(8)?,r.get::<_,i64>(9)?])?;
        report.providers += n;
        picked |= n > 0 && default;
    }
    Ok(())
}
