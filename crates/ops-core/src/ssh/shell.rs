//! 右栏「手动终端」：在**已有 SSH 连接**上再开一个 PTY shell 通道。
//!
//! 和 `ssh_exec` 的区别：
//! - `ssh_exec` 每条命令开一个 exec 通道、命令结束就关，`cd` 不延续；
//! - 这里开的是一个持久 shell：`cd`、提示符、交互式命令都和真实终端一致。
//!
//! 通道按 `shell_id`（前端生成）管理，与主线交互终端互不干扰；关闭时只
//! 释放这一条通道，不动 SSH 连接本身。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, Result};
use russh::{client, ChannelMsg, ChannelWriteHalf};
use tokio::sync::Mutex;

use super::decoder::{OutputDecoder, SessionEncoding};
use super::session::SshSession;

pub(crate) const OUTPUT_EVENT_PREFIX: &str = "ssh-shell-output-";
pub(crate) const CLOSED_EVENT_PREFIX: &str = "ssh-shell-closed-";

struct ShellHandle {
    recent: Mutex<RecentOutput>,
    write: Mutex<Option<ChannelWriteHalf<client::Msg>>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

static SHELLS: OnceLock<Mutex<HashMap<String, Arc<ShellHandle>>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<String, Arc<ShellHandle>>> {
    SHELLS.get_or_init(|| Mutex::new(HashMap::new()))
}

// 仅限制供上下文读取的副本，不截断发给终端的实时事件。
// 以往这份副本按 shell_id 存在全局表中，关闭终端后仍一直占用内存。
const TAIL_LINES: usize = 2000;
const TAIL_BYTES: usize = 1024 * 1024;

#[derive(Default)]
struct RecentOutput {
    rows: VecDeque<String>,
    bytes: usize,
}

impl RecentOutput {
    fn append(&mut self, text: &str) {
        for line in text.split_inclusive('\n') {
            let line = line.trim_end_matches(['\r', '\n']);
            let mut start = line.len().saturating_sub(TAIL_BYTES);
            while !line.is_char_boundary(start) {
                start += 1;
            }
            let line = &line[start..];
            while self.rows.len() >= TAIL_LINES || self.bytes + line.len() > TAIL_BYTES {
                if let Some(old) = self.rows.pop_front() {
                    self.bytes -= old.len();
                }
            }
            self.bytes += line.len();
            self.rows.push_back(line.to_owned());
        }
    }

    fn tail(&self, lines: usize) -> String {
        let start = self.rows.len().saturating_sub(lines.clamp(1, TAIL_LINES));
        let mut output = String::new();
        for (i, line) in self.rows.iter().skip(start).enumerate() {
            if i > 0 {
                output.push('\n');
            }
            output.push_str(line);
        }
        output
    }
}

/// 最近若干行（含提示符与命令回显），供 AI 读取。
pub(crate) async fn tail(shell_id: &str, lines: usize) -> String {
    let handle = registry().lock().await.get(shell_id).cloned();
    let Some(handle) = handle else {
        return String::new();
    };
    let recent = handle.recent.lock().await;
    recent.tail(lines)
}

/// 在已连接的会话上开一个 PTY shell。
pub(crate) async fn open(
    app: &crate::host::Host,
    session: &SshSession,
    shell_id: &str,
    cols: u32,
    rows: u32,
) -> Result<()> {
    let mut channel = session
        .handle
        .channel_open_session()
        .await
        .map_err(|error| anyhow!("SSH 通道创建失败：{error}"))?;
    channel
        .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
        .await
        .map_err(|error| anyhow!("远端拒绝分配 PTY：{error}"))?;
    channel
        .request_shell(true)
        .await
        .map_err(|error| anyhow!("远端拒绝打开 shell：{error}"))?;

    let (mut read, write) = channel.split();
    let handle = Arc::new(ShellHandle {
        recent: Mutex::new(RecentOutput::default()),
        write: Mutex::new(Some(write)),
        task: Mutex::new(None),
    });

    // 同一个 shell_id 重复打开：先收掉旧通道，避免两条 shell 抢同一个面板。
    close(shell_id).await;
    registry()
        .lock()
        .await
        .insert(shell_id.to_string(), handle.clone());

    let app = app.clone();
    let key = shell_id.to_string();
    let task_slot = handle.clone();
    let task = tokio::spawn(async move {
        // 与主终端同一套解码：SSH 的块边界不等于字符边界，中文不能按块切。
        let mut raw = false;
        let mut decoder = OutputDecoder::new(SessionEncoding::Auto);
        while let Some(message) = read.wait().await {
            match message {
                ChannelMsg::Data { data } => {
                    raw = app.events.bytes(&key, &data);
                    let text = decoder.feed(&data);
                    if !text.is_empty() {
                        task_slot.recent.lock().await.append(&text);
                        if !raw {
                            let _ = app.emit(&format!("{OUTPUT_EVENT_PREFIX}{key}"), text);
                        }
                    }
                }
                ChannelMsg::Eof | ChannelMsg::Close { .. } => break,
                _ => continue,
            }
        }
        let tail = decoder.flush();
        if !raw && !tail.is_empty() {
            let _ = app.emit(&format!("{OUTPUT_EVENT_PREFIX}{key}"), tail);
        }
        let _ = app.emit(&format!("{CLOSED_EVENT_PREFIX}{key}"), "closed");
        // 自己退出：只清 writer 与注册表，不要 abort 自己。
        *task_slot.write.lock().await = None;
        let mut handles = registry().lock().await;
        if handles
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, &task_slot))
        {
            handles.remove(&key);
        }
    });
    *handle.task.lock().await = Some(task);
    Ok(())
}

