//! Startup environment self-check task.
//!
//! This is a real background job (not a fake progress demo): it verifies that
//! the application data/log directories are writable and reports the resolved
//! platform and font fallback. It runs on the Tokio worker pool so the UI stays
//! interactive while it executes.

use anyhow::Context;
use rust_ops_common::events::{NoticeLevel, OutputStream};
use rust_ops_common::ids::TaskId;
use rust_ops_common::paths::AppPaths;

use crate::platform;
use crate::scheduler::{ScheduleError, TaskContext, TaskScheduler};

/// Title shown in the task list for the startup check.
pub const TASK_TITLE: &str = "环境自检";

/// Spawns the environment self-check on the scheduler.
pub fn spawn_environment_check(
    scheduler: &TaskScheduler,
    paths: AppPaths,
    font_description: Option<String>,
) -> Result<TaskId, ScheduleError> {
    scheduler.spawn(TASK_TITLE, move |ctx| async move {
        run_environment_check(ctx, paths, font_description).await
    })
}

/// Performs the directory write probe and reports diagnostics.
pub async fn run_environment_check(
    ctx: TaskContext,
    paths: AppPaths,
    font_description: Option<String>,
) -> anyhow::Result<()> {
    ctx.progress("检查应用数据目录", Some(0.0));
    tokio::fs::create_dir_all(paths.data_dir())
        .await
        .with_context(|| format!("无法创建数据目录 {}", paths.data_dir().display()))?;

    let probe_path = paths
        .data_dir()
        .join(format!(".rust-ops-probe-{}", ctx.task_id()));
    tokio::fs::write(&probe_path, b"ok")
        .await
        .with_context(|| format!("数据目录不可写: {}", paths.data_dir().display()))?;
    let probe_content = tokio::fs::read(&probe_path)
        .await
        .with_context(|| format!("数据目录读取校验失败: {}", probe_path.display()))?;
    let _ = tokio::fs::remove_file(&probe_path).await;
    if probe_content != b"ok" {
        anyhow::bail!("数据目录写入校验失败：内容不一致");
    }

    ctx.progress("检查日志目录", Some(0.35));
    tokio::fs::create_dir_all(paths.log_dir())
        .await
        .with_context(|| format!("无法创建日志目录 {}", paths.log_dir().display()))?;

    ctx.progress("收集平台与字体信息", Some(0.7));
    ctx.output(
        OutputStream::System,
        format!("平台: {}\n", platform::platform_summary()),
    );
    ctx.output(
        OutputStream::System,
        format!("数据目录: {}\n", paths.data_dir().display()),
    );
    ctx.output(
        OutputStream::System,
        format!("日志目录: {}\n", paths.log_dir().display()),
    );
    match font_description {
        Some(description) => ctx.output(OutputStream::System, format!("中文字体: {description}\n")),
        None => ctx.output(
            OutputStream::System,
            "中文字体: 未找到系统 CJK 字体，使用默认字体\n".to_owned(),
        ),
    }

    ctx.progress("环境自检完成", Some(1.0));
    ctx.notice(
        NoticeLevel::Success,
        "环境自检通过：后台运行时与本地数据目录可用",
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::AppRuntime;
    use rust_ops_common::events::{AppEvent, EventBus, EventReceiver, TaskOutcome};
    use std::time::Duration;

    fn wait_for_finish(
        handle: &tokio::runtime::Handle,
        receiver: &mut EventReceiver,
    ) -> Vec<AppEvent> {
        handle.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            let mut events = Vec::new();
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                let envelope = tokio::time::timeout(remaining, receiver.recv())
                    .await
                    .expect("timed out waiting for events")
                    .expect("event bus closed");
                let is_finish = matches!(envelope.event, AppEvent::TaskFinished { .. });
                events.push(envelope.event);
                if is_finish {
                    return events;
                }
            }
        })
    }

    #[test]
    fn environment_check_creates_directories_and_reports_success() {
        let dir = tempfile::tempdir().expect("temp dir");
        let paths = AppPaths::with_data_dir(dir.path().join("data"));
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let runtime = AppRuntime::new(events).expect("runtime");
        let handle = runtime.handle().expect("handle");

        spawn_environment_check(
            runtime.scheduler(),
            paths.clone(),
            Some("Test Font".to_owned()),
        )
        .expect("spawn check");
        let events = wait_for_finish(&handle, &mut receiver);

        assert!(paths.data_dir().is_dir());
        assert!(paths.log_dir().is_dir());
        let leftover_probe = std::fs::read_dir(paths.data_dir())
            .expect("read dir")
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".rust-ops-probe-")
            });
        assert!(!leftover_probe, "probe file must be removed");

        let finished_ok = events.iter().any(|event| {
            matches!(
                event,
                AppEvent::TaskFinished {
                    outcome: TaskOutcome::Succeeded,
                    ..
                }
            )
        });
        assert!(finished_ok, "self-check should succeed");

        let has_success_notice = events.iter().any(|event| {
            matches!(
                event,
                AppEvent::Notice {
                    level: NoticeLevel::Success,
                    ..
                }
            )
        });
        assert!(has_success_notice);
    }
}
