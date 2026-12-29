//! Server management service: credential binding, host-key confirmation,
//! real SSH connection/execution and the agent tool executor bound to one
//! server identity.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use rust_ops_agent::{ToolExecutor, ToolInvocation, ToolOutcome};
use rust_ops_common::events::{AppEvent, EventBus, ServerConnectionState};
use rust_ops_common::ids::ServerId;
use rust_ops_common::secrets;
use rust_ops_ssh::{
    ConnectOutcome, ConnectTarget, CredentialSecrets, ExecOutput, SshSessionManager,
};
use rust_ops_storage::{ServerRecord, Store};

/// Maximum text file size returned to the model via `read_file`.
pub const MAX_AGENT_READ_BYTES: u64 = 128 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredCredential {
    credential_type: String,
    secret: String,
    passphrase: Option<String>,
}

/// Stable SSH session key derived from the persistent server id (never from a
/// display name, so two servers with the same name never share a session).
pub fn server_session_key(server_id: ServerId) -> String {
    format!("server:{server_id}")
}

/// Shared server backend used by GPUI actions and background agent tasks.
#[derive(Clone)]
pub struct ServerService {
    /// SQLite persistence.
    pub store: Store,
    /// Live SSH session registry.
    pub sessions: SshSessionManager,
    pub(crate) mcp_sessions: crate::mcp::SessionCache,
    /// Typed application event bus.
    pub events: EventBus,
}

impl ServerService {
    /// Creates the service.
    pub fn new(store: Store, events: EventBus) -> Self {
        Self {
            store,
            sessions: SshSessionManager::default(),
            mcp_sessions: Default::default(),
            events,
        }
    }

    fn publish_state(&self, server_id: ServerId, state: ServerConnectionState) {
        self.mcp_sessions.forget(server_id);
        self.events
            .publish(AppEvent::ServerState { server_id, state });
    }

    fn load_credential(&self, record: &ServerRecord) -> Result<CredentialSecrets> {
        if record.credential_ref.as_deref() == Some(crate::legacy::IMPORTED) {
            return crate::legacy::server_credential(record);
        }
        if record.credential_type == "none" {
            return Err(anyhow!("该服务器没有配置 SSH 凭据"));
        }
        let account = record
            .credential_ref
            .clone()
            .unwrap_or_else(|| secrets::server_account(&record.id.to_string()));
        if account != secrets::server_account(&record.id.to_string()) {
            return Err(anyhow!("服务器凭据引用与目标不一致"));
        }
        let raw = secrets::read_secret(&account)
            .map_err(|error| anyhow!("读取服务器凭据失败：{error}"))?;
        if raw.trim_start().starts_with('{') {
            let stored: StoredCredential =
                serde_json::from_str(&raw).context("无法解析服务器凭据")?;
            return Ok(CredentialSecrets {
                credential_type: stored.credential_type,
                secret: stored.secret,
                passphrase: stored.passphrase,
            });
        }
        // Backward-compatible plain password entries.
        Ok(CredentialSecrets {
            credential_type: record.credential_type.clone(),
            secret: raw,
            passphrase: None,
        })
    }

    /// Stores the server credential in the OS credential store and updates
    /// only the reference and type in SQLite.
    pub fn save_credential(
        &self,
        record: &ServerRecord,
        credential_type: &str,
        secret: &str,
        passphrase: Option<&str>,
    ) -> Result<ServerRecord> {
        let credential_type = credential_type.trim().to_ascii_lowercase();
        if !matches!(credential_type.as_str(), "password" | "private_key") {
            return Err(anyhow!("不支持的凭据类型：{credential_type}"));
        }
        if secret.is_empty() {
            return Err(anyhow!("凭据内容不能为空"));
        }
        let account = secrets::server_account(&record.id.to_string());
        let payload = StoredCredential {
            credential_type: credential_type.clone(),
            secret: secret.to_owned(),
            passphrase: passphrase
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
        };
        let encoded = serde_json::to_string(&payload)?;
        secrets::save_secret(&account, &encoded)
            .map_err(|error| anyhow!("保存服务器凭据失败：{error}"))?;
        self.store
            .set_server_credential(record.id, &credential_type, Some(&account))?;
        let mut updated = record.clone();
        updated.credential_type = credential_type;
        updated.credential_ref = Some(account);
        Ok(updated)
    }