pub async fn input(shell_id: &str, data: &[u8]) -> Result<()> {
    let handle = registry()
        .lock()
        .await
        .get(shell_id)
        .cloned()
        .ok_or_else(|| anyhow!("终端通道已关闭"))?;
    let mut guard = handle.write.lock().await;
    let write = guard.as_mut().ok_or_else(|| anyhow!("终端通道已关闭"))?;
    write.data_bytes(data.to_vec()).await?;
    Ok(())
}

pub(crate) async fn resize(shell_id: &str, cols: u32, rows: u32) -> Result<()> {
    let handle = registry()
        .lock()
        .await
        .get(shell_id)
        .cloned()
        .ok_or_else(|| anyhow!("终端通道已关闭"))?;
    let mut guard = handle.write.lock().await;
    let write = guard.as_mut().ok_or_else(|| anyhow!("终端通道已关闭"))?;
    write.window_change(cols, rows, 0, 0).await?;
    Ok(())
}

/// 关闭通道（不动 SSH 连接）。
pub(crate) async fn close(shell_id: &str) {
    let handle = registry().lock().await.remove(shell_id);
    if let Some(handle) = handle {
        if let Some(task) = handle.task.lock().await.take() {
            task.abort();
        }
        *handle.write.lock().await = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_newest_lines_and_preserves_empty_lines() {
        let mut output = RecentOutput::default();
        output.append(&"old\n".repeat(TAIL_LINES + 5));
        output.append("first\r\n\nlast");
        assert_eq!(output.rows.len(), TAIL_LINES);
        assert_eq!(output.tail(3), "first\n\nlast");
        assert_eq!(output.tail(1), "last");
    }

    #[test]
    fn long_output_respects_byte_limit_and_utf8_boundaries() {
        let mut output = RecentOutput::default();
        output.append("old\n");
        output.append(&"测".repeat(TAIL_BYTES / 3 + 10));
        assert_eq!(output.tail(2), "测".repeat(TAIL_BYTES / 3));
        output.append("last");
        assert_eq!(output.bytes, 4);
        assert_eq!(output.tail(TAIL_LINES), "last");
    }

    #[tokio::test]
    async fn closing_a_shell_releases_its_recent_output() {
        let id = "test-recent-output";
        let handle = Arc::new(ShellHandle {
            recent: Mutex::new(RecentOutput::default()),
            write: Mutex::new(None),
            task: Mutex::new(None),
        });
        handle.recent.lock().await.append("test");
        let weak = Arc::downgrade(&handle);
        registry().lock().await.insert(id.to_string(), handle);
        assert_eq!(tail(id, 1).await, "test");
        close(id).await;
        assert!(weak.upgrade().is_none());
        assert!(tail(id, 1).await.is_empty());
    }
}
