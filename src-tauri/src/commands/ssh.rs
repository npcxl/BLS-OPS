//! Interactive SSH commands: connect (terminal & monitor), I/O, keepalive,
//! disconnect, and the connection test probe.

use rusqlite::Connection;
use tauri::Emitter;
use tauri::State;

use super::{open_db, record_audit, require_existing_credential, DEFAULT_SSH_PORT};
use crate::{
    db,
    db::CredentialRecord,
    keyring,
    ops_error::{OpsError, OpsResult},
    ssh::{ConnectTarget, CredentialSecrets, OutputDecoder, SessionEncoding},
    state::AppState,
};

/// Returned by `ssh_connect` / `server_test_connection`.
///
/// `host` / `port` always describe the final destination (what the user sees
/// in the tab). `challenge_host` / `challenge_port` describe the endpoint whose
/// key must be trusted — with ProxyJump that is the jump host. The UI must save
/// the fingerprint under the *challenge* endpoint; saving it under `host`
/// would loop forever on a two-hop connection.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum SshConnectResult {
    Connected {
        session_id: String,
        host: String,
        port: i64,
        fingerprint: String,
        fingerprint_type: String,
    },
    HostKeyUnknown {
        session_id: String,
        /// Endpoint to trust — a jump host when ProxyJump is in play.
        challenge_host: String,
        challenge_port: i64,
        /// Final destination, for display only.
        host: String,
        port: i64,
        fingerprint: String,
        fingerprint_type: String,
    },
    HostKeyChanged {
        session_id: String,
        /// Endpoint to re-trust — a jump host when ProxyJump is in play.
        challenge_host: String,
        challenge_port: i64,
        /// Final destination, for display only.
        host: String,
        port: i64,
        fingerprint: String,
        fingerprint_type: String,
        known_fingerprint: String,
    },
}

/// Reads the keyring material for a credential. Rust-only: the secret never
/// crosses the IPC boundary.
fn load_secrets(credential: &CredentialRecord) -> Result<CredentialSecrets, String> {
    let secret_ref = credential
        .secret_ref
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("凭据“{}”没有保存密钥材料，请编辑凭据补充", credential.name))?;
    let secret = keyring::read_secret(secret_ref)
        .map_err(|error| format!("无法从系统凭据管理器读取“{}”：{error}", credential.name))?;

    let passphrase = match credential
        .passphrase_ref
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        Some(reference) => Some(
            keyring::read_secret(reference)
                .map_err(|error| format!("无法读取“{}”的私钥口令：{error}", credential.name))?,
        ),
        None => None,
    };

    Ok(CredentialSecrets {
        credential_type: credential.credential_type.clone(),
        secret,
        passphrase,
    })
}

/// 本次连接临时提供的认证材料：只用于当前测试 / 当前这一次正式连接。
///
/// 它从不写 keyring、数据库或日志；请求结束即随闭包一起丢弃。跳板机仍只用
/// 自己保存的凭据 —— 用户为「这台目标」输入的密码不该被拿去登跳板机。
#[derive(Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransientAuth {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub private_key: Option<String>,
    #[serde(default)]
    pub passphrase: Option<String>,
}

impl TransientAuth {
    /// 空字符串表示"这次没提供"；密码本身允许包含空格，所以不做 trim。
    fn provided(value: &Option<String>) -> Option<&str> {
        value.as_deref().filter(|value| !value.is_empty())
    }
}

/// 密码 / 私钥 / 口令一律不打印：`{:?}` 只能看到"有没有"。
impl std::fmt::Debug for TransientAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mask = |value: &Option<String>| value.as_ref().map(|_| "<redacted>");
        f.debug_struct("TransientAuth")
            .field("password", &mask(&self.password))
            .field("private_key", &mask(&self.private_key))
            .field("passphrase", &mask(&self.passphrase))
            .finish()
    }
}

/// 表单里**当前填写**的连接草稿。
///
/// 测试连接与「保存后立即连接」都按这份草稿解析目标：绝不拿数据库里的旧配置
/// 顶替用户刚改的主机、端口、用户名、认证或跳板机。
#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDraft {
    pub host: String,
    pub port: i64,
    pub username: String,
    #[serde(default)]
    pub credential_id: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub private_key: Option<String>,
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default)]
    pub proxy_jump_id: Option<String>,
}

