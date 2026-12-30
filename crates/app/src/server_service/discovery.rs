//! The same command path serves normal and streamed turns. The only generated
//! remote operation is a separately policy-checked POSIX command -v lookup.
//! We never execute a discovered path, retry a command, or change the shell.
use super::*;
use evidence::Query;
use observations::{Entry, Scope};
use rust_ops_agent::{classify_command, CommandRisk, Decision, PermissionMode};
use tokio::sync::mpsc;
mod evidence;
mod observations;
#[cfg(test)]
mod tests;

type Updates = mpsc::Sender<String>;

pub(super) fn unfamiliar_program<'a>(
    policy: &rust_ops_agent::rules::Policy,
    command: &'a str,
) -> Option<&'a str> {
    use rust_ops_agent::permission::UnknownCause;
    let word = command.split_ascii_whitespace().next()?;
    if !evidence::simple_name(word)
        || !command
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b" _./-+=:@".contains(&c))
    {
        return None;
    }
    // A known wrapper may propagate UnknownProgram from a nested invocation.
    // Never substitute the wrapper's own name for the unknown executable.
    let unknown = |text: &str| {
        matches!(
            classify_command(text),
            CommandRisk::Unknown {
                cause: UnknownCause::UnknownProgram,
                ..
            }
        )
    };
    (unknown(word) && unknown(command) && lookup_allowed(policy, word)).then_some(word)
}

pub(super) async fn clear_observations(store: Store, id: ServerId) {
    observations::invalidate(store, id).await;
}

struct Binding {
    scope: Scope,
    sessions: SshSessionManager,
}