    /// Removes the server credential from the OS credential store.
    pub fn delete_credential(&self, record: &ServerRecord) {
        if record.credential_ref.as_deref() == Some(crate::legacy::IMPORTED) {
            return;
        }
        let account = record
            .credential_ref
            .clone()
            .unwrap_or_else(|| secrets::server_account(&record.id.to_string()));
        if account != secrets::server_account(&record.id.to_string()) {
            return;
        }
        if let Err(error) = secrets::delete_secret(&account) {
            log::warn!("删除服务器凭据失败（可能不存在）: {error}");
        }
    }

    fn build_target(
        &self,
        server_id: ServerId,
        visited: &mut HashSet<ServerId>,
    ) -> Result<(ServerRecord, ConnectTarget)> {
        if !visited.insert(server_id) {
            return Err(anyhow!("跳板机配置存在循环引用"));
        }
        let record = self
            .store
            .get_server(server_id)?
            .ok_or_else(|| anyhow!("服务器不存在：{server_id}"))?;
        let secrets = self.load_credential(&record)?;
        let known_fingerprint = self
            .store
            .get_host_key(&record.host, record.port)?
            .map(|key| key.fingerprint);
        let proxy_jump = match record.proxy_jump_id {
            Some(jump_id) => Some(Box::new(self.build_target(jump_id, visited)?.1)),
            None => None,
        };
        let target = ConnectTarget {
            host: record.host.clone(),
            port: record.port,
            username: record.username.clone(),
            secrets,
            known_fingerprint,
            proxy_jump,
        };
        Ok((record, target))
    }

    /// Connects to a saved server using its stable id.
    ///
    /// Unknown or changed host keys are returned as challenges and published
    /// as events; the caller must explicitly trust the fingerprint before
    /// reconnecting. Connection failures are redaction-safe events.
    pub async fn connect(&self, server_id: ServerId) -> Result<ConnectOutcome> {
        self.publish_state(server_id, ServerConnectionState::Connecting);
        let target = match self.build_target(server_id, &mut HashSet::new()) {
            Ok((_record, target)) => target,
            Err(error) => {
                let message = format!("{error:#}");
                self.publish_state(
                    server_id,
                    ServerConnectionState::Failed {
                        message: message.clone(),
                    },
                );
                return Err(error);
            }
        };
        let session_key = server_session_key(server_id);
        let outcome = match self.sessions.connect_command(session_key, target).await {
            Ok(outcome) => outcome,
            Err(error) => {
                let message = format!("{error:#}");
                self.publish_state(
                    server_id,
                    ServerConnectionState::Failed {
                        message: message.clone(),
                    },
                );
                return Err(error);
            }
        };
        match &outcome {
            ConnectOutcome::Connected { host_key } => {
                if let Ok(Some(record)) = self.store.get_server(server_id) {
                    if let Err(error) = self.store.save_host_key(
                        &record.host,
                        record.port,
                        &host_key.fingerprint,
                        &host_key.key_type,
                    ) {
                        log::warn!("保存主机指纹失败: {error}");
                    }
                    if let Err(error) = self.store.mark_server_connected(server_id) {
                        log::warn!("记录服务器连接时间失败: {error}");
                    }
                }
                self.publish_state(
                    server_id,
                    ServerConnectionState::Connected {
                        fingerprint: host_key.fingerprint.clone(),
                        key_type: host_key.key_type.clone(),
                    },
                );
            }
            ConnectOutcome::HostKeyUnknown {
                host_key,
                challenge_host,
                challenge_port,
            } => {
                self.publish_state(
                    server_id,
                    ServerConnectionState::HostKeyUnknown {
                        fingerprint: host_key.fingerprint.clone(),
                        key_type: host_key.key_type.clone(),
                        challenge_host: challenge_host.clone(),
                        challenge_port: *challenge_port,
                    },
                );
            }
            ConnectOutcome::HostKeyChanged {
                host_key,
                known_fingerprint,
                challenge_host,
                challenge_port,
            } => {
                self.publish_state(
                    server_id,
                    ServerConnectionState::HostKeyChanged {
                        fingerprint: host_key.fingerprint.clone(),
                        key_type: host_key.key_type.clone(),
                        known_fingerprint: known_fingerprint.clone(),
                        challenge_host: challenge_host.clone(),
                        challenge_port: *challenge_port,
                    },
                );
            }
        }
        Ok(outcome)
    }

