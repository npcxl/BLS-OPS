//! 服务器资源写锁。
//!
//! 规格要求：能确定影响范围的写操作只锁**具体资源**；影响范围无法可靠判定时
//! 锁**整台服务器**，并且与同服务器上的所有资源写锁互斥。只读检查不参与。
//!
//! 实现要点：
//! * 锁按 `(server_id, resource_key)` 记录，`resource_key` 由 `operation_trace`
//!   的目标归一生成（文件用规范化路径、服务用 `systemd:nginx` 这类稳定标识）；
//! * 服务器级锁（`key = None`）与同服务器的任何资源锁互斥，反之亦然；
//! * 等待有上限，超时返回 [`LockError::Timeout`]，由调用方交给用户决定，而不是
//!   无限挂住任务；
//! * 释放走 `Drop`，取消 / 提前返回也不会泄漏锁。
//!
//! 不做 FIFO 保证：唤醒后所有等待者重新竞争。对「两个会话抢同一个文件」足够，
//! 也避免维护队列带来的额外状态。

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::Notify;

/// 锁的等待与归属错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// 等到上限还没拿到；调用方应把当前持有者信息展示给用户。
    Timeout {
        server_id: String,
        key: Option<String>,
    },
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout { server_id, key } => match key {
                Some(key) => write!(f, "等待资源锁超时：{server_id} / {key}"),
                None => write!(f, "等待服务器写锁超时：{server_id}"),
            },
        }
    }
}

#[derive(Default)]
struct Inner {
    /// server_id → 服务器级锁持有者。
    server: HashMap<String, String>,
    /// `"{server_id}\u{1}{key}"` → 资源锁持有者。
    resources: HashMap<String, String>,
}

/// 全进程共享的资源锁表。
#[derive(Default)]
pub struct ResourceLocks {
    inner: Mutex<Inner>,
    notify: Notify,
}

fn resource_slot(server_id: &str, key: &str) -> String {
    format!("{server_id}\u{1}{key}")
}

impl ResourceLocks {
    pub fn new() -> Self {
        Self::default()
    }

    /// 应用级共享实例：同一进程里所有 Agent 任务共用一张锁表。
    pub fn shared() -> &'static std::sync::Arc<Self> {
        static LOCKS: std::sync::OnceLock<std::sync::Arc<ResourceLocks>> =
            std::sync::OnceLock::new();
        LOCKS.get_or_init(|| std::sync::Arc::new(ResourceLocks::new()))
    }

    /// 尝试立即获取（不等待）：成功返回 guard，被占用返回 `None`。
    ///
    /// 供「拿锁后复查发现条件变了、要不要让出」这类非阻塞判断使用；当前
    /// 执行链路走的是会等待的 [`Self::acquire`]，所以暂未在 lib 内调用。
    #[allow(dead_code)]
    pub fn try_acquire(
        self: &std::sync::Arc<Self>,
        server_id: &str,
        key: Option<&str>,
        holder: &str,
    ) -> Option<ResourceGuard> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        self.grab(&mut inner, server_id, key, holder)
    }

    /// 等待获取；超时返回 [`LockError::Timeout`]。
    pub async fn acquire(
        self: &std::sync::Arc<Self>,
        server_id: &str,
        key: Option<&str>,
        holder: &str,
        timeout: Duration,
    ) -> Result<ResourceGuard, LockError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            // 先登记等待再检查，避免"检查通过但通知已丢失"的空等。
            let notified = self.notify.notified();
            {
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                if let Some(guard) = self.grab(&mut inner, server_id, key, holder) {
                    return Ok(guard);
                }
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err(LockError::Timeout {
                    server_id: server_id.to_string(),
                    key: key.map(str::to_string),
                });
            }
            let wait = deadline - now;
            if tokio::time::timeout(wait, notified).await.is_err() {
                return Err(LockError::Timeout {
                    server_id: server_id.to_string(),
                    key: key.map(str::to_string),
                });
            }
        }
    }

    fn grab(
        self: &std::sync::Arc<Self>,
        inner: &mut Inner,
        server_id: &str,
        key: Option<&str>,
        holder: &str,
    ) -> Option<ResourceGuard> {
        let server_busy = inner.server.contains_key(server_id);
        match key {
            None => {
                // 服务器级：不能有任何同服务器的资源锁或服务器锁。
                if server_busy {
                    return None;
                }
                let prefix = format!("{server_id}\u{1}");
                if inner.resources.keys().any(|slot| slot.starts_with(&prefix)) {
                    return None;
                }
                inner
                    .server
                    .insert(server_id.to_string(), holder.to_string());
                Some(ResourceGuard {
                    locks: self.clone(),
                    server_id: server_id.to_string(),
                    key: None,
                })
            }
            Some(key) => {
                if server_busy {
                    return None;
                }
                let slot = resource_slot(server_id, key);
                if inner.resources.contains_key(&slot) {
                    return None;
                }
                inner.resources.insert(slot, holder.to_string());
                Some(ResourceGuard {
                    locks: self.clone(),
                    server_id: server_id.to_string(),
                    key: Some(key.to_string()),
                })
            }
        }
    }

    /// 当前持有者（用于超时后提示"谁在占用"）。
    #[allow(dead_code)]
    pub fn holders(&self, server_id: &str) -> Vec<(Option<String>, String)> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let mut out = Vec::new();
        if let Some(holder) = inner.server.get(server_id) {
            out.push((None, holder.clone()));
        }
        let prefix = format!("{server_id}\u{1}");
        for (slot, holder) in &inner.resources {
            if let Some(key) = slot.strip_prefix(&prefix) {
                out.push((Some(key.to_string()), holder.clone()));
            }
        }
        out
    }
}

