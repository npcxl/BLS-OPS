//! Each row comes from one observed identity. No state is inferred from a name.
use crate::gpui_app::DesktopApp;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight};
use rust_ops_common::ids::ServerId;
use rust_ops_ui::{
    icons::Icon,
    widgets::{button, dot, icon_button, ButtonKind},
};

pub const DISCOVER: &str = r#"export LC_ALL=C
if command -v systemctl >/dev/null && systemctl list-units --type=service --all --no-pager --no-legend --plain --full; then :
else printf '\n::processes\n'; ps -eo pid=,comm=; fi
if command -v docker >/dev/null; then
printf '\n::containers\n'; docker ps -a --no-trunc --format '{{.ID}}\t{{.Names}}\t{{.State}}\t{{.Image}}\t{{.Status}}'; fi"#;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Snapshot {
    pub server: ServerId,
    pub label: String,
    pub partial: bool,
    pub count: usize,
    pub items: Vec<Observed>,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Observed {
    pub name: String,
    pub kind: String,
    pub identity: String,
    pub state: String,
    pub evidence: String,
}
mod digest;

fn build_snapshot(
    server: ServerId,
    label: String,
    text: &str,
    partial: bool,
) -> anyhow::Result<Snapshot> {
    let rows = entries(text);
    anyhow::ensure!(
        !rows.is_empty(),
        "没有取得服务列表，请检查服务管理器、端口或进程"
    );
    let mut result = Snapshot {
        server,
        label,
        partial,
        count: rows.len(),
        items: Vec::new(),
    };
    for row in rows {
        if row.id.len() > 180 || row.name.len() > 180 || row.state.len() > 60 {
            result.partial = true;
            continue;
        }
        result.items.push(Observed {
            name: row.name.into(),
            kind: row.kind.into(),
            identity: row.id.into(),
            state: row.state.into(),
            evidence: rust_ops_common::redact::redact_str(
                &row.evidence.chars().take(260).collect::<String>(),
            ),
        });
    }
    result.partial |= result.count > result.items.len();
    anyhow::ensure!(!result.items.is_empty(), "没有可展示的有效服务记录");
    Ok(result)
}

pub(crate) async fn snapshot(
    ssh: &crate::server_service::ServerService,
    server: ServerId,
) -> anyhow::Result<rust_ops_agent::ToolOutcome> {
    let store = ssh.store.clone();
    let record = tokio::task::spawn_blocking(move || store.get_server(server))
        .await??
        .ok_or_else(|| anyhow::anyhow!("当前服务器已移除"))?;
    let r = ssh
        .exec(server, DISCOVER, std::time::Duration::from_secs(30))
        .await?;
    let partial = r.exit_code != Some(0) || r.truncated || !r.stderr.trim().is_empty();
    let out = if r.truncated {
        r.stdout.rsplit_once('\n').map(|(s, _)| s).unwrap_or("")
    } else {
        &r.stdout
    };
    let result = build_snapshot(
        server,
        format!("{} · {}", record.name, record.host),
        out,
        partial,
    )?;
    result.outcome()
}

#[derive(Debug)]
struct Row<'a> {
    kind: &'static str,
    name: &'a str,
    id: &'a str,
    state: &'a str,
    evidence: &'a str,
}
fn entries(text: &str) -> Vec<Row<'_>> {
    let mut kind = "systemd";
    let mut out = vec![];
    for line in text.lines() {
        let line = line.trim();
        match line {
            "::processes" => {
                kind = "进程";
                continue;
            }
            "::containers" => {
                kind = "Docker";
                continue;
            }
            _ => {}
        }
        let mut words = line.split_whitespace();
        let Some(id) = words.next() else { continue };
        let (name, state) = match kind {
            "systemd" if id.ends_with(".service") => {
                let Some(state) = words.nth(1) else { continue };
                // systemctl prints LOAD, ACTIVE, SUB. Preserve an inactive/failed
                // state, and distinguish running services from exited one-shots.
                let state = if state == "active" {
                    words.next().unwrap_or(state)
                } else {
                    state
                };
                (id, state)
            }
            "进程" if id.parse::<u32>().is_ok() => {
                let Some(name) = words.next() else { continue };
                (name, "已观测")
            }
            "Docker" if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) => {
                let (Some(name), Some(state)) = (words.next(), words.next()) else {
                    continue;
                };
                (name, state)
            }
            _ => continue,
        };
        out.push(Row {
            kind,
            name,
            id,
            state,
            evidence: line,
        });
    }
    out.sort_by_key(|row| {
        if needs_attention(row) {
            0
        } else {
            match row.state {
                "exited" | "stopped" if row.kind == "Docker" => 1,
                "running" | "active" if row.kind == "Docker" => 2,
                "running" | "active" => 3,
                _ => 4,
            }
        }
    });
    out
}

