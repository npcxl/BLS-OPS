#[tauri::command]
pub async fn probe_nginx_environment(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::env_probe::NginxEnvironment> {
    ops_core::commands::probe_nginx_environment(state.inner(), session_id).await
}
