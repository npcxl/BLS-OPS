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

/// 解析 `user@host:port` / `user@host` / `host:port` / `host`（支持 `[ipv6]:port`）。
fn parse_host_spec(raw: &str) -> Option<(Option<&str>, &str, Option<i64>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (user, rest) = match trimmed.rsplit_once('@') {
        Some((u, r)) if !u.trim().is_empty() && !r.trim().is_empty() => (Some(u.trim()), r.trim()),
        _ => (None, trimmed),
    };
    if let Some(bracket_end) = rest.strip_prefix('[').and_then(|s| s.find(']')) {
        let host = &rest[1..1 + bracket_end];
        let tail = &rest[2 + bracket_end..];
        let port = tail.strip_prefix(':').and_then(|p| p.parse::<i64>().ok());
        return (!host.is_empty()).then_some((user, host, port));
    }
    if let Some((h, p)) = rest.rsplit_once(':') {
        if !h.contains(':') {
            if let Ok(port) = p.parse::<i64>() {
                return (!h.is_empty()).then_some((user, h, Some(port)));
            }
        }
    }
    Some((user, rest, None))
}

fn resolve_local_server_id(
    local: &LocalServers,
    orig_server_id: Option<&str>,
    ws_host: Option<&str>,
    match_by_host: bool,
) -> Option<String> {
    if let Some(sid) = orig_server_id.filter(|s| local.ids.contains(*s)) {
        return Some(sid.to_string());
    }
    if !match_by_host {
        return None;
    }
    let (want_user, want_host, want_port) = ws_host.and_then(parse_host_spec)?;
    let matches: Vec<&str> = local
        .entries
        .iter()
        .filter(|srv| {
            srv.host.eq_ignore_ascii_case(want_host)
                && want_user.is_none_or(|u| srv.username == u)
                && want_port.is_none_or(|p| srv.port == p)
        })
        .map(|srv| srv.id.as_str())
        .collect();
    // 严格唯一匹配：恰好命中 1 台时才自动绑定，避免多台同地址服务器误绑。
    if matches.len() == 1 {
        Some(matches[0].to_string())
    } else {
        None
    }
}

fn append_imported_suffix(base: &str, suffix: &str) -> String {
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return suffix.trim().to_string();
    }
    if trimmed.ends_with(suffix) || trimmed.ends_with("（导入）") || trimmed.ends_with("(Imported)")
    {
        return trimmed.to_string();
    }
    format!("{trimmed}{suffix}")
}

fn remap_task_id(old_id: &str, map: &mut HashMap<String, String>) -> String {
    if let Some(existing) = map.get(old_id) {
        return existing.clone();
    }
    let fresh = format!("task-{}", Uuid::new_v4());
    map.insert(old_id.to_string(), fresh.clone());
    fresh
}

fn remap_attachment_id(old_id: &str, map: &mut HashMap<String, String>) -> String {
    if let Some(existing) = map.get(old_id) {
        return existing.clone();
    }
    let fresh = format!("att-{}", Uuid::new_v4());
    map.insert(old_id.to_string(), fresh.clone());
    fresh
}

fn normalize_imported_task_status(status: &str) -> String {
    match status {
        // 导入的历史任务不可能仍处于活跃执行中，收敛为 cancelled 避免误报运行态。
        "running" | "confirming" | "waiting" => "cancelled".to_string(),
        other => other.to_string(),
    }
}

