#[tauri::command]
pub async fn sftp_open(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::sftp_open(state.inner(), session_id).await
}

#[tauri::command]
pub async fn sftp_list_dir(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::SftpListResult> {
    ops_core::commands::sftp_list_dir(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn directory_size_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    timeout_ms: Option<u64>,
    force: Option<bool>,
) -> ops_core::ops_error::OpsResult<ops_core::dirsize::DirectorySizeResult> {
    ops_core::commands::directory_size_start(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        path,
        timeout_ms,
        force,
    )
    .await
}

#[tauri::command]
pub async fn directory_size_cancel(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::directory_size_cancel(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn directory_size_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<Option<ops_core::dirsize::DirectorySizeResult>> {
    ops_core::commands::directory_size_status(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn directory_size_status_many(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    paths: Vec<String>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::dirsize::DirectorySizeResult>> {
    ops_core::commands::directory_size_status_many(state.inner(), session_id, paths).await
}

#[tauri::command]
pub async fn sftp_realpath(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::sftp_realpath(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn sftp_stat(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<crate::ssh::RemoteFileEntry> {
    ops_core::commands::sftp_stat(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn sftp_close(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::sftp_close(state.inner(), session_id).await
}

#[tauri::command]
pub async fn sftp_read_binary(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    max_len: Option<u64>,
) -> ops_core::ops_error::OpsResult<crate::ssh::RemoteBinaryContent> {
    ops_core::commands::sftp_read_binary(state.inner(), session_id, path, max_len).await
}

#[tauri::command]
pub async fn sftp_download_file(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    local_path: String,
) -> ops_core::ops_error::OpsResult<u64> {
    ops_core::commands::sftp_download_file(state.inner(), session_id, path, local_path).await
}

#[tauri::command]
pub async fn sftp_upload(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    local_paths: Vec<String>,
    remote_dir: String,
) -> ops_core::ops_error::OpsResult<Vec<crate::ssh::RemoteFileEntry>> {
    ops_core::commands::sftp_upload(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        local_paths,
        remote_dir,
    )
    .await
}

#[tauri::command]
pub async fn sftp_write_bytes(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    content_base64: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::sftp_write_bytes(state.inner(), session_id, path, content_base64).await
}

#[tauri::command]
pub async fn sftp_write_chunk(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    offset: u64,
    content_base64: String,
) -> ops_core::ops_error::OpsResult<u64> {
    ops_core::commands::sftp_write_chunk(state.inner(), session_id, path, offset, content_base64)
        .await
}

#[tauri::command]
pub async fn sftp_stage_finish(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    part_path: String,
    target: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::sftp_stage_finish(state.inner(), session_id, part_path, target).await
}

#[tauri::command]
pub async fn sftp_remove(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::sftp_remove(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn sftp_rename(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    new_name: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::sftp_rename(state.inner(), session_id, path, new_name).await
}

#[tauri::command]
pub async fn sftp_copy(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    new_name: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::sftp_copy(state.inner(), session_id, path, new_name).await
}

#[tauri::command]
pub async fn sftp_mkdir(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::sftp_mkdir(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn sftp_touch(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::sftp_touch(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn sftp_read_file(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<crate::ssh::RemoteFileContent> {
    ops_core::commands::sftp_read_file(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn sftp_write_file(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    content: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::sftp_write_file(state.inner(), session_id, path, content).await
}

#[tauri::command]
pub async fn sftp_save_editor_file(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
    content: String,
    expected: Option<ops_core::ssh::RemoteFileVersion>,
    workspace_id: Option<String>,
    server: Option<String>,
    server_id: Option<String>,
) -> ops_core::ops_error::OpsResult<crate::ssh::SaveFileOutcome> {
    ops_core::commands::sftp_save_editor_file(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        path,
        content,
        expected,
        workspace_id,
        server,
        server_id,
    )
    .await
}

#[tauri::command]
pub async fn editor_history_list(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
) -> ops_core::ops_error::OpsResult<Vec<crate::editor_history::EditorHistoryEntry>> {
    ops_core::commands::editor_history_list(state.inner(), path).await
}

#[tauri::command]
pub async fn editor_history_read(
    state: tauri::State<'_, ops_core::state::AppState>,
    path: String,
    id: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::editor_history_read(state.inner(), path, id).await
}
