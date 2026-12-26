//! Window-local notification history and optional platform alerts.
use crate::{
    config::UiConfig,
    gpui_app::{DesktopApp, SettingsTab},
    gpui_management::{note, switch},
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Div, FontWeight};
use rust_ops_common::{
    events::{AppEvent, EventEnvelope, NoticeLevel, TaskOutcome},
    redact::redact_str,
};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::Language,
    widgets::{button, icon_button, ButtonKind},
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct NoticeUi {
    pub unread: usize,
    pub current_chat: std::collections::HashSet<rust_ops_common::ids::TaskId>,
    pub reported: std::collections::HashSet<rust_ops_common::ids::TaskId>,
    recent: VecDeque<(NoticeLevel, String, String)>,
    banner: Option<(NoticeLevel, String)>,
    timer: Option<gpui::Task<()>>,
    last_desktop: Option<(Instant, NoticeLevel)>,
    hidden: bool,
    delivery_error: bool,
    test_sent: bool,
}
impl NoticeUi {
    pub fn mark_read(&mut self) {
        self.unread = 0;
        self.banner = None;
        self.timer = None;
    }
}

fn enabled(ui: &UiConfig, level: NoticeLevel) -> bool {
    match level {
        NoticeLevel::Success => !ui.hide_success,
        NoticeLevel::Error | NoticeLevel::Warning => !ui.hide_errors,
        _ => true,
    }
}
fn label(level: NoticeLevel, l: Language) -> &'static str {
    match level {
        NoticeLevel::Success => l.pick("已完成", "Completed"),
        NoticeLevel::Error => l.pick("操作失败", "Failed"),
        NoticeLevel::Warning => l.pick("需要注意", "Attention"),
        NoticeLevel::Info => l.pick("通知", "Notification"),
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn native_alert(body: &str, sound: bool) -> bool {
    let mut notification = notify_rust::Notification::new();
    notification.summary("BLS-OPS").body(body);
    if sound {
        notification.sound_name(if cfg!(target_os = "macos") {
            "Glass"
        } else {
            "Default"
        });
    }
    notification.show().is_ok()
}
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn native_alert(_body: &str, _sound: bool) -> bool {
    false
}

impl DesktopApp {
    pub(crate) fn watch_notification_visibility(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.workspace.notices.hidden = !window.visibility().is_visible();
        cx.observe_window_visibility(window, |app, _, visibility, _| {
            app.workspace.notices.hidden = !visibility.is_visible();
        })
        .detach();
    }

    fn desktop_alert(
        &mut self,
        body: &'static str,
        sound: bool,
        test: bool,
        cx: &mut Context<Self>,
    ) {
        crate::gpui_app::run_background(
            cx,
            async move { native_alert(body, sound) },
            move |app, ok, cx| {
                if test {
                    app.workspace.notices.test_sent = ok;
                }
                app.workspace.notices.delivery_error = !ok;
                cx.notify();
            },
        );
    }

    pub(crate) fn accept_notice(&mut self, envelope: &EventEnvelope, cx: &mut Context<Self>) {
        let l = self.lang();
        let (level, message) = match &envelope.event {
            AppEvent::Notice { level, message } => (*level, redact_str(message)),
            AppEvent::ServerState {
                server_id,
                state: rust_ops_common::events::ServerConnectionState::Connected { .. },
            } if self.selected_server != Some(*server_id) || self.workspace.notices.hidden => (
                NoticeLevel::Success,
                l.pick("服务器连接成功", "Connected").to_owned(),
            ),
            AppEvent::TaskFinished { task_id, outcome } => {
                if self.workspace.notices.reported.remove(task_id) {
                    return;
                }
                let foreground = self.workspace.notices.current_chat.remove(task_id);
                if foreground
                    && !self.workspace.notices.hidden
                    && !self.settings_open
                    && self.workspace.native.page.is_none()
                {
                    return;
                }
                let title = self
                    .model
                    .task(*task_id)
                    .map(|t| redact_str(&t.title))
                    .unwrap_or_else(|| l.pick("后台任务", "Task").into());
                match outcome {
                    TaskOutcome::Succeeded => (NoticeLevel::Success, title),
                    TaskOutcome::Failed { message } => (
                        NoticeLevel::Error,
                        format!("{title} · {}", redact_str(message)),
                    ),
                    TaskOutcome::Cancelled => (
                        NoticeLevel::Info,
                        format!("{title} · {}", l.pick("已取消", "Cancelled")),
                    ),
                }
            }
            _ => return,
        };
        let reading = self.settings_open && self.settings_tab == SettingsTab::Notifications
            || self
                .workspace
                .menu
                .as_ref()
                .is_some_and(|m| m.shows_notices());
        let ui = &self.config.ui;
        let state = &mut self.workspace.notices;
        let stamp = envelope
            .timestamp
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S")
            .to_string();
        state.recent.push_front((level, message.clone(), stamp));
        state.recent.truncate(50);
        if !enabled(ui, level) || reading && !state.hidden {
            return;
        }
        state.unread = (state.unread + 1).min(50);
        if !ui.hide_banners && !state.hidden {
            state.banner = Some((level, message));
            let delay = cx.background_executor().timer(Duration::from_secs(4));
            state.timer = Some(cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |app, cx| {
                    app.workspace.notices.banner = None;
                    cx.notify();
                });
            }));
        }
        // Keep chat text, server names and file paths out of the OS notification center.
        if ui.desktop_notifications
            && state.hidden
            && level != NoticeLevel::Info
            && state.last_desktop.is_none_or(|(when, last)| {
                when.elapsed() >= Duration::from_secs(2)
                    || (level == NoticeLevel::Error && last != level)
            })
        {
            state.last_desktop = Some((Instant::now(), level));
            let sound = !ui.mute_notifications;
            let text = match level {
                NoticeLevel::Success => l.pick(
                    "任务已完成，请在通知中心查看详情。",
                    "A task finished. Open notifications for details.",
                ),
                NoticeLevel::Error => l.pick(
                    "操作失败，请在通知中心查看详情。",
                    "An operation failed. Open notifications for details.",
                ),
                _ => l.pick(
                    "有新的提醒，请查看通知中心。",
                    "Open notifications for details.",
                ),
            };
            self.desktop_alert(text, sound, false, cx);
        }
    }

    pub(crate) fn notice_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = &self.workspace.notices;
        let (level, message) = state.banner.as_ref()?;
        if self.config.ui.hide_banners || self.workspace.picker.is_some() || self.palette_open {
            return None;
        }
        let l = self.lang();
        let p = self.palette();
        let color = match level {
            NoticeLevel::Error => p.danger,
            NoticeLevel::Warning => p.warning,
            NoticeLevel::Success => p.success,
            _ => p.ai,
        };
        Some(
            div()
                .id("notice-banner")
                .absolute()
                .top(px(51.))
                .right(px(16.))
                .w(px(315.))
                .occlude()
                .p(px(12.))
                .rounded(px(12.))
                .shadow_lg()
                .border_1()
                .border_color(p.line)
                .bg(p.surface1)
                .flex()
                .items_center()
                .gap(px(10.))
                .child(Icon::Bell.tinted(17., color))
                .child(
                    div()
                        .id("notice-details")
                        .flex_1()
                        .min_w(px(0.))
                        .cursor_pointer()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color)
                                .child(label(*level, l)),
                        )
                        .child(div().truncate().child(message.clone()))
                        .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                            this.leave_page(w, cx);
                            this.open_settings(SettingsTab::Notifications, cx);
                        })),
                )
                .child(
                    icon_button(&p)
                        .id("dismiss-notice")
                        .motion_icon(Icon::Close, 16., p.icon())
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.workspace.notices.banner = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn recent_notices(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let recent = &self.workspace.notices.recent;
        div()
            .flex()
            .flex_col()
            .px(px(10.))
            .py(px(8.))
            .gap(px(6.))
            .border_b_1()
            .border_color(p.hairline)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(p.text(15.))
                            .child(l.pick("通知中心", "Notifications")),
                    )
                    .when(!recent.is_empty(), |row| {
                        row.child(
                            icon_button(&p)
                                .id("clear-notices")
                                .child(l.pick("清空", "Clear"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.workspace.notices.recent.clear();
                                    a.workspace.notices.mark_read();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .when(recent.is_empty(), |b| {
                b.child(
                    div()
                        .py(px(18.))
                        .flex()
                        .justify_center()
                        .child(note(&p, l.pick("暂无通知", "No notifications"))),
                )
            })
            .children(recent.iter().take(5).map(|(level, message, time)| {
                let color = match level {
                    NoticeLevel::Error => p.danger,
                    NoticeLevel::Warning => p.warning,
                    NoticeLevel::Success => p.success,
                    NoticeLevel::Info => p.ai,
                };
                div()
                    .py(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_color(color)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(label(*level, l)),
                            )
                            .child(note(&p, time.clone())),
                    )
                    .child(div().w_full().truncate().child(message.clone()))
            }))
    }

    pub(crate) fn notification_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let ui = &self.config.ui;
        let state = &self.workspace.notices;
        macro_rules! option {
            ($field:ident,$value:expr,$title:expr,$detail:expr) => {
                switch(&p, stringify!($field), $title, $detail, $value).on_click(cx.listener(
                    |a, _: &ClickEvent, _, cx| {
                        a.config.ui.$field = !a.config.ui.$field;
                        a.persist_config();
                        cx.notify();
                    },
                ))
            };
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(4.))
            .child(self.alert_settings(cx))
            .child(option!(
                desktop_notifications,
                ui.desktop_notifications,
                l.pick("桌面通知", "Desktop notifications"),
                l.pick(
                    "窗口最小化或隐藏时发送，仅显示结果，隐藏会话内容。",
                    "When minimized or hidden, show outcomes without chat content."
                )
            ))
            .child(option!(
                mute_notifications,
                !ui.mute_notifications,
                l.pick("通知提示音", "Notification sound"),
                l.pick(
                    "随桌面通知播放，音量和免打扰由系统控制。",
                    "Plays with desktop alerts. System sound and focus settings apply."
                )
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .py(px(6.))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("test-sound")
                            .child(Icon::Bell.tinted(15., p.fg_muted))
                            .child(l.pick("试听提示音", "Test sound"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.desktop_alert(
                                    l.pick("这是一条提示音测试通知。", "Notification sound test."),
                                    true,
                                    true,
                                    cx,
                                )
                            })),
                    )
                    .when(state.test_sent && !state.delivery_error, |row| {
                        row.child(note(
                            &p,
                            l.pick("测试通知已提交给系统。", "Test sent to the system."),
                        ))
                    })
                    .when(state.delivery_error, |row| {
                        row.child(note(
                            &p,
                            l.pick(
                                "系统未接受通知，请检查通知权限。",
                                "Check system notification permissions.",
                            ),
                        ))
                    }),
            )
            .child(option!(
                hide_banners,
                !ui.hide_banners,
                l.pick("应用内横幅", "In-app banners"),
                l.pick(
                    "在右上角短暂显示通知。",
                    "Show short banners in the top right."
                )
            ))
            .child(option!(
                hide_success,
                !ui.hide_success,
                l.pick("任务完成", "Success"),
                l.pick("任务成功后提醒。", "Notify when a task completes.")
            ))
            .child(option!(
                hide_errors,
                !ui.hide_errors,
                l.pick("失败与警告", "Errors and warnings"),
                l.pick(
                    "操作失败或出现警告时提醒。",
                    "Notify on failures and warnings."
                )
            ))
            .child(option!(
                hide_task_badge,
                !ui.hide_task_badge,
                l.pick("任务计数", "Task count"),
                l.pick(
                    "在顶栏显示运行中的任务数量。",
                    "Show active tasks in the title bar."
                )
            ))
            .child(
                div()
                    .py(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(l.pick("最近通知", "Recent notifications")),
            )
            .when(state.recent.is_empty(), |b| {
                b.child(note(&p, l.pick("暂无通知", "No notifications")))
            })
            .children(state.recent.iter().map(|(level, message, time)| {
                div()
                    .py(px(8.))
                    .flex()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(note(&p, time.clone()))
                    .child(label(*level, l))
                    .child(div().flex_1().min_w(px(0.)).child(message.clone()))
            }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_outcome_filters() {
        let mut ui = UiConfig {
            hide_success: true,
            ..Default::default()
        };
        assert!(!enabled(&ui, NoticeLevel::Success));
        assert!(enabled(&ui, NoticeLevel::Error));
        ui.hide_errors = true;
        assert!(!enabled(&ui, NoticeLevel::Warning));
        assert!(enabled(&ui, NoticeLevel::Info));
    }
}
