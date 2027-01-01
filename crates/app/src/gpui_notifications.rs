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

#[cfg(windows)]
mod desktop;
mod destination;
pub(crate) use destination::Destination;
#[derive(Default)]
pub(crate) struct NoticeUi {
    pub unread: usize,
    pub current_chat: std::collections::HashSet<rust_ops_common::ids::TaskId>,
    pub reported: std::collections::HashSet<rust_ops_common::ids::TaskId>,
    recent: VecDeque<(NoticeLevel, String, String, Destination)>,
    targets: destination::Targets,
    banner_target: Destination,
    inactive: bool,
    pub(crate) focused_task: Option<rust_ops_common::ids::TaskId>,
    banner: Option<(NoticeLevel, String)>,
    timer: Option<gpui::Task<()>>,
    expanded: bool,
    hovering: bool,
    serial: usize,
    #[cfg(not(windows))]
    last_desktop: Option<(Instant, NoticeLevel)>,
    #[cfg(windows)]
    desktop: desktop::Slot,
    pub(crate) hidden: bool,
    last_seen: Option<Instant>,
    delivery_error: bool,
    test_sent: bool,
}
impl NoticeUi {
    pub fn mark_read(&mut self) {
        self.unread = 0;
        self.clear_banner();
    }
    fn clear_banner(&mut self) {
        self.hovering = false;
        self.expanded = false;
        self.banner = None;
        self.timer = None;
    }
}

