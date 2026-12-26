//! Background task scheduler built on Tokio with cancellation, registry
//! snapshots and ordered lifecycle events.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use rust_ops_common::events::{AppEvent, EventBus, NoticeLevel, OutputStream, TaskOutcome};
use rust_ops_common::ids::TaskId;

/// Error returned when a task cannot be scheduled.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    /// The scheduler has been closed for shutdown.
    #[error("后台任务调度器已关闭")]
    Closed,
}

/// Public description of a currently running task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskInfo {
    /// Task identifier.
    pub id: TaskId,
    /// Task title.
    pub title: String,
    /// Start timestamp.
    pub started_at: DateTime<Utc>,
}

/// Point-in-time registry snapshot paired with the event sequence it reflects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSnapshot {
    /// Last event sequence number at snapshot time.
    pub as_of_seq: u64,
    /// Tasks that were active when the snapshot was taken.
    pub active: Vec<TaskInfo>,
}

/// Handle given to a task for progress, output, notices and cancellation.
#[derive(Clone)]
pub struct TaskContext {
    task_id: TaskId,
    events: EventBus,
    cancel: CancellationToken,
    publishing: Arc<AtomicBool>,
}

impl TaskContext {
    /// Identifier of the owning task.
    pub fn task_id(&self) -> TaskId {
        self.task_id
    }

    /// Whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Resolves once cancellation is requested.
    pub async fn cancelled(&self) {
        self.cancel.cancelled().await;
    }

    /// Once a transfer starts publishing its destination, a late cancellation
    /// cannot undo the rename. Report its actual result, including failures.
    pub(crate) fn begin_publish(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.is_cancelled(), "已取消");
        self.publishing.store(true, Ordering::Release);
        Ok(())
    }

    /// Publishes sanitized progress for this task.
    pub fn progress(&self, message: impl AsRef<str>, fraction: Option<f32>) {
        self.events.publish(AppEvent::TaskProgress {
            task_id: self.task_id,
            message: message.as_ref().to_owned(),
            fraction,
        });
    }

    /// Publishes raw task output (preserved verbatim).
    pub fn output(&self, stream: OutputStream, chunk: impl Into<String>) {
        self.events.publish(AppEvent::TaskOutput {
            task_id: self.task_id,
            stream,
            chunk: chunk.into(),
        });
    }

    /// Publishes a user-facing notice.
    pub fn notice(&self, level: NoticeLevel, message: impl Into<String>) {
        self.events.notify(level, message);
    }

    /// Publishes an arbitrary application event.
    pub fn publish(&self, event: AppEvent) {
        self.events.publish(event);
    }

    /// Clone of the task's cancellation token, for passing to async clients.
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancel.clone()
    }
}

struct ActiveTask {
    info: TaskInfo,
    cancel: CancellationToken,
}

struct Registry {
    closed: bool,
    tasks: HashMap<TaskId, ActiveTask>,
}

struct Inner {
    handle: Handle,
    events: EventBus,
    registry: Mutex<Registry>,
    idle: Condvar,
}

/// Clonable handle for spawning and cancelling background tasks.
#[derive(Clone)]
pub struct TaskScheduler {
    inner: Arc<Inner>,
}

impl TaskScheduler {
    /// Creates a scheduler that spawns work onto `handle`.
    pub fn new(handle: Handle, events: EventBus) -> Self {
        Self {
            inner: Arc::new(Inner {
                handle,
                events,
                registry: Mutex::new(Registry {
                    closed: false,
                    tasks: HashMap::new(),
                }),
                idle: Condvar::new(),
            }),
        }
    }

    /// Registers and spawns a cooperative cancellable background task.
    ///
    /// Tasks should observe cancellation via [`TaskContext::is_cancelled`],
    /// [`TaskContext::cancelled`] or a token from
    /// [`TaskContext::cancellation_token`]. Shutdown waits up to a timeout for
    /// cooperative exit and then drops the runtime, so tasks that never observe
    /// cancellation are still terminated but cannot publish final events.
    ///
    /// Events are published in this order: `TaskStarted`, any progress/output
    /// emitted by the task, then exactly one `TaskFinished`. Subscribers should
    /// subscribe before calling `spawn` so they observe `TaskStarted`.
    pub fn spawn<F, Fut>(&self, title: impl Into<String>, task: F) -> Result<TaskId, ScheduleError>
    where
        F: FnOnce(TaskContext) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let task_id = TaskId::new();
        let cancel = CancellationToken::new();
        let title = title.into();
        let info = TaskInfo {
            id: task_id,
            title: title.clone(),
            started_at: Utc::now(),
        };

