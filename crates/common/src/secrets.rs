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

/// Stores or replaces a secret in the OS credential store.
pub fn save_secret(account: &str, secret: &str) -> Result<(), String> {
    if account.trim().is_empty() {
        return Err("凭据账户名不能为空".to_owned());
    }
    if secret.is_empty() {
        return Err("凭据内容不能为空".to_owned());
    }
    entry(account)?
        .set_password(secret)
        .map_err(|error| error.to_string())
}

/// Reads a secret from the OS credential store.
pub fn read_secret(account: &str) -> Result<String, String> {
    entry(account)?
        .get_password()
        .map_err(|error| error.to_string())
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
    match entry(account)?.delete_credential() {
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
