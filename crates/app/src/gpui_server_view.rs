//! Native GPUI rendering for the server management panel and server form.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClickEvent, Context, FontWeight};

use rust_ops_common::events::ServerConnectionState;
use rust_ops_ui::icons::Icon;
use rust_ops_ui::theme::{mono_font, Language, OpsPalette};
use rust_ops_ui::widgets::{badge, button, h_line, ButtonKind};

use crate::gpui_app::DesktopApp;
use crate::gpui_panels::empty_hint;

pub(crate) fn connection_icon(state: Option<&ServerConnectionState>) -> Icon {
    match state {
        Some(ServerConnectionState::Connected { .. }) => Icon::PlugZap,
        Some(ServerConnectionState::Connecting) => Icon::Loader,
        Some(
            ServerConnectionState::HostKeyUnknown { .. }
            | ServerConnectionState::HostKeyChanged { .. },
        ) => Icon::Fingerprint,
        Some(ServerConnectionState::Failed { .. }) => Icon::XCircle,
        _ => Icon::Unplug,
    }
}

pub(crate) fn connection_status(
    state: Option<&ServerConnectionState>,
    lang: Language,
    p: &OpsPalette,
) -> (&'static str, gpui::Rgba) {
    match state {
        Some(ServerConnectionState::Connected { .. }) => {
            (lang.pick("已连接", "Connected"), p.success)
        }
        Some(ServerConnectionState::Connecting) => (lang.pick("连接中", "Connecting"), p.ai),
        Some(ServerConnectionState::HostKeyUnknown { .. }) => (
            lang.pick("待确认主机指纹", "Host key confirmation"),
            p.warning,
        ),
        Some(ServerConnectionState::HostKeyChanged { .. }) => {
            (lang.pick("主机指纹变化", "Host key changed"), p.warning)
        }
        Some(ServerConnectionState::Failed { .. }) => {
            (lang.pick("连接失败", "Connection failed"), p.danger)
        }
        _ => (lang.pick("未连接", "Disconnected"), p.fg_subtle),
    }
}

