//! The native counterpart of log-buffer.ts and the Extreme log IPC consumer.
//! Raw chunks never enter the UI, SQLite, or the application event bus.
use rust_ops_common::redact::redact_str;
use rust_ops_ssh::{
    ExecOutput, LogConnection, LogFrame, LogInventory, LogSource, Utf8StreamDecoder,
};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

const MAX_LINES: usize = 5000;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINE: usize = 32 * 1024;

#[derive(Default)]
pub(crate) struct Inventory {
    pub sources: Vec<LogSource>,
    pub warnings: Vec<String>,
}

impl Inventory {
    pub fn parse(raw: LogInventory) -> Self {
        let mut items = Self::default();
        // The two fixed queries use the same columns as systemd::parse_list_units
        // and docker::parse_ps. Never convert diagnostic output to a target.
        for (kind, result) in [("systemd", raw.units), ("Docker", raw.containers)] {
            let output = match result {
                Ok(output) => output,
                Err(error) => {
                    items
                        .warnings
                        .push(format!("{kind} · {}", redact_str(&error.to_string())));
                    continue;
                }
            };
            if output.exit_code != Some(0) || output.truncated || !output.stderr.trim().is_empty() {
                items.warnings.push(diagnostic(kind, &output));
            }
            if output.exit_code != Some(0) || output.truncated {
                continue;
            }
            let mut invalid = 0;
            for line in output.stdout.lines().filter(|s| !s.trim().is_empty()) {
                if kind == "systemd" {
                    let mut fields = line.split_whitespace();
                    let (Some(unit), Some(_load), Some(active), Some(_sub)) =
                        (fields.next(), fields.next(), fields.next(), fields.next())
                    else {
                        invalid += 1;
                        continue;
                    };
                    if !unit.ends_with(".service") || unit.starts_with('-') {
                        invalid += 1;
                        continue;
                    }
                    if matches!(active, "active" | "failed") {
                        items.sources.push(LogSource::Journal {
                            unit: unit.into(),
                            label: format!("{unit} · {active}"),
                        });
                    }
                } else {
                    let parts: Vec<_> = line.split('|').collect();
                    if parts.len() != 7
                        || parts[0].len() != 64
                        || !parts[0].bytes().all(|b| b.is_ascii_hexdigit())
                        || parts[1].is_empty()
                    {
                        invalid += 1;
                        continue;
                    }
                    items.sources.push(LogSource::Docker {
                        container: parts[0].into(),
                        label: format!("{} · {}", parts[1], parts[4]),
                    });
                }
            }
            if invalid > 0 {
                items
                    .warnings
                    .push(format!("{kind} · {invalid} unrecognized rows"));
            }
        }
        items
    }
}

fn diagnostic(kind: &str, out: &ExecOutput) -> String {
    let code = out
        .exit_code
        .map(|v| v.to_string())
        .unwrap_or_else(|| "?".into());
    let reason = if out.truncated {
        "truncated".into()
    } else {
        redact_str(out.stderr.trim())
            .chars()
            .take(320)
            .collect::<String>()
    };
    format!("{kind} · exit {code} {reason}")
}

