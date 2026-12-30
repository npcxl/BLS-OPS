//! Only a durably recorded request may unlock the scheduled agent. Until then,
//! keep ownership of the exact composer state, including local-only materials.
use super::*;
use crate::gpui_chat::pending::{Pending, Scope};
use rust_ops_common::ids::MessageId;
use rust_ops_storage::{workspaces::Preview, ChatMessageRecord};

pub(super) struct Recovery {
    pub scope: Scope,
    pub draft: rust_ops_ui::text_area::Draft,
    pub files: Option<crate::attachments::Files>,
}

pub(super) struct Request {
    pub user: ChatMessageRecord,
    pub reply: MessageId,
    pub access: Option<rust_ops_agent::PermissionMode>,
    pub previews: Vec<Preview>,
    pub saved: tokio::sync::oneshot::Sender<bool>,
    pub restore: Option<Recovery>,
}

impl DesktopApp {
    pub(super) fn persist_request(&mut self, request: Request, cx: &mut Context<Self>) {
        let Request {
            user,
            reply,
            access,
            previews,
            saved,
            restore,
        } = request;
        let session = user.session_id;
        let id = user.id;
        let workspace = self.chat.workspace_id;
        let store = self.store.clone();
        run_background(
            cx,
            async move {
                if store
                    .append_request(id, session, &user.content, access.map(|a| a.as_wire()))
                    .is_err()
                {
                    // Retain the gate until the optimistic row has been rolled back.
                    return Err(saved);
                }
                let _ = saved.send(true);
                if !previews.is_empty() && store.save_previews(id, &previews).is_err() {
                    log::warn!("无法保存已发送附件的缩略图");
                }
                // Neither thumbnail nor sidebar refresh failures justify replaying the request.
                Ok(workspace.map(|w| store.list_sessions(w)))
            },
            move |app, result, _| match result {
                Ok(Some(Ok(sessions))) if app.chat.workspace_id == workspace => {
                    app.chat.apply_sessions(sessions);
                }
                Ok(Some(Err(_))) => log::warn!("无法刷新会话列表"),
                Ok(_) => {}
                Err(gate) => {
                    if app.chat.workspace_id == workspace
                        && (app.chat.current_session == Some(session)
                            || app.chat.sessions.iter().any(|s| s.id == session))
                    {
                        app.rollback_request(session, id, reply, restore);
                    }
                    let _ = gate.send(false);
                }
            },
        );
    }

    fn rollback_request(
        &mut self,
        session: SessionId,
        user: MessageId,
        reply: MessageId,
        restore: Option<Recovery>,
    ) {
        self.workspace.native.approvals.finish(reply);
        self.workspace.interruptions.targets.remove(&reply);
        self.release_queue(
            session,
            reply,
            Some(&rust_ops_common::events::ChatOutcome::Failed {
                message: "Request not saved".into(),
            }),
        );
        self.chat.discard_reply(session, reply);
        self.chat.discard_reply(session, user);
        if let Some(Recovery {
            scope,
            draft,
            files,
        }) = restore
        {
            self.workspace
                .pending
                .entry(session)
                .or_default()
                .push_front(Pending::unsaved(reply, scope, draft, files));
        } else {
            self.notify_error(self.lang().pick(
                "消息未保存，未发出请求。请重试。",
                "Message not saved. Nothing was sent. Try again.",
            ));
        }
        if self.chat.current_session == Some(session) {
            // Dropping the optimistic tail should not rebuild the whole session
            // or take the reader back to the bottom.
            let n = self.chat.messages.len();
            let can_truncate = {
                let rows = self.render_messages.borrow();
                self.snapshot_session == Some(session)
                    && rows.len() == n + 2
                    && rows[n].id == user
                    && rows[n + 1].id == reply
            };
            if can_truncate {
                self.truncate_chat_snapshot(n);
            } else {
                self.sync_chat_after_completion();
            }
        }
    }
}

#[cfg(test)]
impl DesktopApp {
    /// A synthetic session absent from the isolated SQLite store will fail
    /// the foreign-key check. No task or provider is launched by this fixture.
    pub(crate) fn exercise_failed_write(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> tokio::sync::oneshot::Receiver<bool> {
        let session = SessionId::new();
        self.chat.begin_select_session(session);
        self.chat.apply_loaded_messages(session, Ok(vec![]));
        self.reset_chat_snapshot();
        let user = self.chat.stage_user_message("first draft").unwrap();
        let (reply, _) = self.chat.begin_assistant_message("local".into()).unwrap();
        self.chat
            .register_reply(rust_ops_common::ids::TaskId::new(), session, reply);
        self.sync_chat_appended();
        let (saved, wait) = tokio::sync::oneshot::channel();
        let restore = Some(Recovery {
            scope: self.send_scope(),
            draft: "first draft".to_owned().into(),
            files: Some(Default::default()),
        });
        self.persist_request(
            Request {
                user,
                reply,
                access: None,
                previews: vec![],
                saved,
                restore,
            },
            cx,
        );
        self.composer.update(cx, |input, cx| {
            input.set_text("next draft".to_owned(), w, cx)
        });
        wait
    }
}
