#[tauri::command]
pub async fn security_database_targets(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> Result<Vec<serde_json::Value>, String> {
    ops_core::commands::security_database_targets(state.inner())
}

#[tauri::command]
pub async fn security_database_watch(
    state: tauri::State<'_, ops_core::state::AppState>,
    input: ops_core::commands::DatabaseWatchInput,
    once: bool,
    on_attempt: tauri::ipc::Channel<u8>,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_database_watch(
        state.inner(),
        input,
        once,
        ops_core::host::Channel::new(move |value| {
            on_attempt.send(value).map_err(|e| e.to_string())
        }),
    )
    .await
}

#[tauri::command]
pub async fn security_mail(
    state: tauri::State<'_, ops_core::state::AppState>,
    action: String,
    settings: Option<ops_core::commands::MailConfig>,
    password: Option<String>,
) -> Result<(), String> {
    ops_core::commands::security_mail(state.inner(), action, settings, password).await
}

#[tauri::command]
pub async fn security_mail_preview(
    state: tauri::State<'_, ops_core::state::AppState>,
    incident_id: Option<String>,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_mail_preview(state.inner(), incident_id)
}

#[tauri::command]
pub async fn security_export_node(input: ops_core::commands::WatchInput) -> Result<String, String> {
    ops_core::commands::security_export_node(input)
}

#[tauri::command]
pub async fn security_probe(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
    site: String,
    logs_only: Option<bool>,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_probe(state.inner(), server_id, site, logs_only).await
}

#[tauri::command]
pub async fn security_log_access(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: String,
    source: String,
    path: String,
    approval: Option<ops_core::commands::LogAccessApproval>,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_log_access(state.inner(), server_id, source, path, approval).await
}

#[tauri::command]
pub async fn security_apply(
    state: tauri::State<'_, ops_core::state::AppState>,
    approval: ops_core::commands::CollectorApproval,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_apply(state.inner(), approval).await
}

#[tauri::command]
pub async fn security_watch(
    state: tauri::State<'_, ops_core::state::AppState>,
    input: ops_core::commands::WatchInput,
    once: bool,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_watch(state.inner(), input, once).await
}

#[tauri::command]
pub async fn security_action(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    action: String,
    revision: Option<String>,
) -> Result<(), String> {
    ops_core::commands::security_action(state.inner(), id, action, revision)
}

#[tauri::command]
pub async fn security_snapshot(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> Result<serde_json::Value, String> {
    ops_core::commands::security_snapshot(state.inner())
}

#[tauri::command]
pub async fn notification_channels(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> Result<serde_json::Value, String> {
    ops_core::commands::notification_channels(state.inner())
}

#[tauri::command]
pub async fn notification_create(
    state: tauri::State<'_, ops_core::state::AppState>,
    input: ops_core::commands::ChannelInput,
) -> Result<(), String> {
    ops_core::commands::notification_create(state.inner(), input)
}

#[tauri::command]
pub async fn notification_action(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    action: String,
) -> Result<(), String> {
    ops_core::commands::notification_action(state.inner(), id, action).await
}
