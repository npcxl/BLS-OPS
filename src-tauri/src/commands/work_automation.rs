#[tauri::command]
pub async fn work_automation_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> Result<Vec<ops_core::commands::WorkAutomation>, String> {
    ops_core::commands::work_automation_list(state.inner())
}

#[tauri::command]
pub async fn work_automation_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: Option<String>,
    revision: i64,
    spec: ops_core::commands::Spec,
    due_at: i64,
    schedule: bool,
    policy: ops_core::commands::AutomationPolicy,
) -> Result<ops_core::commands::WorkAutomation, String> {
    ops_core::commands::work_automation_save(
        state.inner(),
        id,
        revision,
        spec,
        due_at,
        schedule,
        policy,
    )
}

#[tauri::command]
pub async fn work_automation_change(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    revision: i64,
    action: String,
) -> Result<(), String> {
    ops_core::commands::work_automation_change(state.inner(), id, revision, action)
}

#[tauri::command]
pub async fn work_automation_run(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    revision: i64,
    session_id: String,
    policy: ops_core::commands::AutomationPolicy,
) -> Result<Option<ops_core::commands::WorkAutomation>, String> {
    ops_core::commands::work_automation_run(
        crate::bridge::host(app),
        state.inner(),
        id,
        revision,
        session_id,
        policy,
    )
    .await
}
