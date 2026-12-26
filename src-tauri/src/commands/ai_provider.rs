#[tauri::command]
pub async fn ai_provider_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::deployment::ai::model::AiProviderView>> {
    ops_core::commands::ai_provider_list(state.inner()).await
}

#[tauri::command]
pub async fn ai_provider_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    model: Option<String>,
) -> ops_core::ops_error::OpsResult<Option<ops_core::deployment::ai::model::AiProviderView>> {
    ops_core::commands::ai_provider_get(state.inner(), id, model).await
}

#[tauri::command]
pub async fn ai_provider_models(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    allow_insecure_http: Option<bool>,
) -> ops_core::ops_error::OpsResult<Vec<String>> {
    ops_core::commands::ai_provider_models(
        state.inner(),
        id,
        base_url,
        api_key,
        allow_insecure_http,
    )
    .await
}

#[tauri::command]
pub async fn ai_provider_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::deployment::ai::model::AiProviderSaveRequest,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::ai::model::AiProviderView> {
    ops_core::commands::ai_provider_save(state.inner(), request).await
}

#[tauri::command]
pub async fn ai_provider_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    delete_secret: bool,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ai_provider_delete(state.inner(), id, delete_secret).await
}

#[tauri::command]
pub async fn ai_provider_set_default(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ai_provider_set_default(state.inner(), id).await
}

#[tauri::command]
pub async fn ai_provider_test(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::ai::model::AiProviderTestResult> {
    ops_core::commands::ai_provider_test(state.inner(), id).await
}

#[tauri::command]
pub async fn ai_provider_test_draft(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::deployment::ai::model::AiProviderSaveRequest,
) -> ops_core::ops_error::OpsResult<ops_core::deployment::ai::model::AiProviderTestResult> {
    ops_core::commands::ai_provider_test_draft(state.inner(), request).await
}

#[tauri::command]
pub async fn ai_chat(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    messages: Vec<ops_core::commands::ChatTurn>,
    provider_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::AiChatReply> {
    ops_core::commands::ai_chat(state.inner(), task_id, messages, provider_id, model, effort).await
}

#[tauri::command]
pub async fn ai_chat_stream(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
    messages: Vec<ops_core::commands::ChatTurn>,
    provider_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::AiChatReply> {
    ops_core::commands::ai_chat_stream(
        crate::bridge::host(app),
        state.inner(),
        task_id,
        messages,
        provider_id,
        model,
        effort,
    )
    .await
}

#[tauri::command]
pub async fn ai_chat_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    task_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::ai_chat_cancel(state.inner(), task_id).await
}
