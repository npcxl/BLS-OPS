use super::{panel::*, DesktopApp, Detail, Monitor, Reading};
use crate::gpui_chrome::hint;
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, FontWeight};
use rust_ops_common::ids::ServerId;
use rust_ops_ui::{
    theme::{Language, OpsPalette},
    widgets::{button, progress_bar, ButtonKind},
};

fn is_virtual_mount(d: &super::model::DiskMetrics) -> bool {
    matches!(
        d.filesystem.as_str(),
        "overlay" | "tmpfs" | "devtmpfs" | "squashfs"
    ) || d.mount_point.starts_with("/var/lib/docker/")
        || d.mount_point.starts_with("/run/docker/")
        || d.mount_point.starts_with("/var/lib/containerd/")
}

fn disk_rows(
    p: &OpsPalette,
    l: Language,
    r: &Reading,
    limit: usize,
    show_all: bool,
) -> (Vec<Div>, usize) {
    let real: Vec<_> = r.disks.iter().filter(|d| !is_virtual_mount(d)).collect();
    let use_all = show_all || real.is_empty();
    let source: Vec<_> = if use_all {
        r.disks.iter().collect()
    } else {
        real
    };
    let hidden_virtual = if use_all {
        0
    } else {
        r.disks.len().saturating_sub(source.len())
    };
    let rows = source
        .into_iter()
        .take(limit)
        .enumerate()
        .map(|(idx, d)| {
            let color = usage(p, d.usage_percent, p.accent);
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .py(px(5.))
                .child(
                    row()
                        .child(
                            div()
                                .id(format!("mount-{idx}"))
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .tooltip(hint(
                                    p,
                                    &format!("{} · {} · {}", d.device, d.filesystem, d.mount_point),
                                ))
                                .font_weight(FontWeight::MEDIUM)
                                .child(d.mount_point.clone()),
                        )
                        .child(caption(p).child(d.filesystem.clone()))
                        .child(
                            div()
                                .text_color(color)
                                .child(format!("{:.0}%", d.usage_percent)),
                        ),
                )
                .child(progress_bar(p, d.usage_percent as f32 / 100., color))
                .child(
                    row()
                        .justify_between()
                        .child(caption(p).child(format!(
                            "{} / {}",
                            size(d.used as f64),
                            size(d.total as f64)
                        )))
                        .child(caption(p).child(format!(
                            "{} {}",
                            l.pick("可用", "Free"),
                            size(d.available as f64)
                        ))),
                )
        })
        .collect();
    (rows, hidden_virtual)
}

fn network_rows(p: &OpsPalette, l: Language, r: &Reading, limit: usize) -> Vec<Div> {
    r.network
        .iter()
        .take(limit)
        .map(|n| {
            let [a, b] = colors(p);
            let speed = |v: Option<f64>| v.map_or_else(|| "—".into(), rate);
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .py(px(5.))
                .child(
                    row()
                        .flex_wrap()
                        .gap(px(12.))
                        .child(
                            div()
                                .min_w(px(0.))
                                .flex_1()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(n.name.clone()),
                        )
                        .child(
                            div()
                                .text_color(a)
                                .child(format!("↓ {}", speed(n.speed.map(|s| s.0)))),
                        )
                        .child(
                            div()
                                .text_color(b)
                                .child(format!("↑ {}", speed(n.speed.map(|s| s.1)))),
                        ),
                )
                .child(caption(p).child(format!(
                    "{} {}   ·   {} {}",
                    l.pick("累计接收", "Received"),
                    size(n.bytes.received as f64),
                    l.pick("累计发送", "Sent"),
                    size(n.bytes.transmitted as f64)
                )))
        })
        .collect()
}

fn process_rows(p: &OpsPalette, l: Language, r: &Reading, m: &Monitor, limit: usize) -> Vec<Div> {
    let mut list: Vec<_> = r.processes.iter().collect();
    if m.by_memory {
        list.sort_by(|a, b| b.memory_percent.total_cmp(&a.memory_percent));
    }
    let col = || div().w(p.text(65.)).text_right().flex_none();
    let mut rows = vec![row()
        .text_color(p.fg_muted)
        .text_size(p.text(12.))
        .child(div().flex_1().child(l.pick("进程 · PID", "Process · PID")))
        .child(col().child("CPU"))
        .child(col().child(l.pick("内存", "Memory")))];
    rows.extend(list.iter().take(limit).map(|v| {
        row()
            .py(px(4.))
            .child(
                div()
                    .id(format!("process-{}", v.pid))
                    .min_w(px(0.))
                    .flex_1()
                    .truncate()
                    .tooltip(hint(
                        p,
                        &format!(
                            "{} · {} · {} · {}",
                            v.command, v.user, v.status, v.started_at
                        ),
                    ))
                    .child(format!("{} · {}", v.command, v.pid)),
            )
            .child(
                col()
                    .text_color(usage(p, v.cpu_percent, p.fg))
                    .child(percent(Some(v.cpu_percent))),
            )
            .child(col().child(percent(Some(v.memory_percent))))
    }));
    rows
}

