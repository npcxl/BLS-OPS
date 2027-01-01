//! A read-only Docker inventory. Stats join by full container ID, never by display name.
use super::*;
use gpui::Entity;
use rust_ops_common::{ids::SessionId, redact::redact_str};
use rust_ops_ui::text_input::TextInput;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use uuid::Uuid;
type Owner = (SessionId, ServerId);
const STATS: &str =
    "docker stats --no-stream --no-trunc --format '{{.ID}}|{{.CPUPerc}}|{{.MemUsage}}'";
#[derive(Default)]
pub(crate) struct Containers {
    owner: Option<Owner>,
    rows: Vec<Container>,
    filter: usize,
    request: Option<Uuid>,
    last: Option<Instant>,
    selected: Option<String>,
    warning: Option<String>,
    pub(crate) search: Option<Entity<TextInput>>,
    limit: usize,
    again: bool,
}
struct Container {
    id: String,
    name: String,
    image: String,
    status: String,
    running: bool,
    usage: Option<String>,
}
fn decode(list: &str, stats: &str) -> Vec<Container> {
    let usage = stats
        .lines()
        .filter_map(|s| {
            let mut parts = s.split('|');
            let (id, cpu, memory) = (parts.next()?, parts.next()?, parts.next()?);
            Some((id, format!("CPU {cpu}   ·   RAM {memory}")))
        })
        .collect::<HashMap<_, _>>();
    entries(list)
        .into_iter()
        .filter(|r| r.kind == "Docker")
        .filter_map(|r| {
            let mut fields = r.evidence.splitn(5, '\t');
            let image = fields.nth(3)?;
            let status = fields.next()?;
            Some(Container {
                id: r.id.into(),
                name: r.name.into(),
                image: image.into(),
                status: status.into(),
                running: r.state == "running",
                usage: usage.get(r.id).cloned(),
            })
        })
        .collect()
}
impl Containers {
    pub(crate) fn invalidate(&mut self, id: ServerId) {
        if self.owner.is_some_and(|t| t.1 == id) {
            *self = Self::default();
        }
    }
}
impl DesktopApp {
    pub(crate) fn poll_docker(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(owner) = self.file_target() else {
            return;
        };
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let p = self.palette();
        let l = self.lang();
        let state = &mut self.workspace.native.data.containers;
        if state.owner != Some(owner) {
            let input = cx.new(|cx| {
                TextInput::new(
                    l.pick("搜索容器或镜像", "Search container or image"),
                    false,
                    p.fg.into(),
                    p.text(13.),
                    cx,
                )
            });
            cx.subscribe(
                &input,
                |a, _, event: &rust_ops_ui::text_input::TextInputEvent, cx| {
                    if matches!(event, rust_ops_ui::text_input::TextInputEvent::Changed) {
                        a.workspace.native.data.containers.limit = 0;
                        cx.notify();
                    }
                },
            )
            .detach();
            *state = Containers {
                owner: Some(owner),
                search: Some(input),
                ..Default::default()
            };
        }
        if state.request.is_some() {
            state.again |= force;
            return;
        }
        if !force
            && state
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        let request = Uuid::new_v4();
        state.request = Some(request);
        let ssh = self.server_service.clone();
        let task = rt.spawn(async move {
            let conn = ssh
                .sessions
                .log_connection(&crate::server_service::server_session_key(owner.1))
                .await?;
            let (list, stats) = tokio::join!(
                conn.exec_pinned(DOCKER, Duration::from_secs(15)),
                conn.exec_pinned(STATS, Duration::from_secs(10))
            );
            let list = list?;
            anyhow::ensure!(
                list.exit_code == Some(0) && !list.truncated,
                "Docker · {}",
                redact_str(&list.stderr)
                    .chars()
                    .take(160)
                    .collect::<String>()
            );
            let stats = stats
                .ok()
                .filter(|s| s.exit_code == Some(0) && !s.truncated);
            let rows = decode(&list.stdout, stats.as_ref().map_or("", |r| &r.stdout));
            anyhow::ensure!(
                list.stdout
                    .lines()
                    .filter(|s| !s.trim().is_empty() && *s != "::containers")
                    .count()
                    == rows.len(),
                "Docker 清单不完整"
            );
            Ok::<_, anyhow::Error>((rows, stats.is_none()))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |a, cx| {
                let visible =
                    a.file_target() == Some(owner) && a.aux_tab == crate::gpui_app::AuxTab::Docker;
                let d = &mut a.workspace.native.data.containers;
                if d.request != Some(request) {
                    return;
                }
                d.last = Some(Instant::now());
                d.request = None;
                match result {
                    Ok(Ok((rows, missing))) => {
                        d.warning = missing
                            .then(|| l.pick("资源采集不可用", "Usage unavailable").to_owned());
                        if !rows.iter().any(|r| Some(&r.id) == d.selected.as_ref()) {
                            d.selected = None;
                        }
                        d.rows = rows;
                    }
                    _ => {
                        d.rows.clear();
                        d.selected = None;
                        d.warning = Some(
                            l.pick(
                                "无法读取 Docker 清单，请检查连接及 Docker 权限。",
                                "Inventory unavailable. Check connection and Docker access.",
                            )
                            .into(),
                        );
                    }
                }
                if std::mem::take(&mut d.again) && visible {
                    a.poll_docker(true, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn docker_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let d = &self.workspace.native.data.containers;
        let Some(owner) = self.file_target() else {
            let db = self.bound_database().is_some();
            let target = self.panel_server();
            let subtitle = if db {
                l.pick(
                    "当前是数据库会话。请切换到服务器对话查看容器。",
                    "Switch to a server chat to inspect containers.",
                )
            } else {
                l.pick(
                    "连接后可查看容器状态、CPU、内存和实时日志。",
                    "Connect to inspect status, CPU, memory and live logs.",
                )
            };
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .min_h_full()
                .w_full()
                .px(px(22.))
                .gap(px(10.))
                .child(Icon::Docker.symbol(32., p.fg_muted))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(l.pick("Docker 容器", "Docker containers")),
                )
                .child(
                    div()
                        .text_center()
                        .text_size(p.text(13.))
                        .text_color(p.fg_muted)
                        .child(subtitle),
                )
                .when(!db, |v| {
                    v.child(
                        button(&p, ButtonKind::Primary)
                            .id("docker-connect")
                            .child(if target.is_some() {
                                l.pick("连接服务器", "Connect")
                            } else {
                                l.pick("选择服务器", "Choose server")
                            })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.panel_server() != target || a.panel_connecting() {
                                    return;
                                }
                                if let Some(id) = target {
                                    a.spawn_connect_server(id, cx);
                                } else {
                                    a.show_inspector(crate::gpui_app::AuxTab::Server, cx);
                                }
                            })),
                    )
                })
                .into_any_element();
        };
        let Some(input) = d.search.as_ref().filter(|_| d.owner == Some(owner)) else {
            return div()
                .child(l.pick("正在读取容器…", "Loading…"))
                .into_any_element();
        };
        let q = input.read(cx).text().trim().to_lowercase();
        let running = d.rows.iter().filter(|r| r.running).count();
        let mut view = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .gap(px(8.))
            .text_size(p.text(13.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p(px(8.))
                            .rounded_md()
                            .bg(p.content)
                            .child(input.clone()),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("docker-reload")
                            .child(Icon::Refresh.symbol(14., p.fg_muted))
                            .child(if d.request.is_some() {
                                l.pick("采集中", "Loading")
                            } else {
                                l.pick("刷新", "Refresh")
                            })
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, _, cx| a.poll_docker(true, cx)),
                            ),
                    ),
            );
        let mut filters = div().flex().flex_wrap().gap(px(4.));
        for (i, (title, n)) in [
            (l.pick("全部", "All"), d.rows.len()),
            (l.pick("运行中", "Running"), running),
            (l.pick("未运行", "Not running"), d.rows.len() - running),
        ]
        .into_iter()
        .enumerate()
        {
            filters = filters.child(
                button(
                    &p,
                    if d.filter == i {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(("docker-state", i))
                .child(format!("{title} {n}"))
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    let d = &mut a.workspace.native.data.containers;
                    d.filter = i;
                    d.limit = 0;
                    cx.notify()
                })),
            );
        }
        view = view.child(filters);
        if let Some(s) = d.warning.clone() {
            view = view.child(div().text_color(p.warning).child(s));
        }
        let rows = d
            .rows
            .iter()
            .filter(|r| {
                (d.filter == 0 || r.running == (d.filter == 1))
                    && (r.name.to_lowercase().contains(&q)
                        || r.image.to_lowercase().contains(&q)
                        || r.id.contains(&q))
            })
            .collect::<Vec<_>>();
        if rows.is_empty() && d.request.is_none() && d.warning.is_none() {
            view = view.child(l.pick("没有匹配的容器", "No matching containers"));
        }
        for (i, r) in rows.iter().take(d.limit + 30).enumerate() {
            let key = (owner.1, "Docker".into(), r.id.clone(), r.name.clone());
            let target = key.clone();
            let expanded = d.selected.as_ref() == Some(&r.id);
            let mut card = div()
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .min_w_0()
                .bg(p.content)
                .rounded(px(8.))
                .border_1()
                .border_color(p.line)
                .child(
                    div()
                        .id(("container", i))
                        .cursor_pointer()
                        .rounded(px(8.))
                        .hover(move |s| s.bg(p.hover))
                        .p(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(dot(if r.running { p.success } else { p.fg_subtle }))
                        .when_some(
                            crate::brands::technology::container(&r.image, 30., p.dark),
                            |row, icon| row.child(icon),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(r.name.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(p.fg_muted)
                                        .child(r.image.clone()),
                                )
                                .child(div().text_size(p.text(12.)).child(r.status.clone()))
                                .when_some(r.usage.clone(), |v, u| {
                                    v.child(
                                        div()
                                            .text_color(p.fg_muted)
                                            .text_size(p.text(12.))
                                            .child(u),
                                    )
                                }),
                        )
                        .child(if expanded {
                            l.pick("收起", "Hide")
                        } else {
                            l.pick("详情", "Details")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.file_target() != Some(owner) {
                                return;
                            }
                            a.workspace.native.data.containers.selected =
                                (!expanded).then(|| target.2.clone());
                            if !expanded {
                                a.discover_service_config(target.clone(), cx);
                            }
                            cx.notify();
                        })),
                );
            if expanded {
                card = card.child(self.service_config(&key, cx));
            }
            view = view.child(card);
        }
        if rows.len() > d.limit + 30 {
            view = view.child(
                button(&p, ButtonKind::Ghost)
                    .id("more-docker")
                    .child(l.pick("加载更多容器", "More containers"))
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        a.workspace.native.data.containers.limit += 30;
                        cx.notify();
                    })),
            );
        }
        view.into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joins_by_container_id_including_stopped_rows() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let rows=decode(&format!("a.service loaded active running test\n::containers\n{a}\tweb\trunning\tweb:1\tUp 2 days\n{b}\told\texited\told:1\tExited (1)"),&format!("{a}|2%|14MiB / 2GiB"));
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .any(|r| r.name == "old" && r.usage.is_none() && !r.running));
        assert!(rows
            .iter()
            .any(|r| r.name == "web" && r.usage.as_ref().unwrap().contains("14MiB")));
    }
}
