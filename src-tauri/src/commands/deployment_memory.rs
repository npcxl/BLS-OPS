#[tauri::command]
pub async fn deployment_memory_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    include_inactive: Option<bool>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::session::memory::DeploymentMemory>> {
    ops_core::commands::deployment_memory_list(state.inner(), include_inactive).await
}

#[tauri::command]
pub async fn deployment_memory_upsert(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: Option<String>,
    kind: ops_core::deployment::session::memory::MemoryKind,
    scope: ops_core::deployment::session::memory::MemoryScope,
    scope_id: Option<String>,
    key: ops_core::deployment::session::memory::MemoryKey,
    value_json: serde_json::Value,
    explicit: Option<bool>,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::session::memory::DeploymentMemory> {
    ops_core::commands::deployment_memory_upsert(
        state.inner(),
        id,
        kind,
        scope,
        scope_id,
        key,
        value_json,
        explicit,
    )
    .await
}

#[tauri::command]
pub async fn deployment_memory_set_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    status: ops_core::deployment::session::memory::MemoryStatus,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::session::memory::DeploymentMemory> {
    ops_core::commands::deployment_memory_set_status(state.inner(), id, status).await
}

#[tauri::command]
pub async fn deployment_memory_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_memory_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_memory_clear(
    state: tauri::State<'_, ops_core::state::AppState>,
    include_active: Option<bool>,
) -> ops_core::ops_error::OpsResult<usize> {
    ops_core::commands::deployment_memory_clear(state.inner(), include_active).await
}

#[tauri::command]
pub async fn deployment_memory_record_result(
    state: tauri::State<'_, ops_core::state::AppState>,
    memory_ids: Vec<String>,
    succeeded: bool,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::session::memory::DeploymentMemory>> {
    ops_core::commands::deployment_memory_record_result(state.inner(), memory_ids, succeeded).await
}
