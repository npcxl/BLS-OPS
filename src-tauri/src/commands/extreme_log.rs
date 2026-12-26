#[tauri::command]
pub async fn extreme_log_start(
    state: tauri::State<'_, ops_core::state::AppState>,
    request: ops_core::commands::LogStartRequest,
    on_event: tauri::ipc::Channel<ops_core::commands::LogEvent>,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_log_start(
        state.inner(),
        request,
        ops_core::host::Channel::new(move |value| on_event.send(value).map_err(|e| e.to_string())),
    )
    .await
}

#[tauri::command]
pub async fn extreme_log_stop(
    state: tauri::State<'_, ops_core::state::AppState>,
    stream_id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::extreme_log_stop(state.inner(), stream_id).await
}
