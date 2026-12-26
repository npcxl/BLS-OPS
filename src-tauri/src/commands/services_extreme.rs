#[tauri::command]
pub async fn extreme_service_reverify(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::ServiceReverifyRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::ServiceListItem> {
    ops_core::commands::extreme_service_reverify(state.inner(), request).await
}

#[tauri::command]
pub async fn extreme_service_action_prepare(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::ServiceActionPrepareRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::ServiceActionDecision> {
    ops_core::commands::extreme_service_action_prepare(state.inner(), request).await
}

#[tauri::command]
pub async fn extreme_service_action_execute(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::ServiceActionExecuteRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::ServiceActionResult> {
    ops_core::commands::extreme_service_action_execute(
        crate::bridge::host(app),
        state.inner(),
        request,
    )
    .await
}

#[tauri::command]
pub async fn extreme_service_detail(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::ServiceDetailRequest,
) -> ops_core::ops_error::OpsResult<ops_core::agent::ServiceDetailPayload> {
    ops_core::commands::extreme_service_detail(state.inner(), request).await
}
