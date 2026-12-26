//! AI provider configuration persistence (secrets live only in the OS
//! credential store; this table stores the keyring account reference).

use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use rust_ops_common::ids::ProviderId;

use crate::store::Store;

/// One configured OpenAI-compatible model provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProviderRecord {
    /// Provider identifier.
    pub id: ProviderId,
    /// Display name.
    pub name: String,
    /// OpenAI-compatible base URL (for example `https://api.openai.com/v1`).
    pub base_url: String,
    /// Model identifier.
    pub model: String,
    /// Keyring account holding the API key, if saved.
    pub api_key_ref: Option<String>,
    /// Whether plain HTTP endpoints are permitted for this provider.
    pub allow_insecure_http: bool,
    /// Whether the provider may be used.
    pub enabled: bool,
    /// Preferred provider flag.
    pub is_default: bool,
    /// Creation timestamp (milliseconds).
    pub created_at: i64,
    /// Last update timestamp (milliseconds).
    pub updated_at: i64,
}

impl AiProviderRecord {
    /// Stable keyring account name for this provider.
    pub fn keyring_account(&self) -> String {
        rust_ops_common::secrets::provider_account(&self.id.to_string())
    }
}

type ProviderRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    i64,
    i64,
);

const SELECT_COLUMNS: &str = "id, name, base_url, model, api_key_ref, allow_insecure_http, enabled, is_default, created_at, updated_at";

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProviderRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn from_row(row: ProviderRow) -> Result<AiProviderRecord> {
    let (
        id,
        name,
        base_url,
        model,
        api_key_ref,
        allow_insecure_http,
        enabled,
        is_default,
        created_at,
        updated_at,
    ) = row;
    Ok(AiProviderRecord {
        id: id.parse().context("无效的模型提供商 ID")?,
        name,
        base_url,
        model,
        api_key_ref,
        allow_insecure_http: allow_insecure_http != 0,
        enabled: enabled != 0,
        is_default: is_default != 0,
        created_at,
        updated_at,
    })
}