impl DesktopApp {
    pub(super) fn monitor_details(
        &self,
        id: ServerId,
        m: &Monitor,
        r: &Reading,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let l = self.lang();
        let tab = |kind: Detail, name: &'static str| {
            button(&p, ButtonKind::Ghost)
                .id(format!("details-{kind:?}"))
                .px(px(8.))
                .when(kind == m.detail, |d| {
                    d.bg(p.active)
                        .text_color(p.accent)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .child(name)
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if let Some(m) = a.workspace.native.data.monitors.get_mut(&id) {
                        m.detail = kind;
                        m.more = false;
                        if kind == Detail::Network {
                            m.traffic = true;
                        }
                        cx.notify()
                    }
                }))
        };
        let limit = if m.more { usize::MAX } else { 5 };
        let (count, rows, hidden_virtual) = match m.detail {
            Detail::Disk => {
                let (rows, hidden) = disk_rows(&p, l, r, limit, m.more);
                (r.disks.len(), rows, hidden)
            }
            Detail::Network => (r.network.len(), network_rows(&p, l, r, limit), 0),
            Detail::Processes => (r.processes.len(), process_rows(&p, l, r, m, limit), 0),
        };
        let swap = r.memory.as_ref().filter(|v| v.swap_total > 0);
        card(&p)
            .gap(px(5.))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(2.))
                    .child(tab(Detail::Disk, l.pick("磁盘", "Disks")))
                    .child(tab(Detail::Network, l.pick("网卡", "Network")))
                    .child(tab(Detail::Processes, l.pick("进程", "Processes")))
                    .child(div().flex_1())
                    .when(m.detail == Detail::Processes, |d| {
                        d.child(
                            button(&p, ButtonKind::Ghost)
                                .id("process-sort")
                                .px(px(6.))
                                .text_size(p.text(12.))
                                .child(if m.by_memory {
                                    l.pick("内存 ↓", "Memory ↓")
                                } else {
                                    "CPU ↓"
                                })
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if let Some(m) = a.workspace.native.data.monitors.get_mut(&id) {
                                        m.by_memory = !m.by_memory;
                                        cx.notify()
                                    }
                                })),
                        )
                    }),
            )
            .child(div().h(px(1.)).bg(p.line))
            .when(count == 0, |d| {
                d.child(caption(&p).child(l.pick("未采集到该项数据", "No data available")))
            })
            .when(
                m.detail == Detail::Processes && count == super::model::PROCESS_LIMIT,
                |d| {
                    d.child(caption(&p).child(l.pick(
                        "采集范围为 CPU 占用最高的 100 个进程",
                        "Sample includes the top 100 processes by CPU",
                    )))
                },
            )
            .when(count > 0, |d| d.children(rows))
            .when(count > 5 || hidden_virtual > 0, |d| {
                d.child(
                    button(&p, ButtonKind::Ghost)
                        .id("monitor-more")
                        .text_color(p.accent)
                        .child(if m.more {
                            l.pick("收起", "Collapse").to_owned()
                        } else if hidden_virtual > 0 {
                            format!(
                                "{} {count}（含 {hidden_virtual} 个虚拟挂载）",
                                l.pick("查看全部", "Show all")
                            )
                        } else {
                            format!("{} {count}", l.pick("查看全部", "Show all"))
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if let Some(m) = a.workspace.native.data.monitors.get_mut(&id) {
                                m.more = !m.more;
                                cx.notify()
                            }
                        })),
                )
            })
            .when_some(swap.filter(|_| m.detail == Detail::Disk), |d, s| {
                d.child(caption(&p).child(format!(
                    "Swap  {} / {}",
                    size(s.swap_used as f64),
                    size(s.swap_total as f64)
                )))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::model::DiskMetrics;

    fn mount(fs: &str, path: &str) -> DiskMetrics {
        DiskMetrics {
            device: "/dev/vda1".into(),
            mount_point: path.into(),
            filesystem: fs.into(),
            total: 100,
            used: 40,
            available: 60,
            usage_percent: 40.,
        }
    }

    #[test]
    fn filters_docker_overlay_and_virtual_mounts_by_default() {
        assert!(!is_virtual_mount(&mount("ext4", "/")));
        assert!(!is_virtual_mount(&mount("xfs", "/data")));
        assert!(is_virtual_mount(&mount(
            "overlay",
            "/var/lib/docker/rootfs/overlayfs/abc123"
        )));
        assert!(is_virtual_mount(&mount("tmpfs", "/run")));
        assert!(is_virtual_mount(&mount(
            "ext4",
            "/var/lib/docker/volumes/v1"
        )));
    }
}
