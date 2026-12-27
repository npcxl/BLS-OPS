//! Restore display-only lists for already imported messages. No old commands,
//! approval grants or action targets enter the native executor.
use super::*;
use crate::resources::{Observed, Snapshot};
use rust_ops_common::{ids::MessageId, redact::redact_str};
use serde_json::Value;
use std::sync::Arc;

fn field(v: &Value, k: &str, n: usize) -> String {
    plain(v[k].as_str().unwrap_or(""), n)
}

fn plain(raw: &str, n: usize) -> String {
    redact_str(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}

fn snapshot(list: &Value, chat: &str, server: ServerId) -> Option<Snapshot> {
    let belongs = |v: &Value| {
        v["workspaceId"] == chat
            && v["serverId"]
                .as_str()
                .and_then(|s| s.parse::<ServerId>().ok())
                == Some(server)
    };
    if list["type"] != "service-list.v1" || !belongs(list) {
        return None;
    }
    let rows = list["items"].as_array()?;
    let mut items = vec![];
    for item in rows.iter().take(128) {
        if !belongs(item) {
            continue;
        }
        let name = field(item, "name", 180);
        if name.is_empty() {
            continue;
        }
        let kind = field(item, "kind", 50);
        let state = field(item, "status", 48);
        let mut evidence = field(item, "summary", 440);
        // Only the displayed descriptions are kept. Never import the action target.
        let config_paths = item["configPaths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| crate::resources::safe_service_path(s))
            .take(24)
            .map(String::from)
            .collect();
        let ports = item["ports"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                v.as_str()
                    .map(|s| plain(s, 96))
                    .or_else(|| v.as_u64().filter(|n| *n <= 65535).map(|n| n.to_string()))
            })
            .filter(|s| !s.is_empty())
            .take(32)
            .collect();
        for value in item["evidence"]
            .as_array()
            .into_iter()
            .flatten()
            .take(6)
            .filter_map(Value::as_str)
        {
            let line = plain(value, 260);
            if !line.is_empty() && !evidence.contains(&line) {
                if !evidence.is_empty() {
                    evidence.push('\n');
                }
                evidence.push_str(&line);
            }
        }
        items.push(Observed {
            ports,
            config_paths,
            name,
            kind,
            state,
            evidence,
            identity: String::new(),
        });
    }
    if items.is_empty() {
        return None;
    }
    Some(Snapshot {
        docker_only: false,
        server,
        label: field(list, "serverName", 120),
        count: rows.len(),
        partial: items.len() != rows.len(),
        items,
    })
}

/// Only offsets into the already imported, redacted message, never a second
/// copy of the source conversation or tool transcripts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Segment {
    TextEnd(usize),
    Card(usize),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    pub cards: Vec<Snapshot>,
    pub segments: Vec<Segment>,
}

fn layout(msg: &Value, chat: &str, server: Option<ServerId>, body: &str) -> Layout {
    let mut result = Layout::default();
    let mut text = String::new();
    let mut boundary = true;
    for part in msg["parts"].as_array().into_iter().flatten() {
        match part["kind"].as_str() {
            Some("text") => {
                let s = part["text"].as_str().unwrap_or_default();
                if s.is_empty() {
                    continue;
                }
                text.push_str(&redact_str(s));
                if !boundary {
                    result.segments.pop();
                }
                result.segments.push(Segment::TextEnd(text.len()));
                boundary = false;
            }
            Some("service-list") => {
                if let Some(card) = server.and_then(|id| snapshot(&part["list"], chat, id)) {
                    result.segments.push(Segment::Card(result.cards.len()));
                    result.cards.push(card);
                }
                boundary = true;
            }
            _ => boundary = true,
        }
    }
    if text != body || result.segments.len() < 2 {
        result.segments.clear();
    }
    result
}

