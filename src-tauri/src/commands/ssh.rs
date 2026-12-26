#[tauri::command]
pub async fn ssh_connect(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    server_id: Option<String>,
    target: Option<String>,
    credential_id: Option<String>,
    password: Option<String>,
    cols: Option<u32>,
    rows: Option<u32>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::SshConnectResult> {
    ops_core::commands::ssh_connect(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        server_id,
        target,
        credential_id,
        password,
        cols,
        rows,
    )
    .await
}

#[tauri::command]
pub async fn ssh_input(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    data: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_input(state.inner(), session_id, data).await
}

#[tauri::command]
pub async fn ssh_shell_open(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    shell_id: String,
    cols: Option<u32>,
    rows: Option<u32>,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_shell_open(
        crate::bridge::host(app),
        state.inner(),
        session_id,
        shell_id,
        cols,
        rows,
    )
    .await
}

#[tauri::command]
pub async fn ssh_shell_input(shell_id: String, data: String) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_shell_input(shell_id, data).await
}

#[tauri::command]
pub async fn ssh_shell_resize(
    shell_id: String,
    cols: u32,
    rows: u32,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_shell_resize(shell_id, cols, rows).await
}

#[tauri::command]
pub async fn ssh_shell_close(shell_id: String) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_shell_close(shell_id).await
}

#[tauri::command]
pub async fn ssh_shell_tail(
    shell_id: String,
    lines: Option<usize>,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::ssh_shell_tail(shell_id, lines).await
}

#[tauri::command]
pub async fn ssh_exec(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    command: String,
    timeout_ms: Option<u64>,
) -> ops_core::ops_error::OpsResult<crate::ssh::ExecOutput> {
    ops_core::commands::ssh_exec(state.inner(), session_id, command, timeout_ms).await
}

#[tauri::command]
pub async fn ssh_cd(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    path: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::ssh_cd(state.inner(), session_id, path).await
}

#[tauri::command]
pub async fn ssh_set_encoding(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    encoding: String,
) -> ops_core::ops_error::OpsResult<String> {
    ops_core::commands::ssh_set_encoding(state.inner(), session_id, encoding).await
}

#[tauri::command]
pub async fn ssh_get_encoding(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Option<String>> {
    ops_core::commands::ssh_get_encoding(state.inner(), session_id).await
}

#[tauri::command]
pub async fn ssh_resize(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_resize(state.inner(), session_id, cols, rows).await
}

#[tauri::command]
pub async fn ssh_keepalive(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_keepalive(state.inner(), session_id).await
}

#[tauri::command]
pub async fn ssh_status(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<bool> {
    ops_core::commands::ssh_status(state.inner(), session_id).await
}

#[tauri::command]
pub async fn ssh_disconnect(
    app: tauri::AppHandle,
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<()> {
    ops_core::commands::ssh_disconnect(crate::bridge::host(app), state.inner(), session_id).await
}

#[tauri::command]
pub async fn ssh_connect_monitor(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
    server_id: Option<String>,
    target: Option<String>,
    credential_id: Option<String>,
    password: Option<String>,
    private_key: Option<String>,
    passphrase: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::SshConnectResult> {
    ops_core::commands::ssh_connect_monitor(
        state.inner(),
        session_id,
        server_id,
        target,
        credential_id,
        password,
        private_key,
        passphrase,
    )
    .await
}

#[tauri::command]
pub async fn server_test_connection(
    state: tauri::State<'_, ops_core::state::AppState>,
    server_id: Option<String>,
    draft: Option<ops_core::commands::ConnectionDraft>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::SshConnectResult> {
    ops_core::commands::server_test_connection(state.inner(), server_id, draft).await
}
