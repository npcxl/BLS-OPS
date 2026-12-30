//! Typed application events and the ordered, multi-subscriber event bus.
//!
//! Sequence numbers are assigned and broadcast under the same lock, so every
//! subscriber observes envelopes in strictly increasing `seq` order. The UI
//! should subscribe before starting tasks and must ignore duplicate or older
//! sequence numbers, which also protects it from stale state snapshots.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::ids::{MessageId, ServerId, SessionId, TaskId, ToolCallId};
use crate::redact::redact_str;

/// Stream a task output chunk belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
    /// Application/task lifecycle messages.
    System,
}

/// Severity of a user-facing notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel {
    /// Neutral information.
    Info,
    /// Successful completion worth surfacing.
    Success,
    /// Non-fatal warning.
    Warning,
    /// Error tip requiring user attention.
    Error,
}

/// Final outcome of a background task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TaskOutcome {
    /// Task completed successfully.
    Succeeded,
    /// Task failed with a redaction-safe message.
    Failed {
        /// Human-readable failure summary.
        message: String,
    },
    /// Task was cancelled before completing.
    Cancelled,
}

/// Terminal outcome of a streamed AI chat reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ChatOutcome {
    /// Reply finished successfully.
    Completed {
        /// Full final assistant content (also persisted by the task).
        content: String,
        /// Model that produced the reply.
        model: String,
        /// True only after both message and tool receipts were durably saved.
        /// Older event streams keep the in-memory fallback.
        #[serde(default)]
        persisted: bool,
    },
    /// Reply failed before completion.
    Failed {
        /// Redaction-safe failure summary.
        message: String,
    },
    /// Reply was cancelled by the user; may contain partial text.
    Cancelled {
        /// Text accumulated before cancellation.
        partial: String,
    },
}

/// Execution state of one agent tool step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentToolStatus {
    /// Tool is executing.
    Running,
    /// Tool returned a result.
    Succeeded,
    /// Invocation failed or could not be parsed.
    Failed,
    /// Permission policy denied this invocation before dispatch.
    Blocked,
    /// Approval was declined, cancelled or expired before dispatch.
    Unapproved,
}

/// Model-selected purpose of a deployment command. Display only. The executor
/// reports its outcome separately and never grants privileges from this label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentStage {
    /// Build or prepare the candidate.
    Build,
    /// Publish the candidate.
    Publish,
    /// Check the published target.
    Verify,
    /// Restore the previous target.
    Rollback,
}

/// Execution context recorded at the start of a call, absent in older histories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepContext {
    /// Display boundary from the original policy classification, never an authorization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    /// Built-in playbook or reviewed MCP route selected for this call. Display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    /// Missing from old history and unrelated operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deployment: Option<DeploymentStage>,
    /// Bound host, never derived from the text of a command.
    pub server: ServerId,
    /// Model request that initiated this batch.
    pub batch: usize,
    /// Display objective from an explicit step link or a single active reviewed phase. Never approval evidence.
    pub phase: Option<(usize, String)>,
}

/// One visible tool execution step inside an assistant reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentToolStep {
    /// Optional for callers and older history without an explicit task plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<StepContext>,
    /// UTF-8 boundary in the public reply at which execution began.
    #[serde(default)]
    pub content_offset: usize,
    /// Wall time of this observed invocation including any approval wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    /// Stable identifier used to update the step in place.
    pub step_id: ToolCallId,
    /// Tool name (for example `run_command`).
    pub tool: String,
    /// Short human-readable target/command summary.
    pub summary: String,
    /// Current execution status.
    pub status: AgentToolStatus,
    /// Real tool output or failure text (tail-limited by the producer).
    pub output: String,
}

/// Observed connection state of one saved server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServerConnectionState {
    /// Not connected.
    Disconnected,
    /// Handshake in progress.
    Connecting,
    /// Authenticated and alive.
    Connected {
        /// Trusted host key fingerprint.
        fingerprint: String,
        /// Host key algorithm.
        key_type: String,
    },
    /// Server presented an unknown host key; user must trust it explicitly.
    HostKeyUnknown {
        /// Observed fingerprint.
        fingerprint: String,
        /// Observed key algorithm.
        key_type: String,
        /// Endpoint that presented the key.
        challenge_host: String,
        /// Endpoint port.
        challenge_port: u16,
    },
    /// Server presented a different key than the trusted one.
    HostKeyChanged {
        /// Observed fingerprint.
        fingerprint: String,
        /// Observed key algorithm.
        key_type: String,
        /// Previously trusted fingerprint.
        known_fingerprint: String,
        /// Endpoint that presented the key.
        challenge_host: String,
        /// Endpoint port.
        challenge_port: u16,
    },
    /// Connection attempt failed.
    Failed {
        /// Redaction-safe failure message.
        message: String,
    },
}

