//! Watch transports opened by this process. Never connect on startup or repeat a command.
use crate::{attachments::DeferredDraft, gpui_app::DesktopApp};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, Window};
use rust_ops_common::{
    events::ServerConnectionState as State,
    ids::{ServerId, SessionId, TaskId},
};
use rust_ops_ui::widgets::{button, ButtonKind};
use std::{collections::HashMap, time::Duration};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct Health {
    versions: HashMap<ServerId, u64>,
    pending: HashMap<ServerId, CancellationToken>,
    probing: bool,
    focus: Option<ServerId>,
    cycles: u8,
    manual: HashMap<ServerId, TaskId>,
    send: Option<AfterConnect>,
}
struct AfterConnect {
    server: ServerId,
    session: SessionId,
    draft: DeferredDraft,
    scope: crate::gpui_chat::pending::Scope,
    files: Vec<uuid::Uuid>,
}
impl Health {
    pub fn manual(&mut self, id: ServerId, task: TaskId) {
        self.manual.insert(id, task);
    }
    pub(crate) fn has_pending_send(&self) -> bool {
        self.send.is_some()
    }
    pub fn cancel_send(&mut self) {
        self.send = None;
    }
    pub fn can_cancel(&self, id: ServerId) -> bool {
        self.manual.contains_key(&id) || self.is_reconnecting(id)
    }
    pub fn is_reconnecting(&self, id: ServerId) -> bool {
        self.pending.contains_key(&id)
    }

