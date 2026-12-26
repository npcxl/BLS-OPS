#[tauri::command]
pub async fn project_scan_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    server_id: String,
    incremental: Option<bool>,
) -> ops_core::ops_error::OpsResult<crate::project_discovery::ProjectScanStatus> {
    ops_core::commands::project_scan_start(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        server_id,
        incremental,
    )
    .await
}

#[tauri::command]
pub async fn project_scan_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    scan_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::project_scan_cancel(state.inner(), scan_id).await
}

#[tauri::command]
pub async fn project_scan_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    scan_id: String,
) -> ops_core::ops_error::OpsResult<Option<crate::project_discovery::ProjectScanStatus>> {
    ops_core::commands::project_scan_status(state.inner(), scan_id).await
}

#[tauri::command]
pub async fn project_scan_result(
    state: tauri::State<'_, ops_core::state::AppState>,
    scan_id: String,
) -> Result<Option<crate::project_discovery::ProjectScanResult>, String> {
    ops_core::commands::project_scan_result(state.inner(), scan_id).await
}

#[tauri::command]
pub async fn capability_profile(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<crate::capability_probe::ServerCapabilityProfile> {
    ops_core::commands::capability_profile(state.inner(), session_id).await
}

#[tauri::command]
pub async fn project_review_set(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
    path: String,
    review: ops_core::project_discovery::ReviewState,
    name: Option<String>,
    project_type: Option<String>,
    note: Option<String>,
    candidate_payload: Option<String>,
) -> ops_core::ops_error::OpsResult<crate::db::ProjectReviewRecord> {
    ops_core::commands::project_review_set(
        state.inner(),
        server_id,
        path,
        review,
        name,
        project_type,
        note,
        candidate_payload,
    )
    .await
}

#[tauri::command]
pub async fn project_merge_set(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
    child_path: String,
    parent_path: Option<String>,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::project_merge_set(state.inner(), server_id, child_path, parent_path).await
}

#[tauri::command]
pub async fn project_merges_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
) -> Result<Vec<crate::db::ProjectMergeRecord>, String> {
    ops_core::commands::project_merges_list(state.inner(), server_id).await
}

#[tauri::command]
pub async fn project_review_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
) -> Result<Vec<crate::db::ProjectReviewRecord>, String> {
    ops_core::commands::project_review_list(state.inner(), server_id).await
}

#[tauri::command]
pub async fn confirmed_projects_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
) -> Result<Vec<crate::db::ConfirmedProjectRecord>, String> {
    ops_core::commands::confirmed_projects_list(state.inner(), server_id).await
}

#[tauri::command]
pub async fn project_inventory_load(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
) -> ops_core::ops_error::OpsResult<Option<crate::project_discovery::ProjectScanResult>> {
    ops_core::commands::project_inventory_load(state.inner(), server_id).await
}

#[tauri::command]
pub async fn project_readiness_check(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
    scan_id: String,
    candidate_path: String,
) -> ops_core::ops_error::OpsResult<crate::project_readiness::ProjectReadinessReport> {
    ops_core::commands::project_readiness_check(state.inner(), server_id, scan_id, candidate_path)
        .await
}