impl DesktopApp {
    pub(crate) fn render_server_tab(
        &self,
        p: &OpsPalette,
        lang: &Language,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut column = div().flex().flex_col().gap(px(10.)).w_full();
        let top = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                button(p, ButtonKind::Ghost)
                    .id("switch-server")
                    .child(lang.pick("选择服务器", "Select server"))
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                        this.open_picker(crate::gpui_picker::Picker::Servers, w, cx)
                    })),
            )
            .child(
                button(p, ButtonKind::Primary)
                    .id("new-server")
                    .child(Icon::Plus.tinted(14., p.on_accent))
                    .child(lang.pick("新增", "Add"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_new_server(window, cx);
                    })),
            );
        column = column.child(top);
        if let Some(error) = &self.server_error {
            column = column.child(message_box(p, error, p.danger));
        }
        if let Some(notice) = &self.server_notice {
            column = column.child(message_box(p, notice, p.success));
        }
        if self.server_form_visible {
            column = column.child(self.render_server_form(p, lang, cx));
            return column.into_any_element();
        }
        let Some(server) = self
            .panel_server()
            .and_then(|id| self.servers.iter().find(|item| item.id == id))
        else {
            column = column.child(empty_hint(
                p,
                lang.pick(
                    "选择已有服务器，或新增一个 SSH 连接。",
                    "Choose an existing server or add an SSH connection.",
                ),
            ));
            return column.into_any_element();
        };
        column = column.child(self.render_server_details(p, lang, server, cx));
        column.into_any_element()
    }

    pub(crate) fn render_server_form(
        &self,
        p: &OpsPalette,
        lang: &Language,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let editing = self.editing_server.is_some();
        let existing_hint = editing.then_some(lang.pick(
            "留空密码与私钥表示保留已保存的凭据",
            "Leave password and key empty to keep the saved credential",
        ));
        let mut jumps = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .child(Icon::Waypoints.tinted(14., p.fg_muted))
            .child(lang.pick("跳板机", "Jump host"));
        for (id, label) in std::iter::once((None, lang.pick("直连", "Direct").to_string())).chain(
            self.servers
                .iter()
                .filter(|s| Some(s.id) != self.editing_server)
                .map(|s| (Some(s.id), s.name.clone())),
        ) {
            jumps = jumps.child(
                button(
                    p,
                    if self.workspace.jump == id {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .id(format!("jump-{id:?}"))
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    a.workspace.jump = id;
                    cx.notify()
                })),
            );
        }
        let mut column = div()
            .w_full()
            .p(px(12.))
            .rounded_lg()
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(p.text(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if editing {
                        lang.pick("编辑服务器", "Edit server")
                    } else {
                        lang.pick("新增服务器", "Add server")
                    }),
            )
            .child(labeled_input(
                p,
                lang.pick("名称", "Name"),
                self.form_server_name.clone(),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(div().flex_1().child(labeled_input(
                        p,
                        lang.pick("主机", "Host"),
                        self.form_server_host.clone(),
                    )))
                    .child(div().w(px(74.)).child(labeled_input(
                        p,
                        lang.pick("端口", "Port"),
                        self.form_server_port.clone(),
                    ))),
            )
            .child(labeled_input(
                p,
                lang.pick("用户名", "Username"),
                self.form_server_username.clone(),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(div().flex_1().child(labeled_input(
                        p,
                        lang.pick("分组", "Group"),
                        self.form_server_group.clone(),
                    )))
                    .child(div().flex_1().child(labeled_input(
                        p,
                        lang.pick("标签", "Tags"),
                        self.form_server_tags.clone(),
                    ))),
            )
            .child(jumps)
            .child(labeled_input(
                p,
                lang.pick("密码", "Password"),
                self.form_server_password.clone(),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(p.text(11.))
                            .text_color(p.fg_muted)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(lang.pick("私钥", "Private key"))
                            .child(
                                button(p, ButtonKind::Secondary)
                                    .id("import-ssh-key")
                                    .child(lang.pick("选择文件", "Choose file"))
                                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                        a.choose_private_key(cx)
                                    })),
                            )
                            .when_some(self.workspace.key_path.as_ref(), |v, path| {
                                v.child(
                                    div().flex_1().truncate().child(
                                        path.file_name()
                                            .unwrap_or_default()
                                            .to_string_lossy()
                                            .into_owned(),
                                    ),
                                )
                                .child(
                                    button(p, ButtonKind::Ghost)
                                        .id("clear-key-file")
                                        .child(Icon::Close.tinted(14., p.fg_muted))
                                        .tooltip(crate::gpui_chrome::hint(
                                            p,
                                            lang.pick(
                                                "移除密钥文件引用",
                                                "Clear key file selection",
                                            ),
                                        ))
                                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                            a.workspace.key_path = None;
                                            cx.notify()
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(88.))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded_md()
                            .bg(p.app)
                            .border_1()
                            .border_color(p.line)
                            .child(self.form_server_key.clone()),
                    ),
            )
            .child(labeled_input(
                p,
                lang.pick("私钥口令", "Key passphrase"),
                self.form_server_passphrase.clone(),
            ));
        if let Some(hint) = existing_hint {
            column = column.child(
                div()
                    .text_size(p.text(11.))
                    .text_color(p.fg_subtle)
                    .child(hint),
            );
        }
        column = column.child(
            div()
                .text_size(p.text(11.))
                .line_height(gpui::relative(1.5))
                .text_color(p.fg_subtle)
                .flex().items_center().gap(px(5.))
                .child(Icon::EyeOff.tinted(14.,p.fg_subtle))
                .child(div().flex_1().min_w(px(0.)).child(lang.pick(
                    "密码与私钥只保存到系统凭据管理器，SQLite 仅保存引用。",
                    "Passwords and private keys are stored only in the OS credential manager; SQLite keeps a reference.",
                ))),
        );
        column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    button(p, ButtonKind::Primary)
                        .id("save-server")
                        .child(if self.server_busy {
                            lang.pick("保存中…", "Saving…").to_owned()
                        } else if self.workspace.create_after_save {
                            lang.pick("保存并新建对话", "Save and start chat")
                                .to_owned()
                        } else {
                            lang.pick("保存", "Save").to_owned()
                        })
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.save_server_form(window, cx);
                        })),
                )
                .child(
                    button(p, ButtonKind::Secondary)
                        .id("cancel-server-form")
                        .child(lang.pick("取消", "Cancel"))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.cancel_server_form(window, cx);
                        })),
                ),
        )
    }

    pub(crate) fn server_identity_section(
        &self,
        mut column: gpui::Div,
        p: &OpsPalette,
        lang: &Language,
        server: &rust_ops_storage::ServerRecord,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let server_id = server.id;
        let state = self.server_states.get(&server_id).cloned();
        match &state {
            Some(ServerConnectionState::Connected {
                fingerprint,
                key_type,
            }) => {
                column = column.child(server_field(
                    p,
                    lang.pick("已信任主机指纹", "Trusted host fingerprint"),
                    format!("{fingerprint} ({key_type})"),
                    true,
                ));
            }
            Some(ServerConnectionState::Failed { message }) => {
                column = column.child(message_box(p, message, p.danger));
            }
            Some(ServerConnectionState::HostKeyUnknown {
                fingerprint,
                key_type,
                challenge_host,
                challenge_port,
            }) => {
                column = column.child(message_box(
                    p,
                    &format!(
                        "{} {}:{}，指纹 {} ({key_type})。确认后才会发送凭据。",
                        lang.pick("首次连接需要确认主机指纹：", "Confirm unknown host key for"),
                        challenge_host,
                        challenge_port,
                        fingerprint
                    ),
                    p.warning,
                ));
            }
            Some(ServerConnectionState::HostKeyChanged {
                fingerprint,
                key_type,
                known_fingerprint,
                challenge_host,
                challenge_port,
            }) => {
                column = column.child(message_box(
                    p,
                    &format!(
                        "{} {}:{}！原指纹 {}，当前指纹 {} ({key_type})。",
                        lang.pick("警告：主机指纹发生变化", "Warning: host key changed for"),
                        challenge_host,
                        challenge_port,
                        known_fingerprint,
                        fingerprint
                    ),
                    p.danger,
                ));
            }
            _ => {}
        }

        if let Some(ServerConnectionState::HostKeyUnknown {
            fingerprint,
            key_type,
            challenge_host,
            challenge_port,
        })
        | Some(ServerConnectionState::HostKeyChanged {
            fingerprint,
            key_type,
            challenge_host,
            challenge_port,
            ..
        }) = state.clone()
        {
            let expected = state.clone();
            let host = challenge_host.clone();
            let port = challenge_port;
            let fp = fingerprint.clone();
            let key_type_for_click = key_type.clone();
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(
                        button(p, ButtonKind::Danger)
                            .id("trust-host-key")
                            .child(lang.pick("信任并重连", "Trust and reconnect"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                if this.server_states.get(&server_id) != expected.as_ref() {
                                    return;
                                }
                                this.trust_host_key_and_reconnect(
                                    server_id,
                                    host.clone(),
                                    port,
                                    fp.clone(),
                                    key_type_for_click.clone(),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        button(p, ButtonKind::Secondary)
                            .id("cancel-challenge")
                            .child(lang.pick("取消", "Cancel"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.server_states.remove(&server_id);
                                cx.notify();
                            })),
                    ),
            );
        }

        column
    }

    fn render_server_details(
        &self,
        p: &OpsPalette,
        lang: &Language,
        server: &rust_ops_storage::ServerRecord,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let server_id = server.id;
        let state = self.server_states.get(&server_id).cloned();
        let mut column = div()
            .w_full()
            .p(px(12.))
            .rounded_lg()
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .gap(px(9.));
        let mut title = div().flex().flex_row().items_center().gap(px(7.)).child(
            div()
                .text_size(p.text(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(server.name.clone()),
        );
        if !server.tags.is_empty() {
            title = title.child(Icon::Tag.tinted(14., p.fg_muted));
        }
        if server.favorite {
            title = title.child(badge(p, lang.pick("收藏", "Favorite"), p.warning));
        }
        column = column.child(title);
        column = column.child(server_field(
            p,
            lang.pick("主机", "Host"),
            server.host.clone(),
            true,
        ));
        column = column.child(server_field(
            p,
            lang.pick("端口", "Port"),
            server.port.to_string(),
            true,
        ));
        column = column.child(server_field(
            p,
            lang.pick("用户名", "Username"),
            server.username.clone(),
            true,
        ));
        if !server.group_name.is_empty() {
            column = column.child(server_field(
                p,
                lang.pick("分组", "Group"),
                server.group_name.clone(),
                false,
            ));
        }
        if !server.tags.is_empty() {
            column = column.child(server_field(
                p,
                lang.pick("标签", "Tags"),
                server.tags.join(", "),
                false,
            ));
        }
        column = column.child(server_field(
            p,
            lang.pick("凭据", "Credential"),
            match server.credential_type.as_str() {
                "private_key" => lang
                    .pick(
                        "私钥（系统凭据管理器）",
                        "Private key (OS credential manager)",
                    )
                    .to_owned(),
                _ => lang
                    .pick("密码（系统凭据管理器）", "Password (OS credential manager)")
                    .to_owned(),
            },
            false,
        ));

        let connected = matches!(state, Some(ServerConnectionState::Connected { .. }));
        let (status_label, status_color) = connection_status(state.as_ref(), *lang, p);
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .child(connection_icon(state.as_ref()).tinted(14., status_color))
                .child(
                    div()
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .child(status_label),
                ),
        );
        column = self.server_identity_section(column, p, lang, server, cx);

        let mut actions = div().flex().flex_row().flex_wrap().gap(px(6.)).w_full();
        if connected {
            actions = actions
                .child(
                    button(p, ButtonKind::Secondary)
                        .id("check-server")
                        .child(lang.pick("只读检查", "Read-only check"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.spawn_server_check(server_id, cx);
                        })),
                )
                .child(
                    button(p, ButtonKind::Secondary)
                        .id("disconnect-server")
                        .child(lang.pick("断开", "Disconnect"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.spawn_disconnect_server(server_id, cx);
                        })),
                );
        } else if matches!(state, Some(ServerConnectionState::Connecting)) {
            let cancellable = self.workspace.native.health.can_cancel(server_id);
            actions = actions.child(
                button(p, ButtonKind::Secondary)
                    .id("cancel-server-connection")
                    .child(if cancellable {
                        lang.pick("取消连接", "Cancel connection")
                    } else {
                        lang.pick("连接中…", "Connecting…")
                    })
                    .when(cancellable, |d| {
                        d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if this.workspace.native.health.can_cancel(server_id) {
                                this.cancel_connection(server_id, cx);
                            }
                        }))
                    }),
            );
        } else if !matches!(
            state,
            Some(ServerConnectionState::HostKeyUnknown { .. })
                | Some(ServerConnectionState::HostKeyChanged { .. })
        ) {
            actions = actions.child(
                button(p, ButtonKind::Primary)
                    .id("connect-server")
                    .child(lang.pick("连接", "Connect"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.spawn_connect_server(server_id, cx);
                    })),
            );
        }
        actions = actions
            .child(
                button(p, ButtonKind::Secondary)
                    .id("edit-server")
                    .child(lang.pick("编辑", "Edit"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.edit_server(server_id, window, cx);
                    })),
            )
            .child(
                button(p, ButtonKind::Secondary)
                    .id("favorite-server")
                    .child(if server.favorite {
                        lang.pick("取消收藏", "Unfavorite")
                    } else {
                        lang.pick("收藏", "Favorite")
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.toggle_server_favorite(server_id, cx);
                    })),
            );
        if self.pending_delete_server == Some(server_id) {
            actions = actions
                .child(
                    button(p, ButtonKind::Danger)
                        .id("confirm-delete-server")
                        .child(lang.pick("确认删除", "Delete"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.confirm_delete_server(server_id, cx);
                        })),
                )
                .child(
                    button(p, ButtonKind::Secondary)
                        .id("cancel-delete-server")
                        .child(lang.pick("取消", "Cancel"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.cancel_delete_server(cx);
                        })),
                );
        } else {
            actions = actions.child(
                button(p, ButtonKind::Secondary)
                    .id("delete-server")
                    .child(lang.pick("删除", "Delete"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.request_delete_server(server_id, cx);
                    })),
            );
        }
        column = column.child(actions);
        if let Some(check) = self.server_checks.get(&server_id) {
            column = column
                .child(h_line(p.hairline))
                .child(server_field(
                    p,
                    lang.pick("检查命令", "Check command"),
                    check.command.clone(),
                    true,
                ))
                .child(server_field(
                    p,
                    lang.pick("退出码", "Exit code"),
                    check
                        .exit_code
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| lang.pick("未报告", "not reported").to_owned()),
                    true,
                ));
            if !check.stdout.is_empty() {
                column = column.child(output_block(p, "stdout", &check.stdout));
            }
            if !check.stderr.is_empty() {
                column = column.child(output_block(p, "stderr", &check.stderr));
            }
            if check.truncated {
                column = column.child(message_box(
                    p,
                    lang.pick(
                        "输出超过上限被截断，不是完整结果。",
                        "Output was truncated and is not complete.",
                    ),
                    p.warning,
                ));
            }
        }
        column
    }
}

