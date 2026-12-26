#[tauri::command]
pub async fn deployment_knowledge_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    application_id: Option<String>,
    environment_id: Option<String>,
    include_archived: Option<bool>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::knowledge::model::KnowledgeDocument>>
{
    ops_core::commands::deployment_knowledge_list(
        state.inner(),
        application_id,
        environment_id,
        include_archived,
    )
    .await
}

#[tauri::command]
pub async fn deployment_knowledge_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::knowledge::model::KnowledgeDocument>>
{
    ops_core::commands::deployment_knowledge_get(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_knowledge_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    document: ops_core::deployment::knowledge::model::KnowledgeDocument,
    note: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::knowledge::model::KnowledgeDocument> {
    ops_core::commands::deployment_knowledge_save(state.inner(), document, note).await
}

#[tauri::command]
pub async fn deployment_knowledge_versions(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::knowledge::model::KnowledgeVersion>> {
    ops_core::commands::deployment_knowledge_versions(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_knowledge_restore(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    version: i64,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::knowledge::model::KnowledgeDocument> {
    ops_core::commands::deployment_knowledge_restore(state.inner(), id, version).await
}

#[tauri::command]
pub async fn deployment_knowledge_archive(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::deployment_knowledge_archive(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_knowledge_update_meta(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    update: ops_core::commands::KnowledgeMetaUpdate,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::knowledge::model::KnowledgeDocument> {
    ops_core::commands::deployment_knowledge_update_meta(state.inner(), id, update).await
}

#[tauri::command]
pub async fn deployment_knowledge_import_markdown(
    path: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::knowledge::model::ImportedMarkdown> {
    ops_core::commands::deployment_knowledge_import_markdown(path).await
}

#[tauri::command]
pub async fn deployment_knowledge_usage(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::knowledge::model::KnowledgeUsageRecord>>
{
    ops_core::commands::deployment_knowledge_usage(state.inner(), id).await
}

#[tauri::command]
pub async fn deployment_knowledge_search_test(
    state: tauri::State<'_, ops_core::state::AppState>,
    query: ops_core::deployment::knowledge::model::KnowledgeQueryInput,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::knowledge::model::KnowledgeHit>> {
    ops_core::commands::deployment_knowledge_search_test(state.inner(), query).await
}
