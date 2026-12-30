use super::*;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, FontWeight};
use rust_ops_common::events::{AgentToolStatus as Status, AgentToolStep};
use rust_ops_ui::{
    icons::Icon,
    widgets::{button, icon_button, ButtonKind},
};

#[derive(Default)]
struct Tally {
    running: bool,
    approval: bool,
    unresolved: bool,
    ok: usize,
    skipped: usize,
    failed: usize,
}
impl Tally {
    fn add(&mut self, status: Status, streaming: bool, approval: impl FnOnce() -> bool) {
        match status {
            Status::Running if streaming => {
                self.running = true;
                self.approval |= approval();
            }
            Status::Running => self.unresolved = true,
            Status::Succeeded => self.ok += 1,
            Status::Failed => self.failed += 1,
            Status::Unapproved | Status::Blocked => self.skipped += 1,
        }
    }
}

impl DesktopApp {
    pub(crate) fn cluster_title(&self) -> String {
        let l = self.lang();
        let Some(group) = self.cluster() else {
            return l.pick("集群运维", "Cluster").into();
        };
        let names = self.member_names(group);
        if self.cluster_ready() {
            format!("{} · {names}", l.pick("集群", "Cluster"))
        } else {
            format!("{} · {names}", l.pick("待连接", "Check nodes"))
        }
    }

