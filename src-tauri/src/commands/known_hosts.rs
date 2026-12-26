#[tauri::command]
pub async fn known_host_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::KnownHostRecord>> {
    ops_core::commands::known_host_list(state.inner())
}

#[tauri::command]
pub async fn known_host_get(
    state: tauri::State<'_, ops_core::state::AppState>,
    host: String,
    port: i64,
) -> ops_core::ops_error::OpsResult<Option<ops_core::db::KnownHostRecord>> {
    ops_core::commands::known_host_get(state.inner(), host, port)
}

#[tauri::command]
pub async fn known_host_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::known_host_delete(state.inner(), id)
}

#[tauri::command]
pub async fn known_host_trust(
    state: tauri::State<'_, ops_core::state::AppState>,
    host: String,
    port: i64,
    fingerprint: String,
    fingerprint_type: Option<String>,
    trust: bool,
) -> ops_core::ops_error::OpsResult<Option<ops_core::db::KnownHostRecord>> {
    ops_core::commands::known_host_trust(
        state.inner(),
        host,
        port,
        fingerprint,
        fingerprint_type,
        trust,
    )
}
