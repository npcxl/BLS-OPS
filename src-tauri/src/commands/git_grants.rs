use super::{open_db, record_audit};
use crate::{
    git_access::{self, Draft, Grant, Operation},
    state::AppState,
};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::State;

#[tauri::command]
pub(crate) fn git_grant_list(state: State<'_, AppState>) -> Result<Vec<Value>, String> {
    let conn = open_db(&state)?;
    git_access::list(&conn, None)?
        .iter()
        .map(|grant| {
            let mut view = serde_json::to_value(grant).map_err(|_| "git_storage")?;
            view["valid"] = json!(grant.valid(&conn));
            Ok(view)
        })
        .collect()
}

fn audit(state: &AppState, action: &str, g: &Grant) {
    record_audit(
        state,
        action,
        Some(&g.server_id),
        None,
        &json!({"repository":g.repository,"allowPush":g.allow_push}).to_string(),
    );
}

#[tauri::command]
pub(crate) fn git_grant_save(state: State<'_, AppState>, draft: Draft) -> Result<(), String> {
    let grant = git_access::save(&mut open_db(&state)?, draft)?;
    audit(&state, "git_grant_save", &grant);
    Ok(())
}

#[tauri::command]
pub(crate) fn git_grant_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let grant = git_access::remove(&mut open_db(&state)?, &id)?;
    audit(&state, "git_grant_delete", &grant);
    Ok(())
}

#[tauri::command]
pub(crate) async fn git_grant_test(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let (grant, sessions) = {
        let conn = open_db(&state)?;
        let grant = git_access::list(&conn, None)?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or("git_missing")?;
        if !grant.valid(&conn) {
            return Err("git_denied".into());
        }
        let mut stmt = conn
            .prepare(
                "SELECT id FROM ssh_sessions WHERE server_id=? AND status='connected'
                      ORDER BY connected_at DESC",
            )
            .map_err(|_| "git_storage")?;
        let sessions = stmt
            .query_map([&grant.server_id], |r| r.get::<_, String>(0))
            .map_err(|_| "git_storage")?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "git_storage")?;
        (grant, sessions)
    };
    let op = Operation::parse(
        &json!({"repository":grant.repository,"action":"branches"}),
        crate::agent::Lang::En,
    )?;
    for session in sessions {
        if !state.ssh.is_connected(&session).await {
            continue;
        }
        let result =
            git_access::execute(&state, &id, &session, &op, Duration::from_secs(30)).await?;
        audit(&state, "git_grant_test", &grant);
        return match result.exit_code {
            Some(0) => Ok(()),
            _ if result.stderr.contains("not installed")
                || result.stderr.contains("config-env") =>
            {
                Err("git_version".into())
            }
            _ if grant.ssh_key_path.is_some() => Err("git_ssh_check".into()),
            _ => Err("git_check".into()),
        };
    }
    Err("git_offline".into())
}
