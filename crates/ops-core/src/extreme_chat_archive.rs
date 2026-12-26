//! 超能模式对话的压缩导出与安全导入（`.blschat`）。
//!
//! # 格式设计（小体积、防损坏、可识别）
//!
//! ```text
//! Bytes  0..8   : ASCII 魔数 `BLSCHAT\x01`（快速识别文件类型与容器版本）
//! Bytes  8..40  : 未压缩 UTF-8 JSON 正文的 32 字节原始 SHA-256 摘要
//! Bytes 40..    : Gzip（`flate2::Compression::best()`）压缩后的紧凑 JSON
//! ```
//!
//! - **体积小**：聊天正文、工具输出与 Diff 经最优档 Gzip 压缩后通常缩减 80%–90%。
//! - **防损坏**：写入走同目录临时文件 + `sync_all` + 原子 `rename`；读取同时校验
//!   魔数、Gzip CRC32/ISIZE、解压上限（64 MiB 防炸弹）与 SHA-256 摘要，截断、
//!   比特翻转或错选文件都会在落库前被明确拒绝。
//! - **导入即新增（全量重分配 ID）**：每次导入都会为所有对话（workspace）、任务
//!   （task）、消息（message）、片段（part）、服务卡片、提问与附件快照重新分配全新
//!   UUID，并在 `extreme_workspaces` 与 `extreme_tasks` 间保持引用一致；重复导入同一份
//!   文件也不会覆盖或冲掉已有历史。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::extreme_chat_archive_servers::{self, ArchivedServer};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// 二进制容器魔数 + 容器格式版本（1 字节）。
pub const MAGIC: &[u8; 8] = b"BLSCHAT\x01";
const HEADER_LEN: usize = 8 + 32;
const ARCHIVE_FORMAT: &str = "bls-ops.extreme-chats.v1";
const ARCHIVE_VERSION: u32 = 2;
/// 单个压缩包上限（16 MiB），防止误选超大非备份文件耗尽内存。
const MAX_ARCHIVE_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// 解压后 JSON 上限（64 MiB），防止恶意或异常压缩炸弹。
const MAX_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

