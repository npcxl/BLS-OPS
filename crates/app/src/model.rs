//! UI-facing application state derived from ordered events and snapshots.
//!
//! The model is pure and synchronous so it can be unit-tested without a
//! window. It enforces three invariants:
//! * envelopes with `seq <= last_seq` are ignored (duplicate protection);
//! * snapshots older than the last applied event are ignored;
//! * tasks that disappear during a resync are marked `Unknown` rather than
//!   fabricating a success or failure outcome.

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{DateTime, Utc};

use rust_ops_common::events::{
    AppEvent, EventEnvelope, EventReceiver, NoticeLevel, ReceiveOutcome, TaskOutcome,
};
use rust_ops_common::ids::TaskId;
use rust_ops_common::redact::redact_str;

use crate::scheduler::TaskSnapshot;

/// Maximum number of notices retained for display.
pub const MAX_NOTICES: usize = 16;
/// Maximum characters of task output retained per task (tail is kept).
pub const MAX_OUTPUT_CHARS_PER_TASK: usize = 16_000;
/// Maximum number of finished tasks retained in the model.
pub const MAX_FINISHED_TASKS: usize = 20;

/// Presentation status of a background task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskStatus {
    /// Task is currently running.
    Running,
    /// Task completed successfully.
    Succeeded,
    /// Task failed with a redaction-safe message.
    Failed {
        /// Failure summary shown to the user.
        message: String,
    },
    /// Task was cancelled.
    Cancelled,
    /// Task outcome could not be observed (for example after event loss).
    Unknown,
}

impl TaskStatus {
    /// Whether the task is still active.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// Whether no further state transition is expected.
    pub fn is_terminal(&self) -> bool {
        !self.is_running()
    }
}

/// View of one background task.
#[derive(Debug, Clone)]
pub struct TaskView {
    /// Task identifier.
    pub id: TaskId,
    /// Task title.
    pub title: String,
    /// Current status.
    pub status: TaskStatus,
    /// Latest progress message.
    pub progress_message: String,
    /// Latest progress fraction in `0.0..=1.0`.
    pub progress: Option<f32>,
    /// Captured output tail.
    pub output: String,
    /// Start timestamp.
    pub started_at: Option<DateTime<Utc>>,
    /// Finish timestamp when observed.
    pub finished_at: Option<DateTime<Utc>>,
}

impl TaskView {
    fn new(id: TaskId, title: String) -> Self {
        Self {
            id,
            title,
            status: TaskStatus::Running,
            progress_message: String::new(),
            progress: None,
            output: String::new(),
            started_at: None,
            finished_at: None,
        }
    }
}

/// One user-facing notice or error tip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeView {
    /// Severity level.
    pub level: NoticeLevel,
    /// Redacted message.
    pub message: String,
    /// Time the notice was observed by the UI.
    pub at: DateTime<Utc>,
}

/// Pure UI state model.
#[derive(Debug, Default)]
pub struct UiModel {
    tasks: HashMap<TaskId, TaskView>,
    active_order: Vec<TaskId>,
    finished_order: VecDeque<TaskId>,
    notices: VecDeque<NoticeView>,
    last_seq: u64,
    needs_resync: bool,
}

impl UiModel {
    /// Creates an empty model.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sequence number of the last applied event or snapshot.
    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// Whether a snapshot must be applied after event loss.
    pub fn needs_resync(&self) -> bool {
        self.needs_resync
    }

    /// Number of tasks currently running.
    pub fn active_count(&self) -> usize {
        self.tasks
            .values()
            .filter(|task| task.status.is_running())
            .count()
    }

