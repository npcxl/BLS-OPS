#[tauri::command]
pub async fn monitor_system_info(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::monitor::SystemInfo> {
    ops_core::commands::monitor_system_info(state.inner(), session_id).await
}

#[tauri::command]
pub async fn monitor_cpu(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::monitor::CpuMetrics> {
    ops_core::commands::monitor_cpu(state.inner(), session_id).await
}

#[tauri::command]
pub async fn monitor_memory(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::monitor::MemoryMetrics> {
    ops_core::commands::monitor_memory(state.inner(), session_id).await
}

#[tauri::command]
pub async fn monitor_disks(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::monitor::DiskMetrics>> {
    ops_core::commands::monitor_disks(state.inner(), session_id).await
}

#[tauri::command]
pub async fn monitor_network(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::monitor::NetworkMetrics>> {
    ops_core::commands::monitor_network(state.inner(), session_id).await
}

#[tauri::command]
pub async fn monitor_processes(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::monitor::ProcessInfo>> {
    ops_core::commands::monitor_processes(state.inner(), session_id).await
}

#[tauri::command]
pub async fn monitor_snapshot(
    state: tauri::State<'_, ops_core::state::AppState>,
    session_id: String,
) -> ops_core::ops_error::OpsResult<ops_core::monitor::MonitorSnapshot> {
    ops_core::commands::monitor_snapshot(state.inner(), session_id).await
}
