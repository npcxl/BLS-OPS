//! 极核模式的**任务历史**：部署 / 查询 / 检测 / 构建 / 文件传输各落一条，重启后还能查。
//!
//! 任务只存计划步骤 + 每步输出 + 结果 + 关键引用；对话正文单独存
//! `extreme_workspaces`（v28），这样聊天记录不再依赖 WebView 的 localStorage。
//! 大文件、完整查询结果与凭据仍不落库。
//!
//! 表结构见 `db::schema` 的 v20 / v21 / v28 迁移。

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter};
use serde::{Deserialize, Serialize};

pub async fn extreme_export_report(
    app: crate::host::Host,
    content: String,
) -> Result<bool, String> {
    if content.len() > 8 * 1024 * 1024 {
        return Err("Report exceeds 8 MiB".to_owned());
    }
    let Some(file) = app.bridge.save("BLS-OPS-report.md", "md")? else {
        return Ok(false);
    };
    let mut path = file;
    if path.extension().is_none() {
        path.set_extension("md");
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    {
        return Err("Select a Markdown file (.md)".to_owned());
    }
    tokio::fs::write(path, content)
        .await
        .map_err(|e| e.to_string())?;
    Ok(true)
}

use crate::ops_error::{OpsError, OpsResult};
use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFolderImport {
    folder: String,
    files: Vec<WorkspaceFolderFile>,
    limited: bool,
}

#[derive(Serialize)]
struct WorkspaceFolderFile {
    path: String,
    data: String,
}

/// Only paths selected in the native picker are accepted. Do not traverse symlinks.
pub async fn extreme_pick_workspace_folders(
    app: crate::host::Host,
) -> OpsResult<Vec<WorkspaceFolderImport>> {
    let folders = app
        .bridge
        .folders()
        .map_err(|e| OpsError::new("local", e))?;
    tokio::task::spawn_blocking(move || {
        use base64::Engine as _;
        use std::{
            fs,
            io::{BufReader, Read as _},
        };

        const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
        let mut remaining_bytes = 16 * 1024 * 1024u64;
        let mut remaining_files = 512usize;
        let mut remaining_entries = 4096usize;
        let mut imports = Vec::new();

        for root in folders {
            let mut imported = WorkspaceFolderImport {
                folder: root.to_string_lossy().into_owned(),
                files: Vec::new(),
                limited: false,
            };
            let root_name = root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("workspace");
            let mut directories = vec![root.clone()];
            'scan: while let Some(directory) = directories.pop() {
                let Ok(entries) = fs::read_dir(directory) else {
                    imported.limited = true;
                    continue;
                };
                for entry in entries {
                    if remaining_entries == 0 || remaining_files == 0 || remaining_bytes == 0 {
                        imported.limited = true;
                        break 'scan;
                    }
                    remaining_entries -= 1;
                    let Ok(entry) = entry else {
                        imported.limited = true;
                        continue;
                    };
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if name == ".git"
                        || name == "node_modules"
                        || name == ".ssh"
                        || name.starts_with(".env")
                        || name.ends_with(".key")
                        || name.ends_with(".pem")
                    {
                        imported.limited = true;
                        continue;
                    }
                    let Ok(file_type) = entry.file_type() else {
                        imported.limited = true;
                        continue;
                    };
                    let path = entry.path();
                    if file_type.is_dir() {
                        directories.push(path);
                    } else if file_type.is_file() {
                        let cap = MAX_FILE_BYTES.min(remaining_bytes);
                        let mut bytes = Vec::new();
                        let result = fs::File::open(&path).and_then(|file| {
                            if file.metadata()?.len() > cap {
                                return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                            }
                            BufReader::new(file).take(cap + 1).read_to_end(&mut bytes)
                        });
                        if result.is_err() || bytes.len() as u64 > cap {
                            imported.limited = true;
                            continue;
                        }
                        let Ok(relative) = path.strip_prefix(&root) else {
                            continue;
                        };
                        let relative = relative
                            .components()
                            .map(|part| part.as_os_str().to_string_lossy())
                            .collect::<Vec<_>>()
                            .join("/");
                        remaining_bytes -= bytes.len() as u64;
                        remaining_files -= 1;
                        imported.files.push(WorkspaceFolderFile {
                            path: format!("{root_name}/{relative}"),
                            data: base64::engine::general_purpose::STANDARD.encode(bytes),
                        });
                    }
                }
            }
            imports.push(imported);
        }
        imports
    })
    .await
    .map_err(db_error)
}

