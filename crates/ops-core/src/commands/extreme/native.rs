use super::*;

pub fn extreme_native_workspace_list(state: &AppState) -> OpsResult<Vec<serde_json::Value>> {
    let conn = state.db.open().map_err(db_error)?;
    let mut stmt = conn
        .prepare("SELECT payload_json FROM native_workspaces ORDER BY updated_at DESC")
        .map_err(db_error)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(db_error)?;
    rows.map(|row| serde_json::from_str(&row.map_err(db_error)?).map_err(db_error))
        .collect()
}

/// Save one native conversation without replacing another client's full snapshot.
/// Only native IDs can be edited here. Keep the shared redaction policy.
pub fn extreme_native_workspace(
    state: &AppState,
    id: String,
    payload: Option<serde_json::Value>,
) -> OpsResult<()> {
    if !id.starts_with("native-") || id.len() > 128 {
        return Err(OpsError::new("config", "无效的原生对话 ID"));
    }
    let conn = state.db.open().map_err(db_error)?;
    if let Some(mut value) = payload {
        if value["id"].as_str() != Some(&id) {
            return Err(OpsError::new("config", "对话 ID 不匹配"));
        }
        sanitize_workspace_payload(&mut value);
        // The default title comes from the user's first prompt. Never retain
        // the raw script or transient parameters in a native transcript.
        if let Some(title) = value.get_mut("title") {
            sanitize_secret_strings(title);
        }
        if let Some(turns) = value["turns"].as_array_mut() {
            for turn in turns {
                if let Some(steps) = turn.get_mut("steps") {
                    scrub_steps(steps);
                }
            }
        }
        let updated = value["updatedAt"].as_i64().unwrap_or(0);
        conn.execute("INSERT INTO native_workspaces(id,payload_json,updated_at) VALUES(?1,?2,?3)
        ON CONFLICT(id) DO UPDATE SET payload_json=excluded.payload_json,updated_at=excluded.updated_at
        WHERE excluded.updated_at>=native_workspaces.updated_at",params![id,value.to_string(),updated]).map_err(db_error)?;
    } else {
        conn.execute("DELETE FROM native_workspaces WHERE id=?1", [id])
            .map_err(db_error)?;
    }
    Ok(())
}

fn scrub_steps(steps: &mut serde_json::Value) {
    if let Some(steps) = steps.as_array_mut() {
        for step in steps
            .iter_mut()
            .filter_map(serde_json::Value::as_object_mut)
        {
            step.remove("script");
            step.remove("params");
            for key in ["title", "summary", "rollback", "impact"] {
                if let Some(text) = step.get_mut(key) {
                    sanitize_secret_strings(text);
                }
            }
        }
    }
}

/// Swift checkpoints contain a goal and a summary derived from user/model text.
pub fn extreme_native_checkpoint(state: &AppState, mut task: ExtremeTaskRecord) -> OpsResult<()> {
    task.goal = crate::agent::sanitize(&task.goal).0;
    task.summary = crate::agent::sanitize(&task.summary).0;
    let mut steps: serde_json::Value = serde_json::from_str(&task.plan_json).map_err(db_error)?;
    scrub_steps(&mut steps);
    task.plan_json = steps.to_string();
    extreme_task_save(state, task)
}
