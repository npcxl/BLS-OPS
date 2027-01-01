use super::*;
use crate::gpui_management::note;
use gpui::{div, px, ClickEvent, ClipboardItem, Div, FontWeight};
use rust_ops_ui::{
    icons::Icon,
    widgets::{button, ButtonKind},
};

impl DesktopApp {
    pub(crate) fn add_opskey(&mut self, cx: &mut Context<Self>) {
        let input = self.workspace.native.opskey.input.clone();
        let value = input.read(cx).text();
        if value.trim().is_empty() || value.starts_with("opskey://") {
            self.notify_error(
                self.lang()
                    .pick("请填写凭据原文。", "Enter a credential, not a reference."),
            );
            return;
        }
        let kind = if value.trim_start().starts_with("-----BEGIN ") {
            Kind::PrivateKey
        } else {
            Kind::Secret
        };
        let original = value.clone();
        self.store_keys(vec![Found { kind, value }], cx, move |_, cx| {
            if input.read(cx).text() == original {
                input.update(cx, |i, cx| i.reset_text(cx))
            }
        });
    }
    fn remove_opskey(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let v = &mut self.workspace.native.opskey;
        if v.busy || !self.config.ui.opskeys.iter().any(|k| k.id == id) {
            return;
        }
        if v.removing != Some(id) {
            v.removing = Some(id);
            cx.notify();
            return;
        }
        v.removing = None;
        v.busy = true;
        run_background(
            cx,
            async move { secrets::delete_secret(&account(id)) },
            move |a, r, _| {
                a.workspace.native.opskey.busy = false;
                if r.is_ok() {
                    a.config.ui.opskeys.retain(|k| k.id != id);
                    a.persist_config();
                    a.runtime.events().notify(
                        NoticeLevel::Info,
                        a.lang().pick(
                            "OPSKey · 本地引用已移除",
                            "OPSKey · Local reference removed",
                        ),
                    );
                } else {
                    a.notify_error("OPSKey · 删除失败，请重试。")
                }
            },
        );
    }
    pub(crate) fn opskey_page(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let state = &self.workspace.native.opskey;
        let keys = &self.config.ui.opskeys;
        let mut ui=div().flex().flex_col().gap(px(12.)).text_size(p.text(13.)).w_full()
            .child(div().flex().items_center().gap(px(8.)).child(Icon::KeyRound.tinted(16.,p.accent))
                .child(l.pick("仅保存在本机系统凭据库","Stored in the local OS credential vault")))
            .child(note(&p,l.pick("模型只能使用已授权的连接，不能读取凭据。发送时会识别常见密码、令牌和私钥。无标签的密码请在这里添加。","Models can use authorized connections without reading secrets. Common labeled credentials are detected on send. Add unlabeled passwords here.")))
            .child(div().flex().items_center().gap(px(10.))
                .child(div().min_w(px(0.)).flex_1().p(px(10.)).rounded_md().bg(p.hover).child(state.input.clone()))
                .child(button(&p,ButtonKind::Primary).id("opskey-add").gap(px(5.)).child(Icon::Lock.tinted(14.,p.on_accent))
                    .child(if state.busy{l.pick("处理中…","Working…")}else{l.pick("存到本机","Save locally")})
                    .on_click(cx.listener(|a,_:&ClickEvent,_,cx|a.add_opskey(cx)))))
            .child(div().mt(px(8.)).font_weight(FontWeight::SEMIBOLD)
                .child(format!("{} · {}",l.pick("可绑定的凭据","Saved references"),keys.len())))
            .child(note(&p,l.pick("复制引用，粘贴到目标连接的密码或密钥栏并保存。绑定后由该连接独立保管，删除这里的引用不影响已绑定的连接。","Copy a reference into the destination’s credential field and save. Removing a reference here leaves existing connections intact.")));
        for item in keys.iter().rev() {
            let id = item.id;
            let reference = item.reference();
            let title = match item.kind {
                Kind::Password => l.pick("密码", "Password"),
                Kind::Token => l.pick("令牌 / API Key", "Token / API key"),
                Kind::PrivateKey => l.pick("私钥", "Private key"),
                Kind::Secret => l.pick("手动添加", "Manual entry"),
            };
            let time = chrono::DateTime::from_timestamp(item.time, 0)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let confirming = state.removing == Some(id);
            let server = self.selected_server.filter(|_| {
                matches!(item.kind, Kind::Password | Kind::PrivateKey | Kind::Secret)
                    && !self.server_form_visible
                    && !confirming
            });
            let key = item.kind == Kind::PrivateKey;
            ui = ui.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .pb(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(format!("{title} · {}", &id.to_string()[..8]))
                            .child(note(&p, time)),
                    )
                    .when_some(server, |row, server| {
                        row.child(
                            button(&p, ButtonKind::Secondary)
                                .id(("opskey-ssh", id.as_u128() as usize))
                                .child(l.pick("填入当前 SSH", "Fill SSH"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    if a.selected_server != Some(server)
                                        || a.server_form_visible
                                        || a.server_busy
                                        || !a.config.ui.opskeys.iter().any(|v| v.id == id)
                                    {
                                        return;
                                    }
                                    a.close_settings(w, cx);
                                    a.edit_server(server, w, cx);
                                    if a.editing_server != Some(server) {
                                        return;
                                    }
                                    let reference = format!("opskey://{id}");
                                    if key {
                                        a.form_server_key
                                            .update(cx, |i, cx| i.set_text(reference, w, cx));
                                    } else {
                                        a.form_server_password
                                            .update(cx, |i, cx| i.set_text(reference, w, cx));
                                    }
                                    a.server_notice = Some(
                                        a.lang()
                                            .pick(
                                                "已填入 OPSKey 引用，核对服务器后保存。",
                                                "Check the SSH target and save to bind OPSKey.",
                                            )
                                            .to_owned(),
                                    );
                                })),
                        )
                    })
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id(("opskey-copy", id.as_u128() as usize))
                            .child(l.pick("复制引用", "Copy reference"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(reference.clone()));
                                a.runtime.events().notify(
                                    NoticeLevel::Info,
                                    a.lang().pick(
                                        "OPSKey · 已复制引用，不含明文。",
                                        "OPSKey · Copied reference only.",
                                    ),
                                );
                            })),
                    )
                    .when(confirming, |row| {
                        row.child(
                            button(&p, ButtonKind::Secondary)
                                .id("opskey-cancel")
                                .child(l.pick("取消", "Cancel"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.workspace.native.opskey.removing = None;
                                    cx.notify()
                                })),
                        )
                    })
                    .child(
                        button(
                            &p,
                            if confirming {
                                ButtonKind::Danger
                            } else {
                                ButtonKind::Secondary
                            },
                        )
                        .id(("opskey-remove", id.as_u128() as usize))
                        .child(if confirming {
                            l.pick("确认删除", "Confirm removal")
                        } else {
                            l.pick("删除", "Remove")
                        })
                        .on_click(
                            cx.listener(move |a, _: &ClickEvent, _, cx| a.remove_opskey(id, cx)),
                        ),
                    ),
            );
        }
        let server_count = self
            .servers
            .iter()
            .filter(|s| {
                s.credential_ref
                    .as_deref()
                    .is_some_and(|s| s != crate::legacy::IMPORTED)
            })
            .count();
        let model_count = self
            .providers
            .iter()
            .filter(|s| {
                s.api_key_ref
                    .as_deref()
                    .is_some_and(|s| s != crate::legacy::IMPORTED)
            })
            .count();
        let db_count = self
            .config
            .ui
            .database_profiles
            .iter()
            .filter(|d| d.local_account().is_some())
            .count();
        let mcp_count = self
            .workspace
            .mcp
            .local
            .iter()
            .filter(|s| s.headers.iter().chain(&s.env).any(|v| v.has_value))
            .count();
        ui.child(div().mt(px(8.)).font_weight(FontWeight::SEMIBOLD).child(l.pick("连接专用凭据","Connection credentials")))
            .child(note(&p,format!("SSH {server_count}    ·    MCP {mcp_count}    ·    {} {model_count}    ·    {} {db_count}    ·    {} {}",l.pick("模型","Models"),l.pick("数据库","Databases"),l.pick("通知","Alerts"),self.config.ui.channels.len())))
            .child(note(&p,l.pick("连接凭据只供对应目标使用。在原连接或 MCP 连接中修改和移除。","Each credential stays with its destination. Manage it in the original connection or MCP settings.")))
    }
}
