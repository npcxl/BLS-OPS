#[tauri::command]
pub async fn nginx_sites(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Vec<crate::nginx::NginxSite>> {
    ops_core::commands::nginx_sites(state.inner(), session_id).await
}

#[tauri::command]
pub async fn nginx_config(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::nginx_config(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn nginx_save_config(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    content: String,
) -> ops_core::ops_error::OpsResult<ops_core::commands::NginxSaveResult> {
    ops_core::commands::nginx_save_config(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        path,
        content,
    )
    .await
}

#[tauri::command]
pub async fn nginx_test(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<crate::nginx::NginxTestResult> {
    ops_core::commands::nginx_test(state.inner(), session_id).await
}

#[tauri::command]
pub async fn nginx_reload(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::nginx_reload(crate::bridge::host(app), state.inner(), session_id).await
}

#[tauri::command]
pub async fn nginx_set_site_enabled(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    site: String,
    enable: bool,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::nginx_set_site_enabled(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        site,
        enable,
    )
    .await
}