    /// Applies one envelope, ignoring duplicates and out-of-order old events.
    pub fn apply_event(&mut self, envelope: EventEnvelope) -> bool {
        if envelope.seq <= self.last_seq {
            return false;
        }
        if self.last_seq != 0 && envelope.seq > self.last_seq.saturating_add(1) {
            log::warn!(
                "检测到事件序号缺口：期望 {}，收到 {}，将重新同步任务快照",
                self.last_seq + 1,
                envelope.seq
            );
            self.needs_resync = true;
        }
        self.last_seq = envelope.seq;
        let timestamp = envelope.timestamp;

        match envelope.event {
            AppEvent::TaskStarted { task_id, title } => {
                if let Some(existing) = self.tasks.get_mut(&task_id) {
                    if !existing.status.is_terminal() {
                        existing.title = title;
                        existing.status = TaskStatus::Running;
                        existing.started_at.get_or_insert(timestamp);
                    }
                } else {
                    let mut task = TaskView::new(task_id, title);
                    task.started_at = Some(timestamp);
                    self.tasks.insert(task_id, task);
                    self.active_order.push(task_id);
                }
            }
            AppEvent::TaskProgress {
                task_id,
                message,
                fraction,
            } => {
                if let Some(task) = self.tasks.get_mut(&task_id) {
                    if !task.status.is_terminal() {
                        task.progress_message = message;
                        if fraction.is_some() {
                            task.progress = fraction;
                        }
                    }
                }
            }
            AppEvent::TaskOutput { task_id, chunk, .. } => {
                if let Some(task) = self.tasks.get_mut(&task_id) {
                    append_capped(&mut task.output, &chunk, MAX_OUTPUT_CHARS_PER_TASK);
                }
            }
            AppEvent::TaskFinished { task_id, outcome } => {
                match &outcome {
                    TaskOutcome::Failed { message } => {
                        let title = self
                            .tasks
                            .get(&task_id)
                            .map(|task| task.title.clone())
                            .unwrap_or_else(|| "后台任务".to_owned());
                        self.push_notice(
                            NoticeLevel::Error,
                            format!("{title}失败：{message}"),
                            timestamp,
                        );
                    }
                    TaskOutcome::Cancelled => {
                        self.push_notice(NoticeLevel::Info, "后台任务已取消", timestamp);
                    }
                    TaskOutcome::Succeeded => {}
                }
                if let Some(task) = self.tasks.get_mut(&task_id) {
                    task.status = match outcome {
                        TaskOutcome::Succeeded => {
                            task.progress = Some(1.0);
                            TaskStatus::Succeeded
                        }
                        TaskOutcome::Failed { message } => {
                            task.progress_message = message.clone();
                            TaskStatus::Failed { message }
                        }
                        TaskOutcome::Cancelled => {
                            task.progress_message = "已取消".to_owned();
                            TaskStatus::Cancelled
                        }
                    };
                    task.finished_at = Some(timestamp);
                    self.finished_order.push_back(task_id);
                    self.active_order.retain(|id| *id != task_id);
                    self.prune_finished();
                }
            }
            AppEvent::Notice { level, message } => {
                self.push_notice(level, message, timestamp);
            }
            // Chat/agent/server events are applied by their owning state; the
            // task/notice model only advances its sequence guard.
            AppEvent::ChatReconnecting { .. }
            | AppEvent::ChatContext { .. }
            | AppEvent::ChatDelta { .. }
            | AppEvent::ChatCompleted { .. }
            | AppEvent::AgentStep { .. }
            | AppEvent::ServerState { .. }
            | AppEvent::ServerCheckResult { .. } => {}
        }
        true
    }

    /// Marks that an event was lost and a snapshot resync is needed.
    pub fn mark_resync(&mut self) {
        self.needs_resync = true;
    }

    /// Applies a scheduler snapshot if it is not older than already-applied
    /// events. Returns `false` when the snapshot was stale and ignored.
    pub fn apply_snapshot(&mut self, snapshot: TaskSnapshot) -> bool {
        if snapshot.as_of_seq < self.last_seq {
            return false;
        }

        let active_ids: HashSet<TaskId> = snapshot.active.iter().map(|info| info.id).collect();

        // Tasks that were running but are absent from the authoritative active
        // set either finished or were lost to event lag; their exact outcome is
        // unknown, so do not invent one.
        for task in self.tasks.values_mut() {
            if !task.status.is_terminal() && !active_ids.contains(&task.id) {
                task.status = TaskStatus::Unknown;
                task.progress_message = "状态未知：事件丢失后未在活动任务中找到".to_owned();
                self.active_order.retain(|id| *id != task.id);
            }
        }

        for info in snapshot.active {
            match self.tasks.get_mut(&info.id) {
                Some(existing) => {
                    // Never downgrade a task that already reached a terminal
                    // state at or before the snapshot sequence.
                    if !existing.status.is_terminal() {
                        existing.status = TaskStatus::Running;
                        existing.title = info.title;
                        existing.started_at = Some(info.started_at);
                    }
                }
                None => {
                    let mut task = TaskView::new(info.id, info.title);
                    task.started_at = Some(info.started_at);
                    self.tasks.insert(info.id, task);
                    self.active_order.push(info.id);
                }
            }
        }

        self.active_order.retain(|id| {
            self.tasks
                .get(id)
                .is_some_and(|task| task.status.is_running())
        });
        self.last_seq = self.last_seq.max(snapshot.as_of_seq);
        self.needs_resync = false;
        true
    }

