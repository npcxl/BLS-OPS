//! Ownership of the Tokio runtime and graceful shutdown ordering.

use std::time::Duration;

use rust_ops_common::events::EventBus;

use crate::scheduler::TaskScheduler;

/// Time granted to tasks for cooperative shutdown before the runtime is shut
/// down forcibly.
pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Owns the background Tokio runtime and its task scheduler.
pub struct AppRuntime {
    runtime: Option<tokio::runtime::Runtime>,
    events: EventBus,
    scheduler: TaskScheduler,
    worker_threads: usize,
}

impl AppRuntime {
    /// Builds a multi-threaded Tokio runtime on a background-friendly worker
    /// pool. The UI thread never runs async tasks directly.
    pub fn new(events: EventBus) -> std::io::Result<Self> {
        let worker_threads = std::thread::available_parallelism()
            .map(|parallelism| parallelism.get())
            .unwrap_or(2)
            .clamp(2, 8);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(worker_threads)
            .thread_name("rust-ops-worker")
            .enable_all()
            .build()?;
        let scheduler = TaskScheduler::new(runtime.handle().clone(), events.clone());
        Ok(Self {
            runtime: Some(runtime),
            events,
            scheduler,
            worker_threads,
        })
    }

    /// Scheduler used to spawn, cancel and snapshot tasks.
    pub fn scheduler(&self) -> &TaskScheduler {
        &self.scheduler
    }

    /// Event bus shared with the UI and tasks.
    pub fn events(&self) -> &EventBus {
        &self.events
    }

    /// Number of Tokio worker threads.
    pub fn worker_threads(&self) -> usize {
        self.worker_threads
    }

    /// Handle to the runtime, if it has not been shut down yet.
    pub fn handle(&self) -> Option<tokio::runtime::Handle> {
        self.runtime
            .as_ref()
            .map(|runtime| runtime.handle().clone())
    }

    /// Whether shutdown has completed.
    pub fn is_shut_down(&self) -> bool {
        self.runtime.is_none()
    }

    /// Cancels active tasks, waits up to `timeout` for them to publish their
    /// terminal events, then shuts the Tokio runtime down.
    ///
    /// Must be called from a non-async thread (the UI thread on exit).
    pub fn shutdown(&mut self, timeout: Duration) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        log::info!(
            "正在停止后台运行时（活动任务 {} 个）",
            self.scheduler.active_count()
        );
        let graceful = self.scheduler.close_and_wait(timeout);
        if !graceful {
            log::warn!("部分后台任务未在 {:?} 内退出，将强制关闭运行时", timeout);
        }
        // Async tasks have already been dropped by close_and_wait (or timed
        // out); this bounds any remaining blocking work.
        runtime.shutdown_timeout(Duration::from_millis(250));
        log::info!("后台运行时已关闭");
    }
}

impl Drop for AppRuntime {
    fn drop(&mut self) {
        self.shutdown(Duration::from_millis(800));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::events::{
        AppEvent, EventReceiver, NoticeLevel, OutputStream, TaskOutcome,
    };
    use std::time::Instant;

    fn wait_for_finish(
        handle: &tokio::runtime::Handle,
        receiver: &mut EventReceiver,
    ) -> TaskOutcome {
        handle.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let envelope = tokio::time::timeout(remaining, receiver.recv())
                    .await
                    .expect("timed out waiting for events")
                    .expect("event bus closed");
                if let AppEvent::TaskFinished { outcome, .. } = envelope.event {
                    return outcome;
                }
            }
        })
    }

    #[test]
    fn runtime_runs_tasks_and_shuts_down_gracefully() {
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let mut runtime = AppRuntime::new(events.clone()).expect("runtime");
        assert!(runtime.worker_threads() >= 2);
        let handle = runtime.handle().expect("runtime handle");

        runtime
            .scheduler()
            .spawn("quick", |ctx| async move {
                ctx.progress("working", Some(0.25));
                ctx.output(OutputStream::Stdout, "done\n");
                ctx.notice(NoticeLevel::Success, "完成");
                Ok(())
            })
            .expect("spawn");

        assert_eq!(
            wait_for_finish(&handle, &mut receiver),
            TaskOutcome::Succeeded
        );

        let started = Instant::now();
        runtime.shutdown(DEFAULT_SHUTDOWN_TIMEOUT);
        assert!(runtime.is_shut_down());
        assert!(started.elapsed() < Duration::from_secs(2));

        // A second shutdown is a harmless no-op.
        runtime.shutdown(DEFAULT_SHUTDOWN_TIMEOUT);
    }

    #[test]
    fn repeated_cancellation_races_never_report_success() {
        for iteration in 0..200 {
            let events = EventBus::new();
            let mut receiver = events.subscribe();
            let mut runtime = AppRuntime::new(events).expect("runtime");
            let handle = runtime.handle().expect("handle");
            runtime
                .scheduler()
                .spawn("blocked", |ctx| async move {
                    ctx.cancelled().await;
                    Ok(())
                })
                .expect("spawn");
            runtime.shutdown(Duration::from_secs(2));
            let outcome = wait_for_finish(&handle, &mut receiver);
            assert_eq!(
                outcome,
                TaskOutcome::Cancelled,
                "iteration {iteration} produced unexpected outcome"
            );
        }
    }

    #[test]
    fn shutdown_cancels_running_tasks_and_reports_cancelled() {
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let mut runtime = AppRuntime::new(events).expect("runtime");
        let handle = runtime.handle().expect("runtime handle");

        runtime
            .scheduler()
            .spawn("blocked", |ctx| async move {
                ctx.cancelled().await;
                Ok(())
            })
            .expect("spawn");

        runtime.shutdown(Duration::from_secs(2));
        assert!(runtime.is_shut_down());
        assert_eq!(runtime.scheduler().active_count(), 0);
        assert_eq!(
            wait_for_finish(&handle, &mut receiver),
            TaskOutcome::Cancelled
        );
        assert_eq!(
            runtime.scheduler().spawn("late", |_| async { Ok(()) }),
            Err(crate::scheduler::ScheduleError::Closed)
        );
    }
}
