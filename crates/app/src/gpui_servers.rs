//! Server management actions and native rendering for the right panel.

use std::time::Duration;

use gpui::{Context, Window};

use rust_ops_agent::{evaluate_invocation, Decision, PermissionMode, ToolInvocation};
use rust_ops_common::events::{AppEvent, NoticeLevel, OutputStream, ServerCheckResult};
use rust_ops_common::ids::ServerId;
use rust_ops_ssh::ConnectOutcome;
use rust_ops_storage::ServerRecord;

use crate::gpui_app::{run_background, DesktopApp};

/// Generic read-only diagnostic command used by the explicit server check.
pub const READONLY_CHECK_COMMAND: &str = "id; uname -a; uptime";

fn challenge_summary(outcome: &ConnectOutcome) -> String {
    match outcome {
        ConnectOutcome::Connected { .. } => "连接成功".to_owned(),
        ConnectOutcome::HostKeyUnknown {
            host_key,
            challenge_host,
            challenge_port,
        } => format!(
            "首次连接 {}:{}，请确认主机指纹 {} ({})",
            challenge_host, challenge_port, host_key.fingerprint, host_key.key_type
        ),
        ConnectOutcome::HostKeyChanged {
            host_key,
            known_fingerprint,
            challenge_host,
            challenge_port,
        } => format!(
            "警告：{}:{} 的主机指纹发生变化，原指纹 {}，当前指纹 {}。确认前不会发送任何凭据。",
            challenge_host, challenge_port, known_fingerprint, host_key.fingerprint
        ),
    }
}

impl DesktopApp {
    pub(crate) fn reload_servers(&mut self) {
        match self.store.list_servers() {
            Ok(servers) => {
                self.servers = servers;
                if self
                    .selected_server
                    .is_some_and(|id| !self.servers.iter().any(|s| s.id == id))
                {
                    self.bind_target(None);
                }
            }
            Err(error) => {
                log::error!("读取服务器列表失败: {error}");
                self.server_error = Some(format!("读取服务器列表失败：{error}"));
            }
        }
    }