impl Store {
    /// Inserts or updates a provider. When `is_default` is set, other providers
    /// lose the default flag atomically.
    pub fn save_provider(&self, record: &AiProviderRecord) -> Result<AiProviderRecord> {
        if record.name.trim().is_empty() {
            anyhow::bail!("提供商名称不能为空");
        }
        if record.base_url.trim().is_empty() {
            anyhow::bail!("接口地址不能为空");
        }
        if record.model.trim().is_empty() {
            anyhow::bail!("模型名不能为空");
        }
        let mut conn = self.open()?;
        let tx = conn.transaction()?;
        let now = Store::now();
        if record.is_default && record.enabled {
            tx.execute("UPDATE ai_providers SET is_default = 0", [])?;
        }
        let created_at = tx
            .query_row(
                "SELECT created_at FROM ai_providers WHERE id = ?1",
                params![record.id.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(now);
        tx.execute(
            "INSERT INTO ai_providers (
                id, name, base_url, model, api_key_ref, allow_insecure_http,
                enabled, is_default, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                base_url = excluded.base_url,
                model = excluded.model,
                api_key_ref = excluded.api_key_ref,
                allow_insecure_http = excluded.allow_insecure_http,
                enabled = excluded.enabled,
                is_default = excluded.is_default,
                updated_at = excluded.updated_at",
            params![
                record.id.to_string(),
                record.name.trim(),
                record.base_url.trim(),
                record.model.trim(),
                record.api_key_ref,
                i64::from(record.allow_insecure_http),
                i64::from(record.enabled),
                i64::from(record.is_default && record.enabled),
                created_at,
                now,
            ],
        )?;
        tx.commit()?;
        Ok(AiProviderRecord {
            name: record.name.trim().to_owned(),
            base_url: record.base_url.trim().to_owned(),
            model: record.model.trim().to_owned(),
            created_at,
            updated_at: now,
            is_default: record.is_default && record.enabled,
            ..record.clone()
        })
    }

    /// Lists providers: the default first, then most recently updated.
    pub fn list_providers(&self) -> Result<Vec<AiProviderRecord>> {
        let conn = self.open()?;
        let mut statement = conn.prepare(&format!(
            "SELECT {SELECT_COLUMNS} FROM ai_providers ORDER BY is_default DESC, updated_at DESC"
        ))?;
        let rows = statement.query_map([], read_row)?;
        let mut providers = Vec::new();
        for row in rows {
            providers.push(from_row(row?)?);
        }
        Ok(providers)
    }

    /// Loads one provider by identifier.
    pub fn get_provider(&self, id: ProviderId) -> Result<Option<AiProviderRecord>> {
        let conn = self.open()?;
        let row = conn
            .query_row(
                &format!("SELECT {SELECT_COLUMNS} FROM ai_providers WHERE id = ?1"),
                params![id.to_string()],
                read_row,
            )
            .optional()?;
        row.map(from_row).transpose()
    }

    /// Returns the active default provider, falling back to the most recently
    /// updated enabled provider when no default flag is set.
    pub fn default_provider(&self) -> Result<Option<AiProviderRecord>> {
        let conn = self.open()?;
        let row = conn
            .query_row(
                &format!(
                    "SELECT {SELECT_COLUMNS} FROM ai_providers
                     WHERE enabled = 1 AND is_default = 1
                     ORDER BY updated_at DESC LIMIT 1"
                ),
                [],
                read_row,
            )
            .optional()?;
        if let Some(row) = row {
            return from_row(row).map(Some);
        }
        let fallback = conn
            .query_row(
                &format!(
                    "SELECT {SELECT_COLUMNS} FROM ai_providers
                     WHERE enabled = 1 ORDER BY updated_at DESC LIMIT 1"
                ),
                [],
                read_row,
            )
            .optional()?;
        fallback.map(from_row).transpose()
    }

    /// Marks one enabled provider as the default. Returns `false` if it does
    /// not exist or is disabled.
    pub fn set_default_provider(&self, id: ProviderId) -> Result<bool> {
        let mut conn = self.open()?;
        let tx = conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT enabled FROM ai_providers WHERE id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(enabled) = exists else {
            return Ok(false);
        };
        if enabled == 0 {
            return Ok(false);
        }
        tx.execute("UPDATE ai_providers SET is_default = 0", [])?;
        tx.execute(
            "UPDATE ai_providers SET is_default = 1, updated_at = ?1 WHERE id = ?2",
            params![Store::now(), id.to_string()],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Deletes a provider row. The caller removes the keyring entry.
    pub fn delete_provider(&self, id: ProviderId) -> Result<bool> {
        let conn = self.open()?;
        let affected = conn.execute(
            "DELETE FROM ai_providers WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(affected > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: ProviderId, name: &str, is_default: bool) -> AiProviderRecord {
        AiProviderRecord {
            id,
            name: name.to_owned(),
            base_url: "https://api.example.com/v1".to_owned(),
            model: "model-a".to_owned(),
            api_key_ref: None,
            allow_insecure_http: false,
            enabled: true,
            is_default,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn test_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::new(dir.path().join("rust-ops.db"));
        store.init().expect("init");
        (dir, store)
    }

    #[test]
    fn save_list_default_and_delete_provider() {
        let (_dir, store) = test_store();
        let first = store
            .save_provider(&sample(ProviderId::new(), "First", true))
            .expect("save first");
        let second = store
            .save_provider(&sample(ProviderId::new(), "Second", false))
            .expect("save second");

        let default = store
            .default_provider()
            .expect("default")
            .expect("has default");
        assert_eq!(default.id, first.id);
        assert!(store.list_providers().expect("list")[0].is_default);

        assert!(store.set_default_provider(second.id).expect("set default"));
        let default = store
            .default_provider()
            .expect("default")
            .expect("has default");
        assert_eq!(default.id, second.id);
        let providers = store.list_providers().expect("list");
        assert_eq!(providers.iter().filter(|p| p.is_default).count(), 1);

        let mut disabled = second.clone();
        disabled.enabled = false;
        disabled.is_default = true;
        let saved = store.save_provider(&disabled).expect("disable");
        assert!(!saved.is_default);
        assert!(!store.set_default_provider(second.id).expect("set"));
        assert!(store.default_provider().expect("default").is_some());

        assert!(store.delete_provider(second.id).expect("delete"));
        assert!(store.get_provider(second.id).expect("get").is_none());
    }

    #[test]
    fn provider_validation_rejects_blank_fields() {
        let (_dir, store) = test_store();
        let mut record = sample(ProviderId::new(), " ", false);
        assert!(store.save_provider(&record).is_err());
        record.name = "ok".to_owned();
        record.model = "  ".to_owned();
        assert!(store.save_provider(&record).is_err());
        record.model = "m".to_owned();
        record.base_url = "".to_owned();
        assert!(store.save_provider(&record).is_err());
    }
}
