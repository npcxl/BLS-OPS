//! Snapshot lifecycle, incremental streaming sync, and disclosure remeasurement
//! for the virtualized chat row index.

use super::*;

impl DesktopApp {
    pub(crate) fn remeasure_message(&self, msg_ix: usize) {
        if let Some(range) = self.chat_rows.borrow().message_range(msg_ix) {
            self.chat_list.remeasure_items(range);
        }
    }

    pub(crate) fn sync_approval_rows(
        &mut self,
        session: rust_ops_common::ids::SessionId,
        run: MessageId,
    ) {
        if self.chat.current_session != Some(session) || self.snapshot_session != Some(session) {
            return;
        }
        let Some(index) = self.chat.messages.iter().rposition(|m| m.id == run) else {
            return;
        };
        let message = {
            let guard = self.render_messages.borrow();
            guard.get(index).cloned()
        };
        let Some(message) = message else {
            return;
        };
        let sync = self
            .chat_rows
            .borrow_mut()
            .replace_message(index, &message, false, &|s| self.approval_for(s.step_id));
        self.apply_row_sync(sync);
    }

    fn apply_row_sync(&self, sync: virtual_rows::RowSync) {
        match sync {
            virtual_rows::RowSync::Splice {
                old_range,
                new_count,
            } => {
                self.chat_list.splice(old_range, new_count);
                if self.chat_list.is_following_tail() {
                    self.chat_list.scroll_to_end();
                }
            }
            virtual_rows::RowSync::Remeasure(range) => {
                self.chat_list.remeasure_items(range);
            }
        }
    }

    // A disclosure can grow by several screens. Preserve the reader's top
    // anchor so the newly revealed rows appear directly below the click.
    pub(super) fn resize_disclosure(
        &mut self,
        i: usize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.pause_following_tail();
        self.remeasure_message(i);
        self.settle_disclosure_follow(window, cx);
    }

    pub(super) fn resize_disclosure_step(
        &mut self,
        i: usize,
        step_id: rust_ops_common::ids::ToolCallId,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.pause_following_tail();
        let row = {
            let messages = self.render_messages.borrow();
            messages.get(i).and_then(|m| {
                self.chat_rows
                    .borrow()
                    .activity_row_for_step(i, &m.steps, step_id)
            })
        };
        if let Some(row_ix) = row {
            self.chat_list.remeasure_items(row_ix..row_ix + 1);
        } else {
            self.remeasure_message(i);
        }
        self.settle_disclosure_follow(window, cx);
    }