impl ConnectionDraft {
    fn validate(&self) -> Result<(), String> {
        if self.host.trim().is_empty() {
            return Err("主机地址不能为空".to_string());
        }
        if !(1..=65535).contains(&self.port) {
            return Err("端口必须在 1 到 65535 之间".to_string());
        }
        if self.username.trim().is_empty() {
            return Err("用户名不能为空".to_string());
        }
        Ok(())
    }

    fn transient(&self) -> TransientAuth {
        TransientAuth {
            password: self.password.clone(),
            private_key: self.private_key.clone(),
            passphrase: self.passphrase.clone(),
        }
    }
}

impl std::fmt::Debug for ConnectionDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionDraft")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("credential_id", &self.credential_id)
            .field("proxy_jump_id", &self.proxy_jump_id)
            .field("transient", &self.transient())
            .finish()
    }
}

/// 解析认证材料：临时密码 / 临时私钥优先；都没有才读已保存的凭据。
fn resolve_secrets(
    conn: &Connection,
    credential_id: Option<String>,
    transient: TransientAuth,
) -> Result<CredentialSecrets, String> {
    let password = TransientAuth::provided(&transient.password);
    let private_key = TransientAuth::provided(&transient.private_key);
    match (password, private_key) {
        // 两种临时材料同时给出时无法判断用户想用哪一个，直接拒绝而不是猜。
        (Some(_), Some(_)) => {
            Err("临时认证只能选择密码或私钥其中一种，请只保留一项".to_string())
        }
        (None, Some(key)) => Ok(CredentialSecrets {
            credential_type: "private_key".to_string(),
            secret: key.to_string(),
            passphrase: transient.passphrase.filter(|value| !value.is_empty()),
        }),
        (Some(password), None) => Ok(CredentialSecrets {
            credential_type: "password".to_string(),
            secret: password.to_string(),
            passphrase: None,
        }),
        (None, None) => {
            let credential_id = credential_id
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| "请先为该连接选择凭据，或使用本次临时认证".to_string())?;
            let credential = require_existing_credential(conn, &credential_id)?;
            load_secrets(&credential)
        }
    }
}

/// 组装一跳的目标：信任的主机指纹 + 跳板机 + 认证材料。
fn assemble_target(
    conn: &Connection,
    host: String,
    port: i64,
    username: String,
    secrets: CredentialSecrets,
    proxy_jump_id: Option<String>,
) -> Result<ConnectTarget, String> {
    if !(1..=65535).contains(&port) {
        return Err("端口必须在 1 到 65535 之间".to_string());
    }

    let known_fingerprint = db::get_known_host(conn, &host, port)
        .map_err(|error| error.to_string())?
        .filter(|record| record.status == "confirmed")
        .map(|record| record.fingerprint);

    let proxy_jump = match proxy_jump_id.filter(|value| !value.trim().is_empty()) {
        Some(jump_id) => {
            let jump = db::get_server(conn, &jump_id)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "所选跳板机不存在".to_string())?;
            let jump_name = jump.name.clone();
            Some(Box::new(
                build_target(
                    conn,
                    jump.host,
                    jump.port,
                    jump.username,
                    jump.credential_id,
                    // 临时认证只属于目标机：跳板机必须用自己的保存凭据。
                    TransientAuth::default(),
                    jump.proxy_jump_id,
                )
                .map_err(|error| format!("跳板机「{jump_name}」不可用：{error}"))?,
            ))
        }
        None => None,
    };

    Ok(ConnectTarget {
        host,
        port: u16::try_from(port).map_err(|_| "端口必须在 1 到 65535 之间".to_string())?,
        username,
        secrets,
        known_fingerprint,
        proxy_jump,
    })
}

/// Builds one hop of the connection.
///
/// `transient` is used as-is and never persisted. It applies to this hop only;
/// a jump host keeps using its own stored credential.
fn build_target(
    conn: &Connection,
    host: String,
    port: i64,
    username: String,
    credential_id: Option<String>,
    transient: TransientAuth,
    proxy_jump_id: Option<String>,
) -> Result<ConnectTarget, String> {
    let secrets = resolve_secrets(conn, credential_id, transient)?;
    assemble_target(conn, host, port, username, secrets, proxy_jump_id)
}

/// 按表单草稿解析目标（测试连接与保存后立即连接共用同一条路径）。
fn build_draft_target(
    conn: &Connection,
    draft: &ConnectionDraft,
) -> Result<ConnectTarget, String> {
    draft.validate()?;
    let secrets = resolve_secrets(conn, draft.credential_id.clone(), draft.transient())?;
    assemble_target(
        conn,
        draft.host.trim().to_string(),
        draft.port,
        draft.username.trim().to_string(),
        secrets,
        draft.proxy_jump_id.clone(),
    )
}

