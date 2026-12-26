#[tauri::command]
pub async fn deployment_application_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::DeploymentApplication>> {
    ops_core::commands::deployment_application_list(state.inner(), server_id).await
}

#[tauri::command]
pub async fn deployment_application_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::DeploymentApplication>> {
    ops_core::commands::deployment_application_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_application_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    application: ops_core::deployment::model::DeploymentApplication,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::DeploymentApplication> {
    ops_core::commands::deployment_application_save(state.inner(), application).await
}

#[tauri::command]
pub async fn deployment_application_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::DeploymentCascadeResult> {
    ops_core::commands::deployment_application_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_environment_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::DeploymentEnvironment>> {
    ops_core::commands::deployment_environment_list(state.inner(), application_id).await
}

#[tauri::command]
pub async fn deployment_environment_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::DeploymentEnvironment>> {
    ops_core::commands::deployment_environment_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_environment_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    environment: ops_core::deployment::model::DeploymentEnvironment,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::DeploymentEnvironment> {
    ops_core::commands::deployment_environment_save(state.inner(), environment).await
}

#[tauri::command]
pub async fn deployment_environment_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::DeploymentCascadeResult> {
    ops_core::commands::deployment_environment_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_service_unit_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    environment_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::ServiceUnit>> {
    ops_core::commands::deployment_service_unit_list(state.inner(), application_id, environment_id)
        .await
}

#[tauri::command]
pub async fn deployment_service_unit_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::ServiceUnit>> {
    ops_core::commands::deployment_service_unit_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_service_unit_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    unit: ops_core::deployment::model::ServiceUnit,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ServiceUnit> {
    ops_core::commands::deployment_service_unit_save(state.inner(), unit).await
}

#[tauri::command]
pub async fn deployment_service_unit_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<i64> {
    ops_core::commands::deployment_service_unit_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_service_unit_link_project(
    state: tauri::State<'_, ops_core::state::AppState>,
    unit_id: String,
    project_id: Option<String>,
    project_path: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ServiceUnit> {
    ops_core::commands::deployment_service_unit_link_project(
        state.inner(),
        unit_id,
        project_id,
        project_path,
    )
    .await
}

#[tauri::command]
pub async fn deployment_service_unit_unlink_project(
    state: tauri::State<'_, ops_core::state::AppState>,
    unit_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ServiceUnit> {
    ops_core::commands::deployment_service_unit_unlink_project(state.inner(), unit_id).await
}

#[tauri::command]
pub async fn deployment_service_units_for_project(
    state: tauri::State<'_, ops_core::state::AppState>,
    project_id: String,
) -> ops_core::ops_error::OpsResult<Vec<String>> {
    ops_core::commands::deployment_service_units_for_project(state.inner(), project_id).await
}

#[tauri::command]
pub async fn deployment_service_relation_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::ServiceRelation>> {
    ops_core::commands::deployment_service_relation_list(state.inner(), application_id).await
}

#[tauri::command]
pub async fn deployment_service_relation_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    relation: ops_core::deployment::model::ServiceRelation,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ServiceRelation> {
    ops_core::commands::deployment_service_relation_save(state.inner(), relation).await
}

#[tauri::command]
pub async fn deployment_service_relation_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_service_relation_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_capacity_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    environment_id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::CapacityProfile>> {
    ops_core::commands::deployment_capacity_get(state.inner(), environment_id).await
}

#[tauri::command]
pub async fn deployment_capacity_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    profile: ops_core::deployment::model::CapacityProfile,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::CapacityProfile> {
    ops_core::commands::deployment_capacity_save(state.inner(), profile).await
}

#[tauri::command]
pub async fn deployment_domain_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    environment_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::DomainBinding>> {
    ops_core::commands::deployment_domain_list(state.inner(), environment_id).await
}

#[tauri::command]
pub async fn deployment_domain_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    binding: ops_core::deployment::model::DomainBinding,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::DomainBinding> {
    ops_core::commands::deployment_domain_save(state.inner(), binding).await
}

#[tauri::command]
pub async fn deployment_domain_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_domain_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_config_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::ConfigDefinition>> {
    ops_core::commands::deployment_config_list(state.inner(), application_id).await
}

#[tauri::command]
pub async fn deployment_config_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    config: ops_core::deployment::model::ConfigDefinition,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ConfigDefinition> {
    ops_core::commands::deployment_config_save(state.inner(), config).await
}

#[tauri::command]
pub async fn deployment_config_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_config_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_secret_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::SecretRef>> {
    ops_core::commands::deployment_secret_list(state.inner(), application_id).await
}

#[tauri::command]
pub async fn deployment_secret_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    reference: ops_core::deployment::model::SecretRef,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::SecretRef> {
    ops_core::commands::deployment_secret_save(state.inner(), reference).await
}

#[tauri::command]
pub async fn deployment_secret_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_secret_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_artifact_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    service_unit_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::ArtifactRecord>> {
    ops_core::commands::deployment_artifact_list(state.inner(), application_id, service_unit_id)
        .await
}

#[tauri::command]
pub async fn deployment_artifact_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    artifact: ops_core::deployment::model::ArtifactRecord,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ArtifactRecord> {
    ops_core::commands::deployment_artifact_save(state.inner(), artifact).await
}

#[tauri::command]
pub async fn deployment_artifact_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_artifact_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_plan_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    environment_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::DeploymentPlan>> {
    ops_core::commands::deployment_plan_list(state.inner(), application_id, environment_id).await
}

#[tauri::command]
pub async fn deployment_plan_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::DeploymentPlanGraph>> {
    ops_core::commands::deployment_plan_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_plan_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    graph: ops_core::deployment::model::DeploymentPlanGraph,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::DeploymentPlanGraph> {
    ops_core::commands::deployment_plan_save(state.inner(), graph).await
}

#[tauri::command]
pub async fn deployment_plan_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<i64> {
    ops_core::commands::deployment_plan_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_run_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    plan_id: Option<String>,
    limit: Option<u32>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::DeploymentRun>> {
    ops_core::commands::deployment_run_list(state.inner(), application_id, plan_id, limit).await
}

#[tauri::command]
pub async fn deployment_run_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::DeploymentRunDetail>> {
    ops_core::commands::deployment_run_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_release_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    environment_id: Option<String>,
    service_unit_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::model::ReleaseRecord>> {
    ops_core::commands::deployment_release_list(state.inner(), environment_id, service_unit_id)
        .await
}

#[tauri::command]
pub async fn deployment_release_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::ReleaseRecord>> {
    ops_core::commands::deployment_release_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_release_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    release: ops_core::deployment::model::ReleaseRecord,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ReleaseRecord> {
    ops_core::commands::deployment_release_save(state.inner(), release).await
}

#[tauri::command]
pub async fn deployment_release_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_release_delete(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_release_active(
    state: tauri::State<'_, ops_core::state::AppState>,
    service_unit_id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::model::ReleaseRecord>> {
    ops_core::commands::deployment_release_active(state.inner(), service_unit_id).await
}

#[tauri::command]
pub async fn deployment_artifact_import_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::ArtifactImportStartRequest,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::artifact::model::ArtifactImportTask> {
    ops_core::commands::deployment_artifact_import_start(
        crate::bridge::host(app),
        state.inner(),
        request,
    )
    .await
}

#[tauri::command]
pub async fn deployment_artifact_import_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::artifact::model::ArtifactImportTask>>
{
    ops_core::commands::deployment_artifact_import_status(state.inner(), task_id).await
}

#[tauri::command]
pub async fn deployment_artifact_import_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::artifact::model::ArtifactImportTask>>
{
    ops_core::commands::deployment_artifact_import_list(state.inner(), application_id).await
}

#[tauri::command]
pub async fn deployment_artifact_import_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::deployment_artifact_import_cancel(state.inner(), task_id).await
}

#[tauri::command]
pub async fn deployment_artifact_import_retry(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::artifact::model::ArtifactImportTask> {
    ops_core::commands::deployment_artifact_import_retry(
        crate::bridge::host(app),
        state.inner(),
        task_id,
    )
    .await
}

#[tauri::command]
pub async fn deployment_artifact_import_confirm(
    state: tauri::State<'_, ops_core::state::AppState>,
    confirmation: ops_core::deployment::artifact::model::ArtifactImportConfirmation,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::artifact::model::ArtifactConfirmOutcome> {
    ops_core::commands::deployment_artifact_import_confirm(state.inner(), confirmation).await
}

#[tauri::command]
pub async fn deployment_artifact_import_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_artifact_import_delete(state.inner(), task_id).await
}

#[tauri::command]
pub async fn deployment_artifact_upload(
    state: tauri::State<'_, ops_core::state::AppState>,
    artifact_id: String,
    session_id: String,
    remote_dir: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::model::ArtifactRecord> {
    ops_core::commands::deployment_artifact_upload(
        state.inner(),
        artifact_id,
        session_id,
        remote_dir,
    )
    .await
}