fn validate_archive_size(uncompressed: usize, compressed: Option<usize>) -> Result<(), String> {
    if uncompressed > MAX_DECOMPRESSED_BYTES {
        return Err("所选对话过多，备份内容超过 64 MB，请减少选择后重试".into());
    }
    if compressed.is_some_and(|size| size as u64 > MAX_ARCHIVE_FILE_BYTES) {
        return Err("所选对话的备份超过 16 MB，请减少选择后重试".into());
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedTask {
    pub id: String,
    pub kind: String,
    pub server: String,
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub session_id: String,
    pub status: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub risk: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub plan_json: String,
    #[serde(default)]
    pub outcome_json: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub changes_json: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    /// 写操作审计链：导出时一并带走，导入时按新 task id 重新挂回。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<ArchivedOperation>,
}

/// 一条写操作审计记录（`agent_operations` 的归档形态）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedOperation {
    pub id: String,
    #[serde(default)]
    pub workspace_id: Option<String>,
    pub task_id: String,
    #[serde(default)]
    pub server_id: String,
    #[serde(default)]
    pub account: String,
    pub target_kind: String,
    #[serde(default)]
    pub target_key: String,
    #[serde(default)]
    pub intent_json: String,
    #[serde(default)]
    pub approval_json: Option<String>,
    pub status: String,
    #[serde(default)]
    pub backup_ref: Option<String>,
    #[serde(default)]
    pub evidence_json: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatArchiveEnvelope {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub app_version: String,
    pub exported_at: i64,
    pub workspaces: Vec<Value>,
    #[serde(default)]
    pub tasks: Vec<ArchivedTask>,
    #[serde(default)]
    pub server_mode: Option<String>,
    #[serde(default)]
    pub servers: Vec<ArchivedServer>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeChatExportSummary {
    pub path: String,
    pub bytes: u64,
    pub uncompressed_bytes: u64,
    pub exported_at: i64,
    pub workspaces: usize,
    pub messages: usize,
    pub tasks: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeChatPreviewItem {
    pub id: String,
    pub title: String,
    pub server: String,
    pub messages: usize,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeChatImportPreview {
    pub server_mode: Option<String>,
    pub servers: usize,
    pub app_version: String,
    pub exported_at: i64,
    pub bytes: u64,
    pub workspaces: usize,
    pub messages: usize,
    pub tasks: usize,
    pub items: Vec<ExtremeChatPreviewItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeChatImportOptions {
    /// 是否将导入对话的活跃时间设为当前时刻（置顶显示）。
    #[serde(default)]
    pub pin_to_top: bool,
    /// 是否给导入对话标题追加区分后缀（例如「（导入）」）。
    #[serde(default)]
    pub mark_imported_title: bool,
    /// 标题后缀文案（前端按当前语言传入，默认「（导入）」）。
    #[serde(default)]
    pub title_suffix: Option<String>,
    /// 原 serverId 在本机不存在时，是否按主机地址唯一匹配自动关联本机服务器。
    #[serde(default)]
    pub match_server_by_host: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeChatImportResult {
    pub imported_workspaces: usize,
    pub imported_messages: usize,
    pub imported_tasks: usize,
    pub workspaces: Vec<Value>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 编码为 `.blschat` 字节流：`MAGIC(8) + SHA256(32) + Gzip(minified JSON)`。
pub fn encode_archive(envelope: &ChatArchiveEnvelope) -> Result<(Vec<u8>, u64), String> {
    let json_bytes =
        serde_json::to_vec(envelope).map_err(|error| format!("序列化对话备份失败：{error}"))?;
    validate_archive_size(json_bytes.len(), None)?;
    let uncompressed_bytes = json_bytes.len() as u64;
    let digest = Sha256::digest(&json_bytes);

    let mut out = Vec::with_capacity(HEADER_LEN + (json_bytes.len() / 4).max(128));
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&digest);
    {
        let mut encoder = GzEncoder::new(&mut out, Compression::best());
        encoder
            .write_all(&json_bytes)
            .map_err(|error| format!("压缩对话备份失败：{error}"))?;
        encoder
            .finish()
            .map_err(|error| format!("封装压缩流失败：{error}"))?;
    }
    validate_archive_size(json_bytes.len(), Some(out.len()))?;
    Ok((out, uncompressed_bytes))
}

/// 解码并严格校验 `.blschat` 字节流（魔数 + Gzip 完整性 + 解压上限 + SHA-256 + 协议版本）。
pub fn decode_archive(raw: &[u8]) -> Result<ChatArchiveEnvelope, String> {
    if raw.len() < 8 || &raw[..8] != MAGIC {
        return Err("无法识别该文件：仅支持由本应用导出的 .blschat 对话备份文件".into());
    }
    if raw.len() < HEADER_LEN {
        return Err("文件不是有效的对话备份（文件头不完整或已损坏）".into());
    }
    let expected_hash = &raw[8..HEADER_LEN];
    let compressed = &raw[HEADER_LEN..];

    let mut decoder = GzDecoder::new(compressed);
    let mut json_bytes = Vec::new();
    let mut limited = (&mut decoder).take((MAX_DECOMPRESSED_BYTES as u64) + 1);
    limited
        .read_to_end(&mut json_bytes)
        .map_err(|_| "对话备份文件已损坏或被截断（解压校验失败）".to_string())?;
    if json_bytes.len() > MAX_DECOMPRESSED_BYTES {
        return Err("对话备份解压后体积超过安全上限（64 MB），已拒绝导入".into());
    }

    let actual_hash = Sha256::digest(&json_bytes);
    if actual_hash.as_slice() != expected_hash {
        return Err("对话备份完整性校验失败（SHA-256 不匹配，文件可能已损坏或被修改）".into());
    }

    let envelope: ChatArchiveEnvelope = serde_json::from_slice(&json_bytes)
        .map_err(|error| format!("对话备份内容格式损坏：{error}"))?;
    if envelope.format != ARCHIVE_FORMAT {
        return Err(format!("不支持的对话备份格式：{}", envelope.format));
    }
    if envelope.version != 1 && envelope.version != ARCHIVE_VERSION {
        return Err(format!(
            "不支持的对话备份版本：v{}（当前支持 v{}）",
            envelope.version, ARCHIVE_VERSION
        ));
    }
    if envelope.version == 2
        && !matches!(envelope.server_mode.as_deref(), Some("included" | "assign"))
    {
        return Err("备份缺少有效的服务器关联方式".into());
    }
    if envelope.workspaces.is_empty() {
        return Err("备份文件中不包含任何可导入的对话".into());
    }
    Ok(envelope)
}

/// 原子写入：先写同目录临时文件并刷盘，再重命名覆盖目标路径，避免写入中断留下坏文件。
fn write_file_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent).map_err(|error| format!("无法创建导出目录：{error}"))?;
        }
    }
    let tmp_name = format!(
        ".{}.tmp-{}",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("blschat"),
        Uuid::new_v4()
    );
    let tmp_path: PathBuf = target
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));

    let write_res = (|| -> Result<(), String> {
        let mut file =
            File::create(&tmp_path).map_err(|error| format!("无法创建导出文件：{error}"))?;
        file.write_all(bytes)
            .map_err(|error| format!("写入导出文件失败：{error}"))?;
        file.sync_all()
            .map_err(|error| format!("刷盘失败：{error}"))?;
        Ok(())
    })();

    if let Err(error) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }

    if let Err(error) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("保存导出文件失败：{error}"));
    }
    Ok(())
}

