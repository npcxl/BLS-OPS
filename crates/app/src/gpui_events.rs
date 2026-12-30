//! Batch background events before refreshing the visible GPUI workspace.
use crate::gpui_app::DesktopApp;
#[cfg(test)]
pub(crate) mod smoke;
use gpui::Context;
use rust_ops_common::{
    events::{AppEvent, EventReceiver, ReceiveOutcome, ServerConnectionState},
    ids::{MessageId, SessionId},
};

impl DesktopApp {
    pub(crate) fn start_event_loop(&mut self, cx: &mut Context<Self>, mut receiver: EventReceiver) {
        cx.spawn(async move |this, cx| loop {
            let mut batch = Vec::new();
            let mut lagged = false;
            let mut closed = false;
            match receiver.recv().await {
                Ok(first) => {
                    // Give input and painting a turn during a burst. Drain in order,
                    // then reparse Markdown only once for this frame.
                    if matches!(
                        &first.event,
                        AppEvent::ChatDelta { .. }
                            | AppEvent::TaskOutput { .. }
                            | AppEvent::TaskProgress { .. }
                    ) {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(12))
                            .await;
                    }
                    batch.push(first);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    log::warn!("事件通道落后，跳过 {skipped} 条事件，将重新同步快照");
                    lagged = true;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
            while batch.len() < 256 {
                match receiver.try_recv() {
                    ReceiveOutcome::Event(envelope) => batch.push(envelope),
                    ReceiveOutcome::Lagged { skipped } => {
                        log::warn!("事件通道落后，跳过 {skipped} 条事件，将重新同步快照");
                        lagged = true;
                    }
                    ReceiveOutcome::Empty => break,
                    ReceiveOutcome::Closed => {
                        closed = true;
                        break;
                    }
                }
            }
            let updated = this.update(cx, |app, cx| {
                if app.apply_event_batch(batch, lagged, cx) {
                    cx.notify();
                }
            });
            if updated.is_err() || closed {
                break;
            }
        })
        .detach();
    }

    fn apply_event_batch(
        &mut self,
        batch: Vec<rust_ops_common::events::EventEnvelope>,
        lagged: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // Background tokens update their own draft, but have no visible state
        // until that session is selected. Always repaint receipts and resyncs.
        let mut paint = lagged;
        let mut refresh_inspector = false;
        let mut refresh = ChatRefresh::default();
        for envelope in batch {
            // After reconciliation a late completion must not dismiss a newer
            // review, resume its queue or send a second desktop notification.
            if let AppEvent::ChatCompleted {
                session_id,
                message_id,
                ..
            } = &envelope.event
            {
                if self
                    .chat
                    .active_for(*session_id)
                    .is_none_or(|r| r.message_id != *message_id)
                {
                    self.model.apply_event(envelope);
                    continue;
                }
            }
            if envelope.seq > self.model.last_seq() {
                self.accept_notice(&envelope, cx);
            }
            paint |= !matches!(&envelope.event, AppEvent::ChatDelta { session_id, .. }
                if self.chat.current_session != Some(*session_id));
            match &envelope.event {
                AppEvent::ChatReconnecting {
                    session_id,
                    message_id,
                    attempt,
                    limit,
                } => {
                    if self
                        .chat
                        .active_for(*session_id)
                        .is_some_and(|r| r.message_id == *message_id)
                    {
                        self.workspace
                            .model_retry
                            .insert(*message_id, (*attempt, *limit));
                    }
                }
                AppEvent::ChatContext {
                    measured,
                    cached,
                    session_id,
                    message_id,
                    tokens,
                    compacted,
                } => {
                    if self
                        .chat
                        .active_for(*session_id)
                        .is_some_and(|m| m.message_id == *message_id)
                    {
                        self.workspace
                            .input_usage
                            .insert(*session_id, (*tokens, *measured, *cached));
                        // Only the request event starts a wait. A usage receipt or
                        // a gap between streamed tokens must never restart it.
                        if !*measured {
                            let id = *message_id;
                            let stamp = std::time::Instant::now();
                            self.workspace.model_wait.insert(id, stamp);
                            self.workspace.compacting.remove(&id);
                            if *compacted {
                                self.workspace.compacting.insert(id);
                            }
                            let delay = if *compacted {
                                std::time::Duration::from_millis(680)
                            } else {
                                MODEL_WAIT_DELAY
                            };
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(delay).await;
                                let _ = this.update(cx, |a, cx| {
                                    if a.workspace.model_wait.get(&id) == Some(&stamp) {
                                        a.workspace.compacting.remove(&id);
                                        if a.chat
                                            .current_active()
                                            .is_some_and(|r| r.message_id == id)
                                        {
                                            cx.notify()
                                        }
                                    }
                                });
                            })
                            .detach();
                        }
                    }
                }
                AppEvent::ChatDelta {
                    session_id,
                    message_id,
                    ..
                }
                | AppEvent::AgentStep {
                    session_id,
                    message_id,
                    ..
                }
                | AppEvent::ChatCompleted {
                    session_id,
                    message_id,
                    ..
                } => {
                    self.workspace.model_retry.remove(message_id);
                    self.workspace.model_wait.remove(message_id);
                    self.workspace.compacting.remove(message_id);
                    if let AppEvent::ChatCompleted { outcome, .. } = &envelope.event {
                        if matches!(
                            outcome,
                            rust_ops_common::events::ChatOutcome::Completed { .. }
                        ) {
                            self.workspace.work.interrupted.remove(session_id);
                        } else {
                            self.workspace.work.interrupted.insert(*session_id);
                        }
                        if self.chat.current_session == Some(*session_id) {
                            if let Some(active) = self
                                .chat
                                .active_for(*session_id)
                                .filter(|v| v.message_id == *message_id)
                            {
                                self.workspace.notices.current_chat.insert(active.task_id);
                            }
                        }
                        self.workspace.native.approvals.finish(*message_id);
                        use rust_ops_common::events::ChatOutcome;
                        if matches!(outcome, ChatOutcome::Cancelled { .. })
                            && self.workspace.stopping.contains(message_id)
                        {
                            self.workspace.interruptions.stopped.insert(*message_id);
                        }
                        if matches!(outcome, ChatOutcome::Completed { .. }) {
                            self.workspace.interruptions.targets.remove(message_id);
                        }
                        self.release_queue(*session_id, *message_id, Some(outcome));
                        if let Some(m) = self
                            .chat
                            .messages
                            .iter()
                            .rev()
                            .find(|m| m.id == *message_id && m.streaming)
                        {
                            let ms = envelope.timestamp.timestamp_millis() - m.created_at;
                            if ms >= 0 {
                                let durations = &mut self.workspace.reply_durations;
                                if durations.len() >= 512 {
                                    let recent = self
                                        .chat
                                        .messages
                                        .iter()
                                        .rev()
                                        .take(384)
                                        .map(|m| m.id)
                                        .collect::<std::collections::HashSet<_>>();
                                    durations.retain(|id, _| recent.contains(id));
                                }
                                durations.insert(*message_id, ms as u64 / 1000);
                            }
                        }
                    }
                    self.chat.apply_event(&envelope, &self.store);
                    refresh.record(
                        self.chat.current_session,
                        *session_id,
                        *message_id,
                        matches!(envelope.event, AppEvent::ChatDelta { .. }),
                    );
                }
                AppEvent::TaskFinished {
                    task_id,
                    outcome: rust_ops_common::events::TaskOutcome::Succeeded,
                } => {
                    self.refresh_after_upload(*task_id, cx);
                }
                AppEvent::ServerState { server_id, state } => {
                    if self.selected_server == Some(*server_id) {
                        if let Some(id) = self.chat.current_session {
                            self.cancel_send_intent(id)
                        }
                    }
                    self.workspace.native.health.transition(*server_id, state);
                    if self.selected_server == Some(*server_id)
                        && matches!(
                            state,
                            ServerConnectionState::HostKeyUnknown { .. }
                                | ServerConnectionState::HostKeyChanged { .. }
                        )
                    {
                        self.show_inspector(crate::gpui_app::AuxTab::Server, cx);
                    }
                    self.workspace.native.approvals.invalidate(*server_id);
                    self.workspace.native.data.invalidate_samples(*server_id);
                    self.workspace.native.terminals.close(*server_id);
                    self.workspace.logs.remove_server(*server_id);
                    if self.panel_server() == Some(*server_id) {
                        self.workspace.files.clear();
                        refresh_inspector =
                            matches!(state, ServerConnectionState::Connected { .. });
                    }
                    self.server_states.insert(*server_id, state.clone());
                    self.retire_stale_turns(cx);
                }
                AppEvent::ServerCheckResult { result } => {
                    self.server_checks.insert(result.server_id, result.clone());
                }
                _ => {}
            }
            let finished = matches!(envelope.event, AppEvent::TaskFinished { .. });
            self.model.apply_event(envelope);
            if finished && !self.workspace.attachments.is_empty() {
                self.settle_uploads();
            }
        }
        if refresh_inspector {
            self.refresh_inspector(cx);
        }
        if lagged || self.model.needs_resync() {
            paint = true;
            let snapshot = self.runtime.scheduler().snapshot();
            for reply in self.chat.missing_receipts(&snapshot) {
                let store = self.store.clone();
                crate::gpui_app::run_background(
                    cx,
                    async move {
                        let saved = crate::chat_state::load_receipt(&store, &reply);
                        (reply, saved)
                    },
                    |app, (reply, saved), _| {
                        let interrupted = saved
                            .as_ref()
                            .is_none_or(|m| m.error.is_some() || m.cancelled);
                        if !app.chat.reconcile_receipt(&reply, saved) {
                            return;
                        }
                        let id = reply.message_id;
                        if interrupted {
                            app.workspace.work.interrupted.insert(reply.session_id);
                        } else {
                            app.workspace.work.interrupted.remove(&reply.session_id);
                            app.workspace.interruptions.targets.remove(&id);
                        }
                        app.workspace.native.approvals.finish(id);
                        app.workspace.model_retry.remove(&id);
                        app.workspace.model_wait.remove(&id);
                        app.workspace.compacting.remove(&id);
                        app.release_queue(reply.session_id, id, None);
                        if app.chat.current_session == Some(reply.session_id) {
                            app.sync_message_snapshot(id, false);
                        }
                    },
                );
            }
            self.model.apply_snapshot(snapshot);
            self.settle_uploads();
        }
        match refresh {
            ChatRefresh::All => self.sync_chat_after_completion(),
            ChatRefresh::One(id, text_only) => self.sync_message_snapshot(id, text_only),
            ChatRefresh::None => {}
        }
        paint
    }
}

