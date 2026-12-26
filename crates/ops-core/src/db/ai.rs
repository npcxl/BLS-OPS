//! AI 提供方与复核任务的持久化。
//!
//! # 三条硬规则
//!
//! 1. **SQLite 里绝没有明文密钥** —— 只有 `api_key_ref`（钥匙串账户名）。
//!    读写钥匙串只发生在 `commands::ai_provider`，且明文只在保存那一瞬间存在。
//! 2. **删除提供方不删历史复核**：任务表只记 `provider_id` 文本，
//!    提供方没了，历史任务仍然能读（审计要能说清"当时的模型是谁"）。
//! 3. **任务表不存提示词原文与答复原文**：只存状态、耗时、次数与脱敏错误。

use crate::deployment::ai::ModelCatalog;
use anyhow::Result;
use rusqlite::{params, Connection};

use crate::deployment::ai::model::{AiProviderConfig, AiProviderKind, AiReviewTask, AiTaskStatus};

fn kind_from_text(text: &str) -> AiProviderKind {
    match text {
        "openai_compatible" => AiProviderKind::OpenAiCompatible,
        _ => AiProviderKind::OpenAiCompatible,
    }
}

fn status_from_text(text: &str) -> AiTaskStatus {
    match text {
        "queued" => AiTaskStatus::Queued,
        "running" => AiTaskStatus::Running,
        "succeeded" => AiTaskStatus::Succeeded,
        "failed" => AiTaskStatus::Failed,
        "cancelled" => AiTaskStatus::Cancelled,
        _ => AiTaskStatus::Idle,
    }
}

/// `NULL` = 没声明；非空 TEXT = JSON 数组。
///
/// 解析失败按"没声明"处理：坏数据不能让整条配置读不出来 —— 内置能力表仍可兜底。
fn json_list<T: serde::de::DeserializeOwned>(value: Option<String>) -> Option<Vec<T>> {
    let text = value?;
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    serde_json::from_str(&text).ok()
}

