use super::{DesktopApp, Error, Monitor, Reading, ServerConnectionState as State};
use crate::{gpui_app::AuxTab, gpui_chrome::hint, gpui_picker::Picker};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Div, FontWeight, Rgba};
use rust_ops_common::ids::ServerId;
use rust_ops_ui::{
    icons::Icon,
    theme::{Language, OpsPalette},
    widgets::{button, dot, icon_button, progress_bar, ButtonKind},
};

pub(super) fn row() -> Div {
    div().flex().items_center().min_w(px(0.)).gap(px(6.))
}
pub(super) fn card(p: &OpsPalette) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w(px(0.))
        .border_1()
        .border_color(p.line)
        .rounded(px(8.))
        .bg(p.surface1)
        .p(px(12.))
        .gap(px(8.))
}
pub(super) fn caption(p: &OpsPalette) -> Div {
    div()
        .text_size(p.text(12.))
        .text_color(p.fg_muted)
        .min_w(px(0.))
        .truncate()
}
pub(super) fn usage(p: &OpsPalette, percent: f64, normal: Rgba) -> Rgba {
    if percent >= 90. {
        p.danger
    } else if percent >= 75. {
        p.warning
    } else {
        normal
    }
}
pub(super) fn size(n: f64) -> String {
    let mut v = n;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
        if v < 1024. || unit == "PiB" {
            return if unit == "B" || v >= 100. {
                format!("{v:.0} {unit}")
            } else {
                format!("{v:.1} {unit}")
            };
        }
        v /= 1024.;
    }
    unreachable!()
}
pub(super) fn rate(n: f64) -> String {
    format!("{}/s", size(n))
}
pub(super) fn percent(n: Option<f64>) -> String {
    n.map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
}
pub(super) fn colors(p: &OpsPalette) -> [Rgba; 2] {
    [
        p.accent,
        gpui::rgb(if p.dark { 0x4edcc5 } else { 0x008c79 }),
    ]
}
fn metrics(p: &OpsPalette, l: Language, r: &Reading, width: f32) -> Div {
    let wide = width >= 800. * p.scale;
    let stacked = width < 440. * p.scale || (wide && width < 880. * p.scale);
    let [blue, teal] = colors(p);
    let tile = |label: &'static str,
                icon: Icon,
                value: String,
                sub: String,
                pct: Option<f64>,
                ink: Rgba| {
        let tone = pct.map_or(ink, |v| usage(p, v, ink));
        card(p)
            .flex_1()
            .justify_between()
            .gap(px(5.))
            .py(px(10.))
            .child(
                row()
                    .child(icon.symbol(14., tone))
                    .child(caption(p).child(label)),
            )
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .when(stacked, |v| v.flex_col().items_start().flex_nowrap())
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(p.text(21.))
                            .line_height(p.text(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    )
                    .child(caption(p).child(sub)),
            )
            .child(progress_bar(p, pct.unwrap_or(0.) as f32 / 100., tone))
    };
    let ram = r.memory.as_ref();
    let mem = ram.map(|m| m.usage_percent);
    let disk = r.primary_disk();
    let disk_used = disk.map(|v| v.usage_percent);
    let cores = if r.cores > 0 {
        format!("{} {}", r.cores, l.pick("核", "cores"))
    } else {
        String::new()
    };
    let mem_desc = ram
        .map(|m| format!("{} / {}", size(m.used as f64), size(m.total as f64)))
        .unwrap_or_default();
    let fs = disk
        .map(|d| format!("{} · {}", d.mount_point, size(d.total as f64)))
        .unwrap_or_default();
    let load = r
        .load
        .map(|v| format!("{:.2}", v.0))
        .unwrap_or_else(|| "—".into());
    let load_desc = r
        .load
        .map(|v| format!("5m {:.2}  15m {:.2}", v.1, v.2))
        .unwrap_or_default();
    let pair = || {
        row()
            .w_full()
            .gap(px(9.))
            .items_stretch()
            .when(wide, |s| s.flex_1())
    };
    div()
        .flex()
        .flex_none()
        .gap(px(9.))
        .when(!wide, |d| d.flex_col())
        .child(
            pair()
                .child(tile("CPU", Icon::Pulse, percent(r.cpu), cores, r.cpu, blue))
                .child(tile(
                    l.pick("内存", "Memory"),
                    Icon::Memory,
                    percent(mem),
                    mem_desc,
                    mem,
                    teal,
                )),
        )
        .child(
            pair()
                .child(tile(
                    l.pick("磁盘", "Disk"),
                    Icon::Disk,
                    percent(disk_used),
                    fs,
                    disk_used,
                    blue,
                ))
                .child(tile(
                    l.pick("负载 · 1 分钟", "Load · 1 min"),
                    Icon::Tasks,
                    load,
                    load_desc,
                    r.load
                        .filter(|_| r.cores > 0)
                        .map(|v| v.0 * 100. / r.cores as f64),
                    teal,
                )),
        )
}

