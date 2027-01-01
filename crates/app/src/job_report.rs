//! Read-only presentation shared by the latest result and archived runs.
use super::*;
use gpui::{relative, Div, Rgba};
use rust_ops_ui::theme::{mono_font, Language};
#[path = "inspection_data.rs"]
mod data;
use data::Inspection;

#[derive(Default)]
pub(super) struct View {
    raw: bool,
    mounts: bool,
    processes: bool,
}

fn bar(p: &OpsPalette, fraction: f32, ink: Rgba) -> Div {
    div().w_full().h(px(6.)).rounded_full().bg(p.line).child(
        div()
            .h_full()
            .rounded_full()
            .w(relative(fraction.clamp(0., 1.)))
            .bg(ink),
    )
}
fn group(p: &OpsPalette, icon: Icon, title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(12.))
        .p(px(14.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.line)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon.symbol(16., p.accent))
                .child(title),
        )
}
fn metric(p: &OpsPalette, label: &'static str, value: String, color: Rgba) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(14.))
        .py(px(10.))
        .bg(p.surface2)
        .rounded(px(8.))
        .child(
            div()
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(p.text(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(value),
        )
}
fn metrics(p: &OpsPalette, l: Language, r: &Inspection, wide: bool) -> Div {
    let mut row = div().flex().gap(px(8.)).when(!wide, |d| d.flex_col());
    if r.security {
        let count = |label, v: Option<u32>| {
            metric(
                p,
                label,
                v.map_or_else(|| l.pick("未采集", "N/A").to_owned(), |n| n.to_string()),
                match v {
                    Some(0) => p.fg,
                    Some(_) => p.warning,
                    None => p.fg_subtle,
                },
            )
        };
        let pair = || div().flex_1().min_w_0().flex().gap(px(8.));
        row = row
            .child(
                pair()
                    .child(count(
                        l.pick("SSH 失败 · 近 15 分钟", "SSH failures · 15 min"),
                        r.ssh,
                    ))
                    .child(count("HTTP 5xx", r.web.map(|w| w[0]))),
            )
            .child(
                pair()
                    .child(count("HTTP 401 / 403", r.web.map(|w| w[1])))
                    .child(count(
                        l.pick("疑似异常参数", "Suspect parameters"),
                        r.web.map(|w| w[2]),
                    )),
            );
    } else if let Some((used, total, available)) = &r.memory {
        row = row
            .child(metric(
                p,
                l.pick("已用内存", "Used memory"),
                used.clone(),
                p.accent,
            ))
            .child(metric(
                p,
                l.pick("可用内存", "Available memory"),
                available.clone(),
                p.fg,
            ))
            .child(metric(
                p,
                l.pick("总内存", "Total memory"),
                total.clone(),
                p.fg,
            ));
    }
    row
}
fn system(p: &OpsPalette, l: Language, r: &Inspection) -> Div {
    let mut panel = group(p, Icon::Gauge, l.pick("平均负载", "Load average"));
    if let Some(loads) = r.load {
        let peak = loads.into_iter().fold(1.0_f32, f32::max);
        for (period, n) in [1, 5, 15].into_iter().zip(loads) {
            panel = panel.child(
                div()
                    .flex()
                    .gap(px(10.))
                    .items_center()
                    .child(
                        div()
                            .w(p.text(54.))
                            .text_color(p.fg_muted)
                            .child(format!("{period} {}", l.pick("分钟", "min"))),
                    )
                    .child(div().flex_1().child(bar(p, n / peak, p.accent)))
                    .child(
                        div()
                            .w(p.text(48.))
                            .text_right()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{n:.2}")),
                    ),
            );
        }
        panel = panel.child(
            div()
                .text_color(p.fg_subtle)
                .text_size(p.text(11.))
                .child(format!("{} 0 – {peak:.2}", l.pick("负载刻度", "Scale"))),
        );
    } else {
        panel = panel.child(l.pick("未采集", "Unavailable"))
    }
    if let Some(label) = &r.uptime {
        let label = if l == Language::En {
            label.clone()
        } else {
            label
                .replace(" days", " 天")
                .replace(" day", " 天")
                .replace(" users", " 个会话")
                .replace(" user", " 个会话")
                .replace(" min", " 分钟")
        };
        panel = panel.child(
            div()
                .border_t_1()
                .border_color(p.hairline)
                .pt(px(9.))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(format!("{} {label}", l.pick("已运行", "Up"))),
        );
    }
    panel
}
impl DesktopApp {
    pub(super) fn inspection_report(
        &self,
        text: &str,
        width: f32,
        allow_charts: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let l = self.lang();
        let v = &self.workspace.native.jobs.report_view;
        let mut body = div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(10.))
            .text_size(p.text(13.));
        let sample = allow_charts.then(|| Inspection::parse(text)).flatten();
        if let Some(r) = &sample {
            let wide = width >= 690. * p.scale;
            if !r.failed.is_empty() {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .bg(Rgba {
                            a: 0.07,
                            ..p.danger
                        })
                        .rounded(px(8.))
                        .p(px(12.))
                        .text_color(p.danger)
                        .child(Icon::Info.symbol(16., p.danger))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                            "{} {}",
                            r.failed.len(),
                            l.pick("项服务异常", "failed units")
                        )))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .font(mono_font())
                                .child(r.failed.join("  ·  ")),
                        ),
                );
            }
            if r.partial {
                body = body.child(div().text_color(p.warning).child(l.pick(
                    "部分指标未采集或无法识别，请查看原始报告。",
                    "Some readings are unavailable. See the raw report.",
                )));
            }
            body = body.child(metrics(&p, l, r, wide));
            if r.security {
                body = body.child(div().text_color(p.fg_subtle).text_size(p.text(12.)).child(
                    if r.web.is_none() {
                        l.pick("Web 请求日志未取得有效样本", "No usable web log sample")
                    } else {
                        l.pick(
                            "Web 统计范围为最近最多 3,000 条访问日志",
                            "Web metrics cover up to 3,000 recent requests",
                        )
                    },
                ));
            }
            let mut disks = group(&p, Icon::Disk, l.pick("磁盘使用率", "Disk usage")).flex_1();
            let overlay =
                |d: &data::Disk| d.device == "overlay" && d.mount != "/" && d.percent < 90;
            let count = r.disks.iter().filter(|d| overlay(d)).count();
            for d in r.disks.iter().filter(|d| v.mounts || !overlay(d)) {
                let color = if d.percent >= 90 { p.danger } else { p.accent };
                disks =
                    disks.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(d.mount.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(p.text(12.))
                                            .text_color(p.fg_muted)
                                            .child(format!("{} / {}", d.used, d.total)),
                                    )
                                    .child(
                                        div()
                                            .text_color(color)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(format!("{}%", d.percent)),
                                    ),
                            )
                            .child(bar(&p, d.percent as f32 / 100., color))
                            .child(div().text_color(p.fg_muted).text_size(p.text(12.)).child(
                                format!("{}   ·   {} {}", d.device, l.pick("可用", "Free"), d.free),
                            )),
                    );
            }
            if r.disks.is_empty() {
                disks = disks.child(l.pick("未采集", "Unavailable"))
            }
            if count > 0 {
                disks = disks.child(
                    button(&p, ButtonKind::Ghost)
                        .id("report-mounts")
                        .child(if v.mounts {
                            l.pick("收起容器挂载", "Hide overlay mounts").into()
                        } else {
                            format!(
                                "{} ({count})",
                                l.pick("展开容器挂载", "Show overlay mounts")
                            )
                        })
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            let v = &mut a.workspace.native.jobs.report_view;
                            v.mounts = !v.mounts;
                            cx.notify()
                        })),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .gap(px(10.))
                    .when(!wide, |d| d.flex_col())
                    .child(system(&p, l, r).when(wide, |d| d.w(relative(0.36)).flex_none()))
                    .child(disks),
            );
            if !r.processes.is_empty() {
                let mut procs = group(&p, Icon::ServiceUnit, l.pick("进程占用", "Processes"));
                for (name, cpu, mem) in r.processes.iter().take(if v.processes { 12 } else { 3 }) {
                    procs = procs.child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .items_center()
                            .child(div().flex_1().truncate().child(name.clone()))
                            .child(div().w(p.text(96.)).child(format!("CPU  {cpu}%")))
                            .child(div().w(p.text(92.)).child(format!("MEM  {mem}%"))),
                    );
                }
                if r.processes.len() > 3 {
                    procs = procs.child(
                        button(&p, ButtonKind::Ghost)
                            .id("report-processes")
                            .child(if v.processes {
                                l.pick("收起", "Collapse")
                            } else {
                                l.pick("展开更多进程", "Show more processes")
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                let v = &mut a.workspace.native.jobs.report_view;
                                v.processes = !v.processes;
                                cx.notify()
                            })),
                    )
                }
                body = body.child(procs);
            }
        }
        let raw = text.to_owned();
        let mut tools = div().flex().items_center().flex_wrap().gap(px(6.));
        if sample.is_some() {
            tools = tools.child(
                button(&p, ButtonKind::Ghost)
                    .id("report-raw")
                    .child(Icon::Terminal.symbol(14., p.fg_muted))
                    .child(if v.raw {
                        l.pick("收起原文", "Hide raw report")
                    } else {
                        l.pick("原始报告", "Raw report")
                    })
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        let v = &mut a.workspace.native.jobs.report_view;
                        v.raw = !v.raw;
                        cx.notify()
                    })),
            );
        }
        body = body.child(
            tools.child(
                button(&p, ButtonKind::Ghost)
                    .id("report-copy")
                    .child(Icon::Copy.symbol(14., p.fg_muted))
                    .child(l.pick("复制报告", "Copy report"))
                    .on_click(move |_: &ClickEvent, _, cx: &mut gpui::App| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(raw.clone()))
                    }),
            ),
        );
        if v.raw || sample.is_none() {
            body = body.child(
                div()
                    .id("inspection-source")
                    .max_h(px(350.))
                    .overflow_y_scroll()
                    .p(px(12.))
                    .rounded_md()
                    .bg(p.surface2)
                    .line_height(relative(1.6))
                    .when(sample.is_some(), |d| d.font(mono_font()))
                    .child(
                        gpui_kit::base::SelectableText::new("report-source", text.to_owned())
                            .in_paint_order(),
                    ),
            );
        }
        body
    }
}