pub(crate) fn session_record(
    session_id: &str,
    server_id: &str,
    server_name: &str,
    host: &str,
    port: i64,
    username: &str,
    status: &str,
    error: Option<String>,
    cols: u32,
    rows: u32,
    pty: bool,
) -> db::SessionRecord {
    let now = db::AppDb::now();
    db::SessionRecord {
        id: session_id.to_string(),
        server_id: server_id.to_string(),
        server_name: server_name.to_string(),
        server_host: host.to_string(),
        server_port: port,
        username: username.to_string(),
        status: status.to_string(),
        connected_at: if status == "connected" {
            Some(now)
        } else {
            None
        },
        disconnected_at: if status == "connected" {
            None
        } else {
            Some(now)
        },
        error_message: error,
        keep_alive_interval: crate::ssh::DEFAULT_KEEPALIVE_SECS as i64,
        reconnect_policy: "manual".to_string(),
        terminal_rows: Some(i64::from(rows)),
        terminal_cols: Some(i64::from(cols)),
        terminal_pty: Some(pty),
        sftp_enabled: false,
        port_forwards_json: "[]".to_string(),
    }
}

#[tauri::command]
pub async fn ssh_connect(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    server_id: Option<String>,
    target: Option<String>,
    credential_id: Option<String>,
    // Password typed for this one connection. Used to authenticate and then
    // dropped — it never reaches the keyring, the database or a log.
    password: Option<String>,
    cols: Option<u32>,
    rows: Option<u32>,
) -> OpsResult<SshConnectResult> {
    let cols = cols.unwrap_or(120).clamp(20, 500);
    let rows = rows.unwrap_or(32).clamp(5, 200);

    let (result, reader) = ssh_connect_internal(
        &state,
        session_id.clone(),
        server_id,
        target,
        credential_id,
        TransientAuth {
            password,
            private_key: None,
            passphrase: None,
        },
        None,
        cols,
        rows,
        true,
        false,
    )
    .await
    .map_err(|error| error.ensure_stage("ssh").retryable())?;

    if let Some(mut reader) = reader {
        let app_handle = app.clone();
        let session_key = session_id.clone();
        let manager = state.ssh.clone();
        let db_state = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            // stdout 与 stderr **各一个**流式解码器：两条流的字节边界互不
            // 相干，共用会把残片拼在一起产生乱码（中文跨块时尤其明显）。
            let mut stdout_decoder = OutputDecoder::new(SessionEncoding::Auto);
            let mut stderr_decoder = OutputDecoder::new(SessionEncoding::Auto);
            while let Some(message) = reader.wait().await {
                match message {
                    russh::ChannelMsg::Data { data } => {
                        // 编码可运行时切换：每块读一次当前设置。
                        if let Some(wanted) = manager.encoding(&session_key).await {
                            if wanted != stdout_decoder.encoding() {
                                let tail = stdout_decoder.flush();
                                if !tail.is_empty() {
                                    let _ =
                                        app_handle.emit(&format!("ssh-output-{session_key}"), tail);
                                }
                                stdout_decoder = OutputDecoder::new(wanted);
                            }
                        }
                        let text = stdout_decoder.feed(&data);
                        if text.is_empty() {
                            continue; // 整块都是未完成的多字节序列
                        }
                        let _ = app_handle.emit(&format!("ssh-output-{session_key}"), text);
                    }
                    russh::ChannelMsg::ExtendedData { data, .. } => {
                        if let Some(wanted) = manager.encoding(&session_key).await {
                            if wanted != stderr_decoder.encoding() {
                                let tail = stderr_decoder.flush();
                                if !tail.is_empty() {
                                    let _ =
                                        app_handle.emit(&format!("ssh-stderr-{session_key}"), tail);
                                }
                                stderr_decoder = OutputDecoder::new(wanted);
                            }
                        }
                        let text = stderr_decoder.feed(&data);
                        if text.is_empty() {
                            continue;
                        }
                        let _ = app_handle.emit(&format!("ssh-stderr-{session_key}"), text);
                    }
                    russh::ChannelMsg::Eof | russh::ChannelMsg::Close { .. } => break,
                    _ => continue,
                }
            }
            // 连接结束：吐出残留字节，避免丢最后一个字符。
            let tail = stdout_decoder.flush();
            if !tail.is_empty() {
                let _ = app_handle.emit(&format!("ssh-output-{session_key}"), tail);
            }
            let tail = stderr_decoder.flush();
            if !tail.is_empty() {
                let _ = app_handle.emit(&format!("ssh-stderr-{session_key}"), tail);
            }
            manager.disconnect(&session_key).await;
            db_state.dir_sizes.forget_session(&session_key);
            if let Ok(conn) = db_state.db.open() {
                let _ = db::update_session_status(&conn, &session_key, "disconnected", None);
            }
            let _ = app_handle.emit(&format!("ssh-closed-{session_key}"), "closed");
        });
    }

    Ok(result)
}

