//! Only explicit requests can resolve old Windows credentials. Recheck the
//! original destination and account in the source before opening the keyring.
use super::*;
use rust_ops_common::secrets;
use rust_ops_ssh::CredentialSecrets;
use rust_ops_storage::{AiProviderRecord, ServerRecord};

pub(crate) const IMPORTED: &str = "work:linked-v1";
const UNAVAILABLE: &str = "旧版连接已更改或凭据不可用，请重新填写登录信息";
fn original() -> Result<Connection> {
    let path = source_path().ok_or_else(|| anyhow::anyhow!(UNAVAILABLE))?;
    source(&path).map_err(|_| anyhow::anyhow!(UNAVAILABLE))
}
fn read(id: &str) -> Result<String> {
    secrets::read_work_credential(id).map_err(|_| anyhow::anyhow!(UNAVAILABLE))
}

pub(super) fn ssh_ref(id: &str, passphrase: bool) -> bool {
    let Some(suffix) = id.strip_prefix("cred-") else {
        return false;
    };
    let raw = if passphrase {
        suffix.strip_suffix("-pass").unwrap_or_default()
    } else {
        suffix
    };
    Uuid::parse_str(raw).is_ok_and(|v| v.to_string() == raw)
}
pub(super) fn ssh_accounts(db: &Connection, s: &ServerRecord) -> Result<(String, Option<String>)> {
    ensure!(
        s.credential_ref.as_deref() == Some(IMPORTED)
            && matches!(s.credential_type.as_str(), "password" | "private_key"),
        UNAVAILABLE
    );
    let (id,pass):(String,Option<String>)=db.query_row(
      "SELECT c.secret_ref,c.passphrase_ref FROM servers s JOIN credentials c ON c.id=s.credential_id
       WHERE s.id=? AND s.host=? AND s.port=? AND s.username=? AND c.type=? AND s.proxy_jump_id IS ?",
      params![s.id.to_string(),s.host,s.port,s.username,s.credential_type,s.proxy_jump_id.map(|id|id.to_string())],
      |r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|anyhow::anyhow!(UNAVAILABLE))?;
    ensure!(
        ssh_ref(&id, false) && pass.as_ref().is_none_or(|v| ssh_ref(v, true)),
        UNAVAILABLE
    );
    Ok((id, pass))
}
pub(crate) fn server_credential(s: &ServerRecord) -> Result<CredentialSecrets> {
    let (id, pass) = ssh_accounts(&original()?, s)?;
    Ok(CredentialSecrets {
        credential_type: s.credential_type.clone(),
        secret: read(&id)?,
        passphrase: pass.as_deref().map(read).transpose()?,
    })
}

pub(super) fn valid_endpoint(base: &str, allow: bool) -> bool {
    url::Url::parse(base).is_ok_and(|u| {
        u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    }) && rust_ops_ai::validate_base_url(base, allow).is_ok()
}
pub(super) fn ai_account(db: &Connection, p: &AiProviderRecord) -> Result<String> {
    let account = format!("ai-provider:{}", p.id);
    ensure!(
        p.api_key_ref.as_deref() == Some(IMPORTED)
            && valid_endpoint(&p.base_url, p.allow_insecure_http),
        UNAVAILABLE
    );
    let matches: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM ai_providers WHERE id=? AND provider_kind='openai_compatible'
        AND rtrim(base_url,'/')=rtrim(?,'/') AND allow_insecure_http=? AND api_key_ref=?)",
        params![p.id.to_string(), p.base_url, p.allow_insecure_http, account],
        |r| r.get(0),
    )?;
    ensure!(matches, UNAVAILABLE);
    Ok(account)
}
pub(crate) fn provider_key(p: &AiProviderRecord) -> Result<String, String> {
    match p.api_key_ref.as_deref() {
        Some(IMPORTED) => original()
            .and_then(|db| ai_account(&db, p))
            .and_then(|id| read(&id))
            .map_err(|_| UNAVAILABLE.to_owned()),
        Some(local) if local == p.keyring_account() => secrets::read_secret(local),
        Some(_) => Err(UNAVAILABLE.to_owned()),
        None => Err("请先配置 API Key".to_owned()),
    }
}
pub(crate) fn database_password(profile: &Profile) -> Result<String> {
    let id = profile.chat_label().0;
    let matches = Profile::from_work(&original()?, &mut 0)?
        .iter()
        .any(|v| v == profile);
    ensure!(matches, UNAVAILABLE);
    read(&format!("db-profile:{id}"))
}