    fn clear_server_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [
            &self.form_server_name,
            &self.form_server_host,
            &self.form_server_port,
            &self.form_server_username,
            &self.form_server_group,
            &self.form_server_tags,
            &self.form_server_password,
            &self.form_server_passphrase,
        ] {
            input.update(cx, |input, cx| input.clear(window, cx));
        }
        self.form_server_key
            .update(cx, |input, cx| input.clear(window, cx));
    }

    pub(crate) fn open_new_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.create_after_save =
            self.workspace.picker == Some(crate::gpui_picker::Picker::NewTask);
        self.editing_server = None;
        self.pending_delete_server = None;
        self.server_error = None;
        self.server_notice = None;
        self.server_form_visible = true;
        self.clear_server_form(window, cx);
        self.form_server_port
            .update(cx, |input, cx| input.set_text("22".to_owned(), window, cx));
        if self.workspace.create_after_save {
            window.focus(&self.form_server_name.read(cx).focus_handle_clone(), cx);
            cx.notify();
            return;
        }
        self.aux_tab = crate::gpui_app::AuxTab::Server;
        self.config.ui.right_panel_visible = true;
        self.persist_config();
        cx.notify();
    }

    pub(crate) fn edit_server(
        &mut self,
        id: ServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(record) = self.servers.iter().find(|item| item.id == id).cloned() else {
            return;
        };
        self.workspace.create_after_save = false;
        self.stop_reconnect(id, cx);
        self.editing_server = Some(id);
        self.pending_delete_server = None;
        self.server_error = None;
        self.server_notice = None;
        self.server_form_visible = true;
        self.bind_target(Some(id));
        self.aux_tab = crate::gpui_app::AuxTab::Server;
        self.config.ui.right_panel_visible = true;
        self.persist_config();
        self.clear_server_form(window, cx);
        self.form_server_name
            .update(cx, |input, cx| input.set_text(record.name, window, cx));
        self.form_server_host
            .update(cx, |input, cx| input.set_text(record.host, window, cx));
        self.form_server_port.update(cx, |input, cx| {
            input.set_text(record.port.to_string(), window, cx)
        });
        self.form_server_username
            .update(cx, |input, cx| input.set_text(record.username, window, cx));
        self.form_server_group.update(cx, |input, cx| {
            input.set_text(record.group_name, window, cx)
        });
        self.form_server_tags.update(cx, |input, cx| {
            input.set_text(record.tags.join(", "), window, cx)
        });
        cx.notify();
    }

    pub(crate) fn cancel_server_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.create_after_save = false;
        self.server_form_visible = false;
        self.editing_server = None;
        self.server_error = None;
        self.server_notice = None;
        self.clear_server_form(window, cx);
        cx.notify();
    }

    pub(crate) fn save_server_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.server_busy {
            return;
        }
        let lang = self.lang();
        let name = self.form_server_name.read(cx).text().trim().to_owned();
        let host = self.form_server_host.read(cx).text().trim().to_owned();
        let port_text = self.form_server_port.read(cx).text().trim().to_owned();
        let username = self.form_server_username.read(cx).text().trim().to_owned();
        let group = self.form_server_group.read(cx).text().trim().to_owned();
        let tags_text = self.form_server_tags.read(cx).text();
        let password = self.form_server_password.read(cx).text();
        let key_text = self.form_server_key.read(cx).text();
        let passphrase = self.form_server_passphrase.read(cx).text();
        if name.is_empty() {
            self.server_error = Some(
                lang.pick("服务器名称不能为空", "Server name is required")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        if host.is_empty() {
            self.server_error = Some(lang.pick("主机地址不能为空", "Host is required").to_owned());
            cx.notify();
            return;
        }
        if username.is_empty() {
            self.server_error = Some(
                lang.pick("用户名不能为空", "Username is required")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        let port: u16 = match port_text.parse() {
            Ok(port) if port > 0 => port,
            _ => {
                self.server_error = Some(
                    lang.pick(
                        "端口必须是 1 到 65535 之间的数字",
                        "Port must be between 1 and 65535",
                    )
                    .to_owned(),
                );
                cx.notify();
                return;
            }
        };
        let tags: Vec<String> = tags_text
            .split([',', '，'])
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect();
        let existing = self
            .editing_server
            .and_then(|id| self.servers.iter().find(|item| item.id == id).cloned());
        let mut record = existing
            .clone()
            .unwrap_or_else(|| ServerRecord::new(name.clone(), host.clone(), username.clone()));
        record.name = name;
        record.host = host;
        record.port = port;
        record.username = username;
        record.group_name = group;
        record.tags = tags;
        let secret_choice: Option<(String, String, Option<String>)> = if !key_text.trim().is_empty()
        {
            Some((
                "private_key".to_owned(),
                key_text.trim().to_owned(),
                Some(passphrase.trim().to_owned()).filter(|value| !value.is_empty()),
            ))
        } else if !password.trim().is_empty() {
            Some(("password".to_owned(), password.trim().to_owned(), None))
        } else {
            None
        };
        let is_new = existing.is_none();
        if secret_choice.is_none()
            && existing.as_ref().is_some_and(|s| {
                s.credential_ref.as_deref() == Some(crate::legacy::IMPORTED)
                    && (s.host != record.host
                        || s.username != record.username
                        || s.port != record.port
                        || s.proxy_jump_id != record.proxy_jump_id)
            })
        {
            self.server_error = Some(
                lang.pick(
                    "连接目标已改变，请重新填写密码或私钥",
                    "Enter a new password or private key for this destination",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        if secret_choice.is_none() && (is_new || record.credential_ref.is_none()) {
            self.server_error = Some(
                lang.pick(
                    "请填写密码或私钥（凭据只保存在系统凭据管理器）",
                    "Enter a password or private key (stored only in the OS credential manager)",
                )
                .to_owned(),
            );
            cx.notify();
            return;
        }
        if let Some((credential_type, _, _)) = &secret_choice {
            record.credential_type = credential_type.clone();
        }
        self.server_busy = true;
        self.server_error = None;
        self.server_notice = None;
        let store = self.store.clone();
        let service = self.server_service.clone();
        let origin = self.chat.current_session;
        let create_after_save = self.workspace.create_after_save;
        let notice = lang.pick("服务器已保存", "Server saved").to_owned();
        run_background(
            cx,
            async move {
                let saved = store.save_server(record)?;
                let saved = match secret_choice {
                    Some((credential_type, secret, passphrase)) => service.save_credential(
                        &saved,
                        &credential_type,
                        &secret,
                        passphrase.as_deref(),
                    )?,
                    None => saved,
                };
                Ok::<ServerRecord, anyhow::Error>(saved)
            },
            move |app, result: anyhow::Result<ServerRecord>, cx| {
                app.server_busy = false;
                match result {
                    Ok(saved) => {
                        app.reload_servers();
                        if origin != app.chat.current_session
                            || !app.server_form_visible
                            || create_after_save != app.workspace.create_after_save
                        {
                            return;
                        }
                        app.editing_server = None;
                        app.server_form_visible = false;
                        app.server_error = None;
                        if create_after_save {
                            app.workspace.create_after_save = false;
                            app.workspace.task_target = None;
                            app.workspace.picker = None;
                            app.start_task(Some(saved.id), cx);
                        } else {
                            app.bind_target(Some(saved.id));
                        }
                        app.server_notice = Some(notice.clone());
                    }
                    Err(error) => {
                        app.server_error = Some(format!("{error:#}"));
                    }
                }
            },
        );
        let _ = window;
        cx.notify();
    }

    pub(crate) fn request_delete_server(&mut self, id: ServerId, cx: &mut Context<Self>) {
        self.pending_delete_server = Some(id);
        self.server_error = None;
        self.server_notice = None;
        cx.notify();
    }

    pub(crate) fn cancel_delete_server(&mut self, cx: &mut Context<Self>) {
        self.pending_delete_server = None;
        cx.notify();
    }

    pub(crate) fn confirm_delete_server(&mut self, id: ServerId, cx: &mut Context<Self>) {
        if self.workspace.editors.has_drafts(None, Some(id)) {
            self.server_error = Some(
                self.lang()
                    .pick(
                        "这台服务器仍有未保存的文件，请先保存或关闭对应编辑页。",
                        "Save or discard the open drafts for this server first.",
                    )
                    .into(),
            );
            cx.notify();
            return;
        }
        let service = self.server_service.clone();
        let record = self.servers.iter().find(|item| item.id == id).cloned();
        let notice = self
            .lang()
            .pick("服务器已删除", "Server deleted")
            .to_owned();
        run_background(
            cx,
            async move {
                let mut errors = Vec::new();
                if let Some(record) = &record {
                    service.delete_credential(record);
                }
                if service.is_connected(id).await {
                    service.disconnect(id).await;
                }
                if let Err(error) = service.store.delete_server(id) {
                    errors.push(format!("{error:#}"));
                }
                if errors.is_empty() {
                    Ok::<(), String>(())
                } else {
                    Err(errors.join("; "))
                }
            },
            move |app, result: Result<(), String>, _cx| {
                app.pending_delete_server = None;
                match result {
                    Ok(()) => {
                        app.server_error = None;
                        app.server_notice = Some(notice.clone());
                        if app.selected_server == Some(id) {
                            app.bind_target(None);
                        }
                        app.config.ui.targets.retain(|_, target| *target != id);
                        app.persist_config();
                        app.workspace.logs.remove_server(id);
                        app.workspace.editors.forget_server(id);
                        app.server_checks.remove(&id);
                        app.server_states.remove(&id);
                        app.reload_servers();
                    }
                    Err(error) => app.server_error = Some(format!("删除服务器失败：{error}")),
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn toggle_server_favorite(&mut self, id: ServerId, cx: &mut Context<Self>) {
        let next = self
            .servers
            .iter()
            .find(|item| item.id == id)
            .map(|item| !item.favorite)
            .unwrap_or(true);
        let store = self.store.clone();
        run_background(
            cx,
            async move { store.set_server_favorite(id, next) },
            move |app, result, cx| {
                match result {
                    Ok(Some(saved)) => {
                        if let Some(record) = app.servers.iter_mut().find(|s| s.id == id) {
                            record.favorite = saved.favorite;
                        }
                    }
                    Ok(None) => {
                        app.server_error =
                            Some(app.lang().pick("服务器不存在", "Server not found").into())
                    }
                    Err(error) => app.server_error = Some(error.to_string()),
                }
                cx.notify();
            },
        );
    }

    pub(crate) fn spawn_connect_server(&mut self, id: ServerId, cx: &mut Context<Self>) {
        if matches!(
            self.server_states.get(&id),
            Some(rust_ops_common::events::ServerConnectionState::Connecting)
        ) {
            return;
        }
        self.workspace.native.health.stop(id);
        let service = self.server_service.clone();
        let lang = self.lang();
        let title = lang.pick("连接服务器", "Connect server").to_owned();
        self.server_error = None;
        self.server_notice = None;
        let result = self
            .runtime
            .scheduler()
            .spawn(title, move |ctx| async move {
                let cancel = ctx.cancellation_token();
                let outcome = tokio::select! {
                    biased;
                    _=cancel.cancelled()=>{service.disconnect(id).await;return Ok(())}
                    out=service.connect(id)=>out,
                };
                if cancel.is_cancelled() {
                    service.disconnect(id).await;
                    return Ok(());
                }
                match outcome {
                    Ok(outcome) => {
                        match &outcome {
                            ConnectOutcome::Connected { .. } => {}
                            challenge => {
                                ctx.notice(NoticeLevel::Warning, challenge_summary(challenge));
                            }
                        }
                        Ok(())
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        ctx.notice(NoticeLevel::Error, format!("连接服务器失败：{message}"));
                        Err(error)
                    }
                }
            });
        if let Ok(task) = &result {
            self.workspace.native.health.manual(id, *task);
            self.workspace.notices.reported.insert(*task);
            self.server_states.insert(
                id,
                rust_ops_common::events::ServerConnectionState::Connecting,
            );
        }
        if let Err(error) = result {
            self.server_error = Some(format!(
                "{}: {error}",
                lang.pick("无法启动连接任务", "Failed to start connection task")
            ));
        }
        cx.notify();
    }

    pub(crate) fn spawn_disconnect_server(&mut self, id: ServerId, cx: &mut Context<Self>) {
        self.workspace.native.health.stop(id);
        self.server_states.insert(
            id,
            rust_ops_common::events::ServerConnectionState::Disconnected,
        );
        self.workspace.native.terminals.close(id);
        let service = self.server_service.clone();
        let lang = self.lang();
        let title = lang.pick("断开服务器", "Disconnect server").to_owned();
        if let Err(error) = self
            .runtime
            .scheduler()
            .spawn(title, move |_ctx| async move {
                service.disconnect(id).await;
                Ok(())
            })
        {
            self.server_error = Some(format!("{error}"));
        }
        cx.notify();
    }

    pub(crate) fn trust_host_key_and_reconnect(
        &mut self,
        server_id: ServerId,
        host: String,
        port: u16,
        fingerprint: String,
        key_type: String,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self
            .server_service
            .trust_host_key(&host, port, &fingerprint, &key_type)
        {
            self.server_error = Some(format!("{error:#}"));
            cx.notify();
            return;
        }
        // Drop the stale challenge display; the new connect publishes fresh state.
        self.server_states.remove(&server_id);
        self.spawn_connect_server(server_id, cx);
    }

    pub(crate) fn spawn_server_check(&mut self, id: ServerId, cx: &mut Context<Self>) {
        let command = READONLY_CHECK_COMMAND.to_owned();
        let invocation = ToolInvocation::RunCommand {
            command: command.clone(),
            timeout_seconds: 20,
        };
        match evaluate_invocation(PermissionMode::ReadOnly, &invocation) {
            Decision::Allow => {}
            other => {
                self.server_error = Some(format!("只读权限检查拒绝了检查命令：{other:?}"));
                cx.notify();
                return;
            }
        }
        let service = self.server_service.clone();
        let lang = self.lang();
        let title = lang
            .pick("只读服务器检查", "Read-only server check")
            .to_owned();
        let result = self
            .runtime
            .scheduler()
            .spawn(title, move |ctx| async move {
                ctx.progress("执行只读检查命令", Some(0.2));
                match service.exec(id, &command, Duration::from_secs(20)).await {
                    Ok(output) => {
                        ctx.publish(AppEvent::ServerCheckResult {
                            result: ServerCheckResult {
                                server_id: id,
                                command: command.clone(),
                                stdout: output.stdout.clone(),
                                stderr: output.stderr.clone(),
                                exit_code: output.exit_code,
                                truncated: output.truncated,
                            },
                        });
                        if !output.stdout.is_empty() {
                            ctx.output(OutputStream::Stdout, output.stdout);
                        }
                        if !output.stderr.is_empty() {
                            ctx.output(OutputStream::Stderr, output.stderr);
                        }
                        match output.exit_code {
                            Some(0) => {
                                ctx.progress("只读检查完成", Some(1.0));
                                Ok(())
                            }
                            Some(code) => {
                                ctx.notice(NoticeLevel::Warning, format!("只读检查退出码：{code}"));
                                Ok(())
                            }
                            None => {
                                ctx.notice(NoticeLevel::Warning, "服务器未报告退出码，结果不完整");
                                Ok(())
                            }
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        ctx.notice(NoticeLevel::Error, format!("只读检查失败：{message}"));
                        Err(error)
                    }
                }
            });
        if let Err(error) = result {
            self.server_error = Some(format!("{error}"));
        }
        cx.notify();
    }
}
