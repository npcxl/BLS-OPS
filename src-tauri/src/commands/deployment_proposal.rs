#[tauri::command]
pub async fn deployment_proposal_generate(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: String,
    environment_id: Option<String>,
    session_id: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::proposal::model::ProposalOutcome> {
    ops_core::commands::deployment_proposal_generate(
        state.inner(),
        application_id,
        environment_id,
        session_id,
    )
    .await
}

#[tauri::command]
pub async fn deployment_proposal_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    limit: Option<u32>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::proposal::model::DeploymentProposal>>
{
    ops_core::commands::deployment_proposal_list(state.inner(), application_id, limit).await
}

#[tauri::command]
pub async fn deployment_proposal_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::proposal::model::DeploymentProposal>>
{
    ops_core::commands::deployment_proposal_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_proposal_confirm(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<crate::deployment::model::DeploymentPlanGraph> {
    ops_core::commands::deployment_proposal_confirm(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_proposal_reject(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::proposal::model::DeploymentProposal> {
    ops_core::commands::deployment_proposal_reject(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_proposal_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_proposal_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_policy_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::proposal::model::SecurityPolicy> {
    ops_core::commands::deployment_policy_get(state.inner(), application_id).await
}

#[tauri::command]
pub async fn deployment_policy_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: String,
    policy: ops_core::deployment::proposal::model::SecurityPolicy,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::proposal::model::SecurityPolicy> {
    ops_core::commands::deployment_policy_save(state.inner(), application_id, policy).await
}

#[tauri::command]
pub async fn deployment_proposal_ai_review(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    proposal_id: String,
) -> ops_core::ops_error::OpsResult<crate::deployment::ai::model::AiReviewTask> {
    ops_core::commands::deployment_proposal_ai_review(
        crate::bridge::host(app),
        state.inner(),
        proposal_id,
    )
    .await
}

#[tauri::command]
pub async fn deployment_proposal_ai_review_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    proposal_id: String,
) -> ops_core::ops_error::OpsResult<Option<crate::deployment::ai::model::AiReviewTask>> {
    ops_core::commands::deployment_proposal_ai_review_status(state.inner(), proposal_id).await
}

#[tauri::command]
pub async fn deployment_proposal_ai_review_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    proposal_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::deployment_proposal_ai_review_cancel(state.inner(), proposal_id).await
}