pub(super) fn restore(path: &Path, store: &Store, space: WorkspaceId) -> Result<()> {
    let mut db = store.open()?;
    if !path.try_exists()? || db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('work_service_history') WHERE name='segments_json')",
        [], |r|r.get::<_,bool>(0))? {
        return Ok(());
    }
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM work_import WHERE id=1 AND pending IS NULL)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let old = source(path)?;
    if !table(&old, "extreme_workspaces")? {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if table(&tx, "work_service_history")? {
        tx.execute_batch(
            "ALTER TABLE work_service_history ADD COLUMN segments_json TEXT NOT NULL DEFAULT '[]'",
        )?;
    } else {
        tx.execute_batch(
            "CREATE TABLE work_service_history(
            message_id TEXT PRIMARY KEY REFERENCES chat_messages(id) ON DELETE CASCADE,
            cards_json TEXT NOT NULL, segments_json TEXT NOT NULL
        )",
        )?;
    }
    {
        let mut stmt=old.prepare("SELECT id,payload_json,updated_at FROM extreme_workspaces WHERE instr(payload_json,'parts')>0")?;
        let mut rows = stmt.query([])?;
        let mut find = tx.prepare(
            "SELECT m.id FROM chat_messages m JOIN chat_sessions s ON s.id=m.session_id
            WHERE m.session_id=?1 AND s.workspace_id=?2 AND m.created_at=?3 AND m.role='assistant'
              AND m.content=?4 GROUP BY m.session_id HAVING count(*)=1",
        )?;
        while let Some(row) = rows.next()? {
            let chat: String = row.get(0)?;
            let Ok(data) = serde_json::from_str::<Value>(&row.get::<_, String>(1)?) else {
                continue;
            };
            if data["id"] != chat {
                continue;
            }
            let server = data["serverId"]
                .as_str()
                .and_then(|s| s.parse::<ServerId>().ok());
            let Some(messages) = data["messages"].as_array() else {
                continue;
            };
            let mut at = messages
                .first()
                .and_then(|m| m["createdAt"].as_i64())
                .unwrap_or(row.get(2)?);
            for msg in messages {
                if !matches!(msg["role"].as_str(), Some("user" | "assistant")) {
                    continue;
                }
                at = at.max(msg["createdAt"].as_i64().unwrap_or(at));
                if msg["role"] != "assistant" || !msg["parts"].is_array() {
                    continue;
                }
                let body = history::body(msg);
                let layout = layout(msg, &chat, server, &body);
                if layout.cards.is_empty() && layout.segments.is_empty() {
                    continue;
                }
                let Some(id) = find
                    .query_row(params![chat, space.to_string(), at, body], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?
                else {
                    continue;
                };
                tx.execute(
                    "INSERT INTO work_service_history(message_id,cards_json,segments_json) VALUES(?,?,?)
                       ON CONFLICT(message_id) DO UPDATE SET cards_json=excluded.cards_json, segments_json=excluded.segments_json",
                    params![id, serde_json::to_string(&layout.cards)?,serde_json::to_string(&layout.segments)?],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn for_session(store: &Store, id: SessionId) -> Result<HashMap<MessageId, Arc<Layout>>> {
    let db = store.open()?;
    let mut result = HashMap::new();
    if !table(&db, "work_service_history")? {
        return Ok(result);
    }
    let mut stmt=db.prepare("SELECT m.id,h.cards_json,h.segments_json FROM chat_messages m JOIN work_service_history h ON m.id=h.message_id WHERE m.session_id=? AND m.role='assistant'")?;
    let mut rows = stmt.query([id.to_string()])?;
    while let Some(row) = rows.next()? {
        if let (Ok(key), Ok(cards)) = (
            row.get::<_, String>(0)?.parse(),
            serde_json::from_str::<Vec<Snapshot>>(&row.get::<_, String>(1)?),
        ) {
            let segments = serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or_default();
            result.insert(key, Arc::new(Layout { cards, segments }));
        }
    }
    Ok(result)
}

#[test]
fn historical_actions_never_become_native_targets() {
    let server = ServerId::new();
    let chat = SessionId::new().to_string();
    let list = serde_json::json!({"type":"service-list.v1","serverId":server,"workspaceId":chat,
        "items":[{"name":"custom","kind":"unknown","serverId":server,"workspaceId":chat,"status":"running",
        "actions":["restart"],"target":"other","summary":"port 80","ports":[80,"8080/tcp"],
        "configPaths":["/srv/stack/proxy.conf","/srv/stack/.env","/srv/../escape.yml"]},
        {"name":"wrong host","workspaceId":chat,"serverId":ServerId::new()}]});
    let s = snapshot(&list, &chat, server).unwrap();
    assert_eq!(s.items.len(), 1);
    assert!(s.items[0].identity.is_empty() && s.partial);
    assert_eq!(s.items[0].config_paths, ["/srv/stack/proxy.conf"]);
    assert_eq!(s.items[0].ports, ["80", "8080/tcp"]);
    assert_eq!(s.items[0].evidence, "port 80");
    assert!(!serde_json::to_string(&s).unwrap().contains("restart"));
    assert!(snapshot(&list, "other", server).is_none());
}

#[test]
fn restored_paragraphs_require_exact_redacted_text_and_keep_original_boundaries() {
    let msg = serde_json::json!({"parts":[{"kind":"text","text":"第一"},{"kind":"text","text":"段"},
        {"kind":"step","text":"never execute"}, {"kind":"text","text":"第二段"}]});
    let layout1 = layout(&msg, "chat", None, "第一段第二段");
    assert_eq!(
        layout1.segments,
        [Segment::TextEnd(9), Segment::TextEnd(18)]
    );
    assert!(layout(&msg, "chat", None, "已编辑").segments.is_empty());
}