pub(crate) type Identity = (ServerId, String, String, String);

fn prioritize(rows: &mut [Row<'_>], target: &Identity) -> bool {
    if let Some(index) = rows
        .iter()
        .position(|r| r.kind == target.1 && r.id == target.2 && r.name == target.3)
    {
        rows[..=index].rotate_right(1);
        return true;
    }
    false
}
#[derive(Default, Copy, Clone, PartialEq, Eq)]
pub(crate) enum ServiceFilter {
    #[default]
    All,
    Attention,
    Docker,
}

fn needs_attention(row: &Row<'_>) -> bool {
    matches!(row.state, "dead" | "restarting" | "failed" | "unhealthy")
        || (row.kind == "Docker" && row.evidence.contains("(unhealthy)"))
}

fn matches_row(row: &Row<'_>, filter: ServiceFilter, terms: &str) -> bool {
    match filter {
        ServiceFilter::Attention if !needs_attention(row) => return false,
        ServiceFilter::Docker if row.kind != "Docker" => return false,
        _ => {}
    }
    terms.split_whitespace().all(|term| {
        [row.name, row.id, row.kind, row.state]
            .iter()
            .any(|v| v.to_ascii_lowercase().contains(term))
            || (term == "unhealthy" && row.kind == "Docker" && row.evidence.contains("(unhealthy)"))
    })
}

impl DesktopApp {
    pub(crate) fn reset_service_filters(&mut self, cx: &mut Context<Self>) {
        self.workspace.service_preview = None;
        self.workspace
            .service_query
            .update(cx, |s, cx| s.reset_text(cx));
        self.workspace.native.data.filter = ServiceFilter::All;
        self.workspace.native.data.reset_service_selection();
    }

    pub(crate) fn service_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let input = &self.workspace.service_query;
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .p(px(8.))
            .rounded_md()
            .bg(p.surface2)
            .child(Icon::Search.tinted(15., p.fg_subtle))
            .child(div().min_w(px(0.)).flex_1().child(input.clone()))
            .when(!input.read(cx).is_empty(), |el| {
                el.child(
                    icon_button(&p)
                        .id("service-clear")
                        .aria_label(l.pick("清空搜索", "Clear search"))
                        .child(Icon::Close.tinted(13., p.fg_muted))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.workspace
                                .service_query
                                .update(cx, |s, cx| s.reset_text(cx))
                        })),
                )
            })
            .into_any_element()
    }
    pub(crate) fn render_resources(
        &self,
        id: ServerId,
        text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = entries(text);
        let p = self.palette();
        let state = &self.workspace.native.data;
        let mut view = div().flex().flex_col().gap(px(5.)).w_full();
        let total = rows.len();
        let l = self.lang();
        let query = self
            .workspace
            .service_query
            .read(cx)
            .text()
            .to_ascii_lowercase();
        if total > 0 {
            let filters = [
                (ServiceFilter::All, l.pick("全部", "All"), total),
                (
                    ServiceFilter::Attention,
                    l.pick("异常", "Issues"),
                    rows.iter().filter(|r| needs_attention(r)).count(),
                ),
                (
                    ServiceFilter::Docker,
                    "Docker",
                    rows.iter().filter(|r| r.kind == "Docker").count(),
                ),
            ];
            let mut strip = div().flex().flex_wrap().gap(px(3.)).mb(px(4.));
            for (filter, label, count) in filters {
                if filter == ServiceFilter::Docker && count == 0 && state.filter != filter {
                    continue;
                }
                strip = strip.child(
                    button(
                        &p,
                        if state.filter == filter {
                            ButtonKind::Secondary
                        } else {
                            ButtonKind::Ghost
                        },
                    )
                    .id(format!("service-filter-{label}"))
                    .child(format!("{label} {count}"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        let d = &mut a.workspace.native.data;
                        d.reset_service_selection();
                        d.filter = filter;
                        cx.notify();
                    })),
                );
            }
            view = view.child(strip);
            rows.retain(|r| matches_row(r, state.filter, &query));
            if rows.is_empty() {
                return view
                    .child(
                        div()
                            .text_color(p.fg_muted)
                            .p(px(9.))
                            .child(l.pick("没有符合条件的服务", "No matching services")),
                    )
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("show-all-services")
                            .child(l.pick("清除筛选", "Reset filters"))
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, _, cx| a.reset_service_filters(cx)),
                            ),
                    )
                    .into_any_element();
            }
        }
        if let Some(key) = state.detail.as_ref().filter(|key| key.0 == id) {
            if !prioritize(&mut rows, key) {
                view = view.child(
                    div()
                        .text_color(p.warning)
                        .text_size(p.text(12.))
                        .child(format!("本次采集未找到 {} 的匹配记录，状态待核实。", key.3)),
                );
            } else if let Some(previous) = state.previous_state.as_deref() {
                let l = self.lang();
                let actual = rows[0].state;
                let comparison = if previous == actual {
                    format!("{} · {} {actual}", key.3, l.pick("状态未变", "Unchanged"))
                } else {
                    format!("{} · {previous} → {actual}", key.3)
                };
                let tone = match actual {
                    "failed" | "dead" => p.danger,
                    "running" | "active" => p.success,
                    _ => p.fg_muted,
                };
                view = view.child(
                    div()
                        .text_size(p.text(12.))
                        .text_color(tone)
                        .child(comparison),
                );
            }
        }
        let empty = rows.is_empty();
        if !empty {
            let count = rows.len();
            let limit = state.limit.max(30);
            view = view.child(div().text_color(p.fg_muted).text_size(p.text(12.)).child(
                if total == count {
                    format!("{count} {}", l.pick("项观测结果", "observations"))
                } else {
                    format!("{} {count} / {total}", l.pick("匹配", "Matched"))
                },
            ));
            for (index, r) in rows.into_iter().take(limit).enumerate() {
                let key = (id, r.kind.to_string(), r.id.to_owned(), r.name.to_string());
                let open = state.detail.as_ref() == Some(&key);
                let color = match r.state {
                    _ if needs_attention(&r) => p.danger,
                    "running" | "active" => p.success,
                    "restarting" => p.warning,
                    _ => p.fg_subtle,
                };
                let mut row = div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w_full()
                    .rounded(px(9.))
                    .bg(p.content)
                    .child(
                        div()
                            .id(("service", index))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .px(px(9.))
                            .py(px(9.))
                            .cursor_pointer()
                            .rounded(px(9.))
                            .hover(move |s| s.bg(p.hover))
                            .child(dot(color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(r.name.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .text_size(p.text(11.))
                                            .text_color(p.fg_muted)
                                            .child(format!("{}  ·  {}", r.kind, r.state)),
                                    ),
                            )
                            .child(if open { "收起" } else { "详情" })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.workspace.native.data.previous_state = None;
                                a.workspace.native.data.detail =
                                    if open { None } else { Some(key.clone()) };
                                cx.notify();
                            })),
                    );
                if open {
                    let prompt=format!("请在当前服务器只读核实 {} 资源 {}（标识 {}）的实际状态、启动方式和最近异常。",r.kind,r.name,r.id);
                    row = row.child(
                        div()
                            .px(px(10.))
                            .pb(px(9.))
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child(r.evidence.to_owned())
                            .map(|el| {
                                el.child(
                                    div().mt(px(7.)).child(
                                        button(&p, ButtonKind::Secondary)
                                            .id(("attach-service", index))
                                            .child("添加到对话")
                                            .on_click(cx.listener(
                                                move |a, _: &ClickEvent, w, cx| {
                                                    if a.file_target().map(|t| t.1) != Some(id) {
                                                        return;
                                                    }
                                                    let draft =
                                                        a.composer.read(cx).text().to_owned();
                                                    let next = if draft.is_empty() {
                                                        prompt.clone()
                                                    } else {
                                                        format!("{draft}\n{prompt}")
                                                    };
                                                    a.composer.update(cx, |i, cx| {
                                                        i.set_text(next, w, cx)
                                                    });
                                                    a.focus_composer(w, cx);
                                                    cx.notify()
                                                },
                                            )),
                                    ),
                                )
                            }),
                    );
                }
                view = view.child(row);
            }
            if count > limit {
                view = view.child(
                    button(&p, ButtonKind::Ghost)
                        .id("more-services")
                        .child(format!("继续查看 · 还有 {} 项", count - limit))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.workspace.native.data.limit = limit + 30;
                            cx.notify()
                        })),
                );
            }
            view = view.child(
                button(&p, ButtonKind::Ghost)
                    .id("raw-services")
                    .child(if state.raw {
                        "收起原始输出"
                    } else {
                        "查看原始输出"
                    })
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        a.workspace.native.data.raw = !a.workspace.native.data.raw;
                        cx.notify()
                    })),
            );
        }
        if state.raw || empty {
            view = view.child(div().text_size(p.text(12.)).child(text.to_owned()));
        }
        view.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_finds_items_beyond_the_chat_preview_and_keeps_health_distinct() {
        let lines = (0..160)
            .map(|i| format!("worker-{i}.service loaded active running worker"))
            .collect::<Vec<_>>()
            .join("\n");
        let data=format!("{lines}\nother.service loaded failed failed Demo\n::containers\n{} db-prod running redis Up (unhealthy)","a".repeat(64));
        let rows = entries(&data);
        assert_eq!(
            rows.iter()
                .filter(|r| matches_row(r, ServiceFilter::Attention, ""))
                .count(),
            2
        );
        assert!(rows
            .iter()
            .any(|r| matches_row(r, ServiceFilter::All, "worker-149 running")));
        assert!(rows
            .iter()
            .any(|r| matches_row(r, ServiceFilter::Docker, "db-prod unhealthy")));
        assert!(!rows
            .iter()
            .any(|r| matches_row(r, ServiceFilter::Docker, "worker-149")));
    }
    #[test]
    fn recheck_matches_identity_and_name_even_when_list_order_changes() {
        let server = ServerId::new();
        let mut rows = entries("::processes\n1 init\n2 other\n42 worker");
        assert!(!prioritize(
            &mut rows,
            &(server, "进程".into(), "42".into(), "old".into())
        ));
        assert!(prioritize(
            &mut rows,
            &(server, "进程".into(), "42".into(), "worker".into())
        ));
        assert_eq!(rows[0].name, "worker");
        assert_eq!(rows[1].name, "init");
    }
    #[test]
    fn observed_unknown_services_keep_identity_and_server() {
        let server = ServerId::new();
        let value = build_snapshot(
            server,
            "test".into(),
            "unknown-worker.service loaded active running Custom worker",
            false,
        )
        .unwrap();
        let snap = value;
        assert_eq!(snap.server, server);
        assert_eq!(snap.items[0].identity, "unknown-worker.service");
        assert_eq!(snap.items[0].state, "running");
        assert!(build_snapshot(server, "test".into(), "no results", false).is_err());
    }
    #[test]
    fn identities_come_only_from_observations() {
        let txt=format!("orion.service loaded active running Orion\nnext.service loaded failed failed\n::processes\n123 nova\n::containers\n{}\txyz\trunning\timage\tUp\nbad\tid\tactive", "a".repeat(64));
        let rows = entries(&txt);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].name, "next.service");
        assert_eq!(rows.iter().find(|r| r.name == "nova").unwrap().id, "123");
        assert_eq!(
            rows.iter().find(|r| r.name == "xyz").unwrap().state,
            "running"
        );
        assert!(entries("systemctl: command not found").is_empty());
    }
}
