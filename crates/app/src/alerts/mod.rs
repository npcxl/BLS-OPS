//! Only channel IDs, delivery scope and display labels go to the UI config.
//! Addresses, access tokens, recipients and signing keys stay in the OS vault.
mod delivery;
use crate::{
    gpui_app::{run_background, DesktopApp},
    gpui_management::note,
    job_store::{Job, Page},
};
use anyhow::{ensure, Context as _, Result};
use delivery::ChannelInput;
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, Entity, FontWeight, Window};
use rust_ops_common::{events::NoticeLevel, secrets};
use rust_ops_ui::{
    icons::Icon,
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

const TYPES: [(&str, &str); 6] = [
    ("wecom", "企业微信"),
    ("dingtalk", "钉钉"),
    ("smtp", "邮件"),
    ("webhook", "Webhook"),
    ("sms", "短信网关"),
    ("twilio", "Twilio"),
];
fn label(kind: &str) -> &'static str {
    TYPES
        .iter()
        .find(|t| t.0 == kind)
        .map_or("未知渠道", |t| t.1)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Channel {
    id: Uuid,
    kind: String,
    enabled: bool,
    only_alerts: bool,
}
impl Channel {
    fn account(&self) -> String {
        format!("work-alert-{}", self.id)
    }
    fn title(&self) -> String {
        format!("{} · {}", label(&self.kind), &self.id.to_string()[..6])
    }
}
pub(crate) struct Alerts {
    edit: Option<&'static str>,
    endpoint: Entity<TextInput>,
    sender: Entity<TextInput>,
    recipient: Entity<TextInput>,
    secret: Entity<TextInput>,
    deleting: Option<Uuid>,
    saving: bool,
}
impl Alerts {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let mut field = |hint: &'static str| {
            cx.new(|cx| TextInput::new(hint, true, p.fg.into(), p.text(13.), cx))
        };
        Self {
            edit: None,
            endpoint: field("渠道地址"),
            sender: field("发件人"),
            recipient: field("收件人"),
            secret: field("授权码或密钥"),
            deleting: None,
            saving: false,
        }
    }
}
fn store_channel(mut cfg: ChannelInput) -> Result<Channel> {
    cfg.secret = crate::opskey::form_secret(cfg.secret)?;
    cfg.endpoint = crate::opskey::form_secret(cfg.endpoint)?;
    delivery::validate(&cfg)?;
    let channel = Channel {
        id: Uuid::new_v4(),
        kind: cfg.kind.clone(),
        enabled: true,
        only_alerts: true,
    };
    let raw = serde_json::to_string(&cfg)?;
    ensure!(
        raw.encode_utf16().count() <= 1240,
        "地址与凭据过长，请缩短后保存"
    );
    secrets::save_secret(&channel.account(), &raw)
        .map_err(|_| anyhow::anyhow!("系统凭据库写入失败"))?;
    Ok(channel)
}
async fn transmit(channel: Channel, summary: String) -> Result<()> {
    let cfg = tokio::task::spawn_blocking(move || -> Result<ChannelInput> {
        let raw = secrets::read_secret(&channel.account())
            .map_err(|_| anyhow::anyhow!("请重新配置渠道凭据"))?;
        let cfg: ChannelInput = serde_json::from_str(&raw).context("渠道配置已损坏")?;
        ensure!(cfg.kind == channel.kind, "渠道类型已改变");
        Ok(cfg)
    })
    .await??;
    let id = Uuid::new_v4().to_string();
    tokio::time::timeout(
        Duration::from_secs(25),
        delivery::send(cfg, "Airlock", &summary, &id),
    )
    .await
    .context("发送超时，请核对收件记录")?
}
fn summary(j: &Job) -> String {
    let kind = if j.publication.is_some() {
        "发布"
    } else if j.page == Page::Security {
        "安全值守"
    } else {
        "自动化巡检"
    };
    let result = if j.failed {
        j.failure_title()
    } else if j.warning {
        "需关注"
    } else {
        "已完成"
    };
    let code = j.id.chars().take(8).collect::<String>();
    format!("{kind} · {code} · {result}\n请在 Work 中查看任务报告。")
}
impl DesktopApp {
    fn deliver_notice(&self, ch: Channel, summary: String, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let title = ch.title();
        let task = rt.spawn(transmit(ch, summary));
        run_background(cx, task, move |a, r, _| match r {
            Ok(Ok(())) => {
                a.runtime
                    .events()
                    .notify(NoticeLevel::Info, format!("{title} 已受理通知"));
            }
            Ok(Err(e)) => a.notify_error(format!("{title} · {e}")),
            Err(_) => a.notify_error(format!("{title} 通知结果未知")),
        });
    }
    pub(crate) fn alert_job(&self, j: &Job, cx: &mut Context<Self>) {
        for ch in self
            .config
            .ui
            .channels
            .iter()
            .filter(|c| c.enabled && (!c.only_alerts || j.failed || j.warning))
        {
            self.deliver_notice(ch.clone(), summary(j), cx);
        }
    }
    pub(crate) fn notification_from_chat(
        &mut self,
        t: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((kind, _)) = TYPES.iter().find(|(_, label)| {
            ["配置", "添加", "打开", "设置"].iter().any(|verb| {
                let prefix = format!("{verb}{label}");
                t.strip_prefix(&prefix).is_some_and(|suffix| {
                    matches!(suffix, "通知" | "告警" | "通知渠道" | "告警通知" | "渠道")
                })
            })
        }) {
            self.open_settings(crate::gpui_app::SettingsTab::Notifications, cx);
            self.edit_alert(Some(kind), w, cx);
            true
        } else {
            false
        }
    }
    fn edit_alert(&mut self, kind: Option<&'static str>, w: &mut Window, cx: &mut Context<Self>) {
        let form = &mut self.workspace.native.alerts;
        if form.saving {
            return;
        }
        for field in [&form.endpoint, &form.recipient, &form.secret, &form.sender] {
            field.update(cx, |i, cx| i.clear(w, cx))
        }
        form.edit = kind;
        form.deleting = None;
        if kind.is_some() {
            w.focus(&form.endpoint.read(cx).focus_handle_clone(), cx)
        }
        cx.notify()
    }
    fn save_alert(&mut self, cx: &mut Context<Self>) {
        let form = &mut self.workspace.native.alerts;
        let Some(kind) = form.edit else { return };
        if form.saving {
            return;
        }
        let cfg = ChannelInput {
            name: label(kind).into(),
            kind: kind.into(),
            endpoint: form.endpoint.read(cx).text().trim().into(),
            recipient: form.recipient.read(cx).text().trim().into(),
            sender: form.sender.read(cx).text().trim().into(),
            secret: form.secret.read(cx).text(),
        };
        form.saving = true;
        run_background(cx, async move { store_channel(cfg) }, |a, r, cx| {
            let form = &mut a.workspace.native.alerts;
            form.saving = false;
            match r {
                Ok(ch) => {
                    for field in [&form.endpoint, &form.recipient, &form.secret, &form.sender] {
                        field.update(cx, |i, cx| i.reset_text(cx))
                    }
                    form.edit = None;
                    a.opskey_notice("通知渠道凭据", "Notification credentials");
                    a.config.ui.channels.push(ch);
                    a.persist_config();
                }
                Err(e) => a.notify_error(e.to_string()),
            }
        });
    }
    fn channel_action(&mut self, id: Uuid, action: &str, cx: &mut Context<Self>) {
        let Some(ch) = self.config.ui.channels.iter_mut().find(|c| c.id == id) else {
            return;
        };
        match action {
            "test" => {
                let channel = ch.clone();
                self.deliver_notice(channel, "Work 通知渠道测试。".into(), cx);
                return;
            }
            "enable" => ch.enabled = !ch.enabled,
            "scope" => ch.only_alerts = !ch.only_alerts,
            "delete" if self.workspace.native.alerts.deleting == Some(id) => {
                ch.enabled = false;
                self.workspace.native.alerts.deleting = None;
                let account = ch.account();
                run_background(
                    cx,
                    async move { secrets::delete_secret(&account) },
                    move |a, r, _| {
                        if r.is_ok() {
                            a.config.ui.channels.retain(|v| v.id != id);
                            a.persist_config()
                        } else {
                            a.notify_error("凭据库删除失败。该渠道已停用。")
                        }
                    },
                )
            }
            "delete" => self.workspace.native.alerts.deleting = Some(id),
            _ => self.workspace.native.alerts.deleting = None,
        }
        self.persist_config();
        cx.notify();
    }
    pub(crate) fn alert_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let form = &self.workspace.native.alerts;
        let mut body=div().w_full().flex().flex_col().gap(px(10.)).py(px(16.)).border_t_1().border_color(p.hairline)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("外部通知"))
            .child(note(&p,"自动化任务和安全值守共用。默认仅在失败、异常或覆盖不完整时发送任务编号和状态，不发送主机地址、日志或对话。"));
        for ch in &self.config.ui.channels {
            let id = ch.id;
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(5.))
                .child(div().flex_1().child(ch.title()));
            for (key, text) in [
                (
                    "scope",
                    if ch.only_alerts {
                        "仅异常"
                    } else {
                        "全部结果"
                    },
                ),
                ("enable", if ch.enabled { "停用" } else { "启用" }),
                ("test", "发送测试"),
                (
                    "delete",
                    if form.deleting == Some(id) {
                        "确认删除"
                    } else {
                        "删除"
                    },
                ),
            ] {
                row = row.child(
                    button(&p, ButtonKind::Ghost)
                        .id(format!("{id}-{key}"))
                        .child(text)
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.channel_action(id, key, cx)
                        })),
                )
            }
            body = body.child(row)
        }
        let mut options = div().flex().flex_wrap().gap(px(6.));
        for (key, text) in TYPES {
            options = options.child(
                button(
                    &p,
                    if form.edit == Some(key) {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .id(format!("new-{key}"))
                .gap(px(5.))
                .child(
                    match key {
                        "smtp" => Icon::Mail,
                        "sms" | "twilio" => Icon::Chat,
                        _ => Icon::Webhook,
                    }
                    .tinted(
                        14.,
                        if form.edit == Some(key) {
                            p.on_accent
                        } else {
                            p.fg_muted
                        },
                    ),
                )
                .child(text)
                .on_click(
                    cx.listener(move |a, _: &ClickEvent, w, cx| a.edit_alert(Some(key), w, cx)),
                ),
            )
        }
        body = body.child(options);
        if let Some(kind) = form.edit {
            let field = |name: &'static str, input: &Entity<TextInput>| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(note(&p, name))
                    .child(
                        div()
                            .h(px(34.))
                            .rounded_md()
                            .bg(p.surface2)
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .child(input.clone()),
                    )
            };
            body = body.child(field(
                match kind {
                    "twilio" => "Account SID",
                    "smtp" => "SMTP 主机 · TLS 465",
                    _ => "完整 HTTPS Webhook 地址",
                },
                &form.endpoint,
            ));
            if matches!(kind, "smtp" | "twilio") {
                body = body.child(field(
                    if kind == "smtp" {
                        "发件邮箱"
                    } else {
                        "发件号码（含国际区号）"
                    },
                    &form.sender,
                ))
            }
            if matches!(kind, "smtp" | "twilio" | "sms") {
                body = body.child(field(
                    if kind == "smtp" {
                        "收件邮箱"
                    } else {
                        "收件号码（含国际区号）"
                    },
                    &form.recipient,
                ))
            }
            if kind != "wecom" {
                body = body.child(field(
                    match kind {
                        "smtp" => "邮件授权码",
                        "twilio" => "Auth Token",
                        "dingtalk" => "加签密钥（可选）",
                        _ => "Bearer Token（可选）",
                    },
                    &form.secret,
                ))
            }
            body = body
                .child(note(
                    &p,
                    "地址和密钥仅保存到本机凭据库。点击发送测试会向该渠道发送一条真实通知。",
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .justify_end()
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("alert-clear")
                                .child("取消")
                                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                    a.edit_alert(None, w, cx)
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Primary)
                                .id("alert-save")
                                .child(if form.saving {
                                    "正在保存"
                                } else {
                                    "保存并启用"
                                })
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.save_alert(cx))),
                        ),
                )
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notification_never_exposes_report_or_custom_title() {
        let mut job = Job::new(
            Page::Security,
            rust_ops_common::ids::ServerId::new(),
            "sensitive-title".into(),
            String::new(),
            0,
            0,
            false,
        )
        .unwrap();
        job.warning = true;
        job.report = "sensitive-report".into();
        assert!(!summary(&job).contains("sensitive"));
        assert!(summary(&job).contains("需关注"));
    }
    #[test]
    fn channels_are_validated_without_network_or_vault() {
        let mut cfg = ChannelInput {
            kind: "wecom".into(),
            name: "demo".into(),
            endpoint: "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=test".into(),
            secret: "".into(),
            sender: "".into(),
            recipient: "".into(),
        };
        assert!(delivery::validate(&cfg).is_ok());
        cfg.endpoint = "https://qyapi.weixin.qq.com.invalid/cgi-bin/webhook/send?key=test".into();
        assert!(delivery::validate(&cfg).is_err());
        cfg.kind = "smtp".into();
        cfg.secret = "pass".into();
        cfg.endpoint = "mail.test.invalid".into();
        cfg.sender = "test@example.org".into();
        cfg.recipient = "fake\r\nTo: b@a.org".into();
        assert!(delivery::validate(&cfg).is_err());
    }
}
