#[tauri::command]
pub async fn agent_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::AgentStartRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::AgentSnapshot> {
    ops_core::commands::agent_start(crate::bridge::host(app), state.inner(), request).await
}

#[tauri::command]
pub async fn agent_resume(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::AgentResumeRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::AgentSnapshot> {
    ops_core::commands::agent_resume(crate::bridge::host(app), state.inner(), request).await
}

#[tauri::command]
pub async fn agent_snapshot(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::agent::AgentSnapshot>> {
    ops_core::commands::agent_snapshot(state.inner(), task_id)
}

#[tauri::command]
pub async fn agent_operation_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::agent::OperationRecord>> {
    ops_core::commands::agent_operation_list(state.inner(), task_id)
}

#[tauri::command]
pub async fn agent_approve(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    call_id: String,
    allow: bool,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::agent_approve(state.inner(), task_id, call_id, allow)
}

#[tauri::command]
pub async fn agent_answer_question(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    question_id: String,
    selected: Vec<String>,
    custom: Option<String>,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::agent_answer_question(state.inner(), task_id, question_id, selected, custom)
}

#[tauri::command]
pub fn agent_child_control(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    run_id: String,
    action: String,
    text: Option<String>,
) -> bool {
    ops_core::commands::agent_child_control(state.inner(), task_id, run_id, action, text)
}

#[tauri::command]
pub async fn agent_steer(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    text: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::agent_steer(state.inner(), task_id, text)
}

#[tauri::command]
pub async fn agent_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::agent_cancel(state.inner(), task_id)
}

#[tauri::command]
pub async fn agent_abandon(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::agent::AgentSnapshot>> {
    ops_core::commands::agent_abandon(state.inner(), task_id)
}

#[tauri::command]
pub async fn agent_rebind_session(
    state: tauri::State<'_, ops_core::state::AppState>,
    server: String,
    server_id: Option<String>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<usize> {
    ops_core::commands::agent_rebind_session(state.inner(), server, server_id, session_id).await
}

#[tauri::command]
pub async fn agent_file_changes(
    state: tauri::State<'_, ops_core::state::AppState>,
    workspace_id: Option<String>,
    task_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::agent::FileChangeSummary>> {
    ops_core::commands::agent_file_changes(state.inner(), workspace_id, task_id)
}

#[tauri::command]
pub async fn agent_file_changes_net(
    state: tauri::State<'_, ops_core::state::AppState>,
    workspace_id: Option<String>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::agent::NetChangeSet> {
    ops_core::commands::agent_file_changes_net(state.inner(), workspace_id, task_id)
}

#[tauri::command]
pub async fn agent_task_changes_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<usize> {
    ops_core::commands::agent_task_changes_save(state.inner(), task_id)
}

#[tauri::command]
pub async fn agent_file_change_record(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::FileChangeRecordRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::FileChangeSummary> {
    ops_core::commands::agent_file_change_record(crate::bridge::host(app), state.inner(), request)
}

#[tauri::command]
pub async fn agent_file_change_detail(
    state: tauri::State<'_, ops_core::state::AppState>,
    change_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::agent::FileChangeDetail> {
    ops_core::commands::agent_file_change_detail(state.inner(), change_id)
}
