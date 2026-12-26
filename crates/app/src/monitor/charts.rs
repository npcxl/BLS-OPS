//! Native GPUI chart over consecutive samples. Keep unknown values out of the
//! series instead of filling gaps with zeroes.
use super::{panel::*, DesktopApp, Monitor, Point};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, FontWeight, Rgba};
use gpui_kit::component::chart::AreaChart;
use rust_ops_common::ids::ServerId;
use rust_ops_ui::{
    theme::{Language, OpsPalette},
    widgets::{button, dot, ButtonKind},
};

impl Point {
    fn pair(&self, network: bool) -> Option<(f64, f64)> {
        if network {
            self.traffic
        } else {
            self.cpu.zip(self.memory)
        }
    }
}

fn legend(p: &OpsPalette, name: &'static str, value: String, ink: Rgba) -> Div {
    row().child(dot(ink)).child(caption(p).child(name)).child(
        div()
            .text_size(p.text(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(value),
    )
}

fn plot(p: &OpsPalette, l: Language, m: &Monitor, network: bool, width: f32) -> Div {
    let [a, b] = colors(p);
    let (first, second) = if network {
        (l.pick("下载", "Down"), l.pick("上传", "Up"))
    } else {
        ("CPU", l.pick("内存", "Memory"))
    };
    let fmt = move |v: f64| if network { rate(v) } else { format!("{v:.1}%") };
    let mut data: Vec<_> = m
        .history
        .iter()
        .rev()
        .map_while(|v| {
            v.pair(network)
                .map(|(x, y)| (v.at.format("%H:%M:%S").to_string(), x, y))
        })
        .collect();
    data.reverse();
    let last = data.last();
    let display = |v: Option<f64>| v.map(fmt).unwrap_or_else(|| "—".into());
    let mut view = div()
        .w_full()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            row()
                .flex_wrap()
                .gap(px(16.))
                .child(legend(p, first, display(last.map(|v| v.1)), a))
                .child(legend(p, second, display(last.map(|v| v.2)), b)),
        );
    if data.len() < 2 {
        let msg = if m.paused {
            l.pick("已暂停采集", "Sampling paused")
        } else if data.is_empty() {
            l.pick("暂无完整读数", "No complete reading yet")
        } else {
            l.pick("下一次采集后显示趋势", "Trend begins at the next sample")
        };
        return view.child(
            row()
                .h(px(86.))
                .justify_center()
                .child(caption(p).child(msg)),
        );
    }
    let max = if network {
        data.iter().fold(1f64, |acc, (_, x, y)| acc.max(*x).max(*y)) * 1.12
    } else {
        100.
    };
    let chart = AreaChart::new(data)
        .id(if network {
            "traffic-trend"
        } else {
            "usage-trend"
        })
        .accessibility_label(l.pick(
            if network {
                "网络速率"
            } else {
                "资源占用"
            },
            if network {
                "Network throughput"
            } else {
                "Resource usage"
            },
        ))
        .x(|d| d.0.clone())
        .y(|d| d.1)
        .stroke(a)
        .fill(a.opacity(0.11))
        .linear()
        .name(first)
        .y(|d| d.2)
        .stroke(b)
        .fill(b.opacity(0.09))
        .linear()
        .name(second)
        .grid(true)
        .grid_dashed(true)
        .grid_columns(3)
        .x_axis(true)
        .x_tick_count(if width < 400. { 2 } else { 4 })
        .y_axis(true)
        .y_domain(0., max)
        .y_tick_count(3)
        .y_padding(0., 0.)
        .y_tick_format(move |v| if network { rate(v) } else { format!("{v:.0}%") })
        .interactive(true)
        .appear(false)
        .tooltip_value(move |_, _, v| fmt(v).into());
    view = view.child(div().w_full().h(px(124.)).child(chart));
    view
}

impl DesktopApp {
    pub(super) fn trends(
        &self,
        id: ServerId,
        m: &Monitor,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette();
        let l = self.lang();
        if width >= 800. * p.scale {
            let graph = |network, name: &'static str| {
                card(&p)
                    .flex_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(plot(&p, l, m, network, width / 2.))
            };
            return row()
                .flex_none()
                .items_stretch()
                .gap(px(10.))
                .child(graph(false, l.pick("资源趋势", "Resources")))
                .child(graph(true, l.pick("网络速率", "Network")));
        }
        let tab = |network: bool, label: &'static str| {
            button(&p, ButtonKind::Ghost)
                .id(format!("trend-{network}"))
                .text_size(p.text(12.))
                .px(px(9.))
                .py(px(4.))
                .when(network == m.traffic, |v| {
                    v.bg(p.active)
                        .text_color(p.accent)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if let Some(m) = a.workspace.native.data.monitors.get_mut(&id) {
                        m.traffic = network;
                        cx.notify();
                    }
                }))
        };
        card(&p)
            .child(
                row()
                    .justify_between()
                    .child(
                        row()
                            .gap(px(3.))
                            .child(tab(false, l.pick("资源趋势", "Resources")))
                            .child(tab(true, l.pick("网络速率", "Network"))),
                    )
                    .child(caption(&p).child(format!(
                        "{} {}",
                        m.history.len(),
                        l.pick("次采样", "samples")
                    ))),
            )
            .child(plot(&p, l, m, m.traffic, width))
    }
}