#[tauri::command]
pub async fn ssh_input(
    state: State<'_, AppState>,
    session_id: String,
    data: String,
) -> OpsResult<()> {
    state
        .ssh
        .input(&session_id, data.into_bytes())
        .await
        .map_err(|error| OpsError::from_stage("ssh", error))
}

/// 把某个已连接的交互终端切到指定目录（项目卡片右键「在命令面板中打开」）。
///
/// 命令串仍然只在这里拼：前端只给路径，`validate_abs_path` 先卡住相对路径与
/// `..` 段，`shell_quote` 再兜一层引号 —— WebView 永远拿不到拼命令的权力。
///
/// 不加 `--`：路径恒为绝对路径（`validate_abs_path` 保证以 `/` 开头），本就不会
/// 被当成选项；而前端要用同一条命令做 cwd 跟踪（`parseCdArgument` 只认
/// `cd <参数>`），多一个 `--` 会让它把参数解析成相对路径。
///
/// 返回实际写入的那一行，前端据此登记 cwd 跟踪（文件面板才会跟）。
/// 一次性执行一条命令（独立 exec channel），返回 stdout / stderr / 退出码。
///
/// 极核模式的只读预检、DNS/SSL 检查与部署步骤都靠它：
/// 走独立通道，不污染交互终端，也不依赖提示符标记解析。
/// 超时由调用方给（默认 15s，上限 120s），输出超过上限时 `truncated` 为真。
/// 在已连接的会话上开一个独立 PTY shell（右栏「手动终端」用）。
#[tauri::command]
pub async fn ssh_shell_open(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    shell_id: String,
    cols: Option<u32>,
    rows: Option<u32>,
) -> OpsResult<()> {
    let session = state
        .ssh
        .get(&session_id)
        .await
        .map_err(|error| OpsError::from_stage("ssh", error.to_string()))?;
    crate::ssh::shell::open(
        &app,
        &session,
        &shell_id,
        cols.unwrap_or(100).clamp(20, 300),
        rows.unwrap_or(30).clamp(5, 200),
    )
    .await
    .map_err(|error| OpsError::from_stage("ssh", error.to_string()))
}

#[tauri::command]
pub async fn ssh_shell_input(shell_id: String, data: String) -> OpsResult<()> {
    crate::ssh::shell::input(&shell_id, data.as_bytes())
        .await
        .map_err(|error| OpsError::from_stage("ssh", error.to_string()))
}

#[tauri::command]
pub async fn ssh_shell_resize(shell_id: String, cols: u32, rows: u32) -> OpsResult<()> {
    crate::ssh::shell::resize(&shell_id, cols.clamp(20, 300), rows.clamp(5, 200))
        .await
        .map_err(|error| OpsError::from_stage("ssh", error.to_string()))
}

#[tauri::command]
pub async fn ssh_shell_close(shell_id: String) -> OpsResult<()> {
    crate::ssh::shell::close(&shell_id).await;
    Ok(())
}

/// 读手动终端最近若干行（含命令回显与输出），给 AI / 前端做上下文。
#[tauri::command]
pub async fn ssh_shell_tail(shell_id: String, lines: Option<usize>) -> OpsResult<String> {
    Ok(crate::ssh::shell::tail(&shell_id, lines.unwrap_or(200)).await)
}

#[tauri::command]
pub async fn ssh_exec(
    state: State<'_, AppState>,
    session_id: String,
    command: String,
    timeout_ms: Option<u64>,
) -> OpsResult<crate::ssh::ExecOutput> {
    let timeout =
        std::time::Duration::from_millis(timeout_ms.unwrap_or(15_000).clamp(1_000, 120_000));
    state
        .ssh
        .exec(&session_id, &command, timeout)
        .await
        .map_err(|error| OpsError::from_stage("ssh", error))
}

