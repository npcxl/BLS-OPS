//! OS credential storage wrappers.
//!
//! API keys and future server secrets are stored in the platform credential
//! store (Windows Credential Manager, macOS Keychain) and referenced from
//! SQLite only by account identifier. Plaintext secrets never enter the
//! database or log output.

use keyring::Entry;

/// Service namespace used for all Rust-OPS credentials.
pub const KEYRING_SERVICE: &str = "bls-ops-windows";

/// Account identifier saved in the database to reference one credential.
pub fn provider_account(provider_id: &str) -> String {
    format!("ai-provider-{provider_id}")
}

/// Keyring account holding the credential payload for one saved server.
pub fn server_account(server_id: &str) -> String {
    format!("ssh-server-{server_id}")
}

fn entry(account: &str) -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, account).map_err(|error| error.to_string())
}

// A Windows credential has a small blob limit. Long SSH keys stay entirely
// inside Credential Manager. Publish their index last, never a partial key.
const MARKER: &str = "BLS-OPS-CHUNKS-V1:";
fn manifest(value: &str) -> Option<(uuid::Uuid, usize)> {
    let (id, n) = value.strip_prefix(MARKER)?.split_once(':')?;
    let n = n.parse().ok()?;
    (1..=128).contains(&n).then_some((id.parse().ok()?, n))
}
fn part(account: &str, id: uuid::Uuid, i: usize) -> String {
    format!("{account}-part-{id}-{i}")
}
fn remove_parts(account: &str, id: uuid::Uuid, n: usize) -> Result<(), String> {
    for i in 0..n {
        match entry(&part(account, id, i))?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(_) => return Err("无法清理系统凭据分段".into()),
        }
    }
    Ok(())
}
fn split(value: &str) -> Vec<&str> {
    let mut parts = vec![];
    let (mut pos, mut units) = (0, 0);
    for (i, ch) in value.char_indices() {
        if units + ch.len_utf16() > 1200 {
            parts.push(&value[pos..i]);
            pos = i;
            units = 0;
        }
        units += ch.len_utf16();
    }
    parts.push(&value[pos..]);
    parts
}

/// Stores or replaces a secret in the OS credential store.
pub fn save_secret(account: &str, secret: &str) -> Result<(), String> {
    if account.trim().is_empty() {
        return Err("凭据账户名不能为空".to_owned());
    }
    if secret.is_empty() {
        return Err("凭据内容不能为空".to_owned());
    }
    let root = entry(account)?;
    let old = root.get_password().ok().and_then(|s| manifest(&s));
    if secret.starts_with(MARKER) || (cfg!(windows) && secret.encode_utf16().count() > 1200) {
        let parts = split(secret);
        if parts.len() > 128 {
            return Err("凭据过长".into());
        }
        let id = uuid::Uuid::new_v4();
        for (i, chunk) in parts.iter().enumerate() {
            if !entry(&part(account, id, i)).is_ok_and(|v| v.set_password(chunk).is_ok()) {
                let _ = remove_parts(account, id, i);
                return Err("无法写入系统凭据分段".into());
            }
        }
        if root
            .set_password(&format!("{MARKER}{id}:{}", parts.len()))
            .is_err()
        {
            let _ = remove_parts(account, id, parts.len());
            return Err("无法写入系统凭据索引".into());
        }
    } else {
        root.set_password(secret)
            .map_err(|_| "无法写入系统凭据库".to_string())?;
    }
    if let Some((id, n)) = old {
        let _ = remove_parts(account, id, n);
    }
    Ok(())
}

/// Reads a secret from the OS credential store.
pub fn read_secret(account: &str) -> Result<String, String> {
    let value = entry(account)?
        .get_password()
        .map_err(|_| "无法读取系统凭据".to_string())?;
    let Some((id, n)) = manifest(&value) else {
        return Ok(value);
    };
    let mut full = String::new();
    for i in 0..n {
        full.push_str(
            &entry(&part(account, id, i))?
                .get_password()
                .map_err(|_| "系统凭据不完整".to_string())?,
        );
    }
    Ok(full)
}

/// Reads a legacy desktop credential without exposing writes to its namespace.
/// Callers must verify the saved target before requesting the account.
pub fn read_work_credential(account: &str) -> Result<String, String> {
    let raw = account
        .strip_prefix("ai-provider:")
        .or_else(|| account.strip_prefix("db-profile:"))
        .or_else(|| {
            account
                .strip_prefix("cred-")
                .map(|s| s.strip_suffix("-pass").unwrap_or(s))
        });
    if !cfg!(windows)
        || !raw.is_some_and(|s| uuid::Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s))
    {
        return Err("无效的旧版凭据引用".into());
    }
    Entry::new("ops-workbench", account)
        .and_then(|e| e.get_password())
        .map_err(|_| "旧版凭据不可用".to_owned())
}

/// Deletes a stored secret. Missing entries are treated as success so provider
/// cleanup stays idempotent.
pub fn delete_secret(account: &str) -> Result<(), String> {
    let root = entry(account)?;
    match root.get_password() {
        Ok(raw) => {
            if let Some((id, n)) = manifest(&raw) {
                remove_parts(account, id, n)?
            }
        }
        Err(keyring::Error::NoEntry) => return Ok(()),
        Err(_) => return Err("无法访问系统凭据库".into()),
    }
    match root.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_account_is_namespaced_and_stable() {
        assert_eq!(provider_account("abc"), "ai-provider-abc");
        assert_ne!(provider_account("abc"), provider_account("xyz"));
        assert_eq!(server_account("srv-1"), "ssh-server-srv-1");
    }

    #[test]
    fn empty_inputs_are_rejected_without_touching_the_keyring() {
        assert!(save_secret("", "secret").is_err());
        assert!(save_secret("ai-provider-test", "").is_err());
    }
}