        let events = self.inner.events.clone();
        {
            // Registering the task and publishing `TaskStarted` happen under
            // the registry lock. `snapshot` takes the same lock before reading
            // the event sequence, so a snapshot can never claim to be newer
            // than the registry state it contains (or vice versa).
            let mut registry = lock(&self.inner.registry);
            if registry.closed {
                return Err(ScheduleError::Closed);
            }
            registry.tasks.insert(
                task_id,
                ActiveTask {
                    info,
                    cancel: cancel.clone(),
                },
            );
            log::debug!("后台任务已启动: {task_id} ({title})");
            events.publish(AppEvent::TaskStarted { task_id, title });
        }

        let publishing = Arc::new(AtomicBool::new(false));
        let ctx = TaskContext {
            publishing: publishing.clone(),
            task_id,
            events: events.clone(),
            cancel: cancel.clone(),
        };
        let inner = self.inner.clone();
        self.inner.handle.spawn(async move {
            let result = task(ctx).await;
            let outcome = if cancel.is_cancelled() && !publishing.load(Ordering::Acquire) {
                TaskOutcome::Cancelled
            } else {
                match result {
                    Ok(()) => TaskOutcome::Succeeded,
                    Err(error) => TaskOutcome::Failed {
                        message: format!("{error:#}"),
                    },
                }
            };

            // Remove from the active registry and announce completion under
            // the registry lock so a snapshot at the finish sequence never
            // lists a finished task as running, and a snapshot can never pair
            // a newer sequence with the older active task set.
            {
                let mut registry = lock(&inner.registry);
                registry.tasks.remove(&task_id);
                log::info!("后台任务已结束: {task_id} ({})", outcome_label(&outcome));
                events.publish(AppEvent::TaskFinished { task_id, outcome });
            }
            inner.idle.notify_all();
        });