#[tauri::command]
pub async fn ssh_cd(
    state: State<'_, AppState>,
    session_id: String,
    path: String,
) -> OpsResult<String> {
    let path = crate::safe::validate_abs_path(&path, "目录")
        .map_err(|error| OpsError::new("sftp", error.to_string()))?;
    let line = format!("cd {}", crate::safe::shell_quote(path));
    state
        .ssh
        .input(&session_id, format!("{line}\r").into_bytes())
        .await
        .map_err(|error| OpsError::from_stage("ssh", error))?;
    Ok(line)
}

/// 切换一个会话的**输出编码**（`auto` / `utf8` / `gb18030` / `big5`）。
///
/// 老服务器的 `LANG=C` 或 GBK 环境会让 UTF-8 解码整屏乱码，用户需要现场
/// 切换。认不出的编码名直接报错 —— **绝不猜**。返回实际生效的编码（前端
/// 回显真实状态，而不是它自己以为的值）。
#[tauri::command]
pub async fn ssh_set_encoding(
    state: State<'_, AppState>,
    session_id: String,
    encoding: String,
) -> OpsResult<String> {
    let Some(parsed) = SessionEncoding::parse(&encoding) else {
        return Err(OpsError::new(
            "ssh",
            format!("不支持的编码：{encoding}（可选 auto / utf8 / gb18030 / big5）"),
        ));
    };
    let applied = state
        .ssh
        .set_encoding(&session_id, parsed)
        .await
        .map_err(|error| OpsError::from_stage("ssh", error))?;
    Ok(applied.as_str().to_string())
}

/// 当前会话的输出编码（会话不存在返回 `None`）。
#[tauri::command]
pub async fn ssh_get_encoding(
    state: State<'_, AppState>,
    session_id: String,
) -> OpsResult<Option<String>> {
    Ok(state
        .ssh
        .encoding(&session_id)
        .await
        .map(|encoding| encoding.as_str().to_string()))
}

#[tauri::command]
pub async fn ssh_resize(
    state: State<'_, AppState>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> OpsResult<()> {
    state
        .ssh
        .resize(&session_id, cols, rows)
        .await
        .map_err(|error| OpsError::from_stage("ssh", error))
}

#[tauri::command]
pub async fn ssh_keepalive(state: State<'_, AppState>, session_id: String) -> OpsResult<()> {
    state
        .ssh
        .keepalive(&session_id)
        .await
        .map_err(|error| OpsError::from_stage("ssh", error))
}

#[tauri::command]
pub async fn ssh_status(state: State<'_, AppState>, session_id: String) -> OpsResult<bool> {
    Ok(state.ssh.is_connected(&session_id).await)
}