fn read_archive_file(path: &Path) -> Result<(ChatArchiveEnvelope, u64), String> {
    let meta = fs::metadata(path).map_err(|error| format!("无法读取备份文件：{error}"))?;
    if !meta.is_file() {
        return Err("请选择一个有效的 .blschat 备份文件".into());
    }
    let size = meta.len();
    if size > MAX_ARCHIVE_FILE_BYTES {
        return Err("备份文件超过 16 MB 上限，请确认是否选错了文件".into());
    }
    let raw = fs::read(path).map_err(|error| format!("读取备份文件失败：{error}"))?;
    let envelope = decode_archive(&raw)?;
    Ok((envelope, size))
}

fn collect_task_ids_in_workspace(workspace: &Value, out: &mut HashSet<String>) {
    let Some(messages) = workspace.get("messages").and_then(Value::as_array) else {
        return;
    };
    for msg in messages {
        if let Some(tid) = msg
            .get("taskId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            out.insert(tid.to_string());
        }
        if let Some(parts) = msg.get("parts").and_then(Value::as_array) {
            for part in parts {
                if let Some(tid) = part
                    .get("taskId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.insert(tid.to_string());
                }
                if let Some(tid) = part
                    .get("list")
                    .and_then(|l| l.get("taskId"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.insert(tid.to_string());
                }
                if let Some(tid) = part
                    .get("question")
                    .and_then(|q| q.get("taskId"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.insert(tid.to_string());
                }
            }
        }
    }
}

fn count_messages(workspaces: &[Value]) -> usize {
    workspaces
        .iter()
        .map(|ws| {
            ws.get("messages")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        })
        .sum()
}

fn extract_workspace_title(ws: &Value) -> String {
    if let Some(title) = ws
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return title.chars().take(80).collect();
    }
    if let Some(messages) = ws.get("messages").and_then(Value::as_array) {
        for msg in messages {
            if msg.get("role").and_then(Value::as_str) == Some("user") {
                if let Some(first_line) = msg
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .and_then(|t| t.lines().next())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return first_line.chars().take(80).collect();
                }
            }
        }
    }
    "未命名对话".to_string()
}

/// 导出对话与关联任务记录到压缩的 `.blschat` 文件。
///
/// `workspace_ids` 为 `None` 或空时导出全部对话；否则只导出指定对话。
pub fn export_chats(
    conn: &Connection,
    target: &Path,
    workspace_ids: Option<&[String]>,
    app_version: &str,
) -> Result<ExtremeChatExportSummary, String> {
    export_chats_with_mode(conn, target, workspace_ids, app_version, None)
}

