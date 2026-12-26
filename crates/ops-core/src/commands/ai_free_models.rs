//! Public catalogs only. No provider configuration, secrets or user messages.
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

const ROUTER: &str = "https://openrouter.ai/api/v1/models";
const CODE: &str = "https://opencode.ai/docs/console/models.md";
const CODE_CHAT: &str = "https://opencode.ai/inference/openai/v1/chat/completions";

pub async fn ai_free_models(source: String) -> Result<Vec<String>, String> {
    let endpoint = match source.as_str() {
        "openrouter" => ROUTER,
        "opencode" => CODE,
        _ => return Err("unknown_catalog".into()),
    };
    let body = download(endpoint)
        .await
        .map_err(|_| "catalog_unavailable")?;
    if endpoint == ROUTER {
        router_models(&body)
    } else {
        code_models(&body)
    }
    .ok_or_else(|| "unknown_catalog_format".into())
}

pub async fn ai_free_models_cached(
    state: &crate::state::AppState,
) -> crate::ops_error::OpsResult<Vec<crate::db::FreeModelCatalog>> {
    let conn = state
        .db
        .open()
        .map_err(|e| crate::ops_error::OpsError::from_stage("io", e))?;
    crate::db::list_free_model_catalogs(&conn)
        .map_err(|e| crate::ops_error::OpsError::from_stage("io", e))
}

pub async fn ai_free_models_refresh(
    state: &crate::state::AppState,
    source: String,
) -> crate::ops_error::OpsResult<crate::db::FreeModelCatalog> {
    let ids = ai_free_models(source.clone())
        .await
        .map_err(|e| crate::ops_error::OpsError::new("io", e))?;
    let fetched_at = crate::db::AppDb::now();
    let conn = state
        .db
        .open()
        .map_err(|e| crate::ops_error::OpsError::from_stage("io", e))?;
    if !ids.is_empty() {
        crate::db::save_free_model_catalog(&conn, &source, &ids, fetched_at)
            .map_err(|e| crate::ops_error::OpsError::from_stage("io", e))?;
    }
    Ok(crate::db::FreeModelCatalog {
        source,
        model_ids: ids,
        fetched_at,
    })
}

async fn download(endpoint: &str) -> Result<Vec<u8>, ()> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| ())?;
    let mut response = client.get(endpoint).send().await.map_err(|_| ())?;
    if !response.status().is_success() {
        return Err(());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
        if data.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-~/:".contains(&c))
}

fn zero(value: &Value) -> bool {
    if let Some(s) = value.as_str() {
        let (integer, decimal) = s.split_once('.').unwrap_or((s, ""));
        return integer == "0" && decimal.bytes().all(|c| c == b'0') && !s.ends_with('.');
    }
    value.as_f64() == Some(0.0)
}

fn includes(values: &Value, value: &str) -> bool {
    values
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s == value))
}

fn router_models(bytes: &[u8]) -> Option<Vec<String>> {
    let catalog: Value = serde_json::from_slice(bytes).ok()?;
    let rows = catalog.get("data")?.as_array()?;
    let mut ids = BTreeSet::new();
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        // Only dedicated free routes. Never infer free access from a promotional
        // price on a regular paid ID or from an account's remaining allowance.
        if !valid_id(id) || !(id.ends_with(":free") || id == "openrouter/free") {
            continue;
        }
        let Some(prices) = row["pricing"].as_object() else {
            continue;
        };
        if !prices.contains_key("prompt")
            || !prices.contains_key("completion")
            || !prices.values().all(zero)
        {
            continue;
        }
        if !includes(&row["architecture"]["output_modalities"], "text")
            || !includes(&row["architecture"]["input_modalities"], "text")
            || (!row["endpoints"].is_null()
                && !includes(&row["endpoints"], "/api/v1/chat/completions"))
        {
            continue;
        }
        if let Some(expiry) = row["expiration_date"].as_str() {
            if !chrono::NaiveDate::parse_from_str(expiry, "%Y-%m-%d")
                .is_ok_and(|date| date > chrono::Utc::now().date_naive())
            {
                continue;
            }
        }
        ids.insert(id.to_owned());
    }
    Some(ids.into_iter().collect())
}