// Keep the original redacted message intact for history and clipboard.
fn preview(message: &str) -> (&str, bool) {
    let mut breaks = 0;
    for (i, (offset, c)) in message.char_indices().enumerate() {
        if c == '\n' {
            breaks += 1;
        }
        if i == 130 || breaks >= 4 {
            return (message[..offset].trim_end(), true);
        }
    }
    (message, false)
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

#[cfg(target_os = "macos")]
fn native_alert(body: &str, sound: bool) -> bool {
    let mut notification = notify_rust::Notification::new();
    notification.summary("Airlock").body(body);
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
    pub(crate) fn set_work_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.workspace.notices.hidden == hidden {
            return;
        }
        self.workspace.notices.hidden = hidden;
        if hidden {
            self.workspace.notices.clear_banner();
            #[cfg(windows)]
            self.remind_pending_reviews(cx);
        } else {
            if self.settings_open && self.settings_tab == SettingsTab::Notifications {
                self.workspace.notices.mark_read()
            }
            self.sample_tick(cx);
            cx.notify();
        }
    }
    pub(crate) fn watch_notification_visibility(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(260))
                .await;
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        #[cfg(windows)]
        self.watch_desktop_notices(window, cx);
        self.workspace.notices.hidden = !window.visibility().is_visible();
        self.workspace.notices.inactive = !window.is_window_active();
        cx.observe_window_activation(window, |app, w, _| {
            app.workspace.notices.inactive = !w.is_window_active();
        })
        .detach();
        cx.observe_window_visibility(window, |app, _, visibility, cx| {
            app.set_work_hidden(!visibility.is_visible(), cx);
        })
        .detach();
    }

    #[cfg(not(windows))]
    fn desktop_alert(
        &mut self,
        level: NoticeLevel,
        test: bool,
        target: Destination,
        cx: &mut Context<Self>,
    ) {
        let sound = test || !self.config.ui.mute_notifications;
        let body = if test {
            self.lang()
                .pick("这是一条提示音测试通知。", "Notification sound test.")
        } else {
            target.toast(self.lang(), level)
        };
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

    fn dismiss_after(&mut self, seconds: u64, cx: &mut Context<Self>) {
        let state = &mut self.workspace.notices;
        state.timer = None;
        if state.hovering || state.expanded || state.banner.is_none() {
            return;
        }
        let delay = cx.background_executor().timer(Duration::from_secs(seconds));
        state.timer = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |app, cx| {
                app.workspace.notices.banner = None;
                cx.notify();
            });
        }));
    }

    pub(crate) fn accept_notice(&mut self, envelope: &EventEnvelope, cx: &mut Context<Self>) {
        let l = self.lang();
        use rust_ops_common::events::ServerConnectionState as State;
        if let AppEvent::ChatCompleted {
            session_id,
            message_id,
            outcome,
        } = &envelope.event
        {
            self.track_reply(*session_id, *message_id, outcome);
            return;
        }
        let target = self.workspace.notices.targets.take(envelope);
        let (level, message) = match &envelope.event {
            AppEvent::ServerState { server_id, state }
                if self.workspace.native.health.is_reconnecting(*server_id) =>
            {
                match state {
                    State::Failed { message } => (
                        NoticeLevel::Error,
                        format!(
                            "{} · {}",
                            l.pick(
                                "自动重连失败，请检查连接设置",
                                "Reconnect failed. Check connection settings"
                            ),
                            redact_str(message)
                        ),
                    ),
                    State::HostKeyUnknown { .. } | State::HostKeyChanged { .. } => (
                        NoticeLevel::Warning,
                        l.pick(
                            "重连已暂停，请先核对服务器指纹",
                            "Reconnect paused. Verify the host key.",
                        )
                        .into(),
                    ),
                    State::Connected { .. } => (
                        NoticeLevel::Success,
                        l.pick("已重新连接服务器", "Server reconnected").into(),
                    ),
                    _ => return,
                }
            }
            AppEvent::Notice { level, message } => (*level, redact_str(message)),
            AppEvent::ServerState {
                server_id,
                state: rust_ops_common::events::ServerConnectionState::Connected { .. },
            } if self.selected_server != Some(*server_id) || self.workspace.notices.hidden => (
                NoticeLevel::Success,
                l.pick("服务器连接成功", "Connected").to_owned(),
            ),
            AppEvent::TaskFinished { task_id, outcome } => {
                let foreground = self.workspace.notices.current_chat.remove(task_id);
                if self.workspace.notices.reported.remove(task_id) {
                    return;
                }
                if foreground
                    && !target.decision()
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
                    TaskOutcome::Succeeded if target.decision() => (
                        NoticeLevel::Warning,
                        l.pick("任务等待你的答复", "A task needs your input").into(),
                    ),
                    TaskOutcome::Succeeded => match target {
                        Destination::Review(_, _, finish) => (
                            if finish == crate::gpui_chat::progress::Finish::MixedChecks {
                                NoticeLevel::Info
                            } else {
                                NoticeLevel::Warning
                            },
                            format!("{title} · {}", finish.label(l)),
                        ),
                        _ => (NoticeLevel::Success, title),
                    },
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
        if state
            .last_seen
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
            && state
                .recent
                .front()
                .is_some_and(|(l, m, _, dest)| *l == level && m == &message && *dest == target)
        {
            return;
        }
        state.last_seen = Some(Instant::now());
        state
            .recent
            .push_front((level, message.clone(), stamp, target));
        state.recent.truncate(50);
        if !target.allowed(ui, level) || reading && !state.hidden && !state.inactive {
            return;
        }
        state.unread = (state.unread + 1).min(50);
        let show_banner = !ui.hide_banners
            && !state.hidden
            && !state.banner.as_ref().is_some_and(|(old, _)| {
                state.expanded
                    || state.hovering
                    || matches!(old, NoticeLevel::Warning | NoticeLevel::Error)
                        && !matches!(level, NoticeLevel::Error | NoticeLevel::Warning)
            });
        if show_banner {
            state.banner = Some((level, message));
            state.banner_target = target;
            state.serial = state.serial.wrapping_add(1);
            state.expanded = false;
            state.hovering = false;
        }
        // Only the typed destination and severity may leave the main window.
        if ui.desktop_notifications
            && (state.hidden || (target.decision() && state.inactive))
            && level != NoticeLevel::Info
        {
            #[cfg(windows)]
            self.desktop_alert(level, false, target, cx);
            #[cfg(not(windows))]
            if target.decision()
                || state.last_desktop.is_none_or(|(when, last)| {
                    when.elapsed() >= Duration::from_secs(2)
                        || (level == NoticeLevel::Error && last != level)
                })
            {
                state.last_desktop = Some((Instant::now(), level));
                self.desktop_alert(level, false, target, cx);
            }
        }
        if show_banner {
            self.dismiss_after(
                if matches!(level, NoticeLevel::Error | NoticeLevel::Warning) {
                    9
                } else {
                    5
                },
                cx,
            );
        }
    }

    fn copy_notice(&self, id: impl Into<gpui::ElementId>, message: &str) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let copy = l.pick("复制完整通知", "Copy full notification");
        let copied = l.pick("已复制", "Copied");
        div()
            .id(gpui::ElementId::NamedChild(id.into().into(), "wrap".into()))
            .aria_label(copy)
            .tooltip(crate::gpui_chrome::hint(&p, copy))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(rust_ops_ui::motion::CopyActionButton::icon_only(
                gpui::SharedString::from(format!("notice-copy-{}", message.len())),
                message.to_owned(),
                copied,
                14.,
                &p,
                self.config.ui.interface_motion,
            ))
            .into_any_element()
    }

    pub(crate) fn banner_covers_browser(&self) -> bool {
        !self.config.ui.hide_banners
            && self.workspace.notices.banner.is_some()
            && self.workspace.native.browser.narrow_left_margin()
    }
    pub(crate) fn notice_banner(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.workspace.notices;
        let (level, message) = state.banner.as_ref()?;
        let target = state.banner_target;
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
        let (summary, long) = preview(message);
        let body = if long && !state.expanded {
            format!("{summary}…")
        } else {
            message.clone()
        };
        // A failed send can open the provider dialog at the same time as the
        // banner. Never put the notification over the dialog's close button.
        let top = if self.settings_open {
            let (_, dialog_height, _) = crate::preferences::dialog_size(width, height);
            (height - dialog_height) * 0.5 + 56.
        } else {
            51.
        };
        let right = self
            .workspace
            .native
            .browser
            .visible_bounds()
            .filter(|b| f32::from(b.origin.x) > 280.)
            .map_or(16., |b| (width - f32::from(b.origin.x)).max(0.) + 16.);
        let close = l.pick("关闭通知", "Dismiss notification");
        let motion = self.motion_enabled(cx);
        let banner_card = div()
            .id("notice-banner")
            .w(px((width - right - 16.).clamp(0., 386.)))
            .occlude()
            .px(px(14.))
            .pt(px(9.))
            .pb(px(13.))
            .rounded(px(11.))
            .shadow_lg()
            .border_1()
            .border_color(p.line)
            .bg(p.surface1)
            .flex()
            .flex_col()
            .gap(px(3.))
            .on_hover(cx.listener(|a, over: &bool, _, cx| {
                a.workspace.notices.hovering = *over;
                a.dismiss_after(4, cx);
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(Icon::Bell.tinted(16., color))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(label(*level, l)),
                    )
                    .child(self.copy_notice("copy-banner", message))
                    .child(
                        icon_button(&p)
                            .id("dismiss-notice")
                            .motion_icon(Icon::Close, 14., p.icon())
                            .aria_label(close)
                            .tooltip(crate::gpui_chrome::hint(&p, close))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                let state = &mut a.workspace.notices;
                                state.banner = None;
                                state.timer = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id(("notice-details", state.serial))
                    .w_full()
                    .pl(px(23.))
                    .max_h(px((height * 0.4).clamp(100., 320.)))
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .text_size(p.text(13.))
                    .line_height(p.text(21.))
                    .text_color(p.fg)
                    .child(body)
                    .when(!state.expanded && (long || !self.settings_open), |view| {
                        view.cursor_pointer().on_click(cx.listener(
                            move |a, event: &ClickEvent, w, cx| {
                                if long {
                                    a.workspace.notices.expanded = true;
                                    a.dismiss_after(5, cx);
                                    cx.notify();
                                } else {
                                    if target == Destination::Inbox {
                                        a.open_notice_menu(event.position(), cx)
                                    } else {
                                        a.open_notice_target(target, w, cx)
                                    }
                                }
                            },
                        ))
                    }),
            )
            .when(long, |b| {
                b.child(
                    div().flex().pl(px(23.)).pt(px(4.)).child(
                        div()
                            .id("toggle-notice")
                            .cursor_pointer()
                            .text_size(p.text(12.))
                            .text_color(p.ai)
                            .child(if state.expanded {
                                l.pick("收起", "Show less")
                            } else {
                                l.pick("展开全文", "Show more")
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                let n = &mut a.workspace.notices;
                                n.expanded = !n.expanded;
                                a.dismiss_after(5, cx);
                                cx.notify();
                            })),
                    ),
                )
            });
        Some(
            div()
                .absolute()
                .top(px(top))
                .right(px(right))
                .child(rust_ops_ui::motion::enter_slide(
                    ("notice-banner-enter", state.serial),
                    0.,
                    -10.,
                    rust_ops_ui::motion::NORMAL,
                    motion,
                    div().child(banner_card),
                ))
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
                                .gap(px(4.))
                                .child(Icon::Eraser.tinted(14., p.fg_muted))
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
            .child(
                div()
                    .id("notice-history")
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .children(recent.iter().enumerate().map(
                        |(i, (level, message, time, target))| {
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
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(note(&p, time.clone()))
                                                .child(self.jump_to_notice(i, *target, cx))
                                                .child(
                                                    self.copy_notice(("copy-notice", i), message),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .whitespace_normal()
                                        .text_size(p.text(13.))
                                        .line_height(p.text(20.))
                                        .child(message.clone()),
                                )
                        },
                    )),
            )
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
                        if a.config.ui.hide_banners {
                            a.workspace.notices.clear_banner();
                        }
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
                    "最小化或隐藏时显示任务结果，等待确认时也可在后台提醒，不显示会话内容。",
                    "Show outcomes while minimized or hidden and decisions in the background, without chat content."
                )
            ))
            .child(option!(
                mute_notifications,
                !ui.mute_notifications,
                l.pick("通知提示音", "Notification sound"),
                l.pick(
                    "显示桌面通知时播放提示音。",
                    "Play a sound with desktop notifications."
                )
            ))
            .map(|page| {
                #[cfg(windows)]
                let page = page.child(self.desktop_notice_options(cx));
                page
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .items_center()
                    .py(px(6.))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("test-sound")
                            .child(Icon::Bell.tinted(14., p.fg_muted))
                            .child(if cfg!(windows) { l.pick("预览桌面通知", "Preview desktop alert") } else { l.pick("试听提示音", "Test sound") })
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.desktop_alert(NoticeLevel::Success, true, Destination::Inbox, cx)
                            })),
                    )
                    .when(!cfg!(windows) && state.test_sent && !state.delivery_error, |row| {
                        row.child(note(
                            &p,
                            l.pick("测试通知已提交给系统。", "Test sent to the system."),
                        ))
                    })
                    .when(state.delivery_error, |row| {
                        row.child(note(
                            &p,
                            if cfg!(windows) {
                                l.pick("通知窗口未能打开，可在下方查看最近通知。", "Could not open the alert. See recent notifications below.")
                            } else { l.pick(
                                "系统未接受通知，请检查通知权限。",
                                "Check system notification permissions.",
                            ) },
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
            .child(switch(&p,"review-alerts",l.pick("需要确认或答复","Approvals and questions"),l.pick("独立提醒审批和待答问题。启用桌面通知后，窗口不在前台时点击通知可回到对应对话。","Get separate alerts for approvals and questions. Desktop notifications open the conversation when Airlock is in the background."), !ui.work.quiet_review).on_click(cx.listener(|a,_:&ClickEvent,_,cx|{
                let work=&mut a.config.ui.work;
                work.quiet_review=!work.quiet_review;
                if work.quiet_review && a.workspace.notices.banner_target.decision(){a.workspace.notices.clear_banner()}
                a.persist_config();
                cx.notify()
            })))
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
            .children(
                state
                    .recent
                    .iter()
                    .enumerate()
                    .map(|(i, (level, message, time,target))| {
                        div()
                            .py(px(8.))
                            .flex()
                            .gap(px(12.))
                            .border_b_1()
                            .border_color(p.hairline)
                            .child(note(&p, time.clone()))
                            .child(label(*level, l))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .whitespace_normal()
                                    .line_height(p.text(21.))
                                    .child(message.clone()),
                            )
                            .child(self.jump_to_notice(i,*target,cx))
                            .child(self.copy_notice(("settings-copy-notice", i), message))
                    }),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_only_shortens_long_banners() {
        let short = "还没有配置 AI 模型，请先在设置 → 模型与供应商中添加。";
        assert_eq!(preview(short), (short, false));
        let long = "通知".repeat(90);
        assert_eq!(preview(&long), (&long[..390], true));
        assert_eq!(preview("1\n2\n3\n4\n5"), ("1\n2\n3\n4", true));
    }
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
