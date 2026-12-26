#[tauri::command]
pub async fn deployment_session_create(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    environment_id: Option<String>,
    server_id: Option<String>,
    user_description: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::session::model::DeploymentSession> {
    ops_core::commands::deployment_session_create(
        state.inner(),
        application_id,
        environment_id,
        server_id,
        user_description,
    )
    .await
}

#[tauri::command]
pub async fn deployment_session_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::session::model::DeploymentSession>>
{
    ops_core::commands::deployment_session_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_session_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    limit: Option<usize>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::session::model::DeploymentSession>> {
    ops_core::commands::deployment_session_list(state.inner(), limit).await
}

#[tauri::command]
pub async fn deployment_session_events(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::session::model::DeploymentSessionEvent>>
{
    ops_core::commands::deployment_session_events(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_session_ask(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    question: ops_core::deployment::session::model::SessionQuestion,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::session::model::DeploymentSession> {
    ops_core::commands::deployment_session_ask(state.inner(), id, question).await
}

#[tauri::command]
pub async fn deployment_session_answer(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    question_id: String,
    answer: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::session::model::DeploymentSession> {
    ops_core::commands::deployment_session_answer(state.inner(), id, question_id, answer).await
}

#[tauri::command]
pub async fn deployment_session_confirm_and_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    plan_id: String,
    current_fingerprint: String,
    session_id: String,
    idempotency_key: String,
    approve_high_risk: bool,
) -> ops_core::ops_error::OpsResult<ops_core::commands::ConfirmOutcome> {
    ops_core::commands::deployment_session_confirm_and_start(
        crate::bridge::host(app),
        state.inner(),
        id,
        plan_id,
        current_fingerprint,
        session_id,
        idempotency_key,
        approve_high_risk,
    )
    .await
}

#[tauri::command]
pub async fn deployment_session_analyze(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::session::model::DeploymentSession> {
    ops_core::commands::deployment_session_analyze(state.inner(), id).await
}
