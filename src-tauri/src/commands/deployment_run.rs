#[tauri::command]
pub async fn deployment_run_preflight(
    state: tauri::State<'_, ops_core::state::AppState>,
    plan_id: String,
    session_id: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::PreflightOutcome> {
    ops_core::commands::deployment_run_preflight(state.inner(), plan_id, session_id).await
}

#[tauri::command]
pub async fn deployment_run_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    plan_id: String,
    session_id: String,
    approve_high_risk: bool,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::run::DeploymentRunDetail> {
    ops_core::commands::deployment_run_start(
        crate::bridge::host(app),
        state.inner(),
        plan_id,
        session_id,
        approve_high_risk,
    )
    .await
}

#[tauri::command]
pub async fn deployment_run_approve_node(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    run_id: String,
    node_key: String,
    session_id: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::run::DeploymentRunDetail> {
    ops_core::commands::deployment_run_approve_node(
        crate::bridge::host(app),
        state.inner(),
        run_id,
        node_key,
        session_id,
    )
    .await
}

#[tauri::command]
pub async fn deployment_run_resume(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    run_id: String,
    session_id: String,
    from_node_key: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::run::DeploymentRunDetail> {
    ops_core::commands::deployment_run_resume(
        crate::bridge::host(app),
        state.inner(),
        run_id,
        session_id,
        from_node_key,
    )
    .await
}

#[tauri::command]
pub async fn deployment_run_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    run_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::deployment_run_cancel(state.inner(), run_id).await
}

#[tauri::command]
pub async fn deployment_run_rollback(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    run_id: String,
    session_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::run::DeploymentRunDetail> {
    ops_core::commands::deployment_run_rollback(
        crate::bridge::host(app),
        state.inner(),
        run_id,
        session_id,
    )
    .await
}

#[tauri::command]
pub async fn deployment_dns_guidance(
    state: tauri::State<'_, ops_core::state::AppState>,
    binding_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::commands::DnsGuidance> {
    ops_core::commands::deployment_dns_guidance(state.inner(), binding_id).await
}

#[tauri::command]
pub async fn deployment_ssl_plan(
    state: tauri::State<'_, ops_core::state::AppState>,
    binding_id: String,
    session_id: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::exec::guidance::CertificatePlan> {
    ops_core::commands::deployment_ssl_plan(state.inner(), binding_id, session_id).await
}