fn provider_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiProviderConfig> {
    Ok(AiProviderConfig {
        catalog: row
            .get::<_, Option<String>>("model_catalog")?
            .and_then(|raw| serde_json::from_str::<ModelCatalog>(&raw).ok())
            .filter(|catalog| !catalog.ids.is_empty())
            .map(std::sync::Arc::new),
        id: row.get("id")?,
        name: row.get("name")?,
        provider_kind: kind_from_text(&row.get::<_, String>("provider_kind")?),
        base_url: row.get("base_url")?,
        model: row.get("model")?,
        api_key_ref: row.get("api_key_ref")?,
        enabled: row.get::<_, i64>("enabled")? != 0,
        is_default: row.get::<_, i64>("is_default")? != 0,
        allow_insecure_http: row.get::<_, i64>("allow_insecure_http")? != 0,
        timeout_seconds: row.get("timeout_seconds")?,
        max_output_tokens: row.get("max_output_tokens")?,
        context_window: row.get("context_window")?,
        context_budgets: json_list(row.get("context_budgets")?),
        reasoning_efforts: json_list(row.get("reasoning_efforts")?),
        supports_image: row
            .get::<_, Option<i64>>("supports_image")?
            .map(|value| value != 0),
        supports_video: row
            .get::<_, Option<i64>>("supports_video")?
            .map(|value| value != 0),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn list_providers(conn: &Connection) -> Result<Vec<AiProviderConfig>> {
    let mut statement =
        conn.prepare("SELECT * FROM ai_providers ORDER BY is_default DESC, name ASC")?;
    let rows = statement.query_map([], provider_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get_provider(conn: &Connection, id: &str) -> Result<Option<AiProviderConfig>> {
    let mut statement = conn.prepare("SELECT * FROM ai_providers WHERE id = ?1")?;
    let mut rows = statement.query_map([id], provider_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// 当前应当使用的提供方。
///
/// 顺序：
/// 1. **启用 + 设为默认**的那一个（正常路径）；
/// 2. 没有明确默认时，退一步用**最近更新的启用项**。
///
/// 第 2 条是为了"只配了一个模型、但没点『设为默认』"的情况：以前这里直接返回
/// `None`，极核里就会一直说"还没有配置 AI 模型"，用户以为配置没生效。
pub fn default_provider(conn: &Connection) -> Result<Option<AiProviderConfig>> {
    let mut statement = conn.prepare(
        "SELECT * FROM ai_providers WHERE enabled = 1 AND is_default = 1
         ORDER BY updated_at DESC LIMIT 1",
    )?;
    let mut rows = statement.query_map([], provider_from_row)?;
    if let Some(row) = rows.next() {
        return Ok(Some(row?));
    }
    let mut fallback = conn
        .prepare("SELECT * FROM ai_providers WHERE enabled = 1 ORDER BY updated_at DESC LIMIT 1")?;
    let mut rows = fallback.query_map([], provider_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// 这次运行该用哪个提供方。
///
/// * 指定了 `id` → **只认它**，且必须仍然启用（停用的不能偷偷回落到默认，
///   否则用户会以为换了模型、实际还是原来那个）；
/// * 没指定 → 走 [`default_provider`]（默认 → 最近更新的启用项）。
pub fn provider_for(conn: &Connection, id: Option<&str>) -> Result<Option<AiProviderConfig>> {
    match id.map(str::trim).filter(|value| !value.is_empty()) {
        Some(id) => Ok(get_provider(conn, id)?.filter(|config| config.enabled)),
        None => default_provider(conn),
    }
}

/// A response for an edited or removed connection cannot replace its directory.
pub(crate) fn save_model_catalog(
    conn: &Connection,
    config: &AiProviderConfig,
    catalog: &ModelCatalog,
) -> Result<()> {
    anyhow::ensure!(!catalog.ids.is_empty(), "模型列表为空");
    let changed = conn.execute(
        "UPDATE ai_providers SET model_catalog = ?1
         WHERE id = ?2 AND base_url = ?3 AND updated_at = ?4",
        params![
            serde_json::to_string(catalog)?,
            config.id,
            config.base_url,
            config.updated_at
        ],
    )?;
    anyhow::ensure!(changed == 1, "模型连接已变更，请重新获取列表");
    Ok(())
}

pub fn upsert_provider(conn: &Connection, config: &AiProviderConfig) -> Result<()> {
    save_provider_config(conn, config, false)
}

pub(crate) fn save_provider_config(
    conn: &Connection,
    config: &AiProviderConfig,
    new_key: bool,
) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO ai_providers (
            id, name, provider_kind, base_url, model, api_key_ref, enabled, is_default,
            allow_insecure_http, timeout_seconds, max_output_tokens, created_at, updated_at,
            context_window, context_budgets, reasoning_efforts, supports_image, supports_video
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?18, ?19)
        ON CONFLICT(id) DO UPDATE SET
            model_catalog=CASE WHEN ?17 OR base_url != excluded.base_url
                OR api_key_ref IS NOT excluded.api_key_ref THEN NULL ELSE model_catalog END,
            name=excluded.name,
            provider_kind=excluded.provider_kind,
            base_url=excluded.base_url,
            model=excluded.model,
            api_key_ref=excluded.api_key_ref,
            enabled=excluded.enabled,
            is_default=excluded.is_default,
            allow_insecure_http=excluded.allow_insecure_http,
            timeout_seconds=excluded.timeout_seconds,
            max_output_tokens=excluded.max_output_tokens,
            context_window=excluded.context_window,
            context_budgets=excluded.context_budgets,
            reasoning_efforts=excluded.reasoning_efforts,
            supports_image=excluded.supports_image,
            supports_video=excluded.supports_video,
            updated_at=excluded.updated_at
        "#,
        params![
            &config.id,
            &config.name,
            config.provider_kind.as_str(),
            &config.base_url,
            &config.model,
            &config.api_key_ref,
            config.enabled as i64,
            config.is_default as i64,
            config.allow_insecure_http as i64,
            config.timeout_seconds,
            config.max_output_tokens,
            config.created_at,
            config.updated_at,
            config.context_window,
            config
                .context_budgets
                .as_ref()
                .map(|value| serde_json::to_string(value).unwrap_or_default()),
            config
                .reasoning_efforts
                .as_ref()
                .map(|value| serde_json::to_string(value).unwrap_or_default()),
            new_key,
            config.supports_image.map(|value| value as i64),
            config.supports_video.map(|value| value as i64),
        ],
    )?;
    Ok(())
}

/// 设为默认（**先校验，再在事务里切换**）。
///
/// 三条硬规则：
/// 1. 目标提供方必须**存在** —— 一个不存在的 id 不能把现有默认清空
///    （否则 AI 复核会突然变成"没有可用的提供方"）；
/// 2. 目标提供方必须**已启用** —— 绝不允许把停用的提供方设为默认；
/// 3. "取消旧默认 + 设新默认"必须同事务 —— 中途失败不会留下两个默认或零个默认。
pub fn set_default_provider(conn: &Connection, id: &str) -> Result<()> {
    match get_provider(conn, id)? {
        None => anyhow::bail!("提供方不存在：{id}"),
        Some(config) if !config.enabled => {
            anyhow::bail!("不能把已停用的提供方「{}」设为默认", config.name)
        }
        Some(_) => {}
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE ai_providers SET is_default = 0 WHERE id != ?1",
        [id],
    )?;
    tx.execute("UPDATE ai_providers SET is_default = 1 WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

/// 删除提供方。**不动** `ai_review_tasks`（历史复核要保留），
/// 密钥的清理由命令层决定（会明确询问用户是否同步删除钥匙串条目）。
pub fn delete_provider(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM ai_providers WHERE id = ?1", [id])?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FreeModelCatalog {
    pub source: String,
    pub model_ids: Vec<String>,
    pub fetched_at: i64,
}

pub fn save_free_model_catalog(
    conn: &Connection,
    source: &str,
    model_ids: &[String],
    fetched_at: i64,
) -> Result<()> {
    anyhow::ensure!(!model_ids.is_empty(), "模型列表为空");
    conn.execute(
        "INSERT INTO ai_free_model_catalogs (source, model_ids_json, fetched_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(source) DO UPDATE SET
             model_ids_json = excluded.model_ids_json,
             fetched_at = excluded.fetched_at",
        params![source, serde_json::to_string(model_ids)?, fetched_at],
    )?;
    Ok(())
}

pub fn list_free_model_catalogs(conn: &Connection) -> Result<Vec<FreeModelCatalog>> {
    let mut statement = conn.prepare(
        "SELECT source, model_ids_json, fetched_at FROM ai_free_model_catalogs ORDER BY source ASC",
    )?;
    let rows = statement.query_map([], |row| {
        let raw: String = row.get(1)?;
        let model_ids: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        Ok(FreeModelCatalog {
            source: row.get(0)?,
            model_ids,
            fetched_at: row.get(2)?,
        })
    })?;
    Ok(rows
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|entry| !entry.model_ids.is_empty())
        .collect())
}

fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiReviewTask> {
    Ok(AiReviewTask {
        id: row.get("id")?,
        proposal_id: row.get("proposal_id")?,
        provider_id: row.get("provider_id")?,
        model: row.get("model")?,
        status: status_from_text(&row.get::<_, String>("status")?),
        started_at: row.get("started_at")?,
        finished_at: row.get("finished_at")?,
        duration_ms: row.get("duration_ms")?,
        attempts: row.get("attempts")?,
        error: row.get("error")?,
        error_code: row.get("error_code")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn upsert_review_task(conn: &Connection, task: &AiReviewTask) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO ai_review_tasks (
            id, proposal_id, provider_id, model, status, started_at, finished_at,
            duration_ms, attempts, error, error_code, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
        ON CONFLICT(id) DO UPDATE SET
            provider_id=excluded.provider_id,
            model=excluded.model,
            status=excluded.status,
            started_at=excluded.started_at,
            finished_at=excluded.finished_at,
            duration_ms=excluded.duration_ms,
            attempts=excluded.attempts,
            error=excluded.error,
            error_code=excluded.error_code,
            updated_at=excluded.updated_at
        "#,
        params![
            &task.id,
            &task.proposal_id,
            &task.provider_id,
            &task.model,
            match task.status {
                AiTaskStatus::Idle => "idle",
                AiTaskStatus::Queued => "queued",
                AiTaskStatus::Running => "running",
                AiTaskStatus::Succeeded => "succeeded",
                AiTaskStatus::Failed => "failed",
                AiTaskStatus::Cancelled => "cancelled",
            },
            task.started_at,
            task.finished_at,
            task.duration_ms,
            task.attempts,
            &task.error,
            &task.error_code,
            task.created_at,
            task.updated_at,
        ],
    )?;
    Ok(())
}

pub fn get_review_task(conn: &Connection, id: &str) -> Result<Option<AiReviewTask>> {
    let mut statement = conn.prepare("SELECT * FROM ai_review_tasks WHERE id = ?1")?;
    let mut rows = statement.query_map([id], task_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// 某份方案最近一次复核任务（界面用它显示"上次复核的状态"）。
pub fn latest_review_task(conn: &Connection, proposal_id: &str) -> Result<Option<AiReviewTask>> {
    let mut statement = conn.prepare(
        "SELECT * FROM ai_review_tasks WHERE proposal_id = ?1
         ORDER BY created_at DESC LIMIT 1",
    )?;
    let mut rows = statement.query_map([proposal_id], task_from_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// 钥匙串里是否已有这份配置的密钥（**只读布尔值**，永远不返回密钥本身）。
pub fn has_api_key(provider: &AiProviderConfig) -> bool {
    provider
        .api_key_ref
        .as_deref()
        .map(|reference| !reference.trim().is_empty())
        .unwrap_or(false)
        && crate::keyring::read_secret(&provider.keyring_account()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_db;

    fn provider(id: &str, name: &str) -> AiProviderConfig {
        let mut config = AiProviderConfig::new(id, name, 1);
        config.base_url = "https://api.example.com/v1".to_string();
        config.model = "model-a".to_string();
        config
    }

    #[test]
    fn saved_model_catalog_follows_the_connection_and_rejects_late_writes() {
        let conn = test_db();
        let mut first = provider("catalog-a", "A");
        let second = provider("catalog-b", "B");
        upsert_provider(&conn, &first).unwrap();
        upsert_provider(&conn, &second).unwrap();
        let catalog: ModelCatalog = serde_json::from_value(serde_json::json!({
            "ids": ["remote-b", "remote-a"], "fetched_at": 12,
            "info": { "remote-a": { "window": 32768, "reasoning": true } }
        }))
        .unwrap();
        save_model_catalog(&conn, &first, &catalog).unwrap();
        let read = || get_provider(&conn, "catalog-a").unwrap().unwrap();
        assert_eq!(read().catalog.as_deref(), Some(&catalog));
        assert!(get_provider(&conn, &second.id)
            .unwrap()
            .unwrap()
            .catalog
            .is_none());
        let selected = read().for_model(Some("remote-a")).unwrap();
        let view = crate::deployment::ai::model::AiProviderView::from_config(&selected, true);
        assert_eq!(view.model_ids, catalog.ids);
        assert_eq!(view.context_window, 32768);
        assert_eq!(view.updated_at, first.updated_at);
        let mut empty = catalog.clone();
        empty.ids.clear();
        assert!(save_model_catalog(&conn, &first, &empty).is_err());
        first.name = "renamed".into();
        first.updated_at += 1;
        upsert_provider(&conn, &first).unwrap();
        assert_eq!(read().catalog.as_deref(), Some(&catalog));
        let old = first.clone();
        first.updated_at += 1;
        save_provider_config(&conn, &first, true).unwrap();
        assert!(read().catalog.is_none());
        assert!(save_model_catalog(&conn, &old, &catalog).is_err());
        save_model_catalog(&conn, &first, &catalog).unwrap();
        first.base_url = "https://another.example/v1".into();
        upsert_provider(&conn, &first).unwrap();
        assert!(read().catalog.is_none());
        delete_provider(&conn, &first.id).unwrap();
        assert!(save_model_catalog(&conn, &first, &catalog).is_err());
    }

    #[test]
    fn providers_round_trip_without_ever_storing_a_key() {
        let conn = test_db();
        let mut config = provider("p1", "本地");
        config.api_key_ref = Some("ai-provider:p1".to_string());
        upsert_provider(&conn, &config).expect("save");

        let loaded = get_provider(&conn, "p1").expect("get").expect("found");
        assert_eq!(loaded.id, "p1");
        assert_eq!(loaded.api_key_ref.as_deref(), Some("ai-provider:p1"));
        assert_eq!(
            loaded.timeout_seconds,
            crate::deployment::ai::model::DEFAULT_TIMEOUT_SECONDS
        );

        // 表里根本没有能装密钥的字段（只有引用列）。
        let columns: Vec<String> = conn
            .prepare("PRAGMA table_info(ai_providers)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>("name"))
            .unwrap()
            .map(|name| name.unwrap())
            .collect();
        assert!(columns.contains(&"api_key_ref".to_string()));
        assert!(!columns.iter().any(|name| name.contains("api_key\"")));
        assert!(!columns.contains(&"api_key".to_string()), "{columns:?}");
    }

    #[test]
    fn only_one_provider_can_be_the_default() {
        let conn = test_db();
        upsert_provider(&conn, &provider("p1", "A")).unwrap();
        upsert_provider(&conn, &provider("p2", "B")).unwrap();
        set_default_provider(&conn, "p1").unwrap();
        set_default_provider(&conn, "p2").unwrap();

        let default = default_provider(&conn).unwrap().expect("应当有默认");
        assert_eq!(default.id, "p2");
        let p1 = get_provider(&conn, "p1").unwrap().unwrap();
        assert!(!p1.is_default, "p1 不该还是默认");
    }

    #[test]
    fn a_chosen_provider_wins_over_the_default() {
        let conn = test_db();
        upsert_provider(&conn, &provider("p1", "A")).unwrap();
        upsert_provider(&conn, &provider("p2", "B")).unwrap();
        set_default_provider(&conn, "p1").unwrap();

        let picked = provider_for(&conn, Some("p2"))
            .unwrap()
            .expect("应当选中 p2");
        assert_eq!(picked.id, "p2");

        // 不指定就走默认。
        let fallback = provider_for(&conn, None).unwrap().expect("应当回落到默认");
        assert_eq!(fallback.id, "p1");
    }

    #[test]
    fn a_disabled_or_missing_choice_never_falls_back_silently() {
        let conn = test_db();
        let mut paused = provider("p1", "A");
        paused.enabled = false;
        upsert_provider(&conn, &paused).unwrap();
        upsert_provider(&conn, &provider("p2", "B")).unwrap();
        set_default_provider(&conn, "p2").unwrap();

        // 停用的不能"偷偷用默认"——否则用户以为换了模型，实际还是原来那个。
        assert!(provider_for(&conn, Some("p1")).unwrap().is_none());
        assert!(provider_for(&conn, Some("missing")).unwrap().is_none());
        // 空字符串按"没指定"处理。
        let fallback = provider_for(&conn, Some("  "))
            .unwrap()
            .expect("空值应当回落");
        assert_eq!(fallback.id, "p2");
    }

    #[test]
    fn a_disabled_provider_cannot_be_made_default() {
        let conn = test_db();
        let mut config = provider("p1", "A");
        config.enabled = false;
        upsert_provider(&conn, &config).unwrap();

        let error = set_default_provider(&conn, "p1").expect_err("停用的提供方不能设为默认");
        assert!(error.to_string().contains("已停用"), "{error}");
        assert!(default_provider(&conn).unwrap().is_none());
        // 也不该被偷偷写成默认。
        assert!(!get_provider(&conn, "p1").unwrap().unwrap().is_default);
    }

    #[test]
    fn an_invalid_id_never_clears_the_existing_default() {
        let conn = test_db();
        upsert_provider(&conn, &provider("p1", "A")).unwrap();
        set_default_provider(&conn, "p1").unwrap();

        let error = set_default_provider(&conn, "missing").expect_err("不存在的 id 必须报错");
        assert!(error.to_string().contains("不存在"), "{error}");
        // 关键：现有默认**没有被清空**。
        let default = default_provider(&conn).unwrap().expect("原默认必须保留");
        assert_eq!(default.id, "p1");
    }

    #[test]
    fn switching_the_default_keeps_exactly_one_default() {
        let conn = test_db();
        upsert_provider(&conn, &provider("p1", "A")).unwrap();
        upsert_provider(&conn, &provider("p2", "B")).unwrap();
        set_default_provider(&conn, "p1").unwrap();
        set_default_provider(&conn, "p2").unwrap();

        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM ai_providers WHERE is_default = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "任何时刻只能有一个默认");
        assert_eq!(default_provider(&conn).unwrap().unwrap().id, "p2");
    }

    #[test]
    fn deleting_a_provider_keeps_the_review_history() {
        let conn = test_db();
        upsert_provider(&conn, &provider("p1", "A")).unwrap();
        let task = AiReviewTask::queued("t1", "proposal-1", 1);
        upsert_review_task(&conn, &task).unwrap();

        delete_provider(&conn, "p1").unwrap();
        assert!(get_provider(&conn, "p1").unwrap().is_none());
        // 历史任务还在（审计仍然知道"当时是谁跑的"）。
        let loaded = get_review_task(&conn, "t1").unwrap().expect("任务仍在");
        assert_eq!(loaded.status, AiTaskStatus::Queued);
        assert_eq!(
            latest_review_task(&conn, "proposal-1")
                .unwrap()
                .map(|task| task.id)
                .as_deref(),
            Some("t1")
        );
    }

    #[test]
    fn review_tasks_record_status_attempts_and_a_redacted_error() {
        let conn = test_db();
        let mut task = AiReviewTask::queued("t1", "proposal-1", 1);
        task.status = AiTaskStatus::Failed;
        task.attempts = 2;
        task.error = Some("认证失败（API Key 无效）：<redacted>".to_string());
        task.error_code = Some("auth".to_string());
        upsert_review_task(&conn, &task).unwrap();
        let loaded = get_review_task(&conn, "t1").unwrap().unwrap();
        assert_eq!(loaded.status, AiTaskStatus::Failed);
        assert_eq!(loaded.attempts, 2);
        assert_eq!(loaded.error_code.as_deref(), Some("auth"));
        assert!(loaded.error.unwrap().contains("<redacted>"));
    }

    #[test]
    fn free_model_catalogs_round_trip_and_replace() {
        let conn = test_db();
        assert!(list_free_model_catalogs(&conn).unwrap().is_empty());
        save_free_model_catalog(
            &conn,
            "openrouter",
            &["a:free".into(), "b:free".into()],
            100,
        )
        .unwrap();
        save_free_model_catalog(&conn, "opencode", &["c-free".into()], 200).unwrap();
        assert!(save_free_model_catalog(&conn, "openrouter", &[], 300).is_err());

        let rows = list_free_model_catalogs(&conn).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].source, "opencode");
        assert_eq!(rows[0].model_ids, vec!["c-free"]);
        assert_eq!(rows[1].source, "openrouter");
        assert_eq!(rows[1].model_ids, vec!["a:free", "b:free"]);
        assert_eq!(rows[1].fetched_at, 100);

        save_free_model_catalog(&conn, "openrouter", &["d:free".into()], 400).unwrap();
        let updated = list_free_model_catalogs(&conn).unwrap();
        assert_eq!(updated[1].model_ids, vec!["d:free"]);
        assert_eq!(updated[1].fetched_at, 400);
    }
}