#[tauri::command]
pub async fn ssh_disconnect(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> OpsResult<()> {
    // Monitoring must not resume mid-measurement on a reconnect: the rates
    // would be diffed across the outage. Drop the baseline first.
    state.monitor.forget(&session_id).await;
    state.dir_sizes.forget_session(&session_id);
    state.ssh.disconnect(&session_id).await;
    let conn = open_db(&state)?;
    db::update_session_status(&conn, &session_id, "disconnected", None)
        .map_err(|error| error.to_string())?;
    record_audit(&state, "ssh_disconnect", None, None, &session_id);
    let _ = app.emit(&format!("ssh-closed-{session_id}"), "user");
    Ok(())
}

/// Opens a session for monitoring: authenticated, but **no PTY and no shell**.
///
/// Monitoring runs fixed read-only commands on short-lived exec channels, so
/// allocating an interactive terminal on the server would be pure waste. The
/// host-key flow is identical to `ssh_connect`.
#[tauri::command]
pub async fn ssh_connect_monitor(
    state: State<'_, AppState>,
    session_id: String,
    server_id: Option<String>,
    target: Option<String>,
    credential_id: Option<String>,
    password: Option<String>,
    // 临时私钥 / 口令：与一次性密码一样只用于这一次连接，不落库。
    private_key: Option<String>,
    passphrase: Option<String>,
) -> OpsResult<SshConnectResult> {
    // A reconnect with the same id must not inherit the dead connection's
    // rate baselines: CPU/network diffs read across two different TCP
    // sessions are garbage. Drop them before the new handshake starts.
    state.monitor.forget(&session_id).await;

    let (result, reader) = ssh_connect_internal(
        &state,
        session_id.clone(),
        server_id,
        target,
        credential_id,
        TransientAuth {
            password,
            private_key,
            passphrase,
        },
        None,
        // 0×0 is how the SSH layer knows to skip the PTY + shell.
        0,
        0,
        false,
        false,
    )
    .await
    .map_err(|error| error.ensure_stage("ssh").retryable())?;

    // A non-interactive session never has a shell channel, so there is no
    // output pump to start and nothing to read.
    debug_assert!(reader.is_none(), "monitor session must not open a shell");

    Ok(result)
}

/// 测试连接：按表单草稿（`draft`）或已保存服务器（`serverId`）建一次临时连接，
/// 拿到结果后立刻关闭。
///
/// 临时连接不写 `ssh_sessions`、不更新 `last_connected_at`、不记审计 ——
/// 「测试」不能污染正式会话与服务器数据。成功 / 失败 / 等指纹三条路径都必须
/// 关掉连接，不能留后台会话。
#[tauri::command]
pub async fn server_test_connection(
    state: State<'_, AppState>,
    server_id: Option<String>,
    draft: Option<ConnectionDraft>,
) -> OpsResult<SshConnectResult> {
    if server_id.is_none() && draft.is_none() {
        return Err(OpsError::new("config", "缺少服务器或连接草稿"));
    }
    let probe_session = format!("probe-{}", uuid::Uuid::new_v4());
    let outcome = ssh_connect_internal(
        &state,
        probe_session.clone(),
        server_id,
        None,
        None,
        TransientAuth::default(),
        draft,
        // 0×0：不申请 PTY、不占用 shell，认证通过即算成功。
        0,
        0,
        false,
        true,
    )
    .await;
    // 先关连接再返回：失败 / 等指纹时尤其不能把半条会话留在后台。
    state.ssh.disconnect(&probe_session).await;
    match outcome {
        Ok((result, _)) => Ok(result),
        Err(error) => Err(error.ensure_stage("ssh").retryable()),
    }
}

type ConnectAttempt = (SshConnectResult, Option<russh::ChannelReadHalf>);

/// Shared by `ssh_connect` (starts an output pump) and `server_test_connection`
/// (closes immediately). Returns the channel reader so the caller can pump it.
///
/// 返回 `OpsResult`：内层若已经知道更细的阶段（auth / 主机密钥），调用方用
/// `ensure_stage("ssh")` 补默认阶段即可，不会把它盖掉。
async fn ssh_connect_internal(
    state: &AppState,
    session_id: String,
    server_id: Option<String>,
    target: Option<String>,
    credential_id: Option<String>,
    // 临时认证：只用于这一次连接，绝不落库。
    transient: TransientAuth,
    // 表单草稿：优先于 server_id，保证"测试的就是用户刚填的"。
    draft: Option<ConnectionDraft>,
    cols: u32,
    rows: u32,
    // `pty: false` opens the session without a PTY or shell (monitoring).
    pty: bool,
    // 测试探针：不写会话表、不更新最后连接时间、不记审计。
    probe: bool,
) -> OpsResult<ConnectAttempt> {
    let (resolved_server_id, server_name, target) = {
        let conn = open_db(state)?;
        if let Some(draft) = draft {
            let resolved = build_draft_target(&conn, &draft)
                .map_err(|error| OpsError::new("config", error))?;
            let label = format!(
                "{}@{}:{}",
                resolved.username, resolved.host, resolved.port
            );
            (String::new(), label, resolved)
        } else {
            match server_id {
                Some(id) => {
                    let server = db::get_server(&conn, &id)
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| "服务器不存在".to_string())?;
                    let resolved = build_target(
                        &conn,
                        server.host.clone(),
                        server.port,
                        server.username.clone(),
                        server.credential_id.clone().or(credential_id),
                        transient,
                        server.proxy_jump_id.clone(),
                    )?;
                    (server.id.clone(), server.name.clone(), resolved)
                }
                None => {
                    let raw = target.ok_or_else(|| "缺少连接目标".to_string())?;
                    let (username, host, port) =
                        crate::ssh::parse_ssh_target(&raw, DEFAULT_SSH_PORT)
                            .map_err(|error| error.to_string())?;
                    let resolved = build_target(
                        &conn,
                        host.clone(),
                        i64::from(port),
                        username.clone(),
                        credential_id,
                        transient,
                        None,
                    )?;
                    (String::new(), format!("{username}@{host}:{port}"), resolved)
                }
            }
        }
    };

    let host = target.host.clone();
    let port = i64::from(target.port);
    let username = target.username.clone();

    // A session row exists before the handshake so the UI can show progress and
    // a failed attempt stays traceable. 探针不写：测试不是一次正式会话。
    if !probe {
        if let Ok(conn) = state.db.open() {
            let _ = db::insert_session(
                &conn,
                &session_record(
                    &session_id,
                    &resolved_server_id,
                    &server_name,
                    &host,
                    port,
                    &username,
                    "connecting",
                    None,
                    cols,
                    rows,
                    pty,
                ),
            );
        }
    }

    let outcome = state
        .ssh
        .connect(session_id.clone(), target, cols, rows)
        .await;
    let conn = open_db(state)?;

    // The endpoint the user still has to trust. With ProxyJump this is a jump
    // host, so it is deliberately *not* just `host:port`.
    let hop = match &outcome {
        Ok((connect_outcome, _)) => connect_outcome
            .challenge_label()
            .unwrap_or_else(|| format!("{host}:{port}")),
        Err(_) => format!("{host}:{port}"),
    };

    match outcome {
        Ok((crate::ssh::ConnectOutcome::Connected { host_key }, reader)) => {
            if !probe {
                let _ = db::insert_session(
                    &conn,
                    &session_record(
                        &session_id,
                        &resolved_server_id,
                        &server_name,
                        &host,
                        port,
                        &username,
                        "connected",
                        None,
                        cols,
                        rows,
                        pty,
                    ),
                );
                if !resolved_server_id.is_empty() {
                    let _ = db::touch_server_connection(&conn, &resolved_server_id);
                }
            }
            drop(conn);
            if !probe {
                record_audit(
                    state,
                    "ssh_connect",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &format!("{host}:{port}"),
                );
            }
            Ok((
                SshConnectResult::Connected {
                    session_id,
                    host,
                    port,
                    fingerprint: host_key.fingerprint,
                    fingerprint_type: host_key.key_type,
                },
                reader,
            ))
        }
        Ok((
            crate::ssh::ConnectOutcome::HostKeyUnknown {
                host_key,
                challenge_host,
                challenge_port,
            },
            _,
        )) => {
            if !probe {
                let _ =
                    db::update_session_status(&conn, &session_id, "error", Some("主机指纹未确认"));
                record_audit(
                    state,
                    "ssh_host_key_unknown",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &hop,
                );
            }
            Ok((
                SshConnectResult::HostKeyUnknown {
                    session_id,
                    challenge_host,
                    challenge_port: i64::from(challenge_port),
                    host,
                    port,
                    fingerprint: host_key.fingerprint,
                    fingerprint_type: host_key.key_type,
                },
                None,
            ))
        }
        Ok((
            crate::ssh::ConnectOutcome::HostKeyChanged {
                host_key,
                known_fingerprint,
                challenge_host,
                challenge_port,
            },
            _,
        )) => {
            if !probe {
                let _ = db::update_session_status(
                    &conn,
                    &session_id,
                    "error",
                    Some("主机指纹发生变化"),
                );
                record_audit(
                    state,
                    "ssh_host_key_changed",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &hop,
                );
            }
            Ok((
                SshConnectResult::HostKeyChanged {
                    session_id,
                    challenge_host,
                    challenge_port: i64::from(challenge_port),
                    host,
                    port,
                    fingerprint: host_key.fingerprint,
                    fingerprint_type: host_key.key_type,
                    known_fingerprint,
                },
                None,
            ))
        }
        Err(error) => {
            let message = error.to_string();
            if !probe {
                let _ = db::update_session_status(&conn, &session_id, "error", Some(&message));
                record_audit(
                    state,
                    "ssh_connect_error",
                    Some(&resolved_server_id),
                    Some(&server_name),
                    &message,
                );
            }
            // 握手/认证失败：连接类错误原样重试有意义（网络抖动、临时拒连）。
            Err(OpsError::from_stage("ssh", error).retryable())
        }
    }
}