    fn settle_disclosure_follow(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |app, window, cx| {
            // The first layout after remeasurement can still have unknown row
            // heights. Re-read the final scroll range once, even without a wheel event.
            cx.on_next_frame(window, |a, _, cx| {
                a.following = a.chat_list.is_following_tail();
                cx.notify();
            });
            // Short disclosures and collapsing back to the end can re-engage
            // tail mode during layout without generating a wheel event.
            app.following = app.chat_list.is_following_tail();
            cx.notify();
        });
    }

    /// Fully rebuilds the render snapshot after switching sessions or deleting.
    pub(crate) fn reset_chat_snapshot(&mut self) {
        self.install_chat_snapshot(Vec::new());
    }

    /// History is parsed on the worker. A draft, interruption or completion may
    /// have arrived during the read, so reconcile each entry before presenting it.
    pub(crate) fn install_chat_snapshot(&mut self, prepared: Vec<RenderMessage>) {
        self.snapshot_session = self.chat.current_session;
        let mut prepared = prepared
            .into_iter()
            .map(|m| (m.id, m))
            .collect::<std::collections::HashMap<_, _>>();
        let messages = self
            .chat
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let prev = prev_user_request(&self.chat.messages, i);
                prepared
                    .remove(&m.id)
                    .filter(|r| !differs(r, m, prev))
                    .unwrap_or_else(|| build_render_message_with_request(m, prev))
            })
            .collect::<Vec<_>>();
        self.chat_rows
            .borrow_mut()
            .rebuild(&messages, &|s| self.approval_for(s.step_id));
        let row_count = self.chat_rows.borrow().len();
        self.render_messages.replace(messages);
        self.chat_list.reset(row_count);
        self.chat_list.set_follow_mode(gpui::FollowMode::Tail);
        self.following = true;
    }

    /// Truncates the optimistic trailing messages without rebuilding earlier rows.
    pub(crate) fn truncate_chat_snapshot(&mut self, keep_messages: usize) {
        {
            let mut guard = self.render_messages.borrow_mut();
            guard.truncate(keep_messages);
        }
        let cut = self.chat_rows.borrow_mut().truncate_messages(keep_messages);
        if let Some(range) = cut {
            self.chat_list.splice(range, 0);
        }
        if keep_messages > 0 {
            self.remeasure_message(keep_messages - 1);
        }
    }

    /// Reconciles the snapshot after a completed/failed reply without yanking
    /// the viewport when the user intentionally scrolled up.
    pub(crate) fn sync_chat_after_completion(&mut self) {
        if self.snapshot_session != self.chat.current_session {
            self.reset_chat_snapshot();
            return;
        }
        let message_count = self.chat.messages.len();
        let snapshot_count = self.render_messages.borrow().len();
        if message_count != snapshot_count {
            self.reset_chat_snapshot();
            return;
        }
        let mut updated = Vec::new();
        {
            let mut guard = self.render_messages.borrow_mut();
            for (index, message) in self.chat.messages.iter().enumerate() {
                let prev = prev_user_request(&self.chat.messages, index);
                if differs(&guard[index], message, prev) {
                    let built = build_render_message_with_request(message, prev);
                    guard[index] = built.clone();
                    updated.push((index, built));
                }
            }
        }
        for (index, built) in updated {
            let sync = self
                .chat_rows
                .borrow_mut()
                .replace_message(index, &built, false, &|s| self.approval_for(s.step_id));
            self.apply_row_sync(sync);
        }
    }

    /// Updates one streaming message entry in place.
    pub(crate) fn sync_message_snapshot(&mut self, message_id: MessageId, text_only: bool) {
        if self.snapshot_session != self.chat.current_session {
            self.reset_chat_snapshot();
            return;
        }
        let Some(index) = self
            .chat
            .messages
            .iter()
            .rposition(|message| message.id == message_id)
        else {
            return;
        };
        let prev = prev_user_request(&self.chat.messages, index);
        let updated = {
            let mut guard = self.render_messages.borrow_mut();
            if index >= guard.len() {
                drop(guard);
                self.sync_chat_after_completion();
                return;
            }
            let message = &self.chat.messages[index];
            let incremental = text_only && guard[index].append_delta(message);
            if !incremental {
                if !differs(&guard[index], message, prev) {
                    return;
                }
                guard[index] = build_render_message_with_request(message, prev);
            }
            (guard[index].clone(), incremental)
        };
        let sync =
            self.chat_rows
                .borrow_mut()
                .replace_message(index, &updated.0, updated.1, &|s| {
                    self.approval_for(s.step_id)
                });
        self.apply_row_sync(sync);
    }

    /// Appends newly created messages (user turn + assistant placeholder).
    pub(crate) fn sync_chat_appended(&mut self) {
        if self.snapshot_session != self.chat.current_session {
            self.reset_chat_snapshot();
            return;
        }
        let old_len = self.render_messages.borrow().len();
        let new_len = self.chat.messages.len();
        if new_len < old_len {
            self.reset_chat_snapshot();
            return;
        }
        if new_len == old_len {
            self.sync_chat_after_completion();
            return;
        }
        let old_row_len = self.chat_rows.borrow().len();
        let mut added_msgs = Vec::with_capacity(new_len - old_len);
        for index in old_len..new_len {
            let prev = prev_user_request(&self.chat.messages, index);
            added_msgs.push(build_render_message_with_request(
                &self.chat.messages[index],
                prev,
            ));
        }
        let added_rows = self
            .chat_rows
            .borrow_mut()
            .append(old_len, &added_msgs, &|s| self.approval_for(s.step_id));
        {
            let mut guard = self.render_messages.borrow_mut();
            guard.extend(added_msgs);
        }
        self.chat_list.splice(old_row_len..old_row_len, added_rows);
        if old_len > 0 {
            self.remeasure_message(old_len - 1);
        }
        if self.chat_list.is_following_tail() {
            self.chat_list.scroll_to_end();
        }
    }
}
