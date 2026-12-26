#[tauri::command]
pub async fn open_external_url(
    app: tauri::AppHandle,
    url: String,
    browser: Option<String>,
) -> crate::ops_error::OpsResult<()> {
    ops_core::commands::open_external_url(crate::bridge::host(app), url, browser)
}

#[tauri::command]
pub async fn reveal_in_folder(
    app: tauri::AppHandle,
    path: String,
) -> crate::ops_error::OpsResult<()> {
    ops_core::commands::reveal_in_folder(crate::bridge::host(app), path)
}

#[tauri::command]
pub async fn reveal_attachment_data(
    app: tauri::AppHandle,
    name: String,
    data_url: String,
) -> crate::ops_error::OpsResult<String> {
    ops_core::commands::reveal_attachment_data(crate::bridge::host(app), name, data_url)
}
