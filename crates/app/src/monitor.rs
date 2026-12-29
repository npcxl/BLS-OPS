//! Windows Work monitor. Share the pure Linux parsers with the original Work
//! client, but never create a second SSH session or a background polling loop.
use crate::gpui_app::{AuxTab, DesktopApp};
use chrono::{DateTime, Local};
use gpui::Context;
use rust_ops_common::{events::ServerConnectionState, ids::ServerId};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use uuid::Uuid;

// Neither module depends on Tauri. Only a subset of the command table and
// IPC types is needed by the native panel.
#[rustfmt::skip]
#[allow(dead_code)]
#[path = "../../../src-tauri/src/monitor/model.rs"]
mod model;
#[rustfmt::skip]
#[allow(dead_code)]
#[path = "../../../src-tauri/src/monitor/parse.rs"]
mod parse;

mod charts;
mod details;
mod panel;
mod readout;
#[cfg(test)]
mod tests;

use readout::{Error, Reading};

const HISTORY: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Detail {
    #[default]
    Disk,
    Network,
    Processes,
}

#[derive(Clone)]
struct Point {
    at: DateTime<Local>,
    cpu: Option<f64>,
    memory: Option<f64>,
    traffic: Option<(f64, f64)>,
}

pub(crate) struct Monitor {
    interval: u64,
    paused: bool,
    pending: Option<Uuid>,
    last_attempt: Option<Instant>,
    error: Option<Error>,
    failures: u8,
    latest: Option<Reading>,
    history: VecDeque<Point>,
    traffic: bool,
    detail: Detail,
    more: bool,
    by_memory: bool,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            interval: 5,
            paused: false,
            pending: None,
            last_attempt: None,
            error: None,
            failures: 0,
            latest: None,
            history: VecDeque::new(),
            traffic: false,
            detail: Detail::Disk,
            more: false,
            by_memory: false,
        }
    }
}

impl Monitor {
    fn due(&self, force: bool) -> bool {
        self.pending.is_none()
            && (force
                || (!self.paused
                    && !matches!(self.error, Some(Error::Unsupported(_)))
                    && self.last_attempt.is_none_or(|t| {
                        t.elapsed()
                            >= Duration::from_secs(
                                (self.interval * (1 << self.failures.min(4))).min(60),
                            )
                    })))
    }

    fn reset_baseline(&self) -> bool {
        self.error.is_some()
            || self
                .last_attempt
                .is_none_or(|t| t.elapsed().as_secs() > 2 * self.interval + 5)
    }

    fn finish(&mut self, request: Uuid, result: Result<Reading, Error>, fresh: bool) {
        if self.pending != Some(request) {
            return;
        }
        self.pending = None;
        self.last_attempt = Some(Instant::now());
        match result {
            Ok(reading) => {
                self.failures = 0;
                // A fresh SSH baseline, gap or reboot must not be drawn as a
                // continuation of the old curve.
                if fresh
                    || self
                        .latest
                        .as_ref()
                        .is_some_and(|r| reading.counters.uptime < r.counters.uptime)
                {
                    self.history.clear();
                }
                self.error = None;
                let at = Local::now();
                // Fast manual refreshes share a second on the time axis.
                if self
                    .history
                    .back()
                    .is_some_and(|last| last.at.timestamp() == at.timestamp())
                {
                    self.history.pop_back();
                }
                if self.history.len() == HISTORY {
                    self.history.pop_front();
                }
                self.history.push_back(Point {
                    at,
                    cpu: reading.cpu,
                    memory: reading.memory.as_ref().map(|m| m.usage_percent),
                    traffic: reading.throughput(),
                });
                self.latest = Some(reading);
            }
            Err(e) => {
                self.failures = self.failures.saturating_add(1);
                self.error = Some(e)
            }
        }
    }
}

impl DesktopApp {
    fn monitor_target(&self) -> Option<ServerId> {
        self.panel_server()
            .filter(|id| !self.panel_identity_changed(*id))
            .filter(|id| {
                matches!(
                    self.server_states.get(id),
                    Some(ServerConnectionState::Connected { .. })
                )
            })
    }

    pub(crate) fn poll_monitor(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.aux_tab != AuxTab::Monitor || !self.config.ui.right_panel_visible {
            return;
        }
        let Some(id) = self.monitor_target() else {
            return;
        };
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let m = self.workspace.native.data.monitors.entry(id).or_default();
        if !m.due(force) {
            return;
        }
        let request = Uuid::new_v4();
        let fresh = m.reset_baseline();
        let baseline = m
            .latest
            .as_ref()
            .filter(|_| !fresh)
            .map(|s| s.counters.clone());
        m.pending = Some(request);
        let service = self.server_service.clone();
        let job = rt.spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(20),
                readout::collect(service, id, baseline),
            )
            .await
            .unwrap_or_else(|_| Err(Error::Ssh("SSH 采集超时".into())))
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await.unwrap_or(Err(Error::Invalid));
            let _ = weak.update(cx, |a, cx| {
                if let Some(m) = a.workspace.native.data.monitors.get_mut(&id) {
                    m.finish(request, result, fresh);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn set_monitor_interval(
        &mut self,
        id: ServerId,
        seconds: u64,
        cx: &mut Context<Self>,
    ) {
        if self.monitor_target() != Some(id) {
            return;
        }
        self.workspace
            .native
            .data
            .monitors
            .entry(id)
            .or_default()
            .interval = seconds;
        self.poll_monitor(false, cx);
        cx.notify()
    }
}