#[cfg(test)]
mod draft_tests {
    use super::*;

    fn auth(password: Option<&str>, private_key: Option<&str>, passphrase: Option<&str>) -> TransientAuth {
        TransientAuth {
            password: password.map(str::to_string),
            private_key: private_key.map(str::to_string),
            passphrase: passphrase.map(str::to_string),
        }
    }

    #[test]
    fn temp_password_is_used_without_saved_credential() {
        let conn = crate::commands::test_support::db();
        let secrets = resolve_secrets(&conn, None, auth(Some("p@ss word"), None, None)).unwrap();
        assert_eq!(secrets.credential_type, "password");
        assert_eq!(secrets.secret, "p@ss word");
        assert!(secrets.passphrase.is_none());
    }

    #[test]
    fn temp_private_key_keeps_its_passphrase() {
        let conn = crate::commands::test_support::db();
        let secrets = resolve_secrets(
            &conn,
            None,
            auth(None, Some("-----BEGIN KEY-----"), Some("key pass")),
        )
        .unwrap();
        assert_eq!(secrets.credential_type, "private_key");
        assert_eq!(secrets.secret, "-----BEGIN KEY-----");
        assert_eq!(secrets.passphrase.as_deref(), Some("key pass"));
    }

    #[test]
    fn password_and_key_together_is_rejected_without_echoing_secrets() {
        let conn = crate::commands::test_support::db();
        let error = resolve_secrets(
            &conn,
            None,
            auth(Some("secret-password"), Some("secret-key"), None),
        )
        .unwrap_err();
        assert!(!error.contains("secret-password"));
        assert!(!error.contains("secret-key"));
    }