    pub(crate) fn node_name(&self, index: usize, id: ServerId) -> String {
        let name = self
            .servers
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.trim())
            .unwrap_or("");
        let key = format!("s{}", index + 1);
        if name.is_empty() {
            key
        } else {
            format!("{key} · {name}")
        }
    }

    pub(crate) fn cluster_step_title(&self, step: &AgentToolStep, title: String) -> String {
        let Some(group) = self.cluster() else {
            return title;
        };
        let Some(id) = step.context.as_ref().map(|c| c.server) else {
            return title;
        };
        let Some(pos) = group.members.iter().position(|m| m.0 == id) else {
            return title;
        };
        format!("{} · {title}", self.node_name(pos, id))
    }

    pub(crate) fn cluster_progress(
        &self,
        steps: &[AgentToolStep],
        streaming: bool,
    ) -> Option<AnyElement> {
        let group = self.cluster()?;
        if steps.is_empty() {
            return None;
        }
        let p = self.palette();
        let l = self.lang();
        let nodes: Vec<_> = group
            .members
            .iter()
            .enumerate()
            .map(|(i, (id, _))| {
                let mut tally = Tally::default();
                for step in steps
                    .iter()
                    .filter(|s| s.context.as_ref().is_some_and(|c| c.server == *id))
                {
                    tally.add(step.status, streaming, || self.approval_for(step.step_id));
                }
                let (label, ink, dot) = if tally.approval {
                    (l.pick("待确认", "Review").to_owned(), p.warning, p.warning)
                } else if tally.running {
                    (l.pick("执行中", "Running").to_owned(), p.accent, p.accent)
                } else if tally.failed > 0 {
                    (
                        format!("{} {}", l.pick("失败", "Failed"), tally.failed),
                        p.warning,
                        p.danger,
                    )
                } else if tally.unresolved {
                    (
                        l.pick("结果待核对", "Check outcome").to_owned(),
                        p.warning,
                        p.warning,
                    )
                } else if tally.skipped > 0 {
                    (
                        format!("{} {}", l.pick("已跳过", "Skipped"), tally.skipped),
                        p.fg_muted,
                        p.fg_subtle,
                    )
                } else if tally.ok > 0 {
                    (
                        format!("{} {}", l.pick("成功", "Succeeded"), tally.ok),
                        p.fg_muted,
                        p.success,
                    )
                } else {
                    (
                        l.pick("无操作记录", "No actions").to_owned(),
                        p.fg_subtle,
                        p.line_strong,
                    )
                };
                (self.node_name(i, *id), label, ink, dot, tally)
            })
            .collect();
        if nodes.len() > 3 {
            let total = nodes.len();
            let done = nodes
                .iter()
                .filter(|(_, _, _, _, t)| {
                    !t.running && !t.approval && !t.unresolved && t.failed == 0 && t.ok > 0
                })
                .count();
            let running = nodes.iter().filter(|(_, _, _, _, t)| t.running).count();
            let issues = nodes
                .iter()
                .filter(|(_, _, _, _, t)| t.approval || t.failed > 0 || t.unresolved)
                .count();
            let mut summary = format!("{} {done}/{total}", l.pick("节点完成", "Nodes done"));
            if running > 0 {
                summary.push_str(&format!(" · {} {running}", l.pick("运行中", "running")));
            }
            if issues > 0 {
                summary.push_str(&format!(" · {} {issues}", l.pick("待关注", "attention")));
            }
            let detail = nodes
                .iter()
                .map(|(name, label, _, _, _)| format!("{name} · {label}"))
                .collect::<Vec<_>>()
                .join("\n");
            return Some(
                div()
                    .id("cluster-progress-compact")
                    .self_start()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(8.))
                    .bg(p.surface2)
                    .border_1()
                    .border_color(p.hairline)
                    .text_size(p.text(12.))
                    .tooltip(crate::gpui_chrome::hint(&p, &detail))
                    .child(Icon::Cluster.tinted(14., p.fg_muted))
                    .child(
                        div().flex().items_center().gap(px(4.)).children(
                            nodes.iter().map(|(_, _, _, dot, _)| {
                                div().size(px(6.)).rounded_full().bg(*dot)
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_color(if issues > 0 { p.warning } else { p.fg_muted })
                            .child(summary),
                    )
                    .into_any_element(),
            );
        }
        let mut row = div().flex().flex_wrap().gap(px(6.)).text_size(p.text(11.5));
        for (name, label, ink, dot, _) in nodes {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .max_w_full()
                    .rounded(px(8.))
                    .bg(p.surface2)
                    .border_1()
                    .border_color(p.hairline)
                    .px(px(8.))
                    .py(px(4.))
                    .child(div().flex_none().size(px(6.)).rounded_full().bg(dot))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(142.))
                            .truncate()
                            .text_color(p.fg)
                            .child(name),
                    )
                    .child(div().flex_none().text_color(ink).child(label)),
            );
        }
        Some(row.into_any_element())
    }

    fn toggle_member(&mut self, id: ServerId, cx: &mut Context<Self>) {
        let l = self.lang();
        let form = &mut self.workspace.native.cluster;
        if form.creating || form.inspecting.is_some() {
            return;
        }
        form.error = None;
        if let Some(pos) = form.selected.iter().position(|i| *i == id) {
            form.selected.remove(pos);
        } else if form.selected.len() < MAX_NODES {
            form.selected.push(id);
        } else {
            form.error = Some(l.pick("一个集群最多 8 台。", "Up to 8 servers per cluster."));
        }
        cx.notify()
    }

    pub(crate) fn cluster_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let form = &self.workspace.native.cluster;
        let selected = &form.selected;
        let inspect = form.inspecting.is_some();
        let q = self.workspace.input.read(cx).text().trim().to_lowercase();
        let visible: Vec<_> = if inspect {
            selected.clone()
        } else {
            self.servers
                .iter()
                .filter(|s| {
                    q.is_empty()
                        || format!(
                            "{} {} {} {} {}",
                            s.group_name, s.name, s.username, s.host, s.port
                        )
                        .to_lowercase()
                        .contains(&q)
                })
                .map(|s| s.id)
                .collect()
        };
        let n = selected.len();
        let group = self.member_ids(selected).and_then(Group::new);
        let ready = group.is_some() && !form.creating;
        let offline: Vec<_> = selected
            .iter()
            .copied()
            .filter(|id| {
                matches!(
                    self.server_states.get(id),
                    None | Some(Connection::Disconnected | Connection::Failed { .. })
                ) && self.servers.iter().any(|s| s.id == *id)
            })
            .collect();
        let challenge = selected.iter().copied().find(|id| {
            matches!(
                self.server_states.get(id),
                Some(Connection::HostKeyUnknown { .. } | Connection::HostKeyChanged { .. })
            )
        });
        let title = if inspect {
            l.pick("集群成员", "Cluster members")
        } else {
            l.pick("新建集群对话", "New cluster chat")
        };
        let mut body = div()
            .id("cluster-nodes")
            .min_h_0()
            .max_h(px(314.))
            .overflow_y_scroll()
            .track_scroll(&self.workspace.picker_nav.scroll)
            .flex()
            .flex_col()
            .gap(px(3.));
        if visible.is_empty() {
            body = body.child(
                div()
                    .py(px(26.))
                    .text_center()
                    .text_color(p.fg_muted)
                    .child(if self.servers.is_empty() {
                        l.pick(
                            "请先添加至少两台服务器。",
                            "Add at least two servers first.",
                        )
                    } else {
                        l.pick("没有匹配的服务器", "No matching servers")
                    }),
            );
        }
        for id in visible.iter().copied() {
            let pos = selected.iter().position(|v| *v == id);
            let active = pos.is_some();
            let server = self.servers.iter().find(|s| s.id == id);
            let state = self.server_states.get(&id);
            let (mut status, mut ink) = crate::gpui_server_view::connection_status(state, l, &p);
            let (name, detail) = if let Some(host) = server {
                let addr = format!("{}@{}:{}", host.username, host.host, host.port);
                let detail = if host.group_name.is_empty() {
                    addr
                } else {
                    format!("{} · {addr}", host.group_name)
                };
                (host.name.clone(), detail)
            } else {
                (
                    l.pick("成员已移除", "Removed server").to_owned(),
                    String::new(),
                )
            };
            if server.is_none()
                || (inspect
                    && self.access_identity(id).is_some_and(|key| {
                        self.cluster()
                            .is_none_or(|g| !g.members.contains(&(id, key)))
                    }))
            {
                status = l.pick("请新建集群", "Create a new chat");
                ink = p.warning;
            }
            let mut row = div()
                .id(format!("cluster-node-{id}"))
                .flex()
                .flex_none()
                .items_center()
                .rounded(px(8.))
                .gap(px(10.))
                .px(px(10.))
                .py(px(8.));
            if let Some(session) = form.inspecting {
                let current = self.panel_server() == Some(id);
                row = row
                    .when(current, |el| el.bg(p.active))
                    .when(server.is_some(), |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.hover))
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                if a.chat.current_session == Some(session) {
                                    a.close_picker(w, cx);
                                    a.select_panel_node(session, id, cx);
                                }
                            }))
                    });
                row = row
                    .child(
                        div()
                            .w(px(16.))
                            .when(current, |el| el.child(Icon::Check.tinted(14., p.accent))),
                    )
                    .child(
                        div()
                            .text_color(p.fg_muted)
                            .child(format!("s{}", pos.unwrap_or_default() + 1)),
                    );
            } else {
                row = row
                    .when(active, |d| d.bg(p.active))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover))
                    .child(
                        div()
                            .flex_none()
                            .size(px(17.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(p.line_strong)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(active, |el| {
                                el.bg(p.accent)
                                    .border_color(p.accent)
                                    .child(Icon::Check.tinted(12., p.on_accent))
                            }),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| a.toggle_member(id, cx)));
            }
            body = body.child(
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().font_weight(FontWeight::MEDIUM).truncate().child(name))
                        .child(
                            div()
                                .text_size(p.text(11.5))
                                .text_color(p.fg_muted)
                                .truncate()
                                .child(detail),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(p.text(12.))
                        .text_color(ink)
                        .child(status),
                ),
            );
        }

        let mut panel = div()
            .occlude()
            .w(px(580.))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .rounded(px(14.))
            .bg(p.surface1)
            .shadow_lg()
            .text_color(p.fg)
            .text_size(p.text(13.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Icon::Cluster.tinted(16., p.fg))
                    .child(
                        div()
                            .flex_1()
                            .text_size(p.text(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        icon_button(&p)
                            .id("cluster-close")
                            .aria_label(l.pick("关闭", "Close"))
                            .child(Icon::Close.tinted(16., p.fg_muted))
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, w, cx| a.close_picker(w, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .text_color(p.fg_muted)
                    .text_size(p.text(12.))
                    .child(if inspect {
                        l.pick(
                            "点击成员切换右侧工具。整组共用对话权限。",
                            "Choose a node for the right pane. Chat access applies to all nodes.",
                        )
                    } else {
                        l.pick(
                            "选择 2 至 8 台服务器，共用一个对话和一套权限。创建后默认只读。",
                            "Select 2–8 servers for one chat with shared access. Starts read-only.",
                        )
                    }),
            );
        if !inspect {
            let all = !visible.is_empty() && visible.iter().all(|id| selected.contains(id));
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(7.))
                            .bg(p.surface2)
                            .rounded(px(7.))
                            .px(px(10.))
                            .h(px(36.))
                            .child(Icon::Search.tinted(14., p.fg_muted))
                            .child(div().flex_1().min_w_0().child(self.workspace.input.clone())),
                    )
                    .child(
                        icon_button(&p)
                            .id("cluster-toggle-visible")
                            .child(if all {
                                l.pick("取消本页", "Unselect shown")
                            } else {
                                l.pick("全选匹配", "Select shown")
                            })
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                let form = &mut app.workspace.native.cluster;
                                if form.creating || form.inspecting.is_some() {
                                    return;
                                }
                                form.error = None;
                                if all {
                                    form.selected.retain(|id| !visible.contains(id))
                                } else if form.selected.len()
                                    + visible
                                        .iter()
                                        .filter(|id| !form.selected.contains(id))
                                        .count()
                                    <= MAX_NODES
                                {
                                    for id in &visible {
                                        if !form.selected.contains(id) {
                                            form.selected.push(*id)
                                        }
                                    }
                                } else {
                                    form.error = Some(l.pick(
                                        "匹配超过 8 台，请缩小范围。",
                                        "More than 8 nodes. Narrow your search.",
                                    ))
                                }
                                cx.notify()
                            })),
                    ),
            );
        }
        panel = panel.child(body);
        if let Some(error) = form.error {
            panel = panel.child(div().text_color(p.warning).child(error))
        }
        let mut footer = div()
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .pt(px(10.))
            .border_t_1()
            .border_color(p.hairline)
            .child(
                div()
                    .text_color(p.fg_muted)
                    .child(format!("{} {n}", l.pick("已选", "Selected"))),
            )
            .child(div().flex_1());
        if self.servers.len() < 2 && !inspect {
            footer = footer.child(
                button(&p, ButtonKind::Primary)
                    .id("cluster-add")
                    .child(l.pick("添加服务器", "Add server"))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.close_picker(w, cx);
                        a.open_new_server(w, cx)
                    })),
            );
        } else {
            if !offline.is_empty() {
                footer = footer.child(
                    button(&p, ButtonKind::Secondary)
                        .id("cluster-connect")
                        .child(format!(
                            "{} · {}",
                            l.pick("一键连接", "Connect offline"),
                            offline.len()
                        ))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            for id in offline.iter().copied() {
                                if a.workspace.native.cluster.selected.contains(&id)
                                    && a.servers.iter().any(|s| s.id == id)
                                    && matches!(
                                        a.server_states.get(&id),
                                        None | Some(
                                            Connection::Disconnected | Connection::Failed { .. }
                                        )
                                    )
                                {
                                    a.spawn_connect_server(id, cx)
                                }
                            }
                        })),
                );
            }
            if let Some(id) = challenge {
                if form.reviewing == Some(id) {
                    if let Some(server) = self.servers.iter().find(|s| s.id == id) {
                        let section = div()
                            .flex()
                            .flex_col()
                            .gap(px(7.))
                            .child(server.name.clone());
                        panel =
                            panel.child(self.server_identity_section(section, &p, &l, server, cx));
                    }
                } else {
                    footer = footer.child(
                        button(&p, ButtonKind::Secondary)
                            .id("cluster-trust")
                            .child(l.pick("核对主机指纹", "Review host keys"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.workspace.native.cluster.reviewing = Some(id);
                                cx.notify()
                            })),
                    );
                }
            }
            if inspect {
                footer = footer.child(
                    button(&p, ButtonKind::Secondary)
                        .id("cluster-fresh")
                        .child(l.pick("新建集群对话", "New cluster chat"))
                        .on_click(
                            cx.listener(|a, _: &ClickEvent, w, cx| a.open_cluster(false, w, cx)),
                        ),
                );
            } else {
                footer = footer.child(
                    button(&p, ButtonKind::Primary)
                        .id("cluster-create")
                        .when(!ready, |el| el.opacity(0.45))
                        .child(if form.creating {
                            l.pick("创建中…", "Creating…")
                        } else {
                            l.pick("创建对话", "Create chat")
                        })
                        .when(ready, |el| {
                            el.on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if let Some(g) = &group {
                                    a.create_cluster(g.clone(), cx)
                                }
                            }))
                        }),
                );
            }
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(18.))
            .child(
                div()
                    .id("cluster-bg")
                    .absolute()
                    .inset_0()
                    .bg(p.overlay)
                    .occlude()
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.close_picker(w, cx))),
            )
            .child(panel.child(footer))
            .into_any_element()
    }
}