fn rewrite_json_task_id(raw: &str, old_task_id: &str, new_task_id: &str) -> String {
    if raw.trim().is_empty() || !raw.contains(old_task_id) {
        return raw.to_string();
    }
    let Ok(mut val) = serde_json::from_str::<Value>(raw) else {
        return raw.to_string();
    };
    fn walk(v: &mut Value, old_id: &str, new_id: &str) {
        match v {
            Value::Object(map) => {
                for (k, child) in map.iter_mut() {
                    if (k == "taskId" || k == "task_id") && child.as_str() == Some(old_id) {
                        *child = Value::String(new_id.to_string());
                    } else {
                        walk(child, old_id, new_id);
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk(item, old_id, new_id);
                }
            }
            _ => {}
        }
    }
    walk(&mut val, old_task_id, new_task_id);
    serde_json::to_string(&val).unwrap_or_else(|_| raw.to_string())
}

fn rewrite_part(
    part: &mut Value,
    new_ws_id: &str,
    resolved_server_id: Option<&str>,
    task_map: &mut HashMap<String, String>,
    reassigned: bool,
    original_server_id: Option<&str>,
) {
    let Some(obj) = part.as_object_mut() else {
        return;
    };
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mapped_task_id = obj
        .get("taskId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|old| remap_task_id(old, task_map));

    if let Some(ref tid) = mapped_task_id {
        obj.insert("taskId".to_string(), Value::String(tid.clone()));
    }

    match kind.as_str() {
        "step" => {
            if let (Some(tid), Some(step_index)) = (
                mapped_task_id.as_deref(),
                obj.get("stepIndex").and_then(Value::as_i64),
            ) {
                obj.insert(
                    "id".to_string(),
                    Value::String(format!("step-{tid}-{step_index}")),
                );
            } else {
                obj.insert(
                    "id".to_string(),
                    Value::String(format!("step-{}", Uuid::new_v4())),
                );
            }
        }
        "plan" => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("plan-{}", Uuid::new_v4())),
            );
        }
        "question" => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("q-{}", Uuid::new_v4())),
            );
            if matches!(
                obj.get("status").and_then(Value::as_str),
                Some("pending" | "submitting")
            ) {
                obj.insert("status".to_string(), Value::String("expired".to_string()));
            }
            if let Some(q) = obj.get_mut("question").and_then(Value::as_object_mut) {
                q.insert(
                    "questionId".to_string(),
                    Value::String(format!("q-{}", Uuid::new_v4())),
                );
                q.insert(
                    "workspaceId".to_string(),
                    Value::String(new_ws_id.to_string()),
                );
                if let Some(sid) = resolved_server_id {
                    q.insert("serverId".to_string(), Value::String(sid.to_string()));
                } else {
                    q.insert("serverId".to_string(), Value::Null);
                }
                if let Some(ref tid) = mapped_task_id {
                    q.insert("taskId".to_string(), Value::String(tid.clone()));
                } else if let Some(old) = q
                    .get("taskId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                {
                    let tid = remap_task_id(&old, task_map);
                    q.insert("taskId".to_string(), Value::String(tid));
                }
            }
        }
        "service-list" => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("svclist-{}", Uuid::new_v4())),
            );
            if let Some(list) = obj.get_mut("list").and_then(Value::as_object_mut) {
                list.insert(
                    "listId".to_string(),
                    Value::String(format!("svclist-{}", Uuid::new_v4())),
                );
                list.insert(
                    "workspaceId".to_string(),
                    Value::String(new_ws_id.to_string()),
                );
                list.insert("sessionId".to_string(), Value::String(String::new()));
                if let Some(sid) = resolved_server_id {
                    list.insert("serverId".to_string(), Value::String(sid.to_string()));
                } else {
                    list.insert("serverId".to_string(), Value::Null);
                }
                if let Some(ref tid) = mapped_task_id {
                    list.insert("taskId".to_string(), Value::String(tid.clone()));
                } else if let Some(old) = list
                    .get("taskId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                {
                    let tid = remap_task_id(&old, task_map);
                    list.insert("taskId".to_string(), Value::String(tid));
                }
                if let Some(items) = list.get_mut("items").and_then(Value::as_array_mut) {
                    for item in items {
                        if let Some(item_obj) = item.as_object_mut() {
                            item_obj.insert(
                                "serviceId".to_string(),
                                Value::String(format!("svc-{}", Uuid::new_v4())),
                            );
                            item_obj.insert(
                                "workspaceId".to_string(),
                                Value::String(new_ws_id.to_string()),
                            );
                            item_obj.insert("sessionId".to_string(), Value::String(String::new()));
                            item_obj.insert("fromHistory".to_string(), Value::Bool(true));
                            let source_matches = original_server_id.is_some()
                                && item_obj.get("serverId").and_then(Value::as_str)
                                    == original_server_id;
                            if reassigned || (original_server_id.is_some() && !source_matches) {
                                if let Some(target) = item_obj.remove("target") {
                                    item_obj.insert("historicalTarget".into(), target);
                                }
                                if let Some(actions) = item_obj.remove("actions") {
                                    item_obj.insert("historicalActions".into(), actions);
                                }
                                if let Some(paths) = item_obj.remove("configPaths") {
                                    item_obj.insert("historicalConfigPaths".into(), paths);
                                }
                                if let Some(ports) = item_obj.remove("ports") {
                                    item_obj.insert("historicalPorts".into(), ports);
                                }
                                item_obj.insert(
                                    "target".into(),
                                    serde_json::json!({"kind":"unknown", "identifier":""}),
                                );
                                item_obj.insert("actions".into(), serde_json::json!([]));
                            }
                            if let Some(sid) = resolved_server_id {
                                item_obj
                                    .insert("serverId".to_string(), Value::String(sid.to_string()));
                            } else {
                                item_obj.insert("serverId".to_string(), Value::Null);
                            }
                        }
                    }
                }
            }
        }
        _ => {
            obj.insert(
                "id".to_string(),
                Value::String(format!("part-{}", Uuid::new_v4())),
            );
        }
    }
}

