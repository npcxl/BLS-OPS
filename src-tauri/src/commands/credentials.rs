#[tauri::command]
pub async fn credential_list(
    state: tauri::State<'_, ops_core::state::AppState>,
) -> ops_core::ops_error::OpsResult<Vec<ops_core::db::CredentialRecord>> {
    ops_core::commands::credential_list(state.inner())
}

#[tauri::command]
pub async fn credential_save(
    state: tauri::State<'_, ops_core::state::AppState>,
    credential: ops_core::db::CredentialRecord,
    secret: Option<String>,
    passphrase: Option<String>,
) -> ops_core::ops_error::OpsResult<ops_core::db::CredentialRecord> {
    ops_core::commands::credential_save(state.inner(), credential, secret, passphrase)
}

#[tauri::command]
pub async fn credential_delete(
    state: tauri::State<'_, ops_core::state::AppState>,
    id: String,
    force: Option<bool>,
) -> ops_core::ops_error::OpsResult<ops_core::commands::CredentialDeleteResult> {
    ops_core::commands::credential_delete(state.inner(), id, force)
}

#[tauri::command]
pub async fn credential_read_private_key_file(
    path: String,
) -> ops_core::ops_error::OpsResult<ops_core::commands::ImportedPrivateKey> {
    ops_core::commands::credential_read_private_key_file(path).await
}