/// 老记录（v20 之前）没有类型，只能是部署。
fn default_kind() -> String {
    "deploy".to_string()
}

/// 老记录没有风险列：按只读处理，等下一次保存时被真实步骤覆盖。
fn default_risk() -> String {
    "read".to_string()
}

/// 一条任务记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeTaskRecord {
    pub id: String,
    /// `deploy` / `query` / `probe` / `build` / `automation` / `transfer`。
    #[serde(default = "default_kind")]
    pub kind: String,
    /// 目标服务器展示名。
    pub server: String,
    /// 服务器配置 id（同名 / 同地址不同账号靠它区分）；旧记录为 `None`。
    #[serde(default)]
    pub server_id: Option<String>,
    /// 发起这条任务的对话（workspace）；旧记录为 `None`（未关联）。
    #[serde(default)]
    pub workspace_id: Option<String>,
    /// 生成计划时的 SSH 会话 id（仅供关联历史，不保证仍然有效）。
    pub session_id: String,
    /// `success` / `failed` / `cancelled`，以及执行中的 `running` / `waiting`。
    pub status: String,
    /// 用户自定义名称（为空时前端显示 `goal` / `summary`）。
    #[serde(default)]
    pub name: String,
    /// 本次任务的用户目标：**类型与标题**从它来，不再按步骤风险推断。
    #[serde(default)]
    pub goal: String,
    /// 本次任务的最高风险：`read` / `write` / `danger`。与类型分开记录。
    #[serde(default = "default_risk")]
    pub risk: String,
    /// 一句话结论（成功 / 卡在几步）—— 列表里的摘要，不做标题。
    pub summary: String,
    /// 完整步骤的 JSON（含 stdout / stderr / 退出码）。
    pub plan_json: String,
    /// 终态验证结论（JSON）；旧记录为空串。
    #[serde(default)]
    pub outcome_json: String,
    /// 任务当前目录（恢复执行的起点）；旧记录为空。
    #[serde(default)]
    pub cwd: String,
    /// 毫秒时间戳。
    pub created_at: i64,
}

fn db_error(error: impl ToString) -> OpsError {
    OpsError::from_stage("io", error)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtremeMemory {
    id: String,
    scope: String,
    server_id: Option<String>,
    workspace_id: Option<String>,
    content: String,
    #[serde(default)]
    title: String,
    source: String,
    updated_at: i64,
}

pub fn extreme_memory_list(state: &AppState) -> OpsResult<Vec<ExtremeMemory>> {
    let conn = state.db.open().map_err(db_error)?;
    let mut stmt = conn.prepare("SELECT id, scope, server_id, workspace_id, content, source, updated_at, title FROM extreme_memories ORDER BY updated_at DESC LIMIT 2000").map_err(db_error)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ExtremeMemory {
                id: row.get(0)?,
                scope: row.get(1)?,
                server_id: row.get(2)?,
                workspace_id: row.get(3)?,
                content: row.get(4)?,
                source: row.get(5)?,
                updated_at: row.get(6)?,
                title: row.get(7)?,
            })
        })
        .map_err(db_error)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db_error)
}

fn read_context_memories(
    conn: &rusqlite::Connection,
    server_id: Option<&str>,
    recovery_id: Option<&str>,
) -> OpsResult<Vec<ExtremeMemory>> {
    let server_id = server_id.filter(|id| !id.is_empty());
    let mut stmt = conn
        .prepare(
            "SELECT id, scope, server_id, workspace_id, content, source, updated_at, title
        FROM extreme_memories WHERE (scope='global' AND source!='observed:recovery-v1')
        OR (scope='server' AND server_id=?1 AND workspace_id IS NULL
            AND source='observed:recovery-v1' AND id=?2)
        ORDER BY (scope='server') DESC, updated_at DESC LIMIT 2000",
        )
        .map_err(db_error)?;
    let rows = stmt
        .query_map(params![server_id, recovery_id], |row| {
            Ok(ExtremeMemory {
                id: row.get(0)?,
                scope: row.get(1)?,
                server_id: row.get(2)?,
                workspace_id: row.get(3)?,
                content: row.get(4)?,
                source: row.get(5)?,
                updated_at: row.get(6)?,
                title: row.get(7)?,
            })
        })
        .map_err(db_error)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db_error)
}