/// Only identical lookups wait for one another. Never keep a global lock
/// across SSH, or a permission/answer in memory beyond this request.
fn discovery_lock(scope: &Scope, name: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    use std::collections::HashMap;
    use std::sync::{Arc, LazyLock, Mutex, Weak};
    type Pending = HashMap<([u8; 32], String), Weak<tokio::sync::Mutex<()>>>;
    static ACTIVE: LazyLock<Mutex<Pending>> = LazyLock::new(Mutex::default);
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    active.retain(|_, lock| lock.strong_count() != 0);
    let key = (scope.digest, name.to_owned());
    if let Some(existing) = active.get(&key).and_then(Weak::upgrade) {
        return existing;
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    active.insert(key, Arc::downgrade(&lock));
    lock
}

fn lookup_allowed(policy: &rust_ops_agent::rules::Policy, name: &str) -> bool {
    if !evidence::simple_name(name) {
        return false;
    }
    let op = ToolInvocation::RunCommand {
        command: format!("command -v {name}"),
        timeout_seconds: 3,
    };
    // A request to confirm this secondary operation is not a grant.
    matches!(
        policy.report(PermissionMode::ReadOnly, &op).decision,
        Decision::Allow
    ) && matches!(policy.inspection(name), Decision::Allow)
}

impl ServerService {
    async fn verified_channel(
        &self,
        id: ServerId,
    ) -> Option<(ServerRecord, String, SshSessionManager)> {
        let store = self.store.clone();
        let (record, fingerprint) = tokio::task::spawn_blocking(move || {
            let record = store.get_server(id).ok()??;
            let key = store.get_host_key(&record.host, record.port).ok()??;
            Some((record, key.fingerprint))
        })
        .await
        .ok()??;
        let sessions = self.sessions.try_pin(
            &server_session_key(id),
            &record.host,
            record.port,
            &record.username,
            &fingerprint,
        )?;
        Some((record, fingerprint, sessions))
    }

    /// The normal (non-cluster) executor must not follow a replacement
    /// transport when the user reconnects while an approval is pending.
    pub(crate) async fn pin_for_turn(&mut self, id: ServerId) -> bool {
        let Some((_, _, sessions)) = self.verified_channel(id).await else {
            return false;
        };
        self.sessions = sessions;
        true
    }
}

impl ServerToolExecutor {
    async fn profile_binding(&self) -> Option<Binding> {
        // Headless work may not have the interactive user's complete policy.
        self.gate.as_ref()?;
        let (record, fingerprint, sessions) = self.service.verified_channel(self.server_id).await?;
        let scope = Scope::new(&record, &fingerprint)?;
        Some(Binding { scope, sessions })
    }

    async fn observations(&self, binding: &Binding) -> Vec<Entry> {
        let store = self.service.store.clone();
        let scope = binding.scope.clone();
        tokio::task::spawn_blocking(move || observations::list(&store, &scope, Store::now()))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    }

    async fn remember(&self, binding: &Binding, name: &str, observed: Option<Entry>) {
        let store = self.service.store.clone();
        let scope = binding.scope.clone();
        let name = name.to_owned();
        let _ = tokio::task::spawn_blocking(move || {
            observations::save(&store, &scope, &name, observed.as_ref())
        })
        .await;
    }

    pub(super) async fn tool_summary(&self) -> String {
        let Some(binding) = self.profile_binding().await else {
            return String::new();
        };
        let mut entries = Vec::new();
        for entry in self.observations(&binding).await {
            if !lookup_allowed(&self.rules, &entry.tool) {
                continue;
            }
            let show_version = ["--version", "-V", "-v"].iter().all(|flag| {
                matches!(
                    self.rules.inspection(&format!("{} {flag}", entry.tool)),
                    Decision::Allow
                )
            });
            let version = entry
                .version
                .filter(|_| show_version)
                .map(|v| format!(" v{v}"))
                .unwrap_or_default();
            let info = entry.path.as_deref().unwrap_or("未找到");
            entries.push(format!("{}={info}{version}", entry.tool));
            if entries.len() == 6 {
                break;
            }
        }
        if entries.is_empty()
            || !binding.scope.current()
            || !binding
                .sessions
                .is_connected(&server_session_key(self.server_id))
                .await
        {
            return String::new();
        }
        format!(
            "\n当前 SSH 环境近期工具记录（非实时，可用 command -v 重新核实）：{}",
            entries.join("；")
        )
    }

    pub(super) async fn run_command(
        &self,
        command: String,
        seconds: u64,
        updates: Option<Updates>,
    ) -> ToolOutcome {
        let start = std::time::Instant::now();
        let limit = Duration::from_secs(seconds);
        let key = server_session_key(self.server_id);
        let query = evidence::query(&command);
        let name = match &query {
            Some(Query::Locate(name) | Query::Version(name)) => Some(*name),
            None => None,
        };
        let binding = if name.is_some_and(|tool| lookup_allowed(&self.rules, tool)) {
            self.profile_binding().await
        } else {
            None
        };
        // Explicit command -v must always refresh. Serialize it with version
        // lookups through completion, including the final write to SQLite.
        let _guard = if let (Some(binding), Some(name)) = (&binding, name) {
            let guard = tokio::time::timeout(
                limit.saturating_sub(start.elapsed()),
                discovery_lock(&binding.scope, name).lock_owned(),
            )
            .await;
            let Ok(guard) = guard else {
                return ToolOutcome::failure("等待同一工具的探测超时，未执行请求的命令。");
            };
            Some(guard)
        } else {
            None
        };
        let mut observation = None;
        let mut inconclusive = false;
        if let (Some(binding), Some(Query::Version(name))) = (&binding, &query) {
            observation = self
                .observations(binding)
                .await
                .into_iter()
                .find(|item| item.tool == *name);
            if observation.as_ref().is_some_and(|item| item.missing)
                && binding.sessions.is_connected(&key).await
                && binding.scope.current()
            {
                return ToolOutcome::failure(format!(
                    "当前 SSH 环境 30 秒内已核实未找到 {name}，本次未执行版本命令。请改用可用工具；环境改变可显式执行 command -v {name} 重新检查。"
                ));
            }
            let remaining = limit.saturating_sub(start.elapsed());
            // Leave most of a short timeout for the requested operation.
            let budget = (remaining / 3).min(Duration::from_secs(3));
            // A cached path only saves the extra lookup. Never invoke the
            // cached path, or extend its TTL on an unverified version query.
            if observation.is_none() && budget >= Duration::from_millis(300) {
                let lookup = format!("command -v {name}");
                if let Ok(answer) = binding.sessions.exec(&key, &lookup, budget).await {
                    observation = Entry::lookup(name, &answer);
                    if observation.as_ref().is_some_and(|e| e.missing) && binding.scope.current() {
                        self.remember(binding, name, observation).await;
                        return ToolOutcome::failure(format!(
                            "当前 SSH 环境未找到 {name}，未执行版本命令。请核对其他路径或可用替代工具。\n只读探测 {lookup}\n{}",
                            format_exec_output(&answer).1
                        ));
                    }
                }
                inconclusive = observation.is_none();
            }
        }
        let sessions = binding
            .as_ref()
            .map(|b| &b.sessions)
            .unwrap_or(&self.service.sessions);
        let remaining = limit.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return ToolOutcome::failure("超时，未运行请求的命令");
        }
        let may_write =
            query.is_none() && !matches!(classify_command(&command), CommandRisk::ReadOnly);
        // If cancellation drops the future, old observations still cannot be
        // used after a potentially mutating request has been dispatched.
        if may_write {
            observations::forget(self.server_id);
        }
        let result = execute_remote(sessions, &key, &command, remaining, updates).await;
        if let (Some(binding), Some(name)) = (&binding, name) {
            let observed = match (&query, &result) {
                (Some(Query::Locate(_)), Ok(output)) => Entry::lookup(name, output),
                (Some(Query::Version(_)), Ok(output))
                    if evidence::missing(&command, output).is_none() =>
                {
                    observation.filter(|row| !row.missing).map(|mut row| {
                        row.version = evidence::version(name, output);
                        row
                    })
                }
                _ => None,
            };
            self.remember(binding, name, observed).await;
        } else if may_write {
            // A failed or partial write may also change the available tools.
            observations::invalidate(self.service.store.clone(), self.server_id).await;
        }
        let mut result = match result {
            Ok(output) => evidence::outcome(&command, &output),
            Err(error) => ToolOutcome::failure(format!(
                "未收到完整命令回执，远端状态需核实。{}",
                evidence::safe(&format!("{error:#}"))
            )),
        };
        if inconclusive {
            result
                .content
                .push_str("\n额外的位置探测未能确认工具路径，不代表工具缺失。以上反馈来自原命令。");
        }
        result
    }
}

