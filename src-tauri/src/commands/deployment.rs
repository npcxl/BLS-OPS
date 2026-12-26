#[tauri::command]
pub async fn project_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::ProjectRecord>> {
    ops_core::commands::project_list(state.inner()).await
}

#[tauri::command]
pub async fn project_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::db::ProjectRecord>> {
    ops_core::commands::project_get(state.inner(), id).await
}

#[tauri::command]
pub async fn project_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    project: ops_core::db::ProjectRecord,
) -> ops_core::ops_error::OpsResult<ops_core::db::ProjectRecord> {
    ops_core::commands::project_save(state.inner(), project).await
}

#[tauri::command]
pub async fn project_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<i64> {
    ops_core::commands::project_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    project_id: Option<String>,
    limit: Option<u32>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::DeploymentRecord>> {
    ops_core::commands::deployment_list(state.inner(), project_id, limit).await
}

#[tauri::command]
pub async fn deployment_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::db::DeploymentRecord>> {
    ops_core::commands::deployment_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_execute(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    project_id: String,
    session_id: String,
    deployment_id: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::db::DeploymentRecord> {
    ops_core::commands::deployment_execute(
        crate::bridge::host(app),
        state.inner(),
        project_id,
        session_id,
        deployment_id,
    )
    .await
}
