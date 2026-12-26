#[tauri::command]
pub async fn latest_release_notes(
) -> ops_core::ops_error::OpsResult<ops_core::commands::LatestReleaseNotes> {
    ops_core::commands::latest_release_notes().await
}
