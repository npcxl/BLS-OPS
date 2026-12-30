//! Chat session and message actions running database work off the UI thread.

mod persist;

use gpui::{Context, Window};

use crate::gpui_picker::Picker;
use crate::gpui_workspace::TaskGroup;
use rust_ops_common::events::NoticeLevel;
use rust_ops_common::ids::{ServerId, SessionId};

use crate::chat_state::{self, ChatMessageView};
use crate::chat_task::{self, ChatRequest};
use crate::gpui_app::{run_background, DesktopApp, SettingsTab};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TurnIntent {
    Direct,
    Plan,
    Regenerate,
}

impl DesktopApp {
    pub(crate) fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.return_to_chat(window, cx);
        self.open_picker(Picker::NewTask, window, cx);
    }
    pub(crate) fn create_task(
        &mut self,
        target: Option<ServerId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_composer(window, cx);
        self.start_task(target, cx);
    }

    pub(crate) fn start_task(&mut self, target: Option<ServerId>, cx: &mut Context<Self>) {
        self.start_group_task(
            target.map(TaskGroup::Server).unwrap_or(TaskGroup::Local),
            cx,
        );
    }

    pub(crate) fn create_group_task(
        &mut self,
        group: TaskGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.return_to_chat(window, cx);
        self.focus_composer(window, cx);
        self.start_group_task(group, cx);
    }

    fn start_group_task(&mut self, group: TaskGroup, cx: &mut Context<Self>) {
        self.workspace.native.page = None;
        self.config.ui.tasks_collapsed = false;
        self.workspace.folded_groups.remove(&group);
        let cluster = if let TaskGroup::Cluster(folder) = group {
            let Some(group) = self.cluster_folder(folder) else {
                return;
            };
            Some(group.fork())
        } else {
            None
        };
        self.workspace.expanded = false;
        let Some(workspace_id) = self.chat.workspace_id else {
            self.notify_error("没有活动工作区");
            return;
        };
        let store = self.store.clone();
        run_background(
            cx,
            async move {
                let session = store
                    .create_session(workspace_id, None)
                    .map_err(|error| format!("创建会话失败：{error}"))?;
                let sessions = store
                    .list_sessions(workspace_id)
                    .map_err(|error| format!("刷新会话列表失败：{error}"))?;
                let messages = chat_state::load_session_messages(&store, session.id)?;
                Ok::<(Vec<_>, SessionId, Vec<ChatMessageView>), String>((
                    sessions, session.id, messages,
                ))
            },
            move |app, result, cx| match result {
                Ok((sessions, id, messages)) => {
                    if app.chat.workspace_id != Some(workspace_id) {
                        return;
                    }
                    app.chat.apply_sessions(sessions);
                    let panel = match group {
                        TaskGroup::Cluster(_) => {
                            if let Some(cluster) = cluster {
                                app.config.ui.clusters.insert(id, cluster);
                            }
                            None
                        }
                        TaskGroup::Server(key) if app.servers.iter().any(|s| s.id == key) => {
                            app.config.ui.targets.insert(id, key);
                            Some(crate::gpui_app::AuxTab::Server)
                        }
                        TaskGroup::Database(key)
                            if app
                                .config
                                .ui
                                .database_profiles
                                .iter()
                                .any(|p| p.group_label().0 == key) =>
                        {
                            // Restore the profile in SQL without connecting or running the editor.
                            app.config.ui.database_targets.insert(id, key);
                            Some(crate::gpui_app::AuxTab::Sql)
                        }
                        _ => None,
                    };
                    if let Some(tab) = panel {
                        app.aux_tab = tab;
                    }
                    app.config.ui.right_panel_visible = panel.is_some();
                    app.switch_task(id, cx);
                    app.chat.apply_loaded_messages(id, Ok(messages));
                    app.reset_chat_snapshot();
                    app.follow_output();
                }
                Err(error) => app.notify_error(error),
            },
        );
        cx.notify();
    }

    pub(crate) fn select_session(
        &mut self,
        id: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.return_to_chat(window, cx);
        if !self.chat.sessions.iter().any(|session| session.id == id) {
            return;
        }
        self.workspace.expanded = false;
        if self.chat.current_session != Some(id)
            || (self.chat.load_error.is_some() && self.workspace.loading.is_none())
        {
            self.switch_task(id, cx);
            let loading = Some((id, uuid::Uuid::new_v4()));
            self.workspace.loading = loading;
            self.reset_chat_snapshot();
            self.follow_output();
            self.focus_composer(window, cx);
            let store = self.store.clone();
            run_background(
                cx,
                async move {
                    let messages = chat_state::load_session_messages(&store, id);
                    let prepared = match &messages {
                        Ok(list) => list
                            .iter()
                            .enumerate()
                            .map(|(i, m)| {
                                let prev = i
                                    .checked_sub(1)
                                    .and_then(|p| list.get(p))
                                    .filter(|msg| {
                                        matches!(msg.role.as_str(), "user" | "work_request")
                                    })
                                    .map_or("", |msg| msg.content.as_str());
                                crate::gpui_chat::build_render_message_with_request(m, prev)
                            })
                            .collect(),
                        Err(_) => Vec::new(),
                    };
                    (messages, prepared)
                },
                move |app, (result, prepared), cx| {
                    if app.chat.current_session == Some(id) && app.workspace.loading == loading {
                        app.workspace.loading = None;
                        app.chat.apply_loaded_messages(id, result);
                        app.install_chat_snapshot(prepared);
                        if app.finish_message_jump(cx) {
                            return;
                        }
                        if let Some((index, row_in_msg, offset)) = app
                            .workspace
                            .anchors
                            .get(&id)
                            .and_then(|(mid, row_in_msg, offset)| {
                                app.chat
                                    .messages
                                    .iter()
                                    .position(|m| m.id == *mid)
                                    .map(|i| (i, *row_in_msg, *offset))
                            })
                        {
                            app.jump_to_message_row(index, row_in_msg, offset);
                        } else {
                            app.follow_output();
                        }
                    }
                },
            );
        }
        cx.notify();
    }

    pub(crate) fn forget_deleted_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        let deleted_current = self.chat.current_session == Some(id);
        self.chat.remove_session_local(id);
        self.workspace.logs.forget(id);
        self.workspace.panels.clear(id);
        self.workspace.native.browser.forget(id, cx);
        self.workspace.editors.forget_session(id);
        self.workspace.transfers.forget(id);
        self.workspace.attachments.remove(&id);
        self.workspace.pictures.forget(id);
        if deleted_current {
            self.workspace.pictures.close(cx);
        }
        self.workspace.drafts.remove(&id);
        self.workspace.anchors.remove(&id);
        self.workspace.pending.remove(&id);
        self.workspace.prefer_queue.remove(&id);
        self.workspace.input_usage.remove(&id);
        self.config.ui.pinned.remove(&id);
        self.config.ui.targets.remove(&id);
        self.config.ui.access.forget_chat(id);
        self.config.ui.clusters.remove(&id);
        self.config.ui.database_targets.remove(&id);
        self.config.ui.chat_models.remove(&id);
        self.config.ui.single_turn.remove(&id);
        self.config.ui.history_limit.remove(&id);
        self.config.ui.compact_through.remove(&id);
        if self.config.ui.last_chat == Some(id) {
            self.config.ui.last_chat = None;
        }
        if deleted_current {
            self.composer.update(cx, |input, cx| input.reset_text(cx));
            self.selected_server = None;
            self.workspace.files.clear();
            self.reset_chat_snapshot();
        }
    }

    pub(crate) fn delete_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.chat.active_for(id).is_some() || self.scheduling(id) {
            return;
        }
        let workspace_id = self.chat.workspace_id;
        if self.workspace.editors.has_drafts(Some(id), None) {
            self.notify_error(self.lang().pick(
                "这个任务仍有文件草稿，请先保存或关闭对应编辑页。",
                "Save or discard this task's file drafts first.",
            ));
            return;
        }
        let previous_current = self.chat.current_session;
        let deleted_current = previous_current == Some(id);
        self.forget_deleted_session(id, cx);
        self.persist_config();
        let store = self.store.clone();
        run_background(
            cx,
            async move {
                let Some(workspace_id) = workspace_id else {
                    return Err("没有活动工作区".to_owned());
                };
                store
                    .delete_session(id)
                    .map_err(|error| format!("删除会话失败：{error}"))?;
                let mut sessions = store
                    .list_sessions(workspace_id)
                    .map_err(|error| format!("刷新会话列表失败：{error}"))?;
                if sessions.is_empty() {
                    store
                        .create_session(workspace_id, None)
                        .map_err(|error| format!("创建会话失败：{error}"))?;
                    sessions = store
                        .list_sessions(workspace_id)
                        .map_err(|error| format!("刷新会话列表失败：{error}"))?;
                }
                let preferred = if deleted_current {
                    None
                } else {
                    previous_current
                };
                let target = preferred
                    .filter(|current| sessions.iter().any(|session| session.id == *current))
                    .or_else(|| sessions.first().map(|session| session.id))
                    .ok_or_else(|| "没有可用会话".to_owned())?;
                let messages = chat_state::load_session_messages(&store, target)?;
                Ok::<(Vec<_>, SessionId, Vec<ChatMessageView>), String>((
                    sessions, target, messages,
                ))
            },
            move |app, result, cx| match result {
                Ok((sessions, target, messages)) => {
                    if app.chat.workspace_id != workspace_id {
                        return;
                    }
                    app.chat.apply_sessions(sessions);
                    if app.chat.current_session.is_none() {
                        app.switch_task(target, cx);
                        app.chat.apply_loaded_messages(target, Ok(messages));
                        app.reset_chat_snapshot();
                        app.follow_output();
                    }
                }
                Err(error) => app.notify_error(error),
            },
        );
        cx.notify();
    }

    pub(crate) fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.load_error.is_some() {
            self.notify_error(self.lang().pick(
                "请先重新加载对话，草稿已保留。",
                "Reload this conversation first. Your draft is safe.",
            ));
            return;
        }
        if self.connecting() || self.workspace.loading.is_some() {
            return;
        }
        if self.open_policy_trial(cx) {
            return;
        }
        if self.protect_composer(Some(window.window_handle()), None, cx) {
            return;
        }
        let composer = self.composer.read(cx);
        let mut content = composer.text();
        let message_file = rust_ops_ai::message_file::over_limit(&content);
        if !message_file && composer.materials().is_empty() {
            content = content.trim().to_owned();
        }
        if content.trim().is_empty() && !self.has_files() {
            return;
        }
        if content.contains("-----BEGIN ") && content.contains("PRIVATE KEY-----") {
            self.notify_error("请在密钥设置里填写文件路径，不要将私钥内容发到对话。");
            return;
        }
        if self.waiting_for_files() {
            return;
        }
        if let Some((tab, _)) = self.attachment_step() {
            self.show_inspector(tab, cx);
            return;
        }
        if self.chat.active_in_current() {
            self.queue_chat(false, window, cx);
            return;
        }
        let plan = crate::workflow::requests_plan(&content);
        let original = (!message_file).then(|| content.clone());
        // In-memory only: never put this file in the switchable upload list.
        if message_file {
            content = rust_ops_ai::message_file::pack(content);
        }
        if !self.collect_attachments(&mut content, cx)
            || (!plan
                && self.cluster().is_none()
                && self.composer.read(cx).materials().is_empty()
                && !self.has_model_input()
                && original.as_deref().is_some_and(|text| {
                    !text.is_empty()
                        && (self.local_command(text, window, cx)
                            || self.schedule_from_chat(text, window, cx))
                }))
        {
            return;
        }
        let intent = if plan {
            TurnIntent::Plan
        } else {
            TurnIntent::Direct
        };
        self.dispatch_turn(content, None, None, intent, window, cx);
    }

    // A question answer is already a complete user turn. It must not collect
    // attachments, run local shortcuts or consume the independent composer draft.
    pub(crate) fn send_turn(
        &mut self,
        content: String,
        answer_to: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_turn(content, answer_to, None, TurnIntent::Direct, window, cx)
    }

    pub(crate) fn continue_task(
        &mut self,
        id: rust_ops_common::ids::MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.active_in_current()
            || self.workspace.loading.is_some()
            || !self.workspace.interruptions.can_resume(
                &self.chat.messages,
                self.selected_server,
                id,
            )
        {
            return;
        }
        let label = self.lang().pick("继续上次任务", "Continue task");
        self.dispatch_turn(label.into(), None, Some(id), TurnIntent::Direct, window, cx);
    }

    pub(crate) fn regenerate_text(
        &mut self,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_turn(content, None, None, TurnIntent::Regenerate, window, cx)
    }

    fn dispatch_turn(
        &mut self,
        content: String,
        answer_to: Option<String>,
        resume: Option<rust_ops_common::ids::MessageId>,
        intent: TurnIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang();
        let regenerate = intent == TurnIntent::Regenerate;
        let from_card = answer_to.is_some() || resume.is_some();
        if from_card && content.contains("-----BEGIN ") && content.contains("PRIVATE KEY-----") {
            self.notify_error(lang.pick(
                "请勿在回答中发送私钥。",
                "Do not include a private key in your answer.",
            ));
            return;
        }
        if from_card && (self.connecting() || self.offline() || self.waiting_for_files()) {
            self.notify_error(lang.pick(
                "请等待连接或附件就绪后再选择，尚未发送。",
                "Wait for the connection or attachments before answering. Nothing was sent.",
            ));
            return;
        }
        let provider = self.chat_provider();
        match provider.as_ref() {
            None if self.chat_choice().is_some() => {
                self.notify_error(lang.pick(
                    "当前对话的模型连接已移除或停用，请选择其他模型。",
                    "Choose another model. This provider is unavailable.",
                ));
                self.open_picker(Picker::Models, window, cx);
                return;
            }
            None => {
                self.runtime.events().notify(
                    NoticeLevel::Error,
                    lang.pick(
                        "还没有配置 AI 模型，请在「模型与供应商」中添加。",
                        "Add an AI model in Settings → Models & providers.",
                    ),
                );
                self.open_settings(SettingsTab::Model, cx);
                cx.notify();
                return;
            }
            Some(provider) if provider.api_key_ref.is_none() => {
                self.runtime.events().notify(
                    NoticeLevel::Error,
                    lang.pick(
                        "该模型提供商还没有保存 API Key，请在设置中重新填写",
                        "This provider has no saved API key. Re-enter it in Settings.",
                    ),
                );
                self.open_settings(SettingsTab::Model, cx);
                cx.notify();
                return;
            }
            Some(_) => {}
        }
        // Inspecting an attachment does not require reconnecting an offline SSH target.
        let chat_only = regenerate
            || (!from_card
                && self.offline_chat_draft(rust_ops_ai::message_file::unpack(&content).is_some()));
        let pinned = if !regenerate && self.cluster().is_some() {
            let Some(nodes) = self.pin_cluster() else {
                self.notify_error(lang.pick(
                    "集群连接未就绪或身份已变化，本条未发送。请核对成员。",
                    "Cluster unavailable or identity changed. Review members. Nothing sent.",
                ));
                self.open_cluster(true, window, cx);
                return;
            };
            Some(nodes)
        } else {
            None
        };
        let request_server = self.selected_server.filter(|_| !chat_only);
        if !from_card && !chat_only && self.connect_before_send(cx) {
            return;
        }
        // Capture the selected transport before saving a turn or waiting for
        // the scheduler. A replacement under the same id is a different login.
        let bound_service = if let Some(id) = request_server.filter(|_| pinned.is_none()) {
            let Some(service) = self.pinned_work_service(id) else {
                self.notify_error(lang.pick(
                    "无法核实当前服务器连接。本条未发送，请检查连接后重试。",
                    "Could not verify this connection. Check the server and retry. Nothing sent.",
                ));
                return;
            };
            Some((id, service))
        } else {
            None
        };
        let single = self
            .chat
            .current_session
            .is_some_and(|id| self.config.ui.single_turn.contains(&id));
        let database = self
            .chat
            .current_session
            .is_some_and(|id| self.config.ui.database_targets.contains_key(&id));
        let interrupted = self
            .chat
            .messages
            .last()
            .is_some_and(|m| m.cancelled || m.error.is_some());
        let continuation = if interrupted
            && !database
            && !chat_only
            && answer_to.is_none()
            && (!single || resume.is_some())
        {
            self.workspace.interruptions.continuation(
                &self.chat.messages,
                self.selected_server,
                &content,
                resume.is_some(),
            )
        } else {
            None
        };
        if resume.is_some() && continuation.is_none() {
            self.notify_error(lang.pick(
                "无法确认原任务目标，请核对后重新发送。",
                "Check the original target before resending.",
            ));
            return;
        }
        let verify_first = continuation.as_ref().is_some_and(|c| c.verify_first);
        let planning = self.requires_review()
            || intent == TurnIntent::Plan
            || continuation.as_ref().is_some_and(|c| c.needs_plan);
        let user_record = match self.chat.stage_user_message(&content) {
            Ok(record) => record,
            Err(error) => {
                self.notify_error(error);
                cx.notify();
                return;
            }
        };
        // Recovery can require fresh evidence, but it never rewrites the
        // identity-bound access shown in the composer and saved on this turn.
        let request_access = if pinned.is_some() {
            Some(self.access())
        } else {
            request_server.map(|server| self.access_for(Some(server)))
        };
        if let Some(last) = self
            .chat
            .messages
            .last_mut()
            .filter(|m| m.id == user_record.id)
        {
            last.sent_access = request_access;
        }
        let previews = if let Some(files) = self
            .workspace
            .attachments
            .get(&user_record.session_id)
            .filter(|_| !from_card && !regenerate)
        {
            self.workspace
                .pictures
                .remember(user_record.session_id, user_record.id, files);
            files.sent_previews()
        } else {
            vec![]
        };
        if let Some(message) = self
            .chat
            .messages
            .last_mut()
            .filter(|m| m.id == user_record.id)
        {
            message.previews = crate::attachments::sent::snapshot(&previews);
        }
        let (saved, wait) = tokio::sync::oneshot::channel();
        let model_label = provider
            .as_ref()
            .map(|provider| provider.model.clone())
            .unwrap_or_default();
        let Some((message_id, session_id)) = self.chat.begin_assistant_message(model_label) else {
            self.notify_error("没有选中的会话");
            cx.notify();
            return;
        };
        let mut turns = self.chat.prompt_turns();
        if !from_card {
            if let Some(files) = self.workspace.attachments.get(&session_id) {
                files.attach_to(&mut turns);
            }
        }
        let limit = self.trim_history(&mut turns, session_id);
        self.apply_compaction(&mut turns);
        if let Some((server, _)) = bound_service.as_ref().filter(|_| !database && !interrupted) {
            self.chat.add_recent_work(&mut turns, *server);
        }
        if interrupted && !database {
            crate::checkpoint::apply_continuation(&mut turns, continuation);
        }
        if limit == 1 {
            if let Some(question) = answer_to {
                turns.insert(1, rust_ops_ai::ChatTurn::new("assistant", question));
            }
        }
        let mailbox = crate::gpui_chat::steering::Mailbox::default();
        let request = ChatRequest {
            provider,
            session_id,
            assistant_message_id: message_id,
            turns,
            server: pinned
                .map(|nodes| {
                    self.cluster_binding(
                        nodes,
                        session_id,
                        message_id,
                        planning,
                        verify_first,
                        mailbox.clone(),
                    )
                })
                .or_else(|| {
                    bound_service.map(|(server_id, service)| chat_task::ServerBinding {
                        cluster: false,
                        planning,
                        verify_first,
                        rules: self.effective_rules(),
                        inspectors: if from_card {
                            Default::default()
                        } else {
                            self.inspection_targets(server_id, cx)
                        },
                        recovery_enabled: !self.config.ui.disable_recovery_memory,
                        mailbox: mailbox.clone(),
                        access: request_access.unwrap_or(rust_ops_agent::PermissionMode::ReadOnly),
                        gate: self
                            .workspace
                            .native
                            .approvals
                            .gate(session_id, server_id, message_id)
                            .with_browser(if from_card {
                                None
                            } else {
                                self.browser_access(message_id, window, cx)
                            }),
                        service,
                        server_id,
                    })
                }),
        };
        if let Some(server) = &request.server {
            self.bind_turn_policy(message_id, server);
        }
        match chat_task::spawn_saved_chat(
            self.runtime.scheduler(),
            self.store.clone(),
            request,
            if regenerate {
                None
            } else {
                self.database_access()
            },
            !self.config.ui.disable_chat_recall,
            self.run_options(message_id),
            wait,
        ) {
            Ok(task_id) => {
                if request_access.is_some() {
                    self.workspace
                        .steering
                        .insert(message_id, (mailbox, self.send_scope()));
                }
                if !database {
                    self.workspace
                        .interruptions
                        .targets
                        .insert(message_id, request_server);
                }
                self.chat.register_reply(task_id, session_id, message_id);
                // Only a newly accepted turn gets an entrance, never history or the queue.
                self.workspace.outgoing_bubble =
                    (!cx.reduce_motion()).then(|| crate::gpui_chat::Entrance::new(user_record.id));
                self.workspace.replying_to = None;
                let restore = (!from_card && !regenerate).then(|| persist::Recovery {
                    scope: self.send_scope(),
                    draft: self.composer.read(cx).draft(),
                    files: self.workspace.attachments.remove(&session_id),
                });
                self.persist_request(
                    persist::Request {
                        user: user_record,
                        reply: message_id,
                        access: request_access,
                        previews,
                        saved,
                        restore,
                    },
                    cx,
                );
                if !from_card {
                    self.workspace.error = None;
                    self.composer
                        .update(cx, |input, cx| input.clear(window, cx));
                }
                self.sync_chat_appended();
                self.follow_output();
            }
            Err(error) => {
                self.workspace.native.approvals.finish(message_id);
                self.chat.discard_reply(session_id, message_id);
                self.chat.discard_reply(session_id, user_record.id);
                self.notify_error(format!(
                    "{}: {error}",
                    lang.pick("无法启动对话任务", "Failed to start chat task")
                ));
            }
        }
        self.focus_composer(window, cx);
        cx.notify();
    }
}