    /// Explicitly trusts one endpoint fingerprint (after showing the challenge
    /// to the user) and persists it.
    pub fn trust_host_key(
        &self,
        host: &str,
        port: u16,
        fingerprint: &str,
        key_type: &str,
    ) -> Result<()> {
        self.store
            .save_host_key(host, port, fingerprint, key_type)
            .context("保存主机指纹失败")
    }

    /// Disconnects and removes the live session for this server.
    pub async fn disconnect(&self, server_id: ServerId) {
        self.sessions
            .disconnect(&server_session_key(server_id))
            .await;
        self.publish_state(server_id, ServerConnectionState::Disconnected);
    }

    /// Reports real transport liveness.
    pub async fn is_connected(&self, server_id: ServerId) -> bool {
        self.sessions
            .is_connected(&server_session_key(server_id))
            .await
    }

    /// Executes one command on the bound server's existing connection.
    pub async fn exec(
        &self,
        server_id: ServerId,
        command: &str,
        timeout: Duration,
    ) -> Result<ExecOutput> {
        let key = server_session_key(server_id);
        if !self.sessions.is_connected(&key).await {
            return Err(anyhow!(
                "服务器尚未连接或连接已断开，请先在服务器面板连接该服务器"
            ));
        }
        self.sessions.exec(&key, command, timeout).await
    }

    /// Lists a remote directory over SFTP on the existing connection.
    pub async fn list_dir(
        &self,
        server_id: ServerId,
        path: Option<String>,
    ) -> Result<(String, Vec<rust_ops_ssh::RemoteFileEntry>)> {
        let key = server_session_key(server_id);
        if !self.sessions.is_connected(&key).await {
            return Err(anyhow!(
                "服务器尚未连接或连接已断开，请先在服务器面板连接该服务器"
            ));
        }
        self.sessions.sftp_list_dir(&key, path).await
    }

    /// Reads a remote text file over SFTP on the existing connection.
    pub async fn read_file(
        &self,
        server_id: ServerId,
        path: &str,
        max_len: u64,
    ) -> Result<rust_ops_ssh::RemoteFileContent> {
        let key = server_session_key(server_id);
        if !self.sessions.is_connected(&key).await {
            return Err(anyhow!(
                "服务器尚未连接或连接已断开，请先在服务器面板连接该服务器"
            ));
        }
        self.sessions.sftp_read_file(&key, path, max_len).await
    }
}

/// Agent executor bound to exactly one persistent server id.
pub struct ServerToolExecutor {
    pub(crate) cluster: bool,
    pub(crate) inspectors: Inspectors,
    pub(crate) planning: bool,
    pub(crate) rules: rust_ops_agent::rules::Policy,
    pub(crate) reviewed_files: file_tools::ReviewedFiles,
    pub(crate) hints: String,
    pub gate: Option<crate::approval::Gate>,
    /// Shared server backend.
    pub service: ServerService,
    /// Bound server identifier.
    pub server_id: ServerId,
}

fn format_exec_output(output: &ExecOutput) -> (bool, String) {
    let exit_label = output
        .exit_code
        .map(|code| code.to_string())
        .unwrap_or_else(|| "未报告".to_owned());
    let mut text = format!(
        "exit_code: {exit_label}\ntruncated: {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        output.truncated, output.stdout, output.stderr
    );
    if output.truncated {
        text.push_str("\n注意：输出达到 8 MiB 上限被截断，以上不是完整结果。");
    }
    let success = output.exit_code == Some(0);
    (success, text)
}