fn rewrite_workspace_for_import(
    mut ws: Value,
    local_servers: &LocalServers,
    options: &ExtremeChatImportOptions,
    pinned_updated_at: Option<i64>,
    ws_map: &mut HashMap<String, String>,
    task_map: &mut HashMap<String, String>,
    reassigned: bool,
) -> Option<(String, i64, Value)> {
    let base_title = options
        .mark_imported_title
        .then(|| extract_workspace_title(&ws));
    let obj = ws.as_object_mut()?;
    let old_ws_id = obj
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let new_ws_id = Uuid::new_v4().to_string();
    ws_map.insert(old_ws_id, new_ws_id.clone());

    let original_server_id = obj
        .remove("__archiveOriginalServerId")
        .and_then(|value| value.as_str().map(str::to_string));
    let ws_host = obj.get("host").and_then(Value::as_str).map(str::to_string);
    let resolved_server_id = resolve_local_server_id(
        local_servers,
        obj.get("serverId").and_then(Value::as_str),
        ws_host.as_deref(),
        options.match_server_by_host,
    );

    obj.insert("id".to_string(), Value::String(new_ws_id.clone()));
    obj.insert(
        "serverId".to_string(),
        resolved_server_id
            .as_ref()
            .map(|s| Value::String(s.clone()))
            .unwrap_or(Value::Null),
    );
    obj.insert("sessionId".to_string(), Value::String(String::new()));
    obj.remove("context");

    if let Some(title) = base_title {
        let suffix = options
            .title_suffix
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("（导入）");
        obj.insert(
            "title".to_string(),
            Value::String(append_imported_suffix(&title, suffix)),
        );
    }

    let mut att_map: HashMap<String, String> = HashMap::new();
    if let Some(messages) = obj.get_mut("messages").and_then(Value::as_array_mut) {
        for msg in messages {
            let Some(msg_obj) = msg.as_object_mut() else {
                continue;
            };
            msg_obj.insert(
                "id".to_string(),
                Value::String(format!("msg-{}", Uuid::new_v4())),
            );
            msg_obj.remove("tools");

            if let Some(old_tid) = msg_obj
                .get("taskId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            {
                let new_tid = remap_task_id(&old_tid, task_map);
                msg_obj.insert("taskId".to_string(), Value::String(new_tid));
            }

            if let Some(att_ids) = msg_obj
                .get_mut("attachmentIds")
                .and_then(Value::as_array_mut)
            {
                for item in att_ids {
                    if let Some(old_aid) = item.as_str().map(str::to_string) {
                        *item = Value::String(remap_attachment_id(&old_aid, &mut att_map));
                    }
                }
            }
            if let Some(snaps) = msg_obj
                .get_mut("attachmentSnapshot")
                .and_then(Value::as_array_mut)
            {
                for snap in snaps {
                    if let Some(snap_obj) = snap.as_object_mut() {
                        if let Some(old_aid) = snap_obj
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                        {
                            let new_aid = remap_attachment_id(&old_aid, &mut att_map);
                            snap_obj.insert("id".to_string(), Value::String(new_aid));
                        }
                    }
                }
            }
            if let Some(parts) = msg_obj.get_mut("parts").and_then(Value::as_array_mut) {
                for part in parts {
                    rewrite_part(
                        part,
                        &new_ws_id,
                        resolved_server_id.as_deref(),
                        task_map,
                        reassigned,
                        original_server_id.as_deref(),
                    );
                }
            }
        }
    } else {
        obj.insert("messages".to_string(), Value::Array(Vec::new()));
    }

    if !obj.contains_key("folders") {
        obj.insert("folders".to_string(), Value::Array(Vec::new()));
    }
    if !obj.contains_key("draft") {
        obj.insert("draft".to_string(), Value::String(String::new()));
    }
    if !obj.contains_key("serverKey") {
        obj.insert("serverKey".to_string(), Value::String("[]".to_string()));
    }
    if !obj.contains_key("server") {
        obj.insert("server".to_string(), Value::String(String::new()));
    }
    if !obj.contains_key("host") {
        obj.insert("host".to_string(), Value::Null);
    }

    let updated_at = pinned_updated_at.unwrap_or_else(|| {
        obj.get("updatedAt")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .unwrap_or_else(now_ms)
    });
    obj.insert("updatedAt".to_string(), Value::Number(updated_at.into()));

    Some((
        new_ws_id,
        updated_at,
        Value::Object(Map::from_iter(obj.clone())),
    ))
}