pub fn extreme_memory_context(
    state: &AppState,
    server_id: Option<String>,
    workspace_id: String,
    recovery_id: Option<String>,
) -> OpsResult<Vec<ExtremeMemory>> {
    let conn = state.db.open().map_err(db_error)?;
    let _ = workspace_id; // Preserve the existing IPC argument for older clients.
    read_context_memories(&conn, server_id.as_deref(), recovery_id.as_deref())
}

pub fn extreme_memory_save(state: &AppState, memory: ExtremeMemory) -> OpsResult<()> {
    let content = memory.content.trim();
    if content.is_empty()
        || content.chars().count() > 800
        || memory.title.chars().count() > 120
        || memory.id.is_empty()
        || memory.id.len() > 128
        || !matches!(memory.scope.as_str(), "global" | "server" | "conversation")
        || (memory.scope == "server" && memory.server_id.as_deref().unwrap_or("").is_empty())
        || (memory.scope == "conversation"
            && (memory.server_id.as_deref().unwrap_or("").is_empty()
                || memory.workspace_id.as_deref().unwrap_or("").is_empty()))
    {
        return Err(db_error("记忆内容或作用范围无效"));
    }
    let lowered = format!("{} {}", memory.title, content).to_lowercase();
    if [
        "password",
        "passwd",
        "api_key",
        "api-key",
        "api key",
        "secret",
        "private key",
        "authorization:",
        "密码",
        "密钥",
        "私钥",
        "口令",
        "token=",
        "bearer ",
    ]
    .iter()
    .any(|word| lowered.contains(word))
    {
        return Err(db_error("请勿将密码、密钥或令牌保存到长期记忆"));
    }
    let conn = state.db.open().map_err(db_error)?;
    let now = crate::db::AppDb::now();
    let updated_at = if memory.source.starts_with("observed:") {
        memory.updated_at.min(now)
    } else {
        now
    };
    conn.execute("INSERT INTO extreme_memories(id,scope,server_id,workspace_id,content,source,updated_at,title) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET scope=excluded.scope,server_id=excluded.server_id,workspace_id=excluded.workspace_id,content=excluded.content,source=excluded.source,updated_at=excluded.updated_at,title=excluded.title WHERE NOT (extreme_memories.source='user' AND excluded.source LIKE 'observed:%') AND (excluded.source NOT LIKE 'observed:%' OR excluded.updated_at >= extreme_memories.updated_at)",
        params![memory.id, memory.scope, memory.server_id, memory.workspace_id, content, memory.source, updated_at, memory.title.trim()]).map_err(db_error)?;
    Ok(())
}

pub fn extreme_memory_delete(state: &AppState, id: String) -> OpsResult<()> {
    let conn = state.db.open().map_err(db_error)?;
    conn.execute("DELETE FROM extreme_memories WHERE id=?1", params![id])
        .map_err(db_error)?;
    Ok(())
}

pub fn extreme_memory_clear(state: &AppState) -> OpsResult<()> {
    let conn = state.db.open().map_err(db_error)?;
    conn.execute("DELETE FROM extreme_memories", [])
        .map_err(db_error)?;
    Ok(())
}

/// 读取全部对话（正文 / 草稿 / 上下文），按最近活跃排序。
///
/// 返回原始 JSON：前端 `ExtremeWorkspace` 字段还在演进，后端不复制一份
/// 结构体，避免每加一个字段就要改 Rust。
fn read_workspaces(conn: &rusqlite::Connection) -> OpsResult<Vec<serde_json::Value>> {
    let mut stmt = conn
        .prepare("SELECT payload_json FROM extreme_workspaces ORDER BY updated_at DESC")
        .map_err(db_error)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(db_error)?;
    let mut workspaces = Vec::new();
    for row in rows {
        let raw = row.map_err(db_error)?;
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
            workspaces.push(value);
        }
    }
    Ok(workspaces)
}

