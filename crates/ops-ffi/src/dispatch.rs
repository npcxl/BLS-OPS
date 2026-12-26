//! Work command allowlist. Deserialize at the boundary, then invoke typed services.
use super::*;
use serde::{de::DeserializeOwned, Serialize};
mod conversation;
mod database;
mod management;
mod remote;

fn arg<T: DeserializeOwned>(args: &Value, key: &str) -> Result<T, Value> {
    serde_json::from_value(args[key].clone())
        .map_err(|e| json!({"argument":key,"message":e.to_string()}))
}
fn encode<T: Serialize, E: Serialize>(value: Result<T, E>) -> Reply {
    match value {
        Ok(data) => serde_json::to_value(data).map_err(|e| json!(e.to_string())),
        Err(e) => Err(serde_json::to_value(e).unwrap_or_else(|_| json!("Service error"))),
    }
}
fn canonical(method: &str) -> String {
    let mut name = String::new();
    for c in method.chars() {
        if c.is_ascii_uppercase() {
            name.push('_')
        }
        name.push(c.to_ascii_lowercase());
    }
    match name.as_str() {
        "ai_agent" => "ai_chat_agent".into(),
        "ai_agent_run" => "agent_start".into(),
        "ai_agent_answer" | "agent_answer" => "agent_answer_question".into(),
        _ if name.starts_with("ai_agent_") => name[3..].into(),
        _ if name.starts_with("database_") => name.replacen("database_", "db_", 1),
        _ => name,
    }
}

pub async fn invoke(
    method: &str,
    args: Value,
    state: &AppState,
    host: &Host,
    request: u64,
) -> Reply {
    let method = canonical(method);
    let domain = method.split('_').next().unwrap_or_default();
    match domain {
        "agent" | "ai" | "extreme" | "git" | "mcp" | "work" => {
            conversation::run(&method, &args, state, host, request).await
        }
        "audit" | "credential" | "directory" | "docker" | "editor" | "group" | "history"
        | "journal" | "known" | "monitor" | "probe" | "server" | "service" | "session" | "sftp"
        | "ssh" | "transfer" | "trash" => remote::run(&method, &args, state, host, request).await,
        "backup" | "notification" | "open" | "reveal" | "security" => {
            management::run(&method, &args, state, host, request).await
        }
        "db" => database::run(&method, &args, state, host, request).await,
        _ => Err(json!(format!("Unknown method: {method}"))),
    }
}
