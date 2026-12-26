//! Each row comes from one observed identity. No state is inferred from a name.
use crate::gpui_app::DesktopApp;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight};
use rust_ops_common::ids::ServerId;
use rust_ops_ui::widgets::{button, dot, ButtonKind};

pub const DISCOVER: &str = r#"export LC_ALL=C
if command -v systemctl >/dev/null && systemctl list-units --type=service --all --no-pager --no-legend --plain --full; then :
else printf '\n::processes\n'; ps -eo pid=,comm=; fi
if command -v docker >/dev/null; then
printf '\n::containers\n'; docker ps -a --no-trunc --format '{{.ID}}\t{{.Names}}\t{{.State}}\t{{.Image}}\t{{.Status}}'; fi"#;

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Snapshot {
    pub server: ServerId,
    pub label: String,
    pub partial: bool,
    pub count: usize,
    pub items: Vec<Observed>,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Observed {
    pub name: String,
    pub kind: String,
    pub identity: String,
    pub state: String,
    pub evidence: String,
}
fn build_snapshot(
    server: ServerId,
    label: String,
    text: &str,
    partial: bool,
) -> anyhow::Result<String> {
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
    for row in rows.into_iter().take(48) {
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
        if serde_json::to_string(&result)?.len() > 11_800 {
            result.items.pop();
            break;
        }
    }
    result.partial |= result.count > result.items.len();
    anyhow::ensure!(!result.items.is_empty(), "没有可展示的有效服务记录");
    Ok(serde_json::to_string(&result)?)
}

pub(crate) async fn snapshot(
    ssh: &crate::server_service::ServerService,
    server: ServerId,
) -> anyhow::Result<String> {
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
    build_snapshot(
        server,
        format!("{} · {}", record.name, record.host),
        out,
        partial,
    )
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
    out.sort_by_key(|row| match row.state {
        "failed" | "dead" | "restarting" => 0,
        "running" | "active" => 1,
        _ => 2,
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
impl DesktopApp {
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
            view = view.child(
                div()
                    .text_color(p.fg_muted)
                    .text_size(p.text(12.))
                    .child(format!("{count} 项观测结果")),
            );
            for (index, r) in rows.into_iter().take(limit).enumerate() {
                let key = (id, r.kind.to_string(), r.id.to_owned(), r.name.to_string());
                let open = state.detail.as_ref() == Some(&key);
                let color = match r.state {
                    "running" | "active" => p.success,
                    "failed" | "dead" => p.danger,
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
        let snap: Snapshot = serde_json::from_str(&value).unwrap();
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
