//! Tauri command layer, split by domain (阶段 E of docs/模块化重构分析.md).
//!
//! Each child module owns one domain's `#[tauri::command]` functions. The
//! re-exports below keep every path `commands::server_list`-style working, so
//! `lib.rs`'s `invoke_handler` list is untouched by this refactor.

mod agent;
mod ai_agent;
mod ai_free_models;
mod ai_provider;
mod app;
mod backup;
mod browser;
mod command_center;
mod containers;
mod credentials;
mod database;
mod deployment;
mod deployment_center;
mod deployment_knowledge;
mod deployment_memory;
mod deployment_proposal;
mod deployment_run;
mod deployment_session;
mod editor_sync;
mod environment;
mod extreme;
mod extreme_log;
mod gateway;
mod git_grants;
mod known_hosts;
mod mcp;
mod monitor;
mod project;
mod release_notes;
mod security;
mod servers;
mod services;
mod services_extreme;
mod sessions;
mod sftp;
mod ssh;
mod system;
mod transfer;
mod trash;
mod vscode;
mod window_panel;
mod work_automation;

pub use agent::*;
pub use ai_agent::*;
pub use ai_free_models::*;
pub use ai_provider::*;
pub use app::*;
pub use backup::*;
pub use browser::*;
pub use command_center::*;
pub use containers::*;
pub use credentials::*;
pub use database::*;
pub use deployment::*;
pub use deployment_center::*;
pub use deployment_knowledge::*;
pub use deployment_memory::*;
pub use deployment_proposal::*;
pub use deployment_run::*;
pub use deployment_session::*;
pub use editor_sync::*;
pub use environment::*;
pub use extreme::*;
pub use extreme_log::*;
pub use gateway::*;
pub(crate) use git_grants::*;
pub use known_hosts::*;
pub use mcp::*;
pub use monitor::*;
pub use project::*;
pub use release_notes::*;
pub use security::*;
pub use servers::*;
pub use services::*;
pub use services_extreme::*;
pub use sessions::*;
pub use sftp::*;
pub use ssh::*;
pub use system::*;
pub use transfer::*;
pub use trash::*;
pub use vscode::*;
pub use window_panel::*;
pub use work_automation::*;

use rusqlite::Connection;

use crate::{db, state::AppState};

pub(crate) const DEFAULT_SSH_PORT: u16 = 22;

pub(crate) fn open_db(state: &AppState) -> Result<Connection, String> {
    state.db.open().map_err(|error| error.to_string())
}

pub(crate) fn record_audit(
    state: &AppState,
    action: &str,
    server_id: Option<&str>,
    server_name: Option<&str>,
    details: &str,
) {
    let Ok(conn) = state.db.open() else { return };
    let _ = db::insert_audit_log(
        &conn,
        &db::AuditLogRecord {
            id: uuid::Uuid::new_v4().to_string(),
            action: action.to_string(),
            timestamp: db::AppDb::now(),
            user_id: None,
            server_id: server_id.map(str::to_string),
            server_name: server_name.map(str::to_string),
            project_id: None,
            project_name: None,
            details_json: details.to_string(),
            ip_address: None,
            user_agent: Some("ops-workbench".to_string()),
        },
    );
}

pub(crate) fn require_existing_credential(
    conn: &Connection,
    id: &str,
) -> Result<db::CredentialRecord, String> {
    db::get_credential(conn, id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "所选凭据不存在，请重新选择".to_string())
}

#[cfg(test)]
pub(crate) mod test_support {
    use rusqlite::Connection;

    /// Mirrors `AppDb::init` without touching the filesystem.
    pub(crate) fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE servers (
                id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, host TEXT NOT NULL,
                port INTEGER NOT NULL, username TEXT NOT NULL, credential_id TEXT,
                group_id TEXT, tags TEXT NOT NULL DEFAULT '[]', proxy_jump_id TEXT,
                favorite INTEGER NOT NULL DEFAULT 0, last_connected_at INTEGER,
                status TEXT NOT NULL, environment TEXT NOT NULL DEFAULT 'unspecified',
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
            );
            CREATE TABLE server_groups (
                id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, sort_order INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
            );
            CREATE TABLE credentials (
                id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, type TEXT NOT NULL,
                username TEXT NOT NULL, secret_ref TEXT, passphrase_ref TEXT,
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
            );
            CREATE TABLE known_hosts (
                id TEXT PRIMARY KEY NOT NULL, host TEXT NOT NULL, port INTEGER NOT NULL,
                fingerprint TEXT NOT NULL, fingerprint_type TEXT NOT NULL,
                status TEXT NOT NULL, first_seen_at INTEGER NOT NULL,
                last_seen_at INTEGER NOT NULL, UNIQUE(host, port)
            );
            "#,
        )
        .unwrap();
        conn
    }
}

#[cfg(test)]
mod tests;
