#[tauri::command]
pub async fn transfer_upload(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    local_paths: Vec<String>,
    remote_dir: String,
    conflict: Option<ops_core::transfer::ConflictPolicy>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::transfer::TransferTask>> {
    ops_core::commands::transfer_upload(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        local_paths,
        remote_dir,
        conflict,
    )
    .await
}

#[tauri::command]
pub async fn transfer_download(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    local_path: String,
    conflict: Option<ops_core::transfer::ConflictPolicy>,
) -> ops_core::ops_error::OpsResult<ops_core::transfer::TransferTask> {
    ops_core::commands::transfer_download(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        path,
        local_path,
        conflict,
    )
    .await
}

#[tauri::command]
pub async fn transfer_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::transfer::TransferTask>> {
    ops_core::commands::transfer_list(state.inner()).await
}

#[tauri::command]
pub async fn transfer_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::transfer::TransferTask> {
    ops_core::commands::transfer_cancel(state.inner(), id).await
}

#[tauri::command]
pub async fn transfer_retry(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
) -> ops_core::ops_error::OpsResult<ops_core::transfer::TransferTask> {
    ops_core::commands::transfer_retry(crate::bridge::host(app), state.inner(), id).await
}

#[tauri::command]
pub async fn transfer_clear_finished(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<usize> {
    ops_core::commands::transfer_clear_finished(state.inner()).await
}
