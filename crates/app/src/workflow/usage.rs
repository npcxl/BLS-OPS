use super::*;
pub(super) fn history_budget(pref: usize, model: Option<usize>) -> usize {
    match (pref, model) {
        (0, None) => 48,
        (0, Some(n)) => n,
        (v, None) => v,
        (v, Some(n)) => v.min(n),
    }
    .clamp(8, 1024)
}
pub(super) fn parse_rates(text: &str) -> Option<[f64; 3]> {
    let numbers = text
        .split([',', '，'])
        .map(|s| s.trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    numbers
        .iter()
        .all(|&x| x.is_finite() && (0.0..=1.0e9).contains(&x))
        .then_some(numbers)?
        .try_into()
        .ok()
}
#[derive(Default)]
struct Total {
    tokens: [u64; 3],
    amount: f64,
    unpriced: bool,
}
impl Total {
    fn add(&mut self, [input, cached, out]: [u64; 3], rates: Option<&[f64; 3]>) {
        let cached = cached.min(input);
        for (v, n) in self.tokens.iter_mut().zip([input, cached, out]) {
            *v = v.saturating_add(n)
        }
        if let Some([x, y, z]) = rates {
            self.amount +=
                ((input - cached) as f64 * x + cached as f64 * y + out as f64 * z) / 1_000_000.;
        } else {
            self.unpriced = true
        }
    }
}
fn totals(o: &Options, date: &str) -> BTreeMap<String, Total> {
    let mut totals: BTreeMap<String, Total> = BTreeMap::new();
    for (key, count) in &o.usage {
        let Some((day, model)) = key.split_once(" · ") else {
            continue;
        };
        if !day.starts_with(&date[..7]) {
            continue;
        }
        let provider = model.split_once(" · ").map(|x| format!("供应商 · {}", x.0));
        for label in [
            Some("本月"),
            (day == date).then_some("今日"),
            provider.as_deref(),
            Some(model),
        ]
        .into_iter()
        .flatten()
        {
            totals
                .entry(label.into())
                .or_default()
                .add(*count, o.rates.get(model))
        }
    }
    totals
}
pub(super) fn dashboard(p: &OpsPalette, o: &Options, l: rust_ops_ui::theme::Language) -> Div {
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let mut totals = totals(o, &date);
    let mut page = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(rust_ops_ui::widgets::h_line(p.hairline))
        .child(crate::gpui_panels::section_label(
            p,
            l.pick("Token 用量", "Token usage"),
        ))
        .child(note(
            p,
            l.pick(
                "按接口实际返回汇总。费用按当前填写的单价估算，汇总需使用同一币种，缺价时仅显示用量。",
                "Aggregated from actual API usage. Cost is estimated from configured prices; unpriced models show tokens only.",
            ),
        ));
    if totals.is_empty() {
        return page.child(note(
            p,
            l.pick("本月暂无用量数据", "No usage recorded this month"),
        ));
    }
    let days = [
        ("今日", l.pick("今日", "Today").to_owned()),
        ("本月", l.pick("本月", "This month").to_owned()),
    ]
    .map(|(k, label)| (label, totals.remove(k).unwrap_or_default()));
    for (k, total) in days.into_iter().chain(totals) {
        let [a, b, c] = total.tokens;
        page = page.child(
            div()
                .rounded_lg()
                .px(px(12.))
                .py(px(10.))
                .bg(p.app)
                .border_1()
                .border_color(p.line)
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .text_size(p.text(13.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(div().flex_1().min_w(px(0.)).truncate().child(k))
                        .when(!total.unpriced && a + c > 0, |d| {
                            d.child(format!("{} {:.4}", l.pick("预估", "Est."), total.amount))
                        }),
                )
                .child(note(
                    p,
                    if l == rust_ops_ui::theme::Language::En {
                        format!("Input {a} · Cached {b} · Output {c}")
                    } else {
                        format!("输入 {a}　其中缓存 {b}　输出 {c}")
                    },
                )),
        )
    }
    page
}
#[test]
fn rates_do_not_double_count_cache_or_unpriced_models() {
    assert!(parse_rates("NaN,0,5").is_none());
    assert!(parse_rates("1,2").is_none());
    let mut o = Options::default();
    o.rates
        .insert("test · A".into(), parse_rates("2，1, 4").unwrap());
    o.usage.insert(
        "2026-12-03 · test · A".into(),
        [1_000_000, 500_000, 250_000],
    );
    o.usage.insert("2026-12-02 · test · B".into(), [10, 0, 0]);
    o.usage.insert("2026-11-30 · test · B".into(), [900, 0, 0]);
    let t = totals(&o, "2026-12-03");
    assert_eq!(t["今日"].amount, 2.5);
    assert_eq!(t["供应商 · test"].tokens[0], 1_000_010);
    assert!(t["本月"].unpriced);
    assert_eq!(history_budget(0, None), 48);
    assert_eq!(history_budget(0, Some(96)), 96);
    assert_eq!(history_budget(64, Some(96)), 64);
}