/// Result of one explicit read-only server check command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCheckResult {
    /// Server the command was sent to.
    pub server_id: ServerId,
    /// Command that actually ran over SSH.
    pub command: String,
    /// Real standard output.
    pub stdout: String,
    /// Real standard error.
    pub stderr: String,
    /// Exit code when reported by the server.
    pub exit_code: Option<u32>,
    /// Whether the output was capped before completion.
    pub truncated: bool,
}

/// Events published by the runtime and background tasks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    /// A task was registered and is about to run.
    TaskStarted {
        /// Task identifier.
        task_id: TaskId,
        /// Short task title.
        title: String,
    },
    /// Task progress changed.
    TaskProgress {
        /// Task identifier.
        task_id: TaskId,
        /// Current step description.
        message: String,
        /// Optional completion fraction in `0.0..=1.0`.
        fraction: Option<f32>,
    },
    /// A task produced output; raw chunks are preserved verbatim.
    TaskOutput {
        /// Task identifier.
        task_id: TaskId,
        /// Output stream.
        stream: OutputStream,
        /// Output text chunk.
        chunk: String,
    },
    /// A task reached a terminal state.
    TaskFinished {
        /// Task identifier.
        task_id: TaskId,
        /// Final outcome.
        outcome: TaskOutcome,
    },
    /// A user-facing notice or error tip.
    Notice {
        /// Notice severity.
        level: NoticeLevel,
        /// Notice text.
        message: String,
    },
    /// Waiting to retry one model request, without replaying previous operations.
    ChatReconnecting {
        /// Owning conversation.
        session_id: SessionId,
        /// Current assistant turn.
        message_id: MessageId,
        /// Retry number, starting at one.
        attempt: usize,
        /// Retry budget for this inference.
        limit: usize,
    },
    /// Input estimate before the request or confirmed usage after the response.
    ChatContext {
        /// Session owning the request.
        session_id: SessionId,
        /// Assistant message about to stream.
        message_id: MessageId,
        /// Whether the model provider measured this request.
        measured: bool,
        /// Cache hits are included in tokens.
        cached: Option<u64>,
        /// Context plus tool schema tokens, excluding response allowance.
        tokens: usize,
        /// True only when history was reduced this round.
        compacted: bool,
    },
    /// Incremental content streamed from a model reply; kept verbatim.
    ChatDelta {
        /// Session owning the reply.
        session_id: SessionId,
        /// Assistant message being streamed.
        message_id: MessageId,
        /// Newly received text chunk.
        delta: String,
    },
    /// A streamed model reply reached a terminal state.
    ChatCompleted {
        /// Session owning the reply.
        session_id: SessionId,
        /// Assistant message that was streamed.
        message_id: MessageId,
        /// Final outcome.
        outcome: ChatOutcome,
    },
    /// A visible agent tool step started or updated.
    AgentStep {
        /// Session owning the reply.
        session_id: SessionId,
        /// Assistant message being generated.
        message_id: MessageId,
        /// Latest state of the step.
        step: AgentToolStep,
    },
    /// Observed connection state for one saved server.
    ServerState {
        /// Saved server identifier.
        server_id: ServerId,
        /// Latest state.
        state: ServerConnectionState,
    },
    /// Completed read-only server check result.
    ServerCheckResult {
        /// Real command outcome.
        result: ServerCheckResult,
    },
}

impl AppEvent {
    /// Redacts secrets from user-facing text and normalizes progress fractions.
    ///
    /// `TaskOutput` is deliberately left untouched: tool output must stay
    /// faithful to the real stdout/stderr observed on the server.
    pub fn sanitized(self) -> Self {
        match self {
            Self::TaskStarted { task_id, title } => Self::TaskStarted {
                task_id,
                title: redact_str(&title),
            },
            Self::TaskProgress {
                task_id,
                message,
                fraction,
            } => Self::TaskProgress {
                task_id,
                message: redact_str(&message),
                fraction: fraction
                    .filter(|value| value.is_finite())
                    .map(|value| value.clamp(0.0, 1.0)),
            },
            Self::TaskOutput {
                task_id,
                stream,
                chunk,
            } => Self::TaskOutput {
                task_id,
                stream,
                chunk,
            },
            Self::TaskFinished { task_id, outcome } => Self::TaskFinished {
                task_id,
                outcome: match outcome {
                    TaskOutcome::Failed { message } => TaskOutcome::Failed {
                        message: redact_str(&message),
                    },
                    other => other,
                },
            },
            Self::Notice { level, message } => Self::Notice {
                level,
                message: redact_str(&message),
            },
            Self::ChatReconnecting { .. } | Self::ChatContext { .. } => self,
            Self::ChatDelta {
                session_id,
                message_id,
                delta,
            } => Self::ChatDelta {
                session_id,
                message_id,
                delta,
            },
            Self::ChatCompleted {
                session_id,
                message_id,
                outcome,
            } => Self::ChatCompleted {
                session_id,
                message_id,
                outcome: match outcome {
                    ChatOutcome::Failed { message } => ChatOutcome::Failed {
                        message: redact_str(&message),
                    },
                    other => other,
                },
            },
            Self::AgentStep {
                session_id,
                message_id,
                step,
            } => Self::AgentStep {
                session_id,
                message_id,
                step: AgentToolStep {
                    context: step.context.map(|mut c| {
                        c.phase = c.phase.map(|(i, title)| (i, redact_str(&title)));
                        c
                    }),
                    summary: redact_str(&step.summary),
                    output: redact_str(&step.output),
                    ..step
                },
            },
            Self::ServerState { server_id, state } => Self::ServerState {
                server_id,
                state: match state {
                    ServerConnectionState::Failed { message } => ServerConnectionState::Failed {
                        message: redact_str(&message),
                    },
                    other => other,
                },
            },
            Self::ServerCheckResult { result } => Self::ServerCheckResult { result },
        }
    }
}

