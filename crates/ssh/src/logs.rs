//! Native transport for the Extreme Mode log panel. Only the log channel is
//! closed on cancellation. A replaced connection must never inherit a stream.
use super::{
    log_source::follow_command, session::SshSession, ExecOutput, LogSource, SshSessionManager,
};
use anyhow::{anyhow, bail, Result};
use russh::{ChannelMsg, Sig};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

/// Same fixed, read-only inventory queries as the legacy capability layer.
const UNITS: &str = "systemctl list-units --type=service --all --no-legend --no-pager --plain";
const CONTAINERS: &str = concat!(
    "docker ps -a --no-trunc --format ",
    "'{{.ID}}|{{.Names}}|{{.Image}}|{{.Status}}|{{.State}}|{{.Ports}}|{{.CreatedAt}}'"
);

#[derive(Clone)]
pub struct LogConnection(Weak<SshSession>);
pub struct LogInventory {
    pub units: Result<ExecOutput>,
    pub containers: Result<ExecOutput>,
}

pub enum LogFrame {
    Started,
    Data(Vec<u8>),
}

impl SshSessionManager {
    /// Pin the exact transport used to obtain the inventory, not just its key.
    pub async fn log_connection(&self, key: &str) -> Result<LogConnection> {
        Ok(LogConnection(Arc::downgrade(&self.get(key).await?)))
    }
}

impl LogConnection {
    fn session(&self) -> Result<Arc<SshSession>> {
        self.0
            .upgrade()
            .filter(|s| s.is_alive() && !*s.closed.borrow())
            .ok_or_else(|| anyhow!("SSH 会话已结束，请重新选择日志来源"))
    }

    /// Execute on this exact live transport, never on its replacement after reconnect.
    pub async fn exec_pinned(&self, command: &str, limit: Duration) -> Result<ExecOutput> {
        self.session()?.exec(command, limit).await
    }

    pub async fn inventory(&self) -> Result<LogInventory> {
        let session = self.session()?;
        let limit = Duration::from_secs(12);
        let (units, containers) =
            tokio::join!(session.exec(UNITS, limit), session.exec(CONTAINERS, limit));
        Ok(LogInventory { units, containers })
    }

    /// The consumer owns cancellation by dropping the receiver. Bounded sends
    /// keep backpressure on this channel even during a sustained log burst.
    pub async fn follow(&self, source: LogSource, tx: mpsc::Sender<LogFrame>) -> Result<()> {
        let command = follow_command(&source, 200).map_err(anyhow::Error::msg)?;
        if command.contains('\0') {
            bail!("日志来源无效");
        }
        let session = self.session()?;
        let mut closed = session.closed.subscribe();
        let connect = Duration::from_secs(12);
        let mut channel = tokio::select! {
            biased;
            _ = tx.closed() => return Ok(()),
            _ = closed.changed() => bail!("SSH 会话已断开"),
            open = timeout(connect, session.handle.channel_open_session()) => open??,
        };
        let mut exited = false;
        let result: Result<()> = async {
            timeout(connect, channel.exec(true, format!("exec {command} 2>&1"))).await??;
            let mut started = false;
            let deadline = tokio::time::sleep(connect);
            tokio::pin!(deadline);
            loop {
                let event = tokio::select! {
                    biased;
                    _ = tx.closed() => return Ok(()),
                    _ = closed.changed() => bail!("SSH 会话已断开"),
                    _ = &mut deadline, if !started => bail!("日志通道启动超时"),
                    msg = channel.wait() => msg,
                };
                exited = matches!(
                    event,
                    None | Some(
                        ChannelMsg::ExitStatus { .. }
                            | ChannelMsg::Failure
                            | ChannelMsg::ExitSignal { .. }
                            | ChannelMsg::Close
                    )
                );
                match event {
                    Some(ChannelMsg::Success) if !started => {
                        started = true;
                        if tx.send(LogFrame::Started).await.is_err() {
                            return Ok(());
                        }
                    }
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        if tx.send(LogFrame::Data(data.to_vec())).await.is_err() {
                            return Ok(());
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        bail!("日志进程已退出 (exit {exit_status})")
                    }
                    Some(ChannelMsg::Failure) => bail!("服务器拒绝了日志请求"),
                    Some(ChannelMsg::ExitSignal { .. } | ChannelMsg::Close) | None => {
                        bail!("日志通道已中断")
                    }
                    _ => {}
                }
            }
        }
        .await;
        // Signal only the process belonging to this channel, never a PID read
        // from remote output. The UI does not claim remote process termination.
        if !exited && !*closed.borrow() {
            let _ = timeout(Duration::from_secs(1), channel.signal(Sig::TERM)).await;
        }
        let _ = timeout(Duration::from_secs(1), channel.close()).await;
        result
    }
}

#[cfg(test)]
#[path = "log_tests.rs"]
pub(crate) mod tests;