pub fn extreme_workspace_list(state: &AppState) -> OpsResult<Vec<serde_json::Value>> {
    let conn = state.db.open().map_err(db_error)?;
    read_workspaces(&conn)
}

/// 会原样带出用户输入 / 工具结果的字段：入库前必须走同一套脱敏。
fn carries_secret_text(key: &str) -> bool {
    matches!(
        key,
        "text"
            | "draft"
            | "output"
            | "command"
            | "args"
            | "stdout"
            | "stderr"
            | "content"
            | "prompt"
            | "answer"
            | "toolReport"
            | "retryNote"
    )
}

/// 把一段 JSON 里的所有字符串当作待脱敏正文处理（`args` 这类嵌套对象也覆盖）。
fn sanitize_secret_strings(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => {
            let (clean, touched) = crate::agent::sanitize(text);
            if touched {
                *text = clean;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_secret_strings(item);
            }
        }
        serde_json::Value::Object(map) => {
            for child in map.values_mut() {
                sanitize_secret_strings(child);
            }
        }
        _ => {}
    }
}

/// 对话快照入库前的脱敏：只碰正文类字段，标识 / 时间 / 状态保持原样。
fn sanitize_workspace_payload(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_workspace_payload(item);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if carries_secret_text(key) {
                    sanitize_secret_strings(child);
                } else {
                    sanitize_workspace_payload(child);
                }
            }
        }
        _ => {}
    }
}

/// 用前端当前的全量快照覆盖对话表。
///
/// 前端原本每 800ms 全量写一次 localStorage；这里复用同一份快照，事务内
/// 先清空再写入，删除 / 新建 / 改名都只需要一个入口，不会出现半份数据。
fn write_workspaces(
    conn: &mut rusqlite::Connection,
    workspaces: Vec<serde_json::Value>,
) -> OpsResult<()> {
    let tx = conn.transaction().map_err(db_error)?;
    tx.execute("DELETE FROM extreme_workspaces", [])
        .map_err(db_error)?;
    for mut workspace in workspaces {
        let Some(id) = workspace
            .get("id")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        let updated_at = workspace
            .get("updatedAt")
            .and_then(|value| value.as_i64())
            .unwrap_or(0);
        // 粘贴引用、附件文本、工具输出都随对话快照落库；导出也读这份数据。
        sanitize_workspace_payload(&mut workspace);
        let payload = serde_json::to_string(&workspace).map_err(db_error)?;
        tx.execute(
            "INSERT OR REPLACE INTO extreme_workspaces (id, payload_json, updated_at)
             VALUES (?1, ?2, ?3)",
            params![id, payload, updated_at],
        )
        .map_err(db_error)?;
    }
    tx.commit().map_err(db_error)?;
    Ok(())
}

pub fn extreme_workspace_sync(
    state: &AppState,
    workspaces: Vec<serde_json::Value>,
) -> OpsResult<()> {
    let mut conn = state.db.open().map_err(db_error)?;
    write_workspaces(&mut conn, workspaces)
}

fn chat_archive_path(path: &str) -> OpsResult<std::path::PathBuf> {
    let target = std::path::PathBuf::from(path.trim());
    if target.as_os_str().is_empty() {
        return Err(OpsError::new("config", "请选择对话备份文件路径"));
    }
    if !target.is_absolute() {
        return Err(OpsError::new("config", "对话备份路径必须是绝对路径"));
    }
    Ok(target)
}

/// 导出超能对话及关联任务为压缩、带 SHA-256 校验的 `.blschat` 文件。
pub async fn extreme_chat_export(
    state: &AppState,
    path: String,
    workspace_ids: Option<Vec<String>>,
    server_mode: Option<String>,
) -> OpsResult<crate::extreme_chat_archive::ExtremeChatExportSummary> {
    let target = chat_archive_path(&path)?;
    let conn = state.db.open().map_err(db_error)?;
    crate::extreme_chat_archive::export_chats_with_mode(
        &conn,
        &target,
        workspace_ids.as_deref(),
        env!("CARGO_PKG_VERSION"),
        server_mode.as_deref(),
    )
    .map_err(|error| OpsError::from_stage("io", error))
}

