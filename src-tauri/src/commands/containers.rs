#[tauri::command]
pub async fn docker_snapshot(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<crate::docker::DockerSnapshot> {
    ops_core::commands::docker_snapshot(state.inner(), session_id).await
}

#[tauri::command]
pub async fn docker_logs(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    container: String,
    lines: u32,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::docker_logs(state.inner(), session_id, container, lines).await
}

#[tauri::command]
pub async fn docker_container_action(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    action: String,
    container: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::docker_container_action(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        action,
        container,
    )
    .await
}

#[tauri::command]
pub async fn docker_inspect_container(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    container: String,
) -> ops_core::ops_error::OpsResult<crate::docker::ContainerConfig> {
    ops_core::commands::docker_inspect_container(state.inner(), session_id, container).await
}

#[tauri::command]
pub async fn docker_image_remove(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    image: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::docker_image_remove(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        image,
    )
    .await
}

#[tauri::command]
pub async fn docker_prune(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::docker_prune(crate::bridge::host(app), state.inner(), session_id).await
}