pub(crate) fn source_label(source: &LogSource) -> &str {
    match source {
        LogSource::Journal { label, .. }
        | LogSource::Docker { label, .. }
        | LogSource::File { label, .. }
        | LogSource::K8s { label, .. } => label,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) enum Status {
    #[default]
    Connecting,
    Following,
    Stopped,
    Interrupted(String),
}

#[derive(Default, Clone)]
pub(crate) struct Snapshot {
    pub status: Status,
    pub lines: VecDeque<Arc<str>>,
    pub total: usize,
}

impl Snapshot {
    pub fn filter(&self, query: &str) -> Vec<Arc<str>> {
        let term = query.trim().to_lowercase();
        self.lines
            .iter()
            .filter(|s| term.is_empty() || s.to_lowercase().contains(&term))
            .cloned()
            .collect()
    }
}

#[derive(Default)]
struct Buffer {
    snapshot: Snapshot,
    bytes: usize,
    decoder: Utf8StreamDecoder,
    partial: String,
    oversized: bool,
    in_key: bool,
}

impl Buffer {
    fn push(&mut self, data: &[u8]) {
        let text = self.decoder.feed(data);
        for piece in text.split_inclusive('\n') {
            let chunk = piece.trim_end_matches('\n');
            if !self.oversized {
                if self.partial.len() + chunk.len() > MAX_LINE {
                    self.oversized = true;
                } else {
                    self.partial.push_str(chunk);
                }
            }
            if piece.ends_with('\n') {
                self.emit();
            }
        }
    }
    fn finish(&mut self) {
        self.partial.push_str(&self.decoder.flush());
        if !self.partial.is_empty() || self.oversized {
            self.emit();
        }
    }
    fn emit(&mut self) {
        let raw = self.partial.trim_end_matches('\r');
        let begins = raw.contains("-----BEGIN ") && raw.contains("PRIVATE KEY-----");
        let ends = raw.contains("-----END ") && raw.contains("PRIVATE KEY-----");
        let line: Arc<str> = if begins || ends || self.in_key {
            self.in_key = !ends;
            "[REDACTED PRIVATE KEY]".into()
        } else if self.oversized {
            "[oversized line omitted]".into()
        } else {
            redact_str(raw).into()
        };
        self.partial.clear();
        self.oversized = false;
        self.bytes += line.len();
        self.snapshot.lines.push_back(line);
        self.snapshot.total += 1;
        while self.snapshot.lines.len() > MAX_LINES || self.bytes > MAX_BYTES {
            let Some(front) = self.snapshot.lines.pop_front() else {
                break;
            };
            self.bytes -= front.len();
        }
    }
}

/// The worker only publishes complete, sanitized snapshots. A busy GPU can
/// skip intermediate frames without losing text or the final error state.
pub(crate) async fn follow(
    connection: LogConnection,
    source: LogSource,
    cancel: CancellationToken,
    updates: watch::Sender<Arc<Snapshot>>,
) {
    let (tx, rx) = mpsc::channel(16);
    let reader = tokio::spawn(async move { connection.follow(source, tx).await });
    collect(rx, reader, cancel, updates).await;
}

async fn collect(
    mut rx: mpsc::Receiver<LogFrame>,
    reader: tokio::task::JoinHandle<anyhow::Result<()>>,
    cancel: CancellationToken,
    updates: watch::Sender<Arc<Snapshot>>,
) {
    let mut buffer = Buffer::default();
    let mut binary = false;
    let mut dirty = false;
    let mut interval = tokio::time::interval(Duration::from_millis(100));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            _ = updates.closed() => break,
            _ = interval.tick(), if dirty => {
                updates.send_replace(Arc::new(buffer.snapshot.clone()));
                dirty = false;
            }
            frame = rx.recv() => match frame {
                None => break,
                Some(LogFrame::Started) => {
                    buffer.snapshot.status = Status::Following;
                    dirty = true;
                }
                Some(LogFrame::Data(bytes)) => {
                    if bytes.contains(&0) {
                        binary = true;
                        buffer.partial.clear();
                        break;
                    }
                    let old = buffer.snapshot.total;
                    buffer.push(&bytes);
                    dirty |= old != buffer.snapshot.total;
                }
            }
        }
    }
    drop(rx);
    let result = reader.await;
    buffer.finish();
    buffer.snapshot.status = if cancel.is_cancelled() {
        Status::Stopped
    } else if binary {
        Status::Interrupted("检测到二进制数据，已停止读取 / Binary data detected".into())
    } else {
        let reason = match result {
            Ok(Err(e)) => e.to_string(),
            Err(e) => e.to_string(),
            Ok(Ok(())) => "SSH channel closed".into(),
        };
        Status::Interrupted(redact_str(&reason))
    };
    updates.send_replace(Arc::new(buffer.snapshot));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf8_and_secrets_are_assembled_before_display() {
        let data="你好\r\npassword=testvalue\n-----BEGIN OPENSSH PRIVATE KEY-----\nprivatecontent\n-----END OPENSSH PRIVATE KEY-----\nTail";
        for i in 0..data.len() {
            let mut b = Buffer::default();
            b.push(&data.as_bytes()[..i]);
            b.push(&data.as_bytes()[i..]);
            assert_eq!(b.snapshot.total, 5);
            b.finish();
            assert_eq!(&*b.snapshot.lines[0], "你好");
            assert_eq!(&*b.snapshot.lines[1], "password=[REDACTED]");
            assert!(b.snapshot.filter("privatecontent").is_empty());
            assert_eq!(&*b.snapshot.filter("taiL")[0], "Tail");
        }
    }
    #[test]
    fn paused_snapshot_stays_stable_while_ring_evicts_old_data() {
        let mut b = Buffer::default();
        b.push(b"first\n");
        let frozen = b.snapshot.clone();
        b.push("more\n".repeat(MAX_LINES).as_bytes());
        assert_eq!(b.snapshot.lines.len(), MAX_LINES);
        assert_eq!(b.snapshot.total - frozen.total, MAX_LINES);
        assert_eq!(&*frozen.lines[0], "first");
        b.push(&vec![b'x'; MAX_LINE + 1]);
        b.push(b"\nok\n");
        assert_eq!(
            &*b.snapshot.lines[MAX_LINES - 2],
            "[oversized line omitted]"
        );
        assert_eq!(&*b.snapshot.lines[MAX_LINES - 1], "ok");
    }
    #[tokio::test]
    async fn stopping_one_stream_does_not_stop_another() {
        let (ui, mut updates) = watch::channel(Arc::default());
        let (tx, rx) = mpsc::channel(2);
        let cancel = CancellationToken::new();
        let reader = tokio::spawn(async move {
            tx.send(LogFrame::Started).await?;
            tx.send(LogFrame::Data(b"first\n".to_vec())).await?;
            tx.closed().await;
            Ok(())
        });
        let worker = tokio::spawn(collect(rx, reader, cancel.clone(), ui));
        tokio::time::timeout(Duration::from_secs(3), async {
            updates
                .wait_for(|s| s.total == 1 && s.status == Status::Following)
                .await
                .unwrap();
            let (other, mut second) = watch::channel(Arc::default());
            let (tx, rx) = mpsc::channel(2);
            let reader = tokio::spawn(async move {
                tx.send(LogFrame::Data(b"second\npassword=val".to_vec()))
                    .await?;
                anyhow::bail!("exit 7 token=example")
            });
            cancel.cancel();
            collect(rx, reader, CancellationToken::new(), other).await;
            worker.await.unwrap();
            assert_eq!(updates.borrow().status, Status::Stopped);
            assert!(updates.borrow().filter("second").is_empty());
            let snapshot = second.borrow_and_update();
            assert_eq!(
                snapshot.status,
                Status::Interrupted("exit 7 token=[REDACTED]".into())
            );
            assert_eq!(&*snapshot.lines[1], "password=[REDACTED]");
            assert!(snapshot.filter("first").is_empty());
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn closing_the_view_or_opening_binary_data_unblocks_reader() {
        for closed in [true, false] {
            let (ui, updates) = watch::channel(Arc::default());
            let (tx, rx) = mpsc::channel(1);
            let reader = tokio::spawn(async move {
                let _ = tx.send(LogFrame::Data(b"binary\0file".to_vec())).await;
                tx.closed().await;
                Ok(())
            });
            let updates = (!closed).then_some(updates);
            tokio::time::timeout(
                Duration::from_secs(3),
                collect(rx, reader, CancellationToken::new(), ui),
            )
            .await
            .unwrap();
            if let Some(updates) = updates {
                assert!(matches!(updates.borrow().status, Status::Interrupted(_)));
                assert!(updates.borrow().lines.is_empty());
            }
        }
    }

    fn output(text: &str, code: u32) -> ExecOutput {
        ExecOutput {
            stdout: text.into(),
            stderr: String::new(),
            exit_code: Some(code),
            truncated: false,
        }
    }
    #[test]
    fn inventory_rejects_failed_and_malformed_sources_independently() {
        let row = "unfamiliar-worker.service loaded active running Custom worker";
        let container = format!("{}|example|image|Up|running||2026", "a".repeat(64));
        let got = Inventory::parse(LogInventory {
            units: Ok(output(row, 0)),
            containers: Ok(output(&container, 1)),
        });
        assert!(
            matches!(&got.sources[..],[LogSource::Journal{unit,..}] if unit=="unfamiliar-worker.service")
        );
        assert_eq!(got.warnings.len(), 1);
        let got = Inventory::parse(LogInventory {
            units: Ok(output("bad output", 0)),
            containers: Ok(output(&container, 0)),
        });
        assert!(
            matches!(&got.sources[..],[LogSource::Docker{container,..}] if container.len()==64)
        );
        assert_eq!(got.warnings.len(), 1);
    }
}