/// An event together with its global ordering metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    /// Monotonically increasing sequence number starting at 1.
    pub seq: u64,
    /// UTC timestamp assigned by the bus.
    pub timestamp: DateTime<Utc>,
    /// The sanitized event payload.
    pub event: AppEvent,
}

type Waker = Arc<dyn Fn() + Send + Sync + 'static>;

struct Inner {
    sender: broadcast::Sender<EventEnvelope>,
    publish_lock: Mutex<u64>,
    waker: Mutex<Option<Waker>>,
}

/// Clonable event bus with ordered sequence numbers and a UI wake callback.
#[derive(Clone)]
pub struct EventBus {
    inner: Arc<Inner>,
}

impl EventBus {
    /// Default broadcast capacity (number of buffered envelopes).
    pub const DEFAULT_CAPACITY: usize = 1024;

    /// Creates a bus with the default capacity.
    pub fn new() -> Self {
        Self::with_capacity(Self::DEFAULT_CAPACITY)
    }

    /// Creates a bus with an explicit broadcast capacity (minimum 1).
    pub fn with_capacity(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity.max(1));
        Self {
            inner: Arc::new(Inner {
                sender,
                publish_lock: Mutex::new(0),
                waker: Mutex::new(None),
            }),
        }
    }

    /// Creates a new subscriber. Subscribe before starting tasks so no event
    /// is missed.
    pub fn subscribe(&self) -> EventReceiver {
        EventReceiver {
            receiver: self.inner.sender.subscribe(),
        }
    }

    /// Last sequence number assigned, or `0` before the first event.
    pub fn current_seq(&self) -> u64 {
        *lock(&self.inner.publish_lock)
    }

    /// Registers a callback invoked after each published event (for example
    /// `egui::Context::request_repaint`).
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *lock(&self.inner.waker) = Some(Arc::new(waker));
    }

    /// Removes the wake callback, e.g. while shutting down.
    pub fn clear_waker(&self) {
        *lock(&self.inner.waker) = None;
    }

    /// Sanitizes, sequences, broadcasts and wakes for one event.
    ///
    /// The sequence number assignment and the broadcast happen under the same
    /// lock so concurrent publishers can never be observed out of order.
    pub fn publish(&self, event: AppEvent) -> EventEnvelope {
        let envelope = {
            let mut seq = lock(&self.inner.publish_lock);
            *seq = seq.saturating_add(1);
            let envelope = EventEnvelope {
                seq: *seq,
                timestamp: Utc::now(),
                event: event.sanitized(),
            };
            let _ = self.inner.sender.send(envelope.clone());
            envelope
        };

        let waker = lock(&self.inner.waker).clone();
        if let Some(waker) = waker {
            waker();
        }
        envelope
    }

    /// Publishes a user-facing notice.
    pub fn notify(&self, level: NoticeLevel, message: impl Into<String>) -> EventEnvelope {
        self.publish(AppEvent::Notice {
            level,
            message: message.into(),
        })
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Result of a non-blocking receive attempt.
#[derive(Debug, Clone, PartialEq)]
pub enum ReceiveOutcome {
    /// Next event in sequence order.
    Event(EventEnvelope),
    /// No event is currently buffered.
    Empty,
    /// The receiver fell behind and missed `skipped` envelopes; a fresh
    /// snapshot is required before continuing.
    Lagged {
        /// Number of skipped envelopes.
        skipped: u64,
    },
    /// The event bus has been dropped.
    Closed,
}

/// Subscriber handle returned by [`EventBus::subscribe`].
pub struct EventReceiver {
    receiver: broadcast::Receiver<EventEnvelope>,
}

impl EventReceiver {
    /// Non-blocking receive.
    pub fn try_recv(&mut self) -> ReceiveOutcome {
        match self.receiver.try_recv() {
            Ok(envelope) => ReceiveOutcome::Event(envelope),
            Err(TryRecvError::Empty) => ReceiveOutcome::Empty,
            Err(TryRecvError::Lagged(skipped)) => ReceiveOutcome::Lagged { skipped },
            Err(TryRecvError::Closed) => ReceiveOutcome::Closed,
        }
    }

    /// Async receive, primarily useful for tests and headless backends.
    pub async fn recv(&mut self) -> Result<EventEnvelope, RecvError> {
        self.receiver.recv().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_ordered_and_sanitized() {
        let bus = EventBus::new();
        let mut receiver = bus.subscribe();
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake_counter = wakes.clone();
        bus.set_waker(move || {
            wake_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        let first = bus.notify(NoticeLevel::Error, "failed password=hunter2");
        let second = bus.publish(AppEvent::TaskProgress {
            task_id: TaskId::new(),
            message: "password=secret".to_owned(),
            fraction: Some(3.5),
        });

        assert_eq!(first.seq, 1);
        assert_eq!(second.seq, 2);
        assert_eq!(bus.current_seq(), 2);
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 2);

        let one = receiver.try_recv();
        let two = receiver.try_recv();
        assert_eq!(receiver.try_recv(), ReceiveOutcome::Empty);
        match (one, two) {
            (ReceiveOutcome::Event(one), ReceiveOutcome::Event(two)) => {
                assert_eq!(one.seq, 1);
                assert_eq!(two.seq, 2);
                assert_eq!(
                    one.event,
                    AppEvent::Notice {
                        level: NoticeLevel::Error,
                        message: "failed password=[REDACTED]".to_owned(),
                    }
                );
                match two.event {
                    AppEvent::TaskProgress {
                        message, fraction, ..
                    } => {
                        assert_eq!(message, "password=[REDACTED]");
                        assert_eq!(fraction, Some(1.0));
                    }
                    other => panic!("unexpected event: {other:?}"),
                }
            }
            other => panic!("unexpected receive outcomes: {other:?}"),
        }
    }

    #[test]
    fn task_output_is_preserved_verbatim() {
        let bus = EventBus::new();
        let envelope = bus.publish(AppEvent::TaskOutput {
            task_id: TaskId::new(),
            stream: OutputStream::Stdout,
            chunk: "password=real-output".to_owned(),
        });
        match envelope.event {
            AppEvent::TaskOutput { chunk, .. } => assert_eq!(chunk, "password=real-output"),
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn lagging_receiver_is_reported() {
        let bus = EventBus::with_capacity(2);
        let mut receiver = bus.subscribe();
        for index in 0..5 {
            bus.notify(NoticeLevel::Info, format!("notice {index}"));
        }
        let first = receiver.try_recv();
        assert!(matches!(first, ReceiveOutcome::Lagged { skipped: 3 }));
        assert!(matches!(receiver.try_recv(), ReceiveOutcome::Event(_)));
    }

    #[test]
    fn async_receiver_observes_events() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let bus = EventBus::new();
            let mut receiver = bus.subscribe();
            bus.notify(NoticeLevel::Success, "done");
            let envelope = tokio::time::timeout(std::time::Duration::from_secs(1), receiver.recv())
                .await
                .expect("timed out")
                .expect("receive");
            assert_eq!(envelope.seq, 1);
        });
    }

    #[test]
    fn concurrent_publishers_are_broadcast_in_strict_sequence_order() {
        let bus = EventBus::with_capacity(4096);
        let mut receiver = bus.subscribe();
        let threads = 8;
        let per_thread = 200;
        let mut handles = Vec::new();
        for worker in 0..threads {
            let bus = bus.clone();
            handles.push(std::thread::spawn(move || {
                for index in 0..per_thread {
                    bus.publish(AppEvent::Notice {
                        level: NoticeLevel::Info,
                        message: format!("{worker}-{index}"),
                    });
                }
            }));
        }
        for handle in handles {
            handle.join().expect("publisher thread");
        }
        let total = (threads * per_thread) as u64;
        assert_eq!(bus.current_seq(), total);
        let mut expected = 1;
        loop {
            match receiver.try_recv() {
                ReceiveOutcome::Event(envelope) => {
                    assert_eq!(envelope.seq, expected, "subscribers must see strict order");
                    expected += 1;
                }
                ReceiveOutcome::Empty => break,
                other => panic!("unexpected outcome: {other:?}"),
            }
        }
        assert_eq!(expected - 1, total);
    }
}