    /// Drains all currently buffered events. Returns `true` if the receiver
    /// lagged and a resync snapshot is required.
    pub fn poll_events(&mut self, receiver: &mut EventReceiver) -> bool {
        let mut lagged = false;
        loop {
            match receiver.try_recv() {
                ReceiveOutcome::Event(envelope) => {
                    self.apply_event(envelope);
                }
                ReceiveOutcome::Empty | ReceiveOutcome::Closed => break,
                ReceiveOutcome::Lagged { skipped } => {
                    log::warn!("事件通道落后，跳过 {skipped} 条事件，将重新同步任务快照");
                    self.needs_resync = true;
                    lagged = true;
                    break;
                }
            }
        }
        lagged
    }

    pub(crate) fn task(&self, id: TaskId) -> Option<&TaskView> {
        self.tasks.get(&id)
    }

    /// Tasks ordered for display: running first (oldest first), then finished
    /// tasks newest first.
    pub fn ordered_tasks(&self) -> Vec<TaskView> {
        let mut tasks: Vec<TaskView> = self.tasks.values().cloned().collect();
        tasks.sort_by(
            |left, right| match (left.status.is_running(), right.status.is_running()) {
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                (true, true) => left
                    .started_at
                    .cmp(&right.started_at)
                    .then_with(|| left.id.cmp(&right.id)),
                (false, false) => right
                    .finished_at
                    .cmp(&left.finished_at)
                    .then_with(|| left.id.cmp(&right.id)),
            },
        );
        tasks
    }

    /// Notices newest first.
    pub fn notices(&self) -> impl Iterator<Item = &NoticeView> {
        self.notices.iter().rev()
    }

    fn push_notice(&mut self, level: NoticeLevel, message: impl AsRef<str>, at: DateTime<Utc>) {
        self.notices.push_back(NoticeView {
            level,
            message: redact_str(message.as_ref()),
            at,
        });
        while self.notices.len() > MAX_NOTICES {
            self.notices.pop_front();
        }
    }

    fn prune_finished(&mut self) {
        while self.finished_order.len() > MAX_FINISHED_TASKS {
            if let Some(oldest) = self.finished_order.pop_front() {
                if self
                    .tasks
                    .get(&oldest)
                    .is_some_and(|task| task.status.is_terminal())
                {
                    self.tasks.remove(&oldest);
                }
            }
        }
    }
}