/// 预览 `.blschat` 对话备份：校验格式、完整性与包含条数，不写库。
pub async fn extreme_chat_import_preview(
    path: String,
) -> OpsResult<crate::extreme_chat_archive::ExtremeChatImportPreview> {
    let target = chat_archive_path(&path)?;
    crate::extreme_chat_archive::preview_chat_import(&target)
        .map_err(|error| OpsError::from_stage("io", error))
}

/// 导入 `.blschat` 对话备份：为所有对话与任务重新分配全新 ID，以新增方式原子写入数据库。
pub async fn extreme_chat_import(
    state: &AppState,
    path: String,
    assignments: Option<std::collections::HashMap<String, String>>,
    options: Option<crate::extreme_chat_archive::ExtremeChatImportOptions>,
) -> OpsResult<crate::extreme_chat_archive::ExtremeChatImportResult> {
    let target = chat_archive_path(&path)?;
    let mut conn = state.db.open().map_err(db_error)?;
    let opts = options.unwrap_or_default();
    crate::extreme_chat_archive::import_chats_with_options(&mut conn, &target, assignments, &opts)
        .map_err(|error| OpsError::from_stage("io", error))
}

/// 任务历史里的 JSON（计划步骤 / 结论）同样可能带命令输出：入库前统一脱敏。
fn sanitize_history_json(raw: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_string();
    };
    sanitize_workspace_payload(&mut value);
    serde_json::to_string(&value).unwrap_or_else(|_| raw.to_string())
}

