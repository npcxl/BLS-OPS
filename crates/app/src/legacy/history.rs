use super::*;
use rust_ops_common::{ids::MessageId, redact::redact_str};
use serde_json::Value;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

pub(super) fn body(m: &Value) -> String {
    let raw = text(&m["text"]);
    if !raw.trim().is_empty() {
        return redact_str(raw);
    }
    let mut lines = Vec::new();
    let mut steps = 0;
    for part in m["parts"].as_array().into_iter().flatten() {
        match text(&part["kind"]) {
            "text" if !text(&part["text"]).trim().is_empty() => {
                lines.push(text(&part["text"]).to_owned())
            }
            "step" if part["internal"] != true => steps += 1,
            "service-list" => lines.push("旧版服务列表快照".into()),
            "database-card" => lines.push("旧版数据库查询记录".into()),
            _ => {}
        }
    }
    if steps > 0 {
        lines.push(format!("旧版记录包含 {steps} 项操作"))
    }
    if lines.is_empty() {
        lines.push(
            if m["automation"].is_object() {
                "旧版自动化任务记录"
            } else if m["attachmentIds"].is_array() {
                "旧版附件消息"
            } else {
                "旧版消息无正文"
            }
            .to_owned(),
        )
    }
    redact_str(&lines.join("\n\n"))
}

// Do not replay tool calls or convert approvals and previously generated cards
// to native actions. Each message receives an independent local ID.
pub(super) fn import(
    old: &Connection,
    db: &Connection,
    space: WorkspaceId,
    servers: &HashSet<ServerId>,
    p: &mut Pending,
) -> Result<()> {
    if !table(old, "extreme_workspaces")? {
        return Ok(());
    }
    let mut stmt = old.prepare(
        "SELECT id,payload_json,updated_at FROM extreme_workspaces ORDER BY updated_at DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut insert=db.prepare("INSERT INTO chat_messages(id,session_id,role,content,model,created_at) VALUES(?,?,?,?,?,?)")?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let payload: String = row.get(1)?;
        let (Ok(session), Ok(data)) = (
            id.parse::<SessionId>(),
            serde_json::from_str::<Value>(&payload),
        ) else {
            p.report.skipped += 1;
            continue;
        };
        let Some(messages) = data["messages"].as_array() else {
            p.report.skipped += 1;
            continue;
        };
        if data["id"].as_str().is_some_and(|s| s != id) {
            p.report.skipped += 1;
            continue;
        }
        let updated: i64 = row.get(2)?;
        let created = messages
            .first()
            .and_then(|m| m["createdAt"].as_i64())
            .unwrap_or(updated);
        let mut title = text(&data["title"]).trim();
        if title.is_empty() {
            title = messages
                .iter()
                .filter(|m| m["role"] == "user")
                .map(|m| text(&m["text"]).trim())
                .find(|v| !v.is_empty())
                .unwrap_or("旧版对话")
        }
        let title = redact_str(title)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(64)
            .collect::<String>();
        if db.execute("INSERT INTO chat_sessions(id,workspace_id,title,created_at,updated_at) VALUES(?,?,?,?,?) ON CONFLICT(id) DO NOTHING",
        params![id,space.to_string(),title,created,updated])?==0 {continue}
        p.report.sessions += 1;
        if let Ok(key) = text(&data["databaseProfileId"]).parse::<Uuid>() {
            if p.profiles.iter().any(|v| v.chat_label().0 == key) {
                p.databases.insert(session, key);
            }
        } else if let Ok(key) = text(&data["serverId"]).parse::<ServerId>() {
            if servers.contains(&key) {
                p.targets.insert(session, key);
            }
        }
        let mut at = created;
        for m in messages {
            let role = text(&m["role"]);
            if !matches!(role, "user" | "assistant") {
                p.report.skipped += 1;
                continue;
            }
            at = at.max(m["createdAt"].as_i64().unwrap_or(at));
            p.report.messages += insert.execute(params![
                MessageId::new().to_string(),
                id,
                role,
                body(m),
                redact_str(text(&m["model"])),
                at
            ])?;
        }
    }
    Ok(())
}