async fn execute_remote(
    sessions: &SshSessionManager,
    key: &str,
    command: &str,
    limit: Duration,
    updates: Option<Updates>,
) -> Result<ExecOutput> {
    let Some(updates) = updates else {
        return sessions.exec(key, command, limit).await;
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let job = sessions.exec_stream(key, command, limit, tx);
    tokio::pin!(job);
    let mut lines = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(180));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = false;
    let mut hide_preview = false;
    let mut skip_tail = false;
    loop {
        tokio::select! {
            result = &mut job => return result,
            Some(chunk) = rx.recv() => {
                if hide_preview { continue; }
                match chunk {
                    rust_ops_ssh::ExecChunk::Stdout(data) => lines.extend(data),
                    rust_ops_ssh::ExecChunk::Stderr(data) => {
                        lines.extend_from_slice(b"\n[stderr] ");
                        lines.extend(data)
                    }
                }
                // Never stream an incomplete PEM block, nor resume mid-line
                // after dropping a secret's key=value prefix from the buffer.
                if lines.windows(11).any(|w| w == b"-----BEGIN ") {
                    hide_preview = true;
                    lines.clear();
                    dirty = false;
                    continue;
                }
                if skip_tail || lines.len() > 8192 {
                    let start = lines.len().saturating_sub(6144);
                    let Some(n) = lines[start..].iter().position(|&b| matches!(b, b'\n' | b'\r')) else {
                        skip_tail = true;
                        lines.clear();
                        dirty = false;
                        continue;
                    };
                    skip_tail = false;
                    lines.drain(..start + n + 1);
                }
                dirty = true;
            }
            _ = tick.tick(), if dirty => {
                let preview = search::stream_preview(&lines);
                dirty = !preview.is_empty() && updates.try_send(preview).is_err();
            }
        }
    }
}