pub(crate) const MODEL_WAIT_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

/// Only visible changes should invalidate the virtual list. Background
/// sessions still receive every event via ChatState.
#[derive(Default, Debug, PartialEq, Eq)]
enum ChatRefresh {
    #[default]
    None,
    One(MessageId, bool),
    All,
}

impl ChatRefresh {
    fn record(
        &mut self,
        current: Option<SessionId>,
        session: SessionId,
        message: MessageId,
        text_only: bool,
    ) {
        if current != Some(session) {
            return;
        }
        *self = match *self {
            Self::None => Self::One(message, text_only),
            Self::One(id, previous) if id == message => Self::One(message, previous && text_only),
            _ => Self::All,
        };
    }
}

#[test]
fn background_events_do_not_overwrite_visible_chat_updates() {
    let current = SessionId::new();
    let other = SessionId::new();
    let visible = MessageId::new();
    let mut refresh = ChatRefresh::default();
    refresh.record(Some(current), current, visible, true);
    refresh.record(Some(current), other, MessageId::new(), false);
    refresh.record(Some(current), other, MessageId::new(), true);
    assert_eq!(refresh, ChatRefresh::One(visible, true));
    refresh.record(Some(current), current, visible, false);
    refresh.record(Some(current), current, visible, true);
    assert_eq!(refresh, ChatRefresh::One(visible, false));
    refresh.record(Some(current), current, MessageId::new(), false);
    assert_eq!(refresh, ChatRefresh::All);
    let mut completion = ChatRefresh::default();
    completion.record(Some(current), current, visible, false);
    assert_eq!(completion, ChatRefresh::One(visible, false));
}