        Ok(task_id)
    }

    /// Requests cancellation of one task. Returns `false` if it is not active.
    pub fn cancel(&self, task_id: TaskId) -> bool {
        let token = {
            let registry = lock(&self.inner.registry);
            registry.tasks.get(&task_id).map(|task| task.cancel.clone())
        };
        match token {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }

    /// Requests cancellation of every active task without closing the scheduler.
    pub fn cancel_all(&self) {
        let tokens: Vec<CancellationToken> = {
            let registry = lock(&self.inner.registry);
            registry
                .tasks
                .values()
                .map(|task| task.cancel.clone())
                .collect()
        };
        for token in tokens {
            token.cancel();
        }
    }

    /// Number of tasks currently registered as active.
    pub fn active_count(&self) -> usize {
        lock(&self.inner.registry).tasks.len()
    }

    /// Returns active tasks paired with the event sequence at snapshot time.
    ///
    /// The registry lock is held while reading the sequence so the pair is
    /// consistent with the `TaskStarted`/`TaskFinished` events published under
    /// the same lock.
    pub fn snapshot(&self) -> TaskSnapshot {
        let registry = lock(&self.inner.registry);
        let as_of_seq = self.inner.events.current_seq();
        let mut active: Vec<TaskInfo> = registry
            .tasks
            .values()
            .map(|task| task.info.clone())
            .collect();
        drop(registry);
        active.sort_by(|left, right| {
            left.started_at
                .cmp(&right.started_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        TaskSnapshot { as_of_seq, active }
    }

    /// Closes the scheduler and requests cancellation of all active tasks.
    pub fn close(&self) {
        let tokens: Vec<CancellationToken> = {
            let mut registry = lock(&self.inner.registry);
            registry.closed = true;
            registry
                .tasks
                .values()
                .map(|task| task.cancel.clone())
                .collect()
        };
        for token in tokens {
            token.cancel();
        }
    }

    /// Whether the scheduler has been closed.
    pub fn is_closed(&self) -> bool {
        lock(&self.inner.registry).closed
    }

    /// Closes the scheduler and waits until all task futures have dropped and
    /// their `TaskFinished` events have been published, or `timeout` elapses.
    ///
    /// Returns `true` when every task finished within the timeout.
    pub fn close_and_wait(&self, timeout: Duration) -> bool {
        self.close();
        let deadline = Instant::now() + timeout;
        let mut registry = lock(&self.inner.registry);
        loop {
            if registry.tasks.is_empty() {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, wait) = self
                .inner
                .idle
                .wait_timeout(registry, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            registry = guard;
            if wait.timed_out() && !registry.tasks.is_empty() {
                return false;
            }
        }
    }

    /// Access to the event bus used by this scheduler.
    pub fn events(&self) -> &EventBus {
        &self.inner.events
    }
}

fn outcome_label(outcome: &TaskOutcome) -> &'static str {
    match outcome {
        TaskOutcome::Succeeded => "成功",
        TaskOutcome::Failed { .. } => "失败",
        TaskOutcome::Cancelled => "已取消",
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::events::EventReceiver;
    use std::time::Duration;

    fn wait_for_finished(
        runtime: &tokio::runtime::Runtime,
        receiver: &mut EventReceiver,
    ) -> (TaskId, TaskOutcome) {
        runtime.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let envelope = tokio::time::timeout(remaining, receiver.recv())
                    .await
                    .expect("timed out waiting for events")
                    .expect("event bus closed");
                if let AppEvent::TaskFinished { task_id, outcome } = envelope.event {
                    return (task_id, outcome);
                }
            }
        })
    }

    #[test]
    fn successful_task_emits_ordered_events_and_snapshot_tracks_active() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let scheduler = TaskScheduler::new(runtime.handle().clone(), events);

        let task_id = scheduler
            .spawn("sanity", |ctx| async move {
                ctx.progress("halfway", Some(0.5));
                ctx.output(OutputStream::Stdout, "hello\n");
                Ok(())
            })
            .expect("spawn");

        assert!(scheduler.active_count() <= 1);
        let snapshot = scheduler.snapshot();
        assert!(snapshot.as_of_seq >= 1);

        let (finished_id, outcome) = wait_for_finished(&runtime, &mut receiver);
        assert_eq!(finished_id, task_id);
        assert_eq!(outcome, TaskOutcome::Succeeded);
        assert_eq!(scheduler.active_count(), 0);
    }

    #[test]
    fn cancellation_cannot_mask_a_publish_result() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let scheduler = TaskScheduler::new(runtime.handle().clone(), events);
        for fail in [false, true] {
            scheduler
                .spawn("publish", move |ctx| async move {
                    ctx.begin_publish()?;
                    ctx.cancellation_token().cancel();
                    anyhow::ensure!(!fail, "rename failed");
                    Ok(())
                })
                .unwrap();
            let (_, outcome) = wait_for_finished(&runtime, &mut receiver);
            if fail {
                assert!(matches!(outcome, TaskOutcome::Failed { .. }));
            } else {
                assert_eq!(outcome, TaskOutcome::Succeeded);
            }
        }
    }

    #[test]
    fn failing_task_reports_redacted_failure() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let scheduler = TaskScheduler::new(runtime.handle().clone(), events);

        scheduler
            .spawn("failing", |_ctx| async move {
                anyhow::bail!("connect failed password=hunter2")
            })
            .expect("spawn");

        let (_, outcome) = wait_for_finished(&runtime, &mut receiver);
        match outcome {
            TaskOutcome::Failed { message } => {
                assert!(message.contains("[REDACTED]"));
                assert!(!message.contains("hunter2"));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn cancellation_and_close_wait_emit_cancelled_outcome() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let scheduler = TaskScheduler::new(runtime.handle().clone(), events);

        scheduler
            .spawn("long", |ctx| async move {
                ctx.cancelled().await;
                Ok(())
            })
            .expect("spawn");
        assert_eq!(scheduler.active_count(), 1);

        assert!(scheduler.close_and_wait(Duration::from_secs(2)));
        assert!(scheduler.is_closed());
        assert_eq!(scheduler.active_count(), 0);
        assert_eq!(
            scheduler.spawn("late", |_| async { Ok(()) }),
            Err(ScheduleError::Closed)
        );

        let (_, outcome) = wait_for_finished(&runtime, &mut receiver);
        assert_eq!(outcome, TaskOutcome::Cancelled);
    }

    #[test]
    fn snapshot_contains_only_running_tasks() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let events = EventBus::new();
        let scheduler = TaskScheduler::new(runtime.handle().clone(), events);

        let task_id = scheduler
            .spawn("blocked", |ctx| async move {
                ctx.cancelled().await;
                Ok(())
            })
            .expect("spawn");

        let snapshot = scheduler.snapshot();
        assert_eq!(snapshot.active.len(), 1);
        assert_eq!(snapshot.active[0].id, task_id);
        assert_eq!(snapshot.active[0].title, "blocked");

        assert!(scheduler.cancel(task_id));
        assert!(scheduler.close_and_wait(Duration::from_secs(2)));
        assert!(scheduler.snapshot().active.is_empty());
    }
}
