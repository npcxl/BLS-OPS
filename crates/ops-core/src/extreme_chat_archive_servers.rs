//! Server identity handling for chat archives. Credentials are never exported.
use crate::db::{self, ServerRecord};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedServer {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    pub proxy_jump_id: Option<String>,
    pub environment: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
}

pub fn collect_servers(
    conn: &Connection,
    ids: &HashSet<String>,
) -> Result<Vec<ArchivedServer>, String> {
    let mut pending: Vec<String> = ids.iter().cloned().collect();
    let mut found = HashSet::new();
    let mut result = Vec::new();
    while let Some(id) = pending.pop() {
        if !found.insert(id.clone()) {
            continue;
        }
        let server = db::get_server(conn, &id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("关联的服务器配置不存在：{id}"))?;
        if let Some(jump) = &server.proxy_jump_id {
            pending.push(jump.clone());
        }
        result.push(ArchivedServer {
            id: server.id,
            name: server.name,
            host: server.host,
            port: server.port,
            username: server.username,
            proxy_jump_id: server.proxy_jump_id,
            environment: server.environment,
            tags: server.tags,
            favorite: server.favorite,
        });
    }
    Ok(result)
}

/// Create distinct local server records inside the caller's import transaction.
pub fn create_servers_with_options(
    conn: &Connection,
    servers: &[ArchivedServer],
    match_by_host: bool,
) -> Result<HashMap<String, String>, String> {
    let mut ids = HashMap::new();
    for server in servers {
        if server.id.is_empty()
            || server.name.trim().is_empty()
            || server.host.trim().is_empty()
            || server.username.trim().is_empty()
            || !(1..=65535).contains(&server.port)
            || ids
                .insert(server.id.clone(), Uuid::new_v4().to_string())
                .is_some()
        {
            return Err("备份中的服务器配置无效或重复".into());
        }
    }
    // Validate all jump chains before writing any records.
    let lookup: HashMap<_, _> = servers.iter().map(|s| (s.id.as_str(), s)).collect();
    for server in servers {
        let mut seen = HashSet::new();
        let mut current = Some(server.id.as_str());
        while let Some(id) = current {
            if !seen.insert(id) {
                return Err("备份中的跳板机配置存在循环".into());
            }
            current = lookup
                .get(id)
                .ok_or("备份缺少关联的跳板机配置")?
                .proxy_jump_id
                .as_deref();
        }
    }
    // Reuse an existing configuration only when the preserved ID and full jump
    // chain still identify the same account, host, and port. Never overwrite it.
    fn matches_local(
        conn: &Connection,
        lookup: &HashMap<&str, &ArchivedServer>,
        id: &str,
    ) -> Result<bool, String> {
        let mut current = Some(id);
        while let Some(id) = current {
            let source = lookup.get(id).ok_or("备份缺少关联的服务器配置")?;
            let Some(local) = db::get_server(conn, id).map_err(|e| e.to_string())? else {
                return Ok(false);
            };
            if local.host != source.host
                || local.port != source.port
                || local.username != source.username
                || local.proxy_jump_id != source.proxy_jump_id
            {
                return Ok(false);
            }
            current = source.proxy_jump_id.as_deref();
        }
        Ok(true)
    }
    let mut reused = HashSet::new();
    for server in servers {
        if matches_local(conn, &lookup, &server.id)? {
            ids.insert(server.id.clone(), server.id.clone());
            reused.insert(server.id.clone());
        }
    }
    if match_by_host {
        let existing_local = db::list_servers(conn).map_err(|e| e.to_string())?;
        for server in servers {
            if reused.contains(&server.id) || server.proxy_jump_id.is_some() {
                continue;
            }
            let matches: Vec<&str> = existing_local
                .iter()
                .filter(|local| {
                    local.proxy_jump_id.is_none()
                        && local.host.eq_ignore_ascii_case(&server.host)
                        && local.port == server.port
                        && local.username == server.username
                })
                .map(|local| local.id.as_str())
                .collect();
            // 严格唯一匹配：本机恰好存在 1 台同地址同账号且无跳板机的服务器时才复用，避免误绑。
            if matches.len() == 1 {
                ids.insert(server.id.clone(), matches[0].to_string());
                reused.insert(server.id.clone());
            }
        }
    }
    let now = db::AppDb::now();
    let records: Vec<ServerRecord> = servers
        .iter()
        .map(|s| ServerRecord {
            id: ids[&s.id].clone(),
            name: s.name.clone(),
            host: s.host.clone(),
            port: s.port,
            username: s.username.clone(),
            credential_id: None,
            group_id: None,
            tags: s.tags.clone(),
            proxy_jump_id: None,
            favorite: s.favorite,
            last_connected_at: None,
            status: "idle".into(),
            environment: s.environment.clone(),
            created_at: now,
            updated_at: now,
        })
        .collect();
    for (server, record) in servers.iter().zip(&records) {
        if !reused.contains(&server.id) {
            db::insert_or_replace_server(conn, record).map_err(|e| e.to_string())?;
        }
    }
    for (server, mut record) in servers.iter().zip(records) {
        if reused.contains(&server.id) {
            continue;
        }
        if let Some(jump) = &server.proxy_jump_id {
            record.proxy_jump_id = Some(ids.get(jump).ok_or("备份缺少关联的跳板机配置")?.clone());
            db::insert_or_replace_server(conn, &record).map_err(|e| e.to_string())?;
        }
    }
    Ok(ids)
}