// OpenCode publishes the compatible endpoint and the per-token prices in
// separate tables. Match the full name in both and require a free-only ID.
fn code_models(bytes: &[u8]) -> Option<Vec<String>> {
    let doc = std::str::from_utf8(bytes).ok()?;
    let mut free_names = HashSet::new();
    let mut models = Vec::new();
    let mut prices_found = false;
    for line in doc.lines() {
        let Some(line) = line.trim().strip_prefix('|') else {
            continue;
        };
        let cells: Vec<_> = line
            .trim_end_matches('|')
            .split('|')
            .map(|s| s.trim().trim_matches('`'))
            .collect();
        match cells.as_slice() {
            [name, id, endpoint, _] if *endpoint == CODE_CHAT && valid_id(id) => {
                models.push((*name, *id));
            }
            ["Model", "Input", "Output", ..] => prices_found = true,
            [name, "Free", "Free", read, write]
                if matches!(*read, "Free" | "-") && matches!(*write, "Free" | "-") =>
            {
                free_names.insert(*name);
            }
            _ => {}
        }
    }
    if models.is_empty() || !prices_found {
        return None;
    }
    let ids: BTreeSet<_> = models
        .into_iter()
        .filter(|(name, id)| id.ends_with("-free") && free_names.contains(name))
        .map(|(_, id)| id.to_owned())
        .collect();
    Some(ids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn free_models_require_free_route_text_and_zero_prices() {
        let good = json!({"id":"org/name:free","pricing":{"prompt":"0.00","completion":0},
            "architecture":{"input_modalities":["text"],"output_modalities":["text"]}});
        let mut rows = vec![good.clone(), good.clone()];
        for (i, (field, value)) in [
            (
                "pricing",
                json!({"prompt":"0","completion":"0","request":"0.1"}),
            ),
            ("pricing", json!({"prompt":"0","completion":"0.001"})),
            ("pricing", json!({"prompt":"0"})),
            ("pricing", json!({"prompt":null,"completion":0})),
            ("pricing", json!({"prompt":"1e-999","completion":"0"})),
            (
                "architecture",
                json!({"input_modalities":["text"],"output_modalities":["image"]}),
            ),
            ("expiration_date", json!("2000-01-01")),
            ("endpoints", json!(["/api/v1/responses"])),
            ("id", json!("paid/model")),
            ("id", json!("bad\nid:free")),
        ]
        .into_iter()
        .enumerate()
        {
            let mut bad = good.clone();
            bad["id"] = json!(format!("bad/{i}:free"));
            bad[field] = value;
            rows.push(bad);
        }
        assert_eq!(
            router_models(&serde_json::to_vec(&json!({"data":rows})).unwrap()).unwrap(),
            ["org/name:free"]
        );
        assert!(router_models(b"{}").is_none());
    }

    #[test]
    fn free_models_match_price_and_chat_protocol_on_opencode() {
        let doc = format!(
            "| A Free | a-free | `{CODE_CHAT}` | SDK |
| B Free | b-free | `{CODE_CHAT}` | SDK |
| C Free | c-free | https://example.org/v1/responses | SDK |
| Model | Input | Output | Cached Read | Cached Write |
| A Free | Free | Free | Free | - |
| B Free | $1 | Free | Free | - |
| C Free | Free | Free | Free | - |"
        );
        assert_eq!(code_models(doc.as_bytes()).unwrap(), ["a-free"]);
        assert!(code_models(b"no prices").is_none());
    }

    #[test]
    #[ignore = "optional live public catalog smoke test"]
    fn free_models_live_catalogs() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            for source in ["openrouter", "opencode"] {
                let items = ai_free_models(source.into()).await.unwrap();
                println!("{source}: {} models", items.len());
            }
        });
    }
}