/// 保存（或覆盖）一条任务记录。
pub fn extreme_task_save(state: &AppState, task: ExtremeTaskRecord) -> OpsResult<()> {
    let conn = state.db.open().map_err(db_error)?;
    let plan_json = sanitize_history_json(&task.plan_json);
    let outcome_json = if task.outcome_json.trim().is_empty() {
        task.outcome_json.clone()
    } else {
        sanitize_history_json(&task.outcome_json)
    };
    conn.execute(
        "INSERT INTO extreme_tasks (id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(id) DO UPDATE SET
           kind = excluded.kind,
           server = excluded.server,
           -- 归属只在有值时补齐：旧记录第一次重存就能接回原对话，但不拿 null 覆盖。
           server_id = COALESCE(excluded.server_id, extreme_tasks.server_id),
           workspace_id = COALESCE(excluded.workspace_id, extreme_tasks.workspace_id),
           status = excluded.status,
           -- 自定义名称只在有值时更新：执行中的常规保存（空串）不能冲掉用户改好的名字。
           name = CASE WHEN excluded.name = '' THEN extreme_tasks.name ELSE excluded.name END,
           goal = excluded.goal,
           risk = excluded.risk,
           summary = excluded.summary,
           plan_json = excluded.plan_json,
           -- 结论/目录为空时保留上一次的：执行中的保存不能把终态结论冲掉。
           outcome_json = CASE WHEN excluded.outcome_json = '' THEN extreme_tasks.outcome_json ELSE excluded.outcome_json END,
           cwd = CASE WHEN excluded.cwd = '' THEN extreme_tasks.cwd ELSE excluded.cwd END",
        params![
            task.id,
            task.kind,
            task.server,
            task.server_id,
            task.workspace_id,
            task.session_id,
            task.status,
            task.name,
            task.goal,
            task.risk,
            task.summary,
            plan_json,
            outcome_json,
            task.cwd,
            task.created_at,
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

/// 最近的任务记录（新的在前），可按类型 / 状态 / 服务器筛选。
///
/// 筛选留空或传 `all` 表示不筛。执行中的任务由前端置顶，这里统一按时间倒序。
pub fn extreme_task_list(
    state: &AppState,
    limit: Option<i64>,
    kind: Option<String>,
    status: Option<String>,
    server: Option<String>,
    server_id: Option<String>,
    workspace_id: Option<String>,
) -> OpsResult<Vec<ExtremeTaskRecord>> {
    let conn = state.db.open().map_err(db_error)?;

    let mut sql = String::from(
        "SELECT id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, created_at FROM extreme_tasks",
    );
    let mut clauses: Vec<String> = Vec::new();
    let mut args: Vec<Value> = Vec::new();

    // 空串 / "all" 都当"不筛"，前端切筛选时不必清空参数。
    let mut push = |column: &str, value: Option<String>| {
        let Some(value) = value.filter(|value| !value.is_empty() && value != "all") else {
            return;
        };
        args.push(Value::Text(value));
        clauses.push(format!("{column} = ?{}", args.len()));
    };
    push("kind", kind);
    push("status", status);
    push("server", server);
    push("server_id", server_id);
    push("workspace_id", workspace_id);

    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    args.push(Value::Integer(limit.unwrap_or(50).clamp(1, 200)));
    sql.push_str(&format!(" ORDER BY created_at DESC LIMIT ?{}", args.len()));

    let mut statement = conn.prepare(&sql).map_err(db_error)?;
    let rows = statement
        .query_map(params_from_iter(args.iter()), |row| {
            Ok(ExtremeTaskRecord {
                id: row.get(0)?,
                kind: row.get(1)?,
                server: row.get(2)?,
                server_id: row.get(3)?,
                workspace_id: row.get(4)?,
                session_id: row.get(5)?,
                status: row.get(6)?,
                name: row.get(7)?,
                goal: row.get(8)?,
                risk: row.get(9)?,
                summary: row.get(10)?,
                plan_json: row.get(11)?,
                outcome_json: row.get(12)?,
                cwd: row.get(13)?,
                created_at: row.get(14)?,
            })
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(out)
}

/// 读一条任务记录（恢复执行用；历史列表不暴露这个入口）。
pub(crate) fn load_task_record(
    state: &AppState,
    id: &str,
) -> Result<Option<ExtremeTaskRecord>, String> {
    let conn = state.db.open().map_err(|error| error.to_string())?;
    read_task_record(&conn, id)
}

fn read_task_record(
    conn: &rusqlite::Connection,
    id: &str,
) -> Result<Option<ExtremeTaskRecord>, String> {
    let row = conn.query_row(
        "SELECT id, kind, server, server_id, workspace_id, session_id, status, name, goal, risk, summary, plan_json, outcome_json, cwd, created_at
         FROM extreme_tasks WHERE id = ?1",
        params![id],
        |row| {
            Ok(ExtremeTaskRecord {
                id: row.get(0)?,
                kind: row.get(1)?,
                server: row.get(2)?,
                server_id: row.get(3)?,
                workspace_id: row.get(4)?,
                session_id: row.get(5)?,
                status: row.get(6)?,
                name: row.get(7)?,
                goal: row.get(8)?,
                risk: row.get(9)?,
                summary: row.get(10)?,
                plan_json: row.get(11)?,
                outcome_json: row.get(12)?,
                cwd: row.get(13)?,
                created_at: row.get(14)?,
            })
        },
    );
    match row {
        Ok(record) => Ok(Some(record)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Restore only task records referenced by this conversation's history.
pub fn extreme_context_tasks(
    state: &AppState,
    workspace_id: String,
    ids: Vec<String>,
) -> OpsResult<Vec<ExtremeTaskRecord>> {
    let conn = state.db.open().map_err(db_error)?;
    read_context_tasks(&conn, &workspace_id, ids)
}

fn read_context_tasks(
    conn: &rusqlite::Connection,
    workspace_id: &str,
    ids: Vec<String>,
) -> OpsResult<Vec<ExtremeTaskRecord>> {
    let mut records = Vec::new();
    for id in ids {
        if let Some(record) = read_task_record(conn, &id).map_err(db_error)? {
            if record.workspace_id.as_deref() == Some(workspace_id) {
                records.push(record);
            }
        }
    }
    Ok(records)
}

/// 保存某次任务的变更摘要 + 脱敏 Diff（应用重启后右栏还能看）。
///
/// 只更新 `changes_json`：任务记录本身由 `extreme_task_save` 维护，两条写入
/// 不互相覆盖。
pub(crate) fn save_task_changes(state: &AppState, task_id: &str, json: &str) -> Result<(), String> {
    let conn = state.db.open().map_err(|error| error.to_string())?;
    conn.execute(
        "UPDATE extreme_tasks SET changes_json = ?1 WHERE id = ?2",
        params![json, task_id],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// 读取某次任务保存的变更 JSON（没有记录 / 字段为空都返回 `None`）。
pub(crate) fn load_task_changes(state: &AppState, task_id: &str) -> Result<Option<String>, String> {
    let conn = state.db.open().map_err(|error| error.to_string())?;
    match conn.query_row(
        "SELECT changes_json FROM extreme_tasks WHERE id = ?1",
        params![task_id],
        |row| row.get::<_, Option<String>>(0),
    ) {
        Ok(value) => Ok(value.filter(|text| !text.trim().is_empty())),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// 给任务改名（空串 = 恢复显示执行摘要）。
pub fn extreme_task_rename(state: &AppState, id: String, name: String) -> OpsResult<()> {
    let conn = state.db.open().map_err(db_error)?;
    // 只裁掉首尾空白并限长，不做其它改写：名称是用户自己的。
    let name = name.trim().chars().take(120).collect::<String>();
    conn.execute(
        "UPDATE extreme_tasks SET name = ?1 WHERE id = ?2",
        params![name, id],
    )
    .map_err(db_error)?;
    Ok(())
}

/// 删除一条历史（用户主动清理）。
///
/// 执行中 / 等待确认的任务**不允许删**：删掉之后执行器下一次保存会把它插回来，
/// 用户看到的是"删了又出现"。返回 `false` 表示被拦下。
pub fn extreme_task_delete(state: &AppState, id: String) -> OpsResult<bool> {
    if let Some(handle) = state.agents.get(&id) {
        let status = handle.snapshot().status;
        if status == "running" || status == "waiting" {
            return Ok(false);
        }
    }
    let conn = state.db.open().map_err(db_error)?;
    conn.execute("DELETE FROM extreme_tasks WHERE id = ?1", params![id])
        .map_err(db_error)?;
    Ok(true)
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn memory_context_is_scoped_before_limit() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE extreme_memories(id TEXT PRIMARY KEY, scope TEXT, server_id TEXT, workspace_id TEXT, content TEXT, source TEXT, updated_at INTEGER, title TEXT NOT NULL DEFAULT '');
          INSERT INTO extreme_memories(id,scope,server_id,workspace_id,content,source,updated_at) VALUES ('g','global',NULL,NULL,'global','user',1),
          ('s','server','a',NULL,'server a','user',2),
          ('w','conversation','a','one','conversation one','user',3),
          ('x','conversation','a','other','other conversation','user',4),
          ('y','server','b',NULL,'other server','user',5),
          ('r','server','a',NULL,'recovered','observed:recovery-v1',6);").unwrap();
        let result = read_context_memories(&conn, Some("a"), None).unwrap();
        let ids: Vec<&str> = result.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, vec!["g"]);
        let matches = read_context_memories(&conn, Some("a"), Some("r")).unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].id, "r");
        for (server, id) in [("b", "r"), ("a", "other"), ("a", "s")] {
            let rows = read_context_memories(&conn, Some(server), Some(id)).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].id, "g");
        }
        let anonymous = read_context_memories(&conn, None, Some("r")).unwrap();
        assert_eq!(anonymous.len(), 1);
        assert_eq!(anonymous[0].id, "g");
    }

    #[test]
    fn restored_context_tasks_cannot_cross_workspaces() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE extreme_tasks (id TEXT, kind TEXT, server TEXT, server_id TEXT, workspace_id TEXT, session_id TEXT, status TEXT, name TEXT, goal TEXT, risk TEXT, summary TEXT, plan_json TEXT, outcome_json TEXT, cwd TEXT, created_at INTEGER);
          INSERT INTO extreme_tasks VALUES ('one','probe','s','a','w1','ss','success','','','','','[]','','',1), ('two','probe','s','a','w2','ss','success','','','','','[]','','',2);").unwrap();
        let rows = read_context_tasks(
            &conn,
            "w1",
            vec!["one".into(), "two".into(), "missing".into()],
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "one");
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().expect("db");
        conn.execute_batch(
            "CREATE TABLE extreme_workspaces (
                id TEXT PRIMARY KEY NOT NULL,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );",
        )
        .expect("table");
        conn
    }

    #[test]
    fn sync_replaces_snapshot_and_lists_newest_first() {
        let mut conn = db();
        write_workspaces(
            &mut conn,
            vec![
                serde_json::json!({ "id": "a", "updatedAt": 10, "messages": [] }),
                serde_json::json!({ "id": "b", "updatedAt": 20, "messages": [] }),
            ],
        )
        .expect("first sync");
        let rows = read_workspaces(&conn).expect("list");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"], "b");

        // 第二次快照没有 a：整表覆盖后 a 必须消失，不能残留。
        write_workspaces(
            &mut conn,
            vec![serde_json::json!({ "id": "c", "updatedAt": 30, "messages": [] })],
        )
        .expect("second sync");
        let rows = read_workspaces(&conn).expect("list");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "c");
    }

    #[test]
    fn sync_skips_rows_without_an_id() {
        let mut conn = db();
        write_workspaces(
            &mut conn,
            vec![
                serde_json::json!({ "updatedAt": 1, "messages": [] }),
                serde_json::json!({ "id": "  ", "messages": [] }),
            ],
        )
        .expect("sync");
        assert_eq!(read_workspaces(&conn).expect("list").len(), 0);
    }

    #[test]
    fn task_plan_json_is_redacted_before_storage() {
        let raw = r#"[{"command":"mysql --password=hunter2","stdout":"API_TOKEN=abc123\nok"}]"#;
        let out = sanitize_history_json(raw);
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("abc123"));
        assert!(out.contains("ok"));
        // 非 JSON 原样返回，不因脱敏失败丢掉历史。
        assert_eq!(sanitize_history_json("not json"), "not json");
    }

    #[test]
    fn sync_redacts_pasted_text_and_tool_output() {
        let mut conn = db();
        write_workspaces(
            &mut conn,
            vec![serde_json::json!({
                "id": "w",
                "updatedAt": 1,
                "draft": "API_TOKEN=draft-secret",
                "messages": [{
                    "id": "m",
                    "role": "user",
                    "text": "DATABASE_PASSWORD=hunter2\nkeep me",
                    "contextCards": [{ "kind": "paste", "label": "env", "text": "API_TOKEN=abc123" }],
                    "tools": [{ "tool": "run_shell", "output": "secret: sk-leaked", "command": "curl -H 'Bearer t0ken'" }]
                }]
            })],
        )
        .expect("sync");
        let rows = read_workspaces(&conn).expect("list");
        assert!(!rows[0]["draft"].as_str().unwrap().contains("draft-secret"));
        let message = &rows[0]["messages"][0];
        assert!(!message["text"].as_str().unwrap().contains("hunter2"));
        assert!(message["text"].as_str().unwrap().contains("keep me"));
        assert!(!message["contextCards"][0]["text"]
            .as_str()
            .unwrap()
            .contains("abc123"));
        assert!(!message["tools"][0]["output"]
            .as_str()
            .unwrap()
            .contains("sk-leaked"));
        assert!(!message["tools"][0]["command"]
            .as_str()
            .unwrap()
            .contains("t0ken"));
    }
}

/// Save one native conversation without replacing another client's full snapshot.
/// Only native IDs can be edited here. Keep the shared redaction policy.
pub fn extreme_native_workspace(
    state: &AppState,
    id: String,
    payload: Option<serde_json::Value>,
) -> OpsResult<()> {
    if !id.starts_with("native-") || id.len() > 128 {
        return Err(OpsError::new("config", "无效的原生对话 ID"));
    }
    let conn = state.db.open().map_err(db_error)?;
    if let Some(mut value) = payload {
        if value["id"].as_str() != Some(&id) {
            return Err(OpsError::new("config", "对话 ID 不匹配"));
        }
        sanitize_workspace_payload(&mut value);
        let updated = value["updatedAt"].as_i64().unwrap_or(0);
        conn.execute("INSERT INTO extreme_workspaces(id,payload_json,updated_at) VALUES(?1,?2,?3)
        ON CONFLICT(id) DO UPDATE SET payload_json=excluded.payload_json,updated_at=excluded.updated_at
        WHERE excluded.updated_at>=extreme_workspaces.updated_at",params![id,value.to_string(),updated]).map_err(db_error)?;
    } else {
        conn.execute("DELETE FROM extreme_workspaces WHERE id=?1", [id])
            .map_err(db_error)?;
    }
    Ok(())
}