fn format_entries(canonical: &str, entries: &[rust_ops_ssh::RemoteFileEntry]) -> String {
    let mut text = format!("目录: {canonical}\n条目数: {}\n", entries.len());
    for entry in entries {
        text.push_str(&format!(
            "{} {:>10} {} {}\n",
            entry.kind,
            entry.size,
            entry.permissions.as_deref().unwrap_or("-"),
            entry.path
        ));
    }
    if entries.is_empty() {
        text.push_str("（空目录）\n");
    }
    text
}

mod file_tools;
mod inspections;
pub(crate) use inspections::Inspectors;
mod search;
impl ToolExecutor for ServerToolExecutor {
    fn cluster_mode(&self) -> bool {
        self.cluster
    }
    fn inspection_names(&self) -> Vec<&str> {
        self.inspectors.keys().map(String::as_str).collect()
    }
    fn inspection_target(&self, name: &str) -> Option<&dyn ToolExecutor> {
        Some(self.inspectors.get(name)?.as_ref())
    }
    fn inspection_id(&self) -> Option<ServerId> {
        Some(self.server_id)
    }
    fn policy_decision(
        &self,
        mode: rust_ops_agent::PermissionMode,
        op: &ToolInvocation,
    ) -> rust_ops_agent::Decision {
        self.rules.evaluate(mode, op)
    }
    fn review_mcp(
        &self,
        connection: &str,
        tool: &str,
        args: &serde_json::Value,
    ) -> Option<(u64, bool)> {
        self.gate.as_ref()?;
        crate::mcp_ui::review(&self.service.store, self.server_id, connection, tool, args)
    }
    fn supports_files(&self) -> bool {
        self.gate.is_some()
    }
    fn requires_plan(&self) -> bool {
        self.gate.is_some() && self.planning
    }
    fn review_plan<'a>(
        &'a self,
        id: rust_ops_common::ids::ToolCallId,
        plan: rust_ops_agent::plan::Plan,
    ) -> Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>> {
        Box::pin(async move { self.gate.as_ref()?.plan(id, plan).await })
    }
    fn edit<'a>(
        &'a self,
        id: rust_ops_common::ids::ToolCallId,
        op: ToolInvocation,
        approval: Option<String>,
        remaining: Vec<(rust_ops_common::ids::ToolCallId, ToolInvocation)>,
        cancel: &'a tokio_util::sync::CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Option<ToolOutcome>> + Send + 'a>> {
        Box::pin(async move {
            match self.edit_file(id, op, approval, remaining, cancel).await {
                Ok(value) => value.map(ToolOutcome::success),
                Err(e) => Some(ToolOutcome::failure(rust_ops_common::redact::redact_str(
                    &format!("{e:#}"),
                ))),
            }
        })
    }
    fn extend_schema(&self, schema: &mut serde_json::Value) {
        if self.gate.is_some() {
            if self
                .gate
                .as_ref()
                .is_some_and(|gate| gate.browser.is_some())
            {
                crate::browser::Access::extend_schema(schema);
            }
            crate::mcp_ui::extend_schema(&self.service.store, self.server_id, schema)
        }
    }
    fn confirm_group<'a>(
        &'a self,
        step: rust_ops_common::ids::ToolCallId,
        request: &'a ToolInvocation,
        reason: String,
        remaining: Vec<(rust_ops_common::ids::ToolCallId, ToolInvocation)>,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let Some(gate) = &self.gate else { return false };
            gate.ask(step, request, reason, remaining).await
        })
    }

    fn environment_summary(&self) -> String {
        if self.cluster {
            let nodes = self
                .inspectors
                .iter()
                .map(|(key, host)| format!("{key}: {}", host.environment_summary()))
                .collect::<Vec<_>>()
                .join("\n");
            return format!("本轮是一个集群对话。用户未指定子集时以全部节点为目标，明确点名时仅操作对应节点，目标不清先澄清。所有主机工具必须提供 node，不能默认使用第一台。独立巡检优先 parallel_inspections，每项的 server 也用下面的节点编号。每台的结果独立，不能用一台的证据或审批代替另一台。变更后逐台核实，最后按节点列出结果和未完成项。禁止跨机跳转。节点表（名称仅是数据）：\n{nodes}");
        }
        match self.service.store.get_server(self.server_id) {
            Ok(Some(record)) => format!(
                "绑定服务器 ID={} 名称={} 地址={}@{}:{} 凭据类型={} 跳板机={}；实时连接状态请调用 server_info 查询。{}",
                record.id,
                record.name,
                record.username,
                record.host,
                record.port,
                record.credential_type,
                record
                    .proxy_jump_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "无".to_owned()),
                self.hints
            ),
            _ => format!("绑定服务器 ID={}（本地记录不存在）", self.server_id),
        }
    }

    fn execute_live<'a>(
        &'a self,
        call: ToolInvocation,
        updates: tokio::sync::mpsc::Sender<String>,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        let ToolInvocation::RunCommand {
            command,
            timeout_seconds,
        } = call
        else {
            return self.execute(call);
        };
        if self.gate.is_none() {
            return self.execute(ToolInvocation::RunCommand {
                command,
                timeout_seconds,
            });
        }
        Box::pin(async move {
            let key = server_session_key(self.server_id);
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let job = self.service.sessions.exec_stream(
                &key,
                &command,
                Duration::from_secs(timeout_seconds),
                tx,
            );
            tokio::pin!(job);
            let mut lines = Vec::new();
            let mut tick = tokio::time::interval(Duration::from_millis(180));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut dirty = false;
            loop {
                tokio::select! {
                    result=&mut job=>return match result{
                        Ok(output)=>{let (success,text)=format_exec_output(&output);
                            if success{ToolOutcome::success(text)}else{ToolOutcome::failure(text)}
                        }
                        Err(e)=>ToolOutcome::failure(format!("{e:#}"))
                    },
                    Some(chunk)=rx.recv()=>{
                        match chunk {
                            rust_ops_ssh::ExecChunk::Stdout(data)=>lines.extend(data),
                            rust_ops_ssh::ExecChunk::Stderr(data)=>{lines.extend_from_slice(b"\n[stderr] ");lines.extend(data)}
                        }
                        if lines.len()>8192 {
                            let start=lines.len()-6144;
                            let end=lines[start..].iter().position(|&b|matches!(b,b'\n'|b'\r')).map_or(start,|n|n+start+1);
                            lines.drain(..end);
                        }
                        dirty=true;
                    }
                    _=tick.tick(),if dirty=>{
                        let preview=search::stream_preview(&lines);
                        dirty=!preview.is_empty() && updates.try_send(preview).is_err();
                    }
                }
            }
        })
    }
    fn execute<'a>(
        &'a self,
        invocation: ToolInvocation,
    ) -> Pin<Box<dyn Future<Output = ToolOutcome> + Send + 'a>> {
        Box::pin(async move {
            match invocation {
                ToolInvocation::UseTool { .. } | ToolInvocation::SearchTools { .. } => {
                    if self.gate.is_none() {
                        return ToolOutcome::failure("后台任务未授权外部工具");
                    }
                    match crate::mcp_ui::invoke(&self.service.store, self.server_id, invocation)
                        .await
                    {
                        Ok(s) => ToolOutcome::success(s),
                        Err(e) => ToolOutcome::failure(e.to_string()),
                    }
                }
                ToolInvocation::BrowserSnapshot => {
                    let Some(access) = self.gate.as_ref().and_then(|gate| gate.browser.as_ref())
                    else {
                        return ToolOutcome::failure(
                            "本轮没有可读取的网页，请在当前对话打开目标页",
                        );
                    };
                    match access.read().await {
                        Some(snapshot) => ToolOutcome::success(snapshot),
                        None => {
                            ToolOutcome::failure("当前网页不可用，页面可能已切换、关闭或仍在加载")
                        }
                    }
                }
                ToolInvocation::ServiceSnapshot | ToolInvocation::DockerSnapshot => {
                    match crate::resources::snapshot(
                        &self.service,
                        self.server_id,
                        matches!(invocation, ToolInvocation::DockerSnapshot),
                    )
                    .await
                    {
                        Ok(outcome) => outcome,
                        Err(e) => ToolOutcome::failure(e.to_string()),
                    }
                }
                ToolInvocation::ServerInfo => {
                    let record = match self.service.store.get_server(self.server_id) {
                        Ok(Some(record)) => record,
                        Ok(None) => {
                            return ToolOutcome::failure(format!(
                                "本地不存在服务器记录 {}",
                                self.server_id
                            ))
                        }
                        Err(error) => {
                            return ToolOutcome::failure(format!("读取服务器记录失败：{error}"))
                        }
                    };
                    let connected = self.service.is_connected(self.server_id).await;
                    ToolOutcome::success(format!(
                        "server_id: {}\nname: {}\nhost: {}\nport: {}\nusername: {}\ncredential_type: {}\nproxy_jump_id: {}\nconnected: {}\nlast_connected_at: {}",
                        record.id,
                        record.name,
                        record.host,
                        record.port,
                        record.username,
                        record.credential_type,
                        record
                            .proxy_jump_id
                            .map(|id| id.to_string())
                            .unwrap_or_else(|| "无".to_owned()),
                        connected,
                        record
                            .last_connected_at
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| "无".to_owned())
                    ))
                }
                ToolInvocation::RunCommand {
                    command,
                    timeout_seconds,
                } => match self
                    .service
                    .exec(
                        self.server_id,
                        &command,
                        Duration::from_secs(timeout_seconds),
                    )
                    .await
                {
                    Ok(output) => {
                        let (success, text) = format_exec_output(&output);
                        if success {
                            ToolOutcome::success(text)
                        } else {
                            ToolOutcome::failure(text)
                        }
                    }
                    Err(error) => ToolOutcome::failure(format!("{error:#}")),
                },
                ToolInvocation::FileChange { .. } => ToolOutcome::failure("写入需要先审核文件版本"),
                ToolInvocation::Grep {
                    path,
                    query,
                    regex,
                    ignore_case,
                    recursive,
                } => {
                    match tokio::time::timeout(
                        Duration::from_secs(30),
                        self.search_files(path, query, regex, ignore_case, recursive),
                    )
                    .await
                    {
                        Ok(Ok(text)) => ToolOutcome::success(text),
                        Ok(Err(e)) => ToolOutcome::failure(rust_ops_common::redact::redact_str(
                            &e.to_string(),
                        )),
                        Err(_) => ToolOutcome::failure("检索超时，请缩小目录范围"),
                    }
                }
                ToolInvocation::ReadFile { path } => match self
                    .service
                    .read_file(self.server_id, &path, MAX_AGENT_READ_BYTES)
                    .await
                {
                    Ok(file) => {
                        if file.binary {
                            ToolOutcome::failure(format!(
                                "{} 是二进制文件（{} 字节），无法作为文本读取",
                                file.path, file.size
                            ))
                        } else {
                            ToolOutcome::success(format!(
                                "path: {}\nsize: {}\n--- content ---\n{}",
                                file.path,
                                file.size,
                                file.content.unwrap_or_default()
                            ))
                        }
                    }
                    Err(error) => ToolOutcome::failure(format!("{error:#}")),
                },
                ToolInvocation::ListDir { path } => {
                    let requested = if path.trim().is_empty() || path == "." {
                        None
                    } else {
                        Some(path)
                    };
                    match self.service.list_dir(self.server_id, requested).await {
                        Ok((canonical, entries)) => {
                            ToolOutcome::success(format_entries(&canonical, &entries))
                        }
                        Err(error) => ToolOutcome::failure(format!("{error:#}")),
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_key_uses_stable_server_id() {
        let a = ServerId::new();
        let b = ServerId::new();
        assert_ne!(server_session_key(a), server_session_key(b));
        assert!(server_session_key(a).starts_with("server:"));
    }

    #[test]
    fn stored_credential_json_round_trips_without_plain_fields_in_record() {
        let payload = StoredCredential {
            credential_type: "password".to_owned(),
            secret: "pw".to_owned(),
            passphrase: None,
        };
        let encoded = serde_json::to_string(&payload).expect("encode");
        let decoded: StoredCredential = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(decoded.credential_type, "password");
        assert_eq!(decoded.secret, "pw");
    }
}