/// 导入对话备份：为所有对话与关联任务重新分配全新 ID，以**新增**方式原子写入数据库，
/// 绝不覆盖或修改已有历史。
pub fn import_chats(conn: &mut Connection, path: &Path) -> Result<ExtremeChatImportResult, String> {
    import_chats_with_options(conn, path, None, &ExtremeChatImportOptions::default())
}

pub fn import_chats_with_mapping(
    conn: &mut Connection,
    path: &Path,
    assignments: Option<HashMap<String, String>>,
) -> Result<ExtremeChatImportResult, String> {
    import_chats_with_options(
        conn,
        path,
        assignments,
        &ExtremeChatImportOptions::default(),
    )
}

pub fn import_chats_with_options(
    conn: &mut Connection,
    path: &Path,
    assignments: Option<HashMap<String, String>>,
    options: &ExtremeChatImportOptions,
) -> Result<ExtremeChatImportResult, String> {
    let (mut envelope, _bytes) = read_archive_file(path)?;
    let mode = envelope.server_mode.as_deref();
    if !matches!(mode, None | Some("included") | Some("assign")) {
        return Err("不支持的备份服务器关联方式".into());
    }
    if mode.is_some() {
        let mut ids = HashSet::new();
        for ws in &envelope.workspaces {
            let id = ws
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .ok_or("备份中的对话缺少标识")?;
            if !ids.insert(id.to_string()) {
                return Err("备份中的对话标识重复".into());
            }
        }
    }
    let source_server_by_workspace: HashMap<String, String> = envelope
        .workspaces
        .iter()
        .filter_map(|ws| {
            Some((
                ws.get("id")?.as_str()?.to_string(),
                ws.get("serverId")?.as_str()?.to_string(),
            ))
        })
        .collect();
    let tx = conn
        .transaction()
        .map_err(|error| format!("开启数据库事务失败：{error}"))?;
    if mode == Some("assign") {
        let assignments = assignments.ok_or("请为每条对话选择服务器")?;
        for ws in &mut envelope.workspaces {
            let obj = ws.as_object_mut().ok_or("备份中的对话格式无效")?;
            let id = obj
                .get("id")
                .and_then(Value::as_str)
                .ok_or("备份中的对话缺少标识")?;
            let server_id = assignments.get(id).ok_or("请为每条对话选择服务器")?;
            let server = crate::db::get_server(&tx, server_id)
                .map_err(|e| e.to_string())?
                .ok_or("所选服务器不存在")?;
            obj.insert("serverId".into(), Value::String(server.id));
            obj.insert("server".into(), Value::String(server.name.clone()));
            obj.insert(
                "host".into(),
                Value::String(format!(
                    "{}@{}:{}",
                    server.username, server.host, server.port
                )),
            );
            obj.insert(
                "serverKey".into(),
                Value::String(
                    serde_json::json!([
                        server.name,
                        format!("{}@{}:{}", server.username, server.host, server.port)
                    ])
                    .to_string(),
                ),
            );
        }
    }
    if mode == Some("included") {
        let map = extreme_chat_archive_servers::create_servers_with_options(
            &tx,
            &envelope.servers,
            options.match_server_by_host,
        )?;
        for ws in &mut envelope.workspaces {
            let obj = ws.as_object_mut().ok_or("备份中的对话格式无效")?;
            let old = obj
                .get("serverId")
                .and_then(Value::as_str)
                .ok_or("备份中的对话缺少服务器关联")?;
            let original = old.to_string();
            let new = map.get(&original).ok_or("备份缺少对话关联的服务器配置")?;
            let local = crate::db::get_server(&tx, new)
                .map_err(|e| e.to_string())?
                .ok_or("导入的服务器配置不存在")?;
            let host = format!("{}@{}:{}", local.username, local.host, local.port);
            obj.insert("__archiveOriginalServerId".into(), Value::String(original));
            obj.insert("serverId".into(), Value::String(new.clone()));
            obj.insert("server".into(), Value::String(local.name.clone()));
            obj.insert("host".into(), Value::String(host.clone()));
            obj.insert(
                "serverKey".into(),
                Value::String(serde_json::json!([local.name, host]).to_string()),
            );
        }
    }
    let local_servers = load_local_servers(&tx);

    let mut ws_map: HashMap<String, String> = HashMap::new();
    let mut task_map: HashMap<String, String> = HashMap::new();
    let mut rewritten_workspaces: Vec<(String, i64, Value)> = Vec::new();
    let pin_base_ms = options.pin_to_top.then(now_ms);

    for (idx, ws) in envelope.workspaces.into_iter().enumerate() {
        let pinned_updated_at = pin_base_ms.map(|base| base.saturating_sub(idx as i64));
        if let Some(entry) = rewrite_workspace_for_import(
            ws,
            &local_servers,
            options,
            pinned_updated_at,
            &mut ws_map,
            &mut task_map,
            mode == Some("assign"),
        ) {
            rewritten_workspaces.push(entry);
        }
    }

    if rewritten_workspaces.is_empty() {
        return Err("备份文件中没有有效的对话记录".into());
    }

    for (new_ws_id, updated_at, ws_val) in &rewritten_workspaces {
        let payload = serde_json::to_string(ws_val)
            .map_err(|error| format!("序列化导入对话失败：{error}"))?;
        tx.execute(
            "INSERT INTO extreme_workspaces (id, payload_json, updated_at) VALUES (?1, ?2, ?3)",
            params![new_ws_id, payload, updated_at],
        )
        .map_err(|error| format!("写入导入对话失败：{error}"))?;
    }

    let workspace_servers: HashMap<String, String> = rewritten_workspaces
        .iter()
        .filter_map(|(id, _, value)| {
            value
                .get("serverId")
                .and_then(Value::as_str)
                .map(|server| (id.clone(), server.to_string()))
        })
        .collect();
    let mut imported_tasks = 0usize;
    for task in &envelope.tasks {
        let new_task_id = remap_task_id(&task.id, &mut task_map);
        let new_ws_id = task
            .workspace_id
            .as_deref()
            .and_then(|old| ws_map.get(old))
            .cloned();
        let same_source = task
            .workspace_id
            .as_ref()
            .and_then(|id| source_server_by_workspace.get(id))
            .zip(task.server_id.as_ref())
            .is_some_and(|(workspace_server, task_server)| workspace_server == task_server);
        let resolved_server_id =
            if mode == Some("assign") || (mode == Some("included") && same_source) {
                new_ws_id
                    .as_ref()
                    .and_then(|id| workspace_servers.get(id))
                    .cloned()
            } else if mode == Some("included") {
                None
            } else {
                task.server_id
                    .as_deref()
                    .filter(|sid| local_servers.ids.contains(*sid))
                    .map(str::to_string)
                    .or_else(|| {
                        if options.match_server_by_host && same_source {
                            new_ws_id
                                .as_ref()
                                .and_then(|id| workspace_servers.get(id))
                                .cloned()
                        } else {
                            None
                        }
                    })
            };
        let status = normalize_imported_task_status(&task.status);
        let plan_json = rewrite_json_task_id(&task.plan_json, &task.id, &new_task_id);
        let outcome_json = rewrite_json_task_id(&task.outcome_json, &task.id, &new_task_id);
        let changes_json = task
            .changes_json
            .as_deref()
            .map(|raw| rewrite_json_task_id(raw, &task.id, &new_task_id));

        tx.execute(
            "INSERT INTO extreme_tasks (id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, changes_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                new_task_id,
                task.kind,
                task.server,
                resolved_server_id,
                new_ws_id,
                status,
                task.name,
                task.goal,
                task.risk,
                task.summary,
                plan_json,
                outcome_json,
                task.cwd,
                changes_json,
                task.created_at,
            ],
        )
        .map_err(|error| format!("写入导入任务失败：{error}"))?;
        /*
         * 审计链跟着任务走：重新分配 operation_id，但保留目标、审批、状态、
         * 备份与证据，导入后的历史仍能按 id 串起来。
         */
        for operation in &task.operations {
            let new_ws = operation
                .workspace_id
                .as_deref()
                .and_then(|old| ws_map.get(old))
                .cloned()
                .or_else(|| new_ws_id.clone());
            let op_server = resolved_server_id
                .clone()
                .or_else(|| Some(operation.server_id.clone()).filter(|id| !id.is_empty()))
                .or_else(|| task.server_id.clone())
                .unwrap_or_else(|| task.server.clone());
            tx.execute(
                "INSERT INTO agent_operations (id, workspace_id, task_id, server_id, account, \
                 target_kind, target_key, intent_json, approval_json, status, backup_ref, \
                 evidence_json, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    crate::agent::new_operation_id(),
                    new_ws,
                    new_task_id,
                    op_server,
                    operation.account,
                    operation.target_kind,
                    operation.target_key,
                    operation.intent_json,
                    operation.approval_json,
                    operation.status,
                    operation.backup_ref,
                    operation.evidence_json,
                    operation.created_at,
                    operation.updated_at,
                ],
            )
            .map_err(|error| format!("写入导入操作记录失败：{error}"))?;
        }
        imported_tasks += 1;
    }

    tx.commit()
        .map_err(|error| format!("提交导入事务失败：{error}"))?;

    let workspaces: Vec<Value> = rewritten_workspaces
        .into_iter()
        .map(|(_, _, val)| val)
        .collect();
    let imported_messages = count_messages(&workspaces);

    Ok(ExtremeChatImportResult {
        imported_workspaces: workspaces.len(),
        imported_messages,
        imported_tasks,
        workspaces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn export_limits_match_import_limits() {
        assert!(validate_archive_size(
            MAX_DECOMPRESSED_BYTES,
            Some(MAX_ARCHIVE_FILE_BYTES as usize)
        )
        .is_ok());
        assert!(validate_archive_size(MAX_DECOMPRESSED_BYTES + 1, None).is_err());
        assert!(validate_archive_size(1, Some(MAX_ARCHIVE_FILE_BYTES as usize + 1)).is_err());
    }

    fn setup_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE servers (id TEXT PRIMARY KEY);
             INSERT INTO servers (id) VALUES ('srv-local');
             CREATE TABLE extreme_workspaces (
                 id TEXT PRIMARY KEY,
                 payload_json TEXT NOT NULL,
                 updated_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE extreme_tasks (
                 id TEXT PRIMARY KEY,
                 kind TEXT NOT NULL DEFAULT 'deploy',
                 server TEXT NOT NULL DEFAULT '',
                 server_id TEXT,
                 workspace_id TEXT,
                 session_id TEXT NOT NULL DEFAULT '',
                 status TEXT NOT NULL DEFAULT 'success',
                 name TEXT NOT NULL DEFAULT '',
                 goal TEXT NOT NULL DEFAULT '',
                 risk TEXT NOT NULL DEFAULT 'read',
                 summary TEXT NOT NULL DEFAULT '',
                 plan_json TEXT NOT NULL DEFAULT '[]',
                 outcome_json TEXT NOT NULL DEFAULT '',
                 cwd TEXT NOT NULL DEFAULT '',
                 changes_json TEXT,
                 created_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE agent_operations (
                 id TEXT PRIMARY KEY NOT NULL,
                 workspace_id TEXT,
                 task_id TEXT NOT NULL,
                 server_id TEXT NOT NULL,
                 account TEXT NOT NULL DEFAULT '',
                 target_kind TEXT NOT NULL,
                 target_key TEXT NOT NULL DEFAULT '',
                 intent_json TEXT NOT NULL DEFAULT '{}',
                 approval_json TEXT,
                 status TEXT NOT NULL,
                 backup_ref TEXT,
                 evidence_json TEXT,
                 created_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL
             );",
        )
        .unwrap();
        conn
    }

    fn seed_sample(conn: &Connection) {
        let question_part = json!({
            "kind": "question",
            "id": "q-orig-1",
            "taskId": "task-orig-1",
            "status": "pending",
            "draftSelected": [],
            "draftCustom": "",
            "draftCustomActive": false,
            "question": {
                "questionId": "q-orig-1",
                "taskId": "task-orig-1",
                "workspaceId": "ws-orig-1",
                "serverId": "srv-local",
                "question": "确认重启？",
                "kind": "single",
                "options": [],
                "allowCustom": false,
                "deadline": 0
            }
        });
        let service_item = json!({
            "serviceId": "svc-orig-1",
            "workspaceId": "ws-orig-1",
            "serverId": "srv-local",
            "serverName": "prod-a",
            "sessionId": "ssh-live-1",
            "kind": "systemd",
            "name": "nginx",
            "status": "running",
            "statusText": "running",
            "summary": "active",
            "target": { "kind": "systemd", "unit": "nginx.service" },
            "actions": [],
            "verifiedAt": 1700000000000i64
        });
        let service_list_part = json!({
            "kind": "service-list",
            "id": "sl-orig-1",
            "taskId": "task-orig-1",
            "list": {
                "type": "service-list.v1",
                "listId": "svclist-orig-1",
                "taskId": "task-orig-1",
                "title": "服务列表",
                "workspaceId": "ws-orig-1",
                "serverId": "srv-local",
                "serverName": "prod-a",
                "sessionId": "ssh-live-1",
                "verifiedAt": 1700000000000i64,
                "items": [service_item]
            }
        });
        let ws = json!({
            "id": "ws-orig-1",
            "serverId": "srv-local",
            "server": "prod-a",
            "host": "10.0.0.1",
            "serverKey": "[\"prod-a\",\"10.0.0.1\"]",
            "sessionId": "ssh-live-1",
            "folders": ["/etc/nginx"],
            "draft": "",
            "title": "排查 Nginx 502",
            "updatedAt": 1700000001000i64,
            "messages": [
                {
                    "id": "msg-orig-1",
                    "role": "user",
                    "text": "帮我看下 Nginx 为什么 502",
                    "attachmentIds": ["att-orig-1"],
                    "attachmentSnapshot": [{ "id": "att-orig-1", "name": "nginx.conf", "size": 120 }]
                },
                {
                    "id": "msg-orig-2",
                    "role": "assistant",
                    "text": "已核查 Nginx 配置与上游端口。".repeat(20),
                    "taskId": "task-orig-1",
                    "parts": [
                        { "kind": "text", "id": "txt-1", "text": "正在检查" },
                        { "kind": "step", "id": "step-task-orig-1-0", "taskId": "task-orig-1", "stepIndex": 0 },
                        question_part,
                        service_list_part
                    ]
                }
            ]
        });
        conn.execute(
            "INSERT INTO extreme_workspaces (id, payload_json, updated_at) VALUES (?1, ?2, ?3)",
            params![
                "ws-orig-1",
                serde_json::to_string(&ws).unwrap(),
                1700000001000i64
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO extreme_tasks (id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, changes_json, created_at)
             VALUES ('task-orig-1', 'agent', 'prod-a', 'srv-local', 'ws-orig-1', 'ssh-live-1', 'running', '查 502', '查 502', 'read', 'ok', '[]', '', '/root', '[{\"taskId\":\"task-orig-1\",\"path\":\"/etc/nginx/nginx.conf\"}]', 1700000000000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_operations (id, workspace_id, task_id, server_id, account, \
             target_kind, target_key, intent_json, approval_json, status, backup_ref, \
             evidence_json, created_at, updated_at) \
             VALUES ('op-orig-1', 'ws-orig-1', 'task-orig-1', 'srv-local', '', 'file', \
             '/etc/nginx/nginx.conf', '{\"tool\":\"write_file\",\"permission\":\"ask\"}', \
             NULL, 'verified', '/etc/nginx/nginx.conf.bls-bak-1', '{\"exitKnown\":true}', \
             1700000000000, 1700000000001)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn export_and_repeated_imports_allocate_fresh_ids_and_preserve_originals() {
        let mut conn = setup_db();
        seed_sample(&conn);

        let archive_path =
            std::env::temp_dir().join(format!("bls-chat-test-{}.blschat", Uuid::new_v4()));

        // 1) 导出并验证压缩体积显著小于原 JSON
        let summary = export_chats(&conn, &archive_path, None, "0.1.43").unwrap();
        assert_eq!(summary.workspaces, 1);
        assert_eq!(summary.messages, 2);
        assert_eq!(summary.tasks, 1);
        assert!(
            summary.bytes < summary.uncompressed_bytes,
            "compressed={} uncompressed={}",
            summary.bytes,
            summary.uncompressed_bytes
        );

        // 2) 预览不写库，能识别标题与条数
        let preview = preview_chat_import(&archive_path).unwrap();
        assert_eq!(preview.workspaces, 1);
        assert_eq!(preview.tasks, 1);
        assert_eq!(preview.items[0].title, "排查 Nginx 502");

        // 3) 第一次导入 + 第二次重复导入同一个文件：每次都新增，且 ID 全新不复用老 ID
        let first = import_chats(&mut conn, &archive_path).unwrap();
        let second = import_chats(&mut conn, &archive_path).unwrap();

        let ws1 = &first.workspaces[0];
        let ws2 = &second.workspaces[0];
        let ws1_id = ws1["id"].as_str().unwrap();
        let ws2_id = ws2["id"].as_str().unwrap();
        assert_ne!(ws1_id, "ws-orig-1");
        assert_ne!(ws2_id, "ws-orig-1");
        assert_ne!(ws1_id, ws2_id);

        // 校验消息、任务、步骤片段、服务卡、提问、附件 ID 全部重分配且内部自洽
        let msg1 = &ws1["messages"][1];
        let new_task_id_1 = msg1["taskId"].as_str().unwrap();
        let new_task_id_2 = ws2["messages"][1]["taskId"].as_str().unwrap();
        assert_ne!(new_task_id_1, "task-orig-1");
        assert_ne!(new_task_id_2, "task-orig-1");
        assert_ne!(new_task_id_1, new_task_id_2);

        let parts1 = msg1["parts"].as_array().unwrap();
        assert_eq!(parts1[1]["taskId"].as_str(), Some(new_task_id_1));
        assert_eq!(
            parts1[1]["id"].as_str(),
            Some(format!("step-{new_task_id_1}-0").as_str())
        );
        // pending question 已被收敛为 expired
        assert_eq!(parts1[2]["status"].as_str(), Some("expired"));
        assert_eq!(
            parts1[2]["question"]["taskId"].as_str(),
            Some(new_task_id_1)
        );
        assert_eq!(parts1[2]["question"]["workspaceId"].as_str(), Some(ws1_id));
        // service-list 已被重分配并标为 fromHistory = true
        assert_eq!(parts1[3]["list"]["taskId"].as_str(), Some(new_task_id_1));
        assert_eq!(parts1[3]["list"]["workspaceId"].as_str(), Some(ws1_id));
        assert_eq!(
            parts1[3]["list"]["items"][0]["fromHistory"].as_bool(),
            Some(true)
        );
        assert_ne!(
            parts1[3]["list"]["items"][0]["serviceId"].as_str(),
            Some("svc-orig-1")
        );

        // 附件 ID 在 attachmentIds 与 attachmentSnapshot 中一致重映射
        let att_id = ws1["messages"][0]["attachmentIds"][0].as_str().unwrap();
        assert_ne!(att_id, "att-orig-1");
        assert_eq!(
            ws1["messages"][0]["attachmentSnapshot"][0]["id"].as_str(),
            Some(att_id)
        );

        // 数据库中原有 1 条 + 导入 2 次 = 3 条对话与 3 条任务；导入的 running 任务已收敛为 cancelled
        let ws_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM extreme_workspaces", [], |r| r.get(0))
            .unwrap();
        let task_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM extreme_tasks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ws_count, 3);
        assert_eq!(task_count, 3);

        let (imported_status, imported_ws_id, imported_changes): (String, String, String) = conn
            .query_row(
                "SELECT status, workspace_id, changes_json FROM extreme_tasks WHERE id = ?1",
                params![new_task_id_1],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(imported_status, "cancelled");
        assert_eq!(imported_ws_id, ws1_id);
        assert!(imported_changes.contains(new_task_id_1));
        assert!(!imported_changes.contains("task-orig-1"));

        // 写操作审计跟着任务走：两次导入各留一条，id 全新、目标与证据保留。
        let mut op_stmt = conn
            .prepare(
                "SELECT id, task_id, target_key, status, intent_json, backup_ref \
                 FROM agent_operations ORDER BY created_at ASC",
            )
            .unwrap();
        let ops: Vec<(String, String, String, String, String, Option<String>)> = op_stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert_eq!(ops.len(), 3, "original + two imports");
        assert!(ops.iter().any(|(id, ..)| id == "op-orig-1"));
        let imported_ops: Vec<_> = ops
            .iter()
            .filter(|(_, task_id, ..)| task_id != "task-orig-1")
            .cloned()
            .collect();
        assert_eq!(imported_ops.len(), 2);
        for (id, task_id, target, status, intent, backup) in &imported_ops {
            assert_ne!(id.as_str(), "op-orig-1");
            assert_ne!(task_id.as_str(), "task-orig-1");
            assert_eq!(target, "/etc/nginx/nginx.conf");
            assert_eq!(status, "verified");
            assert!(intent.contains("\"permission\":\"ask\""));
            assert_eq!(backup.as_deref(), Some("/etc/nginx/nginx.conf.bls-bak-1"));
        }
        assert_ne!(imported_ops[0].0, imported_ops[1].0);

        let _ = fs::remove_file(&archive_path);
    }

    #[test]
    fn corrupted_or_wrong_files_are_rejected_without_touching_db() {
        let mut conn = setup_db();
        seed_sample(&conn);

        let archive_path =
            std::env::temp_dir().join(format!("bls-chat-corrupt-{}.blschat", Uuid::new_v4()));
        export_chats(&conn, &archive_path, None, "0.1.43").unwrap();

        let original_bytes = fs::read(&archive_path).unwrap();

        // 1) 非备份文件（纯文本 JSON）
        let plain_err = decode_archive(br#"{"workspaces":[]}"#).unwrap_err();
        assert!(plain_err.contains(".blschat"));

        // 2) 截断损坏
        let truncated_err =
            decode_archive(&original_bytes[..original_bytes.len() - 12]).unwrap_err();
        assert!(truncated_err.contains("损坏") || truncated_err.contains("截断"));

        // 3) 修改 SHA-256 摘要（模拟篡改/比特翻转）
        let mut tampered = original_bytes.clone();
        tampered[12] ^= 0xFF;
        let hash_err = decode_archive(&tampered).unwrap_err();
        assert!(hash_err.contains("SHA-256"));

        // 确认损坏文件导入不会写入数据库
        fs::write(&archive_path, &tampered).unwrap();
        assert!(import_chats(&mut conn, &archive_path).is_err());
        let ws_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM extreme_workspaces", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ws_count, 1);

        let _ = fs::remove_file(&archive_path);
    }
}