/// 持有的写锁；`Drop` 时释放并唤醒等待者。
pub struct ResourceGuard {
    locks: std::sync::Arc<ResourceLocks>,
    server_id: String,
    key: Option<String>,
}

impl std::fmt::Debug for ResourceGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceGuard")
            .field("server_id", &self.server_id)
            .field("key", &self.key)
            .finish()
    }
}

impl Drop for ResourceGuard {
    fn drop(&mut self) {
        {
            let mut inner = self
                .locks
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            match &self.key {
                None => {
                    inner.server.remove(&self.server_id);
                }
                Some(key) => {
                    inner.resources.remove(&resource_slot(&self.server_id, key));
                }
            }
        }
        self.locks.notify.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn different_resources_are_independent() {
        let locks = Arc::new(ResourceLocks::new());
        let a = locks
            .try_acquire("srv", Some("/etc/a.conf"), "task-a")
            .expect("a");
        let b = locks
            .try_acquire("srv", Some("/etc/b.conf"), "task-b")
            .expect("b");
        drop(a);
        drop(b);
    }

    #[test]
    fn same_resource_is_exclusive() {
        let locks = Arc::new(ResourceLocks::new());
        let first = locks
            .try_acquire("srv", Some("/etc/a.conf"), "task-a")
            .expect("first");
        assert!(locks
            .try_acquire("srv", Some("/etc/a.conf"), "task-b")
            .is_none());
        drop(first);
        assert!(locks
            .try_acquire("srv", Some("/etc/a.conf"), "task-b")
            .is_some());
    }

    #[test]
    fn server_lock_blocks_resource_locks_and_vice_versa() {
        let locks = Arc::new(ResourceLocks::new());
        let server = locks.try_acquire("srv", None, "task-a").expect("server");
        assert!(locks
            .try_acquire("srv", Some("/etc/a.conf"), "task-b")
            .is_none());
        drop(server);

        let resource = locks
            .try_acquire("srv", Some("/etc/a.conf"), "task-b")
            .expect("res");
        assert!(locks.try_acquire("srv", None, "task-c").is_none());
        drop(resource);
        assert!(locks.try_acquire("srv", None, "task-c").is_some());
    }

    #[test]
    fn other_servers_are_not_blocked() {
        let locks = Arc::new(ResourceLocks::new());
        let _a = locks.try_acquire("srv-a", None, "task-a").expect("a");
        assert!(locks.try_acquire("srv-b", None, "task-b").is_some());
    }

    #[tokio::test]
    async fn waiters_are_woken_when_lock_is_released() {
        let locks = Arc::new(ResourceLocks::new());
        let held = locks
            .acquire(
                "srv",
                Some("/etc/a.conf"),
                "task-a",
                Duration::from_millis(50),
            )
            .await
            .expect("first");

        let waiter = {
            let locks = locks.clone();
            tokio::spawn(async move {
                locks
                    .acquire("srv", Some("/etc/a.conf"), "task-b", Duration::from_secs(2))
                    .await
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(held);

        let guard = waiter.await.expect("join").expect("acquired after release");
        drop(guard);
    }

    #[tokio::test]
    async fn acquire_times_out_and_reports_holder() {
        let locks = Arc::new(ResourceLocks::new());
        let _held = locks
            .acquire("srv", None, "task-a", Duration::from_millis(10))
            .await
            .expect("first");

        let error = locks
            .acquire(
                "srv",
                Some("/etc/a.conf"),
                "task-b",
                Duration::from_millis(60),
            )
            .await
            .expect_err("timeout expected");
        assert!(matches!(error, LockError::Timeout { .. }));
        assert_eq!(locks.holders("srv"), vec![(None, "task-a".to_string())]);
    }
}