    pub fn stop(&mut self, id: ServerId) {
        *self.versions.entry(id).or_default() += 1;
        if let Some(token) = self.pending.remove(&id) {
            token.cancel()
        }
        if self.focus == Some(id) {
            self.focus = None
        }
    }
    pub fn transition(&mut self, id: ServerId, state: &State) {
        *self.versions.entry(id).or_default() += 1;
        if !matches!(state, State::Connecting) {
            self.pending.remove(&id);
            self.manual.remove(&id);
            if matches!(
                state,
                State::Failed { .. } | State::Disconnected | State::HostKeyChanged { .. }
            ) && self.send.as_ref().is_some_and(|s| s.server == id)
            {
                self.send = None;
            }
            if matches!(state, State::Connected { .. }) {
                self.focus = Some(id)
            } else if self.focus == Some(id) {
                self.focus = None
            }
        }
    }
    fn version(&self, id: ServerId) -> u64 {
        self.versions.get(&id).copied().unwrap_or(0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnectionSurface {
    Composer,
    Files,
    Services,
}

// Keep the controls in their current slot throughout a connection attempt.
// The draft action and host-key confirmation stay visible in chat.
fn connection_surface(
    state: Option<&State>,
    files: bool,
    services: bool,
    sending: bool,
) -> ConnectionSurface {
    if sending
        || matches!(
            state,
            Some(State::HostKeyUnknown { .. } | State::HostKeyChanged { .. })
        )
    {
        ConnectionSurface::Composer
    } else if files {
        ConnectionSurface::Files
    } else if services {
        ConnectionSurface::Services
    } else {
        ConnectionSurface::Composer
    }
}

impl DesktopApp {
    pub(crate) fn offline(&self) -> bool {
        self.selected_server
            .is_some_and(|id| !matches!(self.server_states.get(&id), Some(State::Connected { .. })))
    }
    pub(crate) fn connect_before_send(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(server), Some(session)) = (self.selected_server, self.chat.current_session)
        else {
            return false;
        };
        if !self.offline() {
            return false;
        }
        if matches!(
            self.server_states.get(&server),
            Some(State::HostKeyChanged { .. } | State::HostKeyUnknown { .. })
        ) {
            self.workspace.native.health.cancel_send();
            self.show_inspector(crate::gpui_app::AuxTab::Server, cx);
            return true;
        }
        let send = AfterConnect {
            server,
            session,
            draft: DeferredDraft::capture(self, cx),
            scope: self.send_scope(),
            files: self.draft_file_keys(session),
        };
        self.spawn_connect_server(server, cx);
        if self.connecting() {
            self.workspace.native.health.send = Some(send)
        }
        true
    }
    fn matches_connect_request(&self, s: &AfterConnect, cx: &Context<Self>) -> bool {
        self.chat.current_session == Some(s.session)
            && self.selected_server == Some(s.server)
            && self.send_scope() == s.scope
            && self.draft_file_keys(s.session) == s.files
            && s.draft.still_current(self, cx)
            && !self.chat.active_in_current()
            && !self.settings_open
            && !self.server_form_visible
            && self.workspace.native.page.is_none()
            && self.workspace.picker.is_none()
            && !self.palette_open
    }
    pub(crate) fn sync_connected_send(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(req) = self.workspace.native.health.send.as_ref() else {
            return;
        };
        if !self.matches_connect_request(req, cx) {
            self.workspace.native.health.cancel_send();
            return;
        }
        if self.offline() || self.file_dialog_open() || self.workspace.menu.is_some() {
            return;
        }
        if let Some(send) = self.workspace.native.health.send.take() {
            cx.defer_in(w, move |app, w, cx| {
                if app.matches_connect_request(&send, cx)
                    && !app.offline()
                    && !app.file_dialog_open()
                    && app.workspace.menu.is_none()
                {
                    app.send_message(w, cx)
                }
            });
        }
    }
    pub(crate) fn restore_chat_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.workspace.native.health.focus.take() else {
            return;
        };
        // A completed connection may arrive while the user is typing a URL.
        // Consume this focus request now rather than stealing focus later.
        if self.config.ui.right_panel_visible {
            let native = &self.workspace.native;
            let field = match self.aux_tab {
                crate::gpui_app::AuxTab::Browser => Some(&native.browser.address),
                crate::gpui_app::AuxTab::Launcher => Some(&native.launch_query),
                _ => None,
            };
            if field.is_some_and(|input| input.read(cx).focus_handle_clone().is_focused(w)) {
                return;
            }
        }
        if self.selected_server == Some(id)
            && !self.settings_open
            && !self.server_form_visible
            && !self.workspace.expanded
            && self.workspace.native.page.is_none()
            && !self.palette_open
            && self.workspace.picker.is_none()
            && !self.workspace.notices.hidden
            && self.workspace.menu.is_none()
            && !self.file_dialog_open()
            && w.is_window_active()
        {
            self.focus_composer(w, cx);
        }
    }
    pub(crate) fn watch_transports(&mut self, cx: &mut Context<Self>) {
        let h = &mut self.workspace.native.health;
        h.cycles = (h.cycles + 1) % 3;
        if h.cycles != 0 || h.probing {
            return;
        }
        let live = self
            .server_states
            .iter()
            .filter_map(|(&id, state)| {
                matches!(state, State::Connected { .. }).then_some((id, h.version(id)))
            })
            .collect::<Vec<_>>();
        if live.is_empty() {
            return;
        }
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let ssh = self.server_service.clone();
        h.probing = true;
        let task = rt.spawn(async move {
            let mut dead = vec![];
            for (id, v) in live {
                if !ssh.is_connected(id).await {
                    dead.push((id, v))
                }
            }
            dead
        });
        cx.spawn(async move |this, cx| {
            let dead = task.await.unwrap_or_default();
            let _ = this.update(cx, |a, cx| {
                a.workspace.native.health.probing = false;
                for (id, v) in dead {
                    if a.workspace.native.health.version(id) != v
                        || !matches!(a.server_states.get(&id), Some(State::Connected { .. }))
                    {
                        continue;
                    }
                    a.lost_transport(id, cx);
                }
            });
        })
        .detach()
    }
    fn lost_transport(&mut self, id: ServerId, cx: &mut Context<Self>) {
        self.workspace.native.health.stop(id);
        self.workspace.native.approvals.invalidate(id);
        self.workspace.native.data.invalidate_samples(id);
        self.workspace.native.terminals.close(id);
        self.workspace.logs.remove_server(id);
        if self.selected_server == Some(id) {
            self.workspace.files.clear();
        }
        self.server_states.insert(
            id,
            State::Failed {
                message: "SSH 连接已断开".into(),
            },
        );
        cx.notify();
        if self.config.ui.disable_reconnect {
            self.notify_error(self.lang().pick(
                "SSH 连接已断开，可在服务器面板重新连接",
                "SSH disconnected. Reconnect from the server panel.",
            ));
            return;
        }
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let token = CancellationToken::new();
        self.workspace
            .native
            .health
            .pending
            .insert(id, token.clone());
        let ssh = self.server_service.clone();
        let task = rt.spawn(async move {
            tokio::select! {
                biased;
                _=token.cancelled()=>{},
                _=async{
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    // A failed login or trust challenge must be resolved explicitly.
                    let _=ssh.connect(id).await;
                }=>{}
            }
        });
        cx.spawn(async move |this, cx| {
            if task.await.is_err() {
                let _ = this.update(cx, |a, cx| a.stop_reconnect(id, cx));
            }
        })
        .detach();
    }
    pub(crate) fn cancel_connection(&mut self, id: ServerId, cx: &mut Context<Self>) {
        self.workspace.native.health.cancel_send();
        if self.workspace.native.health.is_reconnecting(id) {
            self.stop_reconnect(id, cx);
        } else if let Some(task) = self.workspace.native.health.manual.remove(&id) {
            self.cancel_task(task, cx);
        }
    }
    pub(crate) fn stop_reconnect(&mut self, id: ServerId, cx: &mut Context<Self>) {
        if self.workspace.native.health.pending.contains_key(&id) {
            self.workspace.native.health.stop(id);
            self.spawn_disconnect_server(id, cx);
            self.server_states.insert(id, State::Disconnected);
            cx.notify();
        }
    }
    pub(crate) fn auto_connect_switch(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let p = self.palette();
        let l = self.lang();
        crate::gpui_management::switch(
            &p,
            "auto-connect",
            l.pick("自动重连", "Reconnect automatically"),
            l.pick(
                "仅对本次已连接的服务器尝试一次，失败后可编辑凭据。",
                "Retry an interrupted session once. Credentials can be edited after a failure.",
            ),
            !self.config.ui.disable_reconnect,
        )
        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
            a.config.ui.disable_reconnect = !a.config.ui.disable_reconnect;
            if a.config.ui.disable_reconnect {
                let ids = a
                    .workspace
                    .native
                    .health
                    .pending
                    .keys()
                    .copied()
                    .collect::<Vec<_>>();
                for id in ids {
                    a.stop_reconnect(id, cx);
                }
            }
            a.persist_config();
            cx.notify()
        }))
    }
    pub(crate) fn connecting(&self) -> bool {
        self.selected_server.is_some_and(|id| {
            self.workspace.native.health.pending.contains_key(&id)
                || matches!(self.server_states.get(&id), Some(State::Connecting))
        })
    }
    /// Only a live directory tab can carry the connection controls instead of chat.
    fn offline_files_visible(&self, id: ServerId) -> bool {
        self.config.ui.right_panel_visible
            && self.aux_tab == crate::gpui_app::AuxTab::Files
            && self.servers.iter().any(|s| s.id == id)
            && self
                .chat
                .current_session
                .is_some_and(|s| !self.workspace.editors.showing_editor((s, id)))
    }

    pub(crate) fn needs_ssh_setup(&self, id: ServerId) -> bool {
        self.servers.iter().find(|s| s.id == id).is_some_and(|s| {
            s.credential_type == "none"
                && s.credential_ref.as_deref() != Some(crate::legacy::IMPORTED)
        })
    }

    pub(crate) fn reconnect_controls(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.connection_strip(false, cx)
    }

    // Pin offline actions to the visible snapshot. Switching Files → Services
    // should not add another row above the composer or shift the transcript.
    pub(crate) fn connection_strip(&self, panel: bool, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.selected_server?;
        let health = &self.workspace.native.health;
        let sending = health.send.as_ref().is_some_and(|s| s.server == id);
        let services = self.config.ui.right_panel_visible
            && self.aux_tab == crate::gpui_app::AuxTab::Services
            && self.workspace.service_preview.is_some()
            && self.panel_server() == Some(id);
        let surface = connection_surface(
            self.server_states.get(&id),
            self.offline_files_visible(id) && self.panel_server() == Some(id),
            services,
            sending,
        );
        if surface == ConnectionSurface::Files || panel != (surface == ConnectionSurface::Services)
        {
            return None;
        }
        let p = self.palette();
        let l = self.lang();
        let row = div()
            .w_full()
            .min_w(px(0.))
            .mb(px(6.))
            .min_h(p.text(40.))
            .rounded(px(10.))
            .bg(p.surface2)
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .items_center()
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .py(px(5.))
            .px(px(11.));
        if self.workspace.native.health.pending.contains_key(&id) {
            return Some(
                row.child(l.pick("正在重连服务器…", "Reconnecting…"))
                    .child(div().flex_1())
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("cancel-retry")
                            .child(l.pick("取消重连", "Cancel"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.stop_reconnect(id, cx)
                            })),
                    ),
            );
        }
        match self.server_states.get(&id).unwrap_or(&State::Disconnected) {
            State::Connecting => Some(
                row.child(if sending {
                    l.pick(
                        "连接成功后发送，编辑草稿可取消自动发送",
                        "Will send when connected. Editing the draft cancels sending.",
                    )
                } else {
                    l.pick(
                        "正在连接，可继续编辑草稿…",
                        "Connecting. You can keep editing…",
                    )
                })
                .child(div().flex_1())
                .when(sending, |row| {
                    row.child(
                        button(&p, ButtonKind::Ghost)
                            .id("cancel-connecting-send")
                            .child(l.pick("取消发送", "Cancel send"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.selected_server == Some(id) {
                                    a.workspace.native.health.cancel_send();
                                    cx.notify();
                                }
                            })),
                    )
                })
                .when(!sending && health.manual.contains_key(&id), |row| {
                    row.child(
                        button(&p, ButtonKind::Secondary)
                            .id("stop-connection")
                            .child(l.pick("取消连接", "Cancel connection"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.cancel_connection(id, cx);
                            })),
                    )
                }),
            ),
            State::HostKeyUnknown { .. } | State::HostKeyChanged { .. } => Some(
                row.child(l.pick("请核对主机指纹", "Verify the host key"))
                    .child(div().flex_1())
                    .when(sending, |row| {
                        row.child(
                            button(&p, ButtonKind::Ghost)
                                .id("cancel-trust-send")
                                .child(l.pick("取消发送", "Cancel send"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.workspace.native.health.cancel_send();
                                    cx.notify()
                                })),
                        )
                    })
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("review-host")
                            .child(l.pick("查看指纹", "Review"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.show_inspector(crate::gpui_app::AuxTab::Server, cx)
                            })),
                    ),
            ),
            State::Failed { .. } | State::Disconnected if self.needs_ssh_setup(id) => Some(
                row.child(
                    div()
                        .min_w(px(0.))
                        .flex_1()
                        .truncate()
                        .child(l.pick("未配置 SSH 凭据", "SSH credentials required")),
                )
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("setup-credential")
                        .child(l.pick("配置连接", "Set up connection"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            if a.selected_server == Some(id) {
                                a.edit_server(id, w, cx)
                            }
                        })),
                ),
            ),
            State::Failed { .. } | State::Disconnected => Some(
                row.child(div().flex_1().min_w(px(0.)).truncate().child(
                    match self.server_states.get(&id) {
                        Some(State::Failed { message }) => {
                            rust_ops_common::redact::redact_str(message)
                        }
                        _ => l.pick("服务器未连接", "Server offline").into(),
                    },
                ))
                .child(
                    button(&p, ButtonKind::Ghost)
                        .id("fix-credential")
                        .child(l.pick("编辑连接", "Edit"))
                        .on_click(
                            cx.listener(move |a, _: &ClickEvent, w, cx| a.edit_server(id, w, cx)),
                        ),
                )
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("try-again")
                        .child(l.pick("连接", "Connect"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.spawn_connect_server(id, cx)
                        })),
                ),
            ),
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn reconnect_does_not_move_between_panel_and_composer() {
        use super::{connection_surface, ConnectionSurface::*, State};
        for state in [
            None,
            Some(State::Disconnected),
            Some(State::Connecting),
            Some(State::Failed {
                message: "offline".into(),
            }),
        ] {
            assert_eq!(
                connection_surface(state.as_ref(), true, false, false),
                Files
            );
            assert_eq!(
                connection_surface(state.as_ref(), false, true, false),
                Services
            );
            assert_eq!(
                connection_surface(state.as_ref(), false, false, false),
                Composer
            );
            assert_eq!(
                connection_surface(state.as_ref(), true, false, true),
                Composer
            );
            assert_eq!(
                connection_surface(state.as_ref(), false, true, true),
                Composer
            );
        }
    }

    use super::*;
    #[test]
    fn cancel_invalidates_probe_and_prevents_delayed_login() {
        let mut h = Health::default();
        let id = ServerId::new();
        let v = h.version(id);
        let t = CancellationToken::new();
        h.pending.insert(id, t.clone());
        h.stop(id);
        assert_ne!(h.version(id), v);
        assert!(t.is_cancelled());
        h.transition(id, &State::Disconnected);
        assert!(h.pending.is_empty());
        assert!(h.focus.is_none());
    }
}