pub fn export_chats_with_mode(
    conn: &Connection,
    target: &Path,
    workspace_ids: Option<&[String]>,
    app_version: &str,
    server_mode: Option<&str>,
) -> Result<ExtremeChatExportSummary, String> {
    if !matches!(server_mode, None | Some("included") | Some("assign")) {
        return Err("不支持的服务器导出方式".into());
    }
    let filter: Option<HashSet<&str>> = workspace_ids
        .filter(|ids| !ids.is_empty())
        .map(|ids| ids.iter().map(String::as_str).collect());

    let mut stmt = conn
        .prepare("SELECT payload_json FROM extreme_workspaces ORDER BY updated_at DESC")
        .map_err(|error| format!("读取对话列表失败：{error}"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| format!("查询对话列表失败：{error}"))?;

    let mut workspaces = Vec::new();
    let mut exported_ws_ids = HashSet::new();
    let mut referenced_task_ids = HashSet::new();

    for row in rows {
        let raw = row.map_err(|error| format!("读取对话记录失败：{error}"))?;
        let Ok(mut ws) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(id) = ws
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        if let Some(allowed) = filter.as_ref() {
            if !allowed.contains(id.as_str()) {
                continue;
            }
        }
        // 清理连接会话 ID（换机或重开后无效），保留完整对话与工具轨迹。
        if let Some(obj) = ws.as_object_mut() {
            obj.insert("sessionId".to_string(), Value::String(String::new()));
            obj.remove("context");
        }
        collect_task_ids_in_workspace(&ws, &mut referenced_task_ids);
        exported_ws_ids.insert(id);
        workspaces.push(ws);
    }

    if workspaces.is_empty() {
        return Err("当前没有可导出的对话记录".into());
    }

    /*
     * 写操作审计单独查一次并按 task 分组：历史页与导出都按 operation_id 串联。
     * 老库若还没有这张表，导出照常进行（审计是附加信息，不是导出的前提）。
     */
    let mut operations_by_task: HashMap<String, Vec<ArchivedOperation>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, workspace_id, task_id, server_id, account, target_kind, target_key, \
         intent_json, approval_json, status, backup_ref, evidence_json, created_at, updated_at \
         FROM agent_operations ORDER BY created_at ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok(ArchivedOperation {
                id: row.get(0)?,
                workspace_id: row.get(1)?,
                task_id: row.get(2)?,
                server_id: row.get(3)?,
                account: row.get(4)?,
                target_kind: row.get(5)?,
                target_key: row.get(6)?,
                intent_json: row.get(7)?,
                approval_json: row.get(8)?,
                status: row.get(9)?,
                backup_ref: row.get(10)?,
                evidence_json: row.get(11)?,
                created_at: row.get(12)?,
                updated_at: row.get(13)?,
            })
        }) {
            for record in rows.flatten() {
                operations_by_task
                    .entry(record.task_id.clone())
                    .or_default()
                    .push(record);
            }
        }
    }

    let mut task_stmt = conn
        .prepare(
            "SELECT id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, changes_json, created_at
             FROM extreme_tasks
             ORDER BY created_at DESC",
        )
        .map_err(|error| format!("读取关联任务失败：{error}"))?;
    let task_rows = task_stmt
        .query_map([], |row| {
            Ok(ArchivedTask {
                id: row.get(0)?,
                kind: row.get(1)?,
                server: row.get(2)?,
                server_id: row.get(3)?,
                workspace_id: row.get(4)?,
                session_id: String::new(),
                status: row.get(6)?,
                name: row.get(7)?,
                goal: row.get(8)?,
                risk: row.get(9)?,
                summary: row.get(10)?,
                plan_json: row.get(11)?,
                outcome_json: row.get(12)?,
                cwd: row.get(13)?,
                changes_json: row.get(14)?,
                created_at: row.get(15)?,
                operations: Vec::new(),
            })
        })
        .map_err(|error| format!("查询关联任务失败：{error}"))?;

    let mut tasks = Vec::new();
    for row in task_rows {
        let mut task = row.map_err(|error| format!("读取任务行失败：{error}"))?;
        let belongs_to_ws = task
            .workspace_id
            .as_deref()
            .is_some_and(|ws_id| exported_ws_ids.contains(ws_id));
        if belongs_to_ws || referenced_task_ids.contains(&task.id) {
            task.operations = operations_by_task.remove(&task.id).unwrap_or_default();
            tasks.push(task);
        }
    }

    let servers = if server_mode == Some("included") {
        let ids: HashSet<String> = workspaces
            .iter()
            .map(|ws| {
                ws.get("serverId")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .ok_or("所选对话有未关联服务器，无法连同服务器导出")
            })
            .collect::<Result<_, _>>()?;
        extreme_chat_archive_servers::collect_servers(conn, &ids)?
    } else {
        Vec::new()
    };
    if server_mode == Some("assign") {
        for ws in &mut workspaces {
            if let Some(obj) = ws.as_object_mut() {
                obj.insert("serverId".into(), Value::Null);
            }
        }
        for task in &mut tasks {
            task.server_id = None;
        }
    }
    let exported_at = now_ms();
    let messages_count = count_messages(&workspaces);
    let envelope = ChatArchiveEnvelope {
        format: ARCHIVE_FORMAT.to_string(),
        version: if server_mode.is_some() {
            ARCHIVE_VERSION
        } else {
            1
        },
        app_version: app_version.to_string(),
        exported_at,
        workspaces,
        tasks,
        server_mode: server_mode.map(str::to_string),
        servers,
    };

    let (encoded, uncompressed_bytes) = encode_archive(&envelope)?;
    write_file_atomic(target, &encoded)?;

    Ok(ExtremeChatExportSummary {
        path: target.to_string_lossy().to_string(),
        bytes: encoded.len() as u64,
        uncompressed_bytes,
        exported_at,
        workspaces: envelope.workspaces.len(),
        messages: messages_count,
        tasks: envelope.tasks.len(),
    })
}