impl DesktopApp {
    fn monitor_offline(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .px(px(16.))
            .child(Icon::Pulse.symbol(28., p.fg_muted));
        let Some(server) = self
            .servers
            .iter()
            .find(|s| Some(s.id) == self.selected_server)
        else {
            return body
                .child(l.pick("选择服务器以查看监控", "Select a server to monitor"))
                .child(
                    button(&p, ButtonKind::Primary)
                        .id("monitor-target")
                        .child(l.pick("选择服务器", "Select server"))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.open_picker(Picker::Servers, w, cx)
                        })),
                )
                .into_any_element();
        };
        let id = server.id;
        let body = body.child(
            div()
                .max_w_full()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(server.name.clone()),
        );
        if self.connecting() {
            return body
                .child(crate::gpui_chat::activity_dots(&p, cx.reduce_motion()))
                .child(l.pick("连接后将开始采集", "Monitoring will start when connected"))
                .into_any_element();
        }
        let check = matches!(
            self.server_states.get(&id),
            Some(State::HostKeyChanged { .. } | State::HostKeyUnknown { .. })
        );
        let missing = self.needs_ssh_setup(id);
        let action = if check {
            l.pick("核对主机指纹", "Review host key")
        } else if missing {
            l.pick("配置连接", "Set up connection")
        } else {
            l.pick("连接服务器", "Connect")
        };
        body.child(caption(&p).child(l.pick(
            "SSH 未连接，监控已停止",
            "SSH disconnected · monitoring stopped",
        )))
        .child(
            button(&p, ButtonKind::Primary)
                .id("monitor-connect")
                .child(action)
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                    if a.selected_server != Some(id) || a.connecting() {
                        return;
                    }
                    if check {
                        a.show_inspector(AuxTab::Server, cx)
                    } else if missing {
                        a.edit_server(id, w, cx)
                    } else {
                        a.spawn_connect_server(id, cx)
                    }
                })),
        )
        .into_any_element()
    }
    fn monitor_controls(&self, id: ServerId, m: &Monitor, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let (status, tone) = if m.pending.is_some() {
            (l.pick("采集中", "Sampling"), p.accent)
        } else if m.paused {
            (l.pick("已暂停", "Paused"), p.fg_muted)
        } else if m.error.is_some() {
            (l.pick("采集失败", "Failed"), p.danger)
        } else if m.latest.as_ref().is_some_and(|s| s.incomplete) {
            (l.pick("部分采集", "Partial"), p.warning)
        } else if m.latest.is_none() {
            (l.pick("等待采集", "Waiting"), p.fg_muted)
        } else {
            (l.pick("监控中", "Live"), p.success)
        };
        let interval = m.interval;
        let name = self
            .servers
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let refresh = l.pick("立即刷新", "Refresh now");
        row()
            .w_full()
            .bg(p.content)
            .border_b_1()
            .border_color(p.line)
            .flex_none()
            .px(px(10.))
            .h(px(42.))
            .gap(px(3.))
            .child(
                row()
                    .flex_1()
                    .child(dot(tone))
                    .child(div().text_size(p.text(12.)).truncate().child(status))
                    .child(caption(&p).flex_1().child(name)),
            )
            .child(
                button(&p, ButtonKind::Ghost)
                    .id("monitor-rate")
                    .px(px(7.))
                    .gap(px(4.))
                    .tooltip(hint(&p, l.pick("采集间隔", "Sampling interval")))
                    .child(format!("{} {}", interval, l.pick("秒", "s")))
                    .child(Icon::Down.symbol(10., p.fg_muted))
                    .on_click(cx.listener(move |a, e: &ClickEvent, _, cx| {
                        a.monitor_interval_menu(id, interval, e.position(), cx)
                    })),
            )
            .child(
                button(&p, ButtonKind::Ghost)
                    .id("monitor-pause")
                    .px(px(7.))
                    .child(if m.paused {
                        l.pick("继续", "Resume")
                    } else {
                        l.pick("暂停", "Pause")
                    })
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.monitor_target() != Some(id) {
                            return;
                        }
                        let m = a.workspace.native.data.monitors.entry(id).or_default();
                        m.paused = !m.paused;
                        if !m.paused {
                            a.poll_monitor(true, cx);
                        }
                        cx.notify()
                    })),
            )
            .child(
                icon_button(&p)
                    .id("monitor-now")
                    .tooltip(hint(&p, refresh))
                    .aria_label(refresh)
                    .child(Icon::Refresh.symbol(
                        15.,
                        if m.pending.is_some() {
                            p.fg_subtle
                        } else {
                            p.fg
                        },
                    ))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.monitor_target() == Some(id) {
                            a.poll_monitor(true, cx)
                        }
                    })),
            )
    }
    pub(crate) fn monitor_pane(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let Some(id) = self.monitor_target() else {
            return self.monitor_offline(cx);
        };
        let empty = Monitor::default();
        let m = self
            .workspace
            .native
            .data
            .monitors
            .get(&id)
            .unwrap_or(&empty);
        let mut body = div()
            .id(format!("monitor-scroll-{id}"))
            .min_h(px(0.))
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(12.))
            .gap(px(10.));
        if let Some(error) = &m.error {
            let message = match error {
                Error::Unsupported(os) => format!(
                    "{} · {os}",
                    l.pick("仅支持 Linux，当前系统", "Only Linux is supported")
                ),
                Error::Invalid => l
                    .pick("没有收到有效的资源指标", "No valid metrics returned")
                    .to_owned(),
                Error::Ssh(reason) => reason.clone(),
            };
            body = body.child(
                card(&p)
                    .border_color(p.warning.opacity(0.4))
                    .text_color(p.warning)
                    .text_size(p.text(12.))
                    .child(message)
                    .child(
                        row()
                            .justify_between()
                            .child(caption(&p).flex_1().child(if m.latest.is_some() {
                                l.pick("显示上次成功采集的数据", "Showing last good sample")
                            } else {
                                l.pick("暂时无法采集", "No sample available")
                            }))
                            .child(
                                button(&p, ButtonKind::Secondary)
                                    .id("monitor-retry")
                                    .child(l.pick("重试", "Retry"))
                                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                        if a.monitor_target() == Some(id) {
                                            a.poll_monitor(true, cx)
                                        }
                                    })),
                            ),
                    ),
            );
        }
        if let Some(r) = m.latest.as_ref() {
            let time = m
                .history
                .back()
                .map(|v| v.at.format("%H:%M:%S").to_string())
                .unwrap_or_default();
            let minutes = (r.counters.uptime / 60.) as u64;
            let uptime = if minutes >= 1440 {
                format!("{}d {}h", minutes / 1440, minutes / 60 % 24)
            } else {
                format!("{}h {}m", minutes / 60, minutes % 60)
            };
            let host = if r.host.is_empty() {
                r.kernel.clone()
            } else {
                r.host.clone()
            };
            body = body
                .child(
                    row()
                        .flex_none()
                        .child(Icon::Server.symbol(14., p.fg_muted))
                        .child(
                            caption(&p)
                                .flex_1()
                                .id("monitor-host")
                                .tooltip(hint(&p, &r.kernel))
                                .child(host),
                        )
                        .child(
                            caption(&p)
                                .child(format!("{} {uptime}  ·  {time}", l.pick("已运行", "Up"))),
                        ),
                )
                .child(metrics(&p, l, r, width));
            for gpu in &r.gpus {
                body = body.child(
                    card(&p)
                        .child(
                            row()
                                .justify_between()
                                .child(
                                    caption(&p).child(format!("GPU {} · {}", gpu.index, gpu.name)),
                                )
                                .child(percent(Some(gpu.utilization_percent))),
                        )
                        .child(progress_bar(
                            &p,
                            gpu.utilization_percent as f32 / 100.,
                            p.accent,
                        ))
                        .child(caption(&p).child(format!(
                            "{} / {}   ·   {:.0} °C",
                            size(gpu.memory_used as f64),
                            size(gpu.memory_total as f64),
                            gpu.temperature_c
                        ))),
                );
            }
            body = body
                .child(self.trends(id, m, width, cx))
                .child(self.monitor_details(id, m, r, cx));
        } else if m.error.is_none() {
            body = body.child(
                div()
                    .mt(px(56.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(Icon::Pulse.symbol(26., p.accent))
                    .child(caption(&p).child(if m.paused {
                        l.pick("已暂停采集", "Sampling paused")
                    } else {
                        l.pick("正在采集首组数据…", "Collecting first sample…")
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.))
            .child(self.monitor_controls(id, m, cx))
            .child(body)
            .into_any_element()
    }
}