fn message_box(p: &OpsPalette, text: &str, color: gpui::Rgba) -> gpui::Div {
    div()
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .rounded_md()
        .bg(color.opacity(0.09))
        .border_1()
        .border_color(color.opacity(0.3))
        .text_size(p.text(11.5))
        .line_height(gpui::relative(1.5))
        .text_color(color)
        .child(text.to_owned())
}

fn labeled_input(
    p: &OpsPalette,
    label: &str,
    input: gpui::Entity<rust_ops_ui::text_input::TextInput>,
) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(p.text(11.))
                .text_color(p.fg_muted)
                .child(label.to_owned()),
        )
        .child(
            div()
                .w_full()
                .h(px(32.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded_md()
                .bg(p.app)
                .border_1()
                .border_color(p.line)
                .child(input),
        )
}

fn server_field(p: &OpsPalette, label: &str, value: String, mono: bool) -> gpui::Div {
    let value_div = div().text_size(p.text(12.)).text_color(p.fg).child(value);
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(p.text(10.5))
                .text_color(p.fg_subtle)
                .child(label.to_owned()),
        )
        .child(if mono {
            value_div.font(mono_font())
        } else {
            value_div
        })
}

fn output_block(p: &OpsPalette, label: &str, text: &str) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(p.text(10.5))
                .text_color(p.fg_subtle)
                .child(label.to_owned()),
        )
        .child(
            div()
                .w_full()
                .max_h(px(200.))
                .overflow_hidden()
                .px(px(8.))
                .py(px(6.))
                .rounded_md()
                .bg(p.code_bg)
                .border_1()
                .border_color(p.hairline)
                .font(mono_font())
                .text_size(p.text(11.))
                .line_height(gpui::relative(1.45))
                .text_color(p.fg_muted)
                .child(text.to_owned()),
        )
}