/// 预览导入文件：校验格式与完整性但不写库。
pub fn preview_chat_import(path: &Path) -> Result<ExtremeChatImportPreview, String> {
    let (envelope, bytes) = read_archive_file(path)?;
    let items = envelope
        .workspaces
        .iter()
        .map(|ws| ExtremeChatPreviewItem {
            id: ws
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            title: extract_workspace_title(ws),
            server: ws
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            messages: ws
                .get("messages")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            updated_at: ws.get("updatedAt").and_then(Value::as_i64).unwrap_or(0),
        })
        .collect();

    Ok(ExtremeChatImportPreview {
        server_mode: envelope.server_mode.clone(),
        servers: envelope.servers.len(),
        app_version: envelope.app_version,
        exported_at: envelope.exported_at,
        bytes,
        workspaces: envelope.workspaces.len(),
        messages: count_messages(&envelope.workspaces),
        tasks: envelope.tasks.len(),
        items,
    })
}

#[derive(Debug, Clone)]
struct LocalServerEntry {
    id: String,
    host: String,
    port: i64,
    username: String,
}

#[derive(Debug, Default)]
struct LocalServers {
    ids: HashSet<String>,
    entries: Vec<LocalServerEntry>,
}

fn load_local_servers(conn: &Connection) -> LocalServers {
    let mut out = LocalServers::default();
    let Ok(mut stmt) = conn.prepare("SELECT id, host, port, username FROM servers") else {
        // 兼容只含 id 列的精简单测表。
        if let Ok(mut fallback) = conn.prepare("SELECT id FROM servers") {
            if let Ok(rows) = fallback.query_map([], |row| row.get::<_, String>(0)) {
                out.ids = rows.filter_map(Result::ok).collect();
            }
        }
        return out;
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok(LocalServerEntry {
            id: row.get(0)?,
            host: row.get::<_, String>(1).unwrap_or_default(),
            port: row.get::<_, i64>(2).unwrap_or(22),
            username: row.get::<_, String>(3).unwrap_or_default(),
        })
    }) else {
        return out;
    };
    for entry in rows.flatten() {
        out.ids.insert(entry.id.clone());
        out.entries.push(entry);
    }
    out
}

mod import;
pub use import::*;

#[cfg(test)]
mod tests;