    #[test]
    fn missing_auth_names_the_fix_instead_of_guessing() {
        let conn = crate::commands::test_support::db();
        let error = resolve_secrets(&conn, None, TransientAuth::default()).unwrap_err();
        assert!(error.contains("凭据"));
        assert!(error.contains("临时认证"));
    }

    #[test]
    fn empty_transient_values_mean_not_provided() {
        let conn = crate::commands::test_support::db();
        // 空串不能被当成"空密码"拿去认证。
        let error =
            resolve_secrets(&conn, None, auth(Some(""), Some(""), Some(""))).unwrap_err();
        assert!(error.contains("凭据"));
    }

    #[test]
    fn draft_target_uses_the_values_typed_in_the_form() {
        let conn = crate::commands::test_support::db();
        let draft = ConnectionDraft {
            host: " 10.0.0.9 ".to_string(),
            port: 2222,
            username: " deploy ".to_string(),
            credential_id: None,
            password: Some("pw".to_string()),
            private_key: None,
            passphrase: None,
            proxy_jump_id: None,
        };
        let target = build_draft_target(&conn, &draft).unwrap();
        assert_eq!(target.host, "10.0.0.9");
        assert_eq!(target.port, 2222);
        assert_eq!(target.username, "deploy");
        assert!(target.proxy_jump.is_none());
        assert!(target.known_fingerprint.is_none());
    }

    #[test]
    fn draft_rejects_invalid_endpoints_before_touching_the_network() {
        let conn = crate::commands::test_support::db();
        for (host, port, username) in [
            ("", 22, "root"),
            ("h", 0, "root"),
            ("h", 65536, "root"),
            ("h", 22, "  "),
        ] {
            let draft = ConnectionDraft {
                host: host.to_string(),
                port,
                username: username.to_string(),
                credential_id: None,
                password: Some("pw".to_string()),
                private_key: None,
                passphrase: None,
                proxy_jump_id: None,
            };
            assert!(build_draft_target(&conn, &draft).is_err(), "{host}:{port} {username}");
        }
    }

    #[test]
    fn draft_with_unknown_jump_host_is_rejected() {
        let conn = crate::commands::test_support::db();
        let draft = ConnectionDraft {
            host: "10.0.0.9".to_string(),
            port: 22,
            username: "root".to_string(),
            credential_id: None,
            password: Some("pw".to_string()),
            private_key: None,
            passphrase: None,
            proxy_jump_id: Some("missing-jump".to_string()),
        };
        assert!(build_draft_target(&conn, &draft)
            .unwrap_err()
            .contains("跳板机"));
    }

    #[test]
    fn debug_output_never_contains_the_secret() {
        let draft = ConnectionDraft {
            host: "h".to_string(),
            port: 22,
            username: "root".to_string(),
            credential_id: None,
            password: Some("super-secret-pw".to_string()),
            private_key: Some("super-secret-key".to_string()),
            passphrase: Some("super-secret-pass".to_string()),
            proxy_jump_id: None,
        };
        let rendered = format!("{draft:?}");
        assert!(!rendered.contains("super-secret"));
        assert!(rendered.contains("redacted"));
    }
}