fn append_capped(buffer: &mut String, chunk: &str, max_chars: usize) {
    if max_chars == 0 {
        buffer.clear();
        return;
    }
    if chunk.len() >= max_chars {
        if let Some((start, _)) = chunk.char_indices().rev().nth(max_chars - 1) {
            buffer.clear();
            buffer.push_str(&chunk[start..]);
            return;
        }
    }
    buffer.push_str(chunk);
    if buffer.len() > max_chars {
        let excess = buffer.chars().count().saturating_sub(max_chars);
        if excess > 0 {
            if let Some((cut, _)) = buffer.char_indices().nth(excess) {
                buffer.drain(..cut);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::TaskInfo;
    use rust_ops_common::events::OutputStream;

    fn envelope(seq: u64, event: AppEvent) -> EventEnvelope {
        EventEnvelope {
            seq,
            timestamp: Utc::now(),
            event: event.sanitized(),
        }
    }

    fn info(id: TaskId, title: &str) -> TaskInfo {
        TaskInfo {
            id,
            title: title.to_owned(),
            started_at: Utc::now(),
        }
    }

    #[test]
    fn task_lifecycle_updates_model_and_ignores_duplicates() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();

        assert!(model.apply_event(envelope(
            1,
            AppEvent::TaskStarted {
                task_id,
                title: "check".to_owned(),
            }
        )));
        assert_eq!(model.active_count(), 1);

        assert!(!model.apply_event(envelope(
            1,
            AppEvent::TaskStarted {
                task_id,
                title: "duplicate".to_owned(),
            }
        )));

        assert!(model.apply_event(envelope(
            2,
            AppEvent::TaskProgress {
                task_id,
                message: "step 1".to_owned(),
                fraction: Some(0.5),
            }
        )));
        assert!(model.apply_event(envelope(
            3,
            AppEvent::TaskOutput {
                task_id,
                stream: OutputStream::Stdout,
                chunk: "hello".to_owned(),
            }
        )));
        assert!(model.apply_event(envelope(
            4,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Succeeded,
            }
        )));

        assert_eq!(model.last_seq(), 4);
        assert_eq!(model.active_count(), 0);
        let tasks = model.ordered_tasks();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].status, TaskStatus::Succeeded);
        assert_eq!(tasks[0].progress, Some(1.0));
        assert_eq!(tasks[0].output, "hello");
    }

    #[test]
    fn stale_snapshot_never_overwrites_newer_events() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();

        model.apply_event(envelope(
            1,
            AppEvent::TaskStarted {
                task_id,
                title: "check".to_owned(),
            },
        ));
        model.apply_event(envelope(
            2,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Succeeded,
            },
        ));

        let stale = TaskSnapshot {
            as_of_seq: 1,
            active: vec![info(task_id, "check")],
        };
        assert!(!model.apply_snapshot(stale));

        let tasks = model.ordered_tasks();
        assert_eq!(tasks[0].status, TaskStatus::Succeeded);
        assert_eq!(model.last_seq(), 2);
    }

    #[test]
    fn snapshot_restores_running_tasks_and_resync_marks_missing_unknown() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();

        assert!(model.apply_snapshot(TaskSnapshot {
            as_of_seq: 0,
            active: vec![info(task_id, "resumed")],
        }));
        assert_eq!(model.active_count(), 1);

        // Events at or before the snapshot sequence are skipped.
        assert!(!model.apply_event(envelope(
            0,
            AppEvent::TaskStarted {
                task_id,
                title: "old".to_owned(),
            }
        )));

        model.needs_resync = true;
        assert!(model.apply_snapshot(TaskSnapshot {
            as_of_seq: 5,
            active: Vec::new(),
        }));
        assert!(!model.needs_resync());

        let tasks = model.ordered_tasks();
        assert_eq!(tasks[0].status, TaskStatus::Unknown);
        assert_eq!(model.last_seq(), 5);
        assert_eq!(model.active_count(), 0);

        // A newer finish event after the resync is still applied.
        assert!(model.apply_event(envelope(
            6,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Failed {
                    message: "boom".to_owned(),
                },
            }
        )));
        assert!(matches!(
            model.ordered_tasks()[0].status,
            TaskStatus::Failed { .. }
        ));
    }

    #[test]
    fn task_output_is_capped_keeping_tail() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();
        model.apply_event(envelope(
            1,
            AppEvent::TaskStarted {
                task_id,
                title: "chatty".to_owned(),
            },
        ));
        let chunk = "a".repeat(MAX_OUTPUT_CHARS_PER_TASK);
        model.apply_event(envelope(
            2,
            AppEvent::TaskOutput {
                task_id,
                stream: OutputStream::Stdout,
                chunk: format!("{chunk}TAIL"),
            },
        ));
        let output = &model.ordered_tasks()[0].output;
        assert_eq!(output.chars().count(), MAX_OUTPUT_CHARS_PER_TASK);
        assert!(output.ends_with("TAIL"));
    }

    #[test]
    fn failed_task_creates_redacted_error_notice() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();
        model.apply_event(envelope(
            1,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Failed {
                    message: "login password=hunter2".to_owned(),
                },
            },
        ));
        let notice = model.notices().next().expect("notice");
        assert_eq!(notice.level, NoticeLevel::Error);
        assert!(notice.message.contains("[REDACTED]"));
        assert!(!notice.message.contains("hunter2"));
    }

    #[test]
    fn sequence_gap_requests_resync_and_snapshot_never_overwrites_newer_finish() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();
        model.apply_event(envelope(
            1,
            AppEvent::TaskStarted {
                task_id,
                title: "check".to_owned(),
            },
        ));
        assert!(!model.needs_resync());
        model.apply_event(envelope(
            5,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Succeeded,
            },
        ));
        assert!(model.needs_resync());
        // A snapshot whose sequence is older than the applied finish event is
        // ignored even though it still lists the task as active.
        assert!(!model.apply_snapshot(TaskSnapshot {
            as_of_seq: 4,
            active: vec![info(task_id, "check")],
        }));
        assert_eq!(model.ordered_tasks()[0].status, TaskStatus::Succeeded);
        // A consistent newer snapshot clears the resync flag.
        assert!(model.apply_snapshot(TaskSnapshot {
            as_of_seq: 5,
            active: Vec::new(),
        }));
        assert!(!model.needs_resync());
    }

    #[test]
    fn duplicate_and_older_events_never_mutate_task_state() {
        let mut model = UiModel::new();
        let task_id = TaskId::new();
        model.apply_event(envelope(
            1,
            AppEvent::TaskStarted {
                task_id,
                title: "first".to_owned(),
            },
        ));
        model.apply_event(envelope(
            2,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Cancelled,
            },
        ));
        assert!(!model.apply_event(envelope(
            2,
            AppEvent::TaskFinished {
                task_id,
                outcome: TaskOutcome::Succeeded,
            },
        )));
        assert!(!model.apply_event(envelope(
            1,
            AppEvent::TaskProgress {
                task_id,
                message: "late duplicate".to_owned(),
                fraction: Some(0.5),
            },
        )));
        let task = &model.ordered_tasks()[0];
        assert_eq!(task.status, TaskStatus::Cancelled);
        assert_eq!(task.progress_message, "已取消");
    }
}
