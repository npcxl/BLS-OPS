//! A card is created only from the dedicated executor's typed result. Never
//! use an assistant's markdown or arbitrary shell output to create actions.
mod filters;
use super::*;
use crate::resources::{Observed, Snapshot};
use filters::{group, Selection};
use gpui::Div;
use rust_ops_common::ids::ToolCallId;

pub(super) fn from_step(s: &AgentToolStep) -> Option<(ToolCallId, Snapshot)> {
    if s.status != AgentToolStatus::Succeeded || s.tool != "service_snapshot" {
        return None;
    }
    let data: Snapshot = serde_json::from_str(&s.output).ok()?;
    if (data.items.is_empty() && !(data.docker_only && data.count == 0 && !data.partial))
        || data.items.len() > data.count
    {
        return None;
    }
    Some((s.step_id, data))
}

pub(super) fn kind_label(kind: &str) -> &str {
    match kind {
        "docker" | "container" => "Docker",
        "compose" => "Compose",
        "nginx_site" => "Nginx 站点",
        "nginx_instance" => "Nginx",
        "k8s" => "Kubernetes",
        "unknown" => "",
        other => other,
    }
}

pub(super) fn state_label(state: &str, l: Language) -> &str {
    match state {
        "running" => l.pick("运行中", "Running"),
        "active (exited)" => l.pick("已执行", "Active (exited)"),
        "unhealthy" => l.pick("不健康", "Unhealthy"),
        "inactive" => l.pick("未运行", "Inactive"),
        "active" => l.pick("活动", "Active"),
        "failed" => l.pick("失败", "Failed"),
        "exited" => l.pick("已退出", "Exited"),
        "stopped" => l.pick("已停止", "Stopped"),
        "dead" => l.pick("已终止", "Dead"),
        "restarting" => l.pick("重启中", "Restarting"),
        "enabled" => l.pick("已启用", "Enabled"),
        "disabled" => l.pick("已禁用", "Disabled"),
        "" | "unknown" => l.pick("未知", "Unknown"),
        other => other,
    }
}

const PREVIEW: usize = 6;
fn shown(count: usize, expanded: bool) -> usize {
    if expanded {
        count
    } else {
        count.min(PREVIEW)
    }
}

fn matches_text(item: &Observed, query: &str, lang: Language) -> bool {
    if query.is_empty() {
        return true;
    }
    let fields = [
        item.name.as_str(),
        item.identity.as_str(),
        kind_label(&item.kind),
        item.display_state(),
        state_label(item.display_state(), lang),
        item.evidence.as_str(),
        &item.config_paths.join(" "),
        &item.ports.join(" "),
    ]
    .join(" ")
    .to_lowercase();
    query.split_whitespace().all(|word| fields.contains(word))
}
fn state_group(item: &Observed) -> &'static str {
    match item.display_state() {
        "running" | "active" => "!running",
        "enabled" => "!enabled",
        "restarting" => "!restarting",
        "failed" | "unhealthy" | "degraded" | "error" | "dead" | "stopped" | "inactive"
        | "disabled" | "exited" => "!issues",
        _ => "!other",
    }
}

pub(super) fn state_badge(p: &OpsPalette, item: &Observed, l: Language) -> Div {
    let (icon, tone) = match state_group(item) {
        "!issues" => (Icon::XCircle, p.danger),
        "!running" | "!enabled" => (Icon::CheckCircle, p.success),
        "!restarting" => (Icon::RotateCw, p.warning),
        _ => (Icon::Clock, p.fg_subtle),
    };
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .min_w(px(0.))
        .child(icon.tinted(13., tone))
        .line_height(p.text(18.))
        .text_size(p.text(13.))
        .text_color(tone)
        .child(
            div()
                .min_w(px(0.))
                .truncate()
                .child(state_label(item.display_state(), l).to_owned()),
        )
}

pub(super) fn service_mark(
    item: &Observed,
    side: f32,
    ink: gpui::Rgba,
    dark: bool,
) -> gpui::AnyElement {
    crate::brands::technology::service(item, side, dark).unwrap_or_else(|| {
        service_icon(&item.kind)
            .tinted(side, ink)
            .into_any_element()
    })
}

/// Keep generic services usable without an icon or product-specific adapter.
pub(super) fn service_icon(kind: &str) -> Icon {
    match kind {
        "Docker" | "docker" | "compose" => Icon::Docker,
        "container" => Icon::Container,
        "reverse_proxy" | "proxy" => Icon::ReverseProxy,
        "systemd" => Icon::Systemd,
        "nginx_site" | "nginx_instance" => Icon::Nginx,
        "k8s" => Icon::Kubernetes,
        _ => Icon::ServiceUnit,
    }
}

pub(super) fn frame(p: &OpsPalette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .bg(p.fg.opacity(if p.dark { 0.055 } else { 0.036 }))
        .text_color(p.fg)
        .p(px(8.))
}

impl timeline::Timeline<'_> {
    fn toggle_card_search(
        &self,
        key: String,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut App) + 'static {
        let owner = self.owner.clone();
        let id = self.message.id;
        move |_, w, cx| {
            let _ = owner.update(cx, |a, cx| {
                let Some(i) = a.chat.messages.iter().position(|m| m.id == id) else {
                    return;
                };
                let previous = a.workspace.card_search.take();
                let close = previous.as_ref().is_some_and(|(_, k, _)| *k == key);
                if let Some((old, _, _)) = previous {
                    if let Some(j) = a.chat.messages.iter().position(|m| m.id == old) {
                        a.remeasure_message(j);
                    }
                }
                a.workspace
                    .card_query
                    .update(cx, |input, cx| input.reset_text(cx));
                if close {
                    a.focus_composer(w, cx);
                } else {
                    a.workspace.card_search = Some((id, key.clone(), String::new()));
                    let handle = a.workspace.card_query.read(cx).focus_handle_clone();
                    w.focus(&handle, cx);
                }
                a.resize_disclosure(i, w, cx);
                cx.notify();
            });
        }
    }
    pub(super) fn expand_card(
        &self,
        key: String,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut App) + 'static {
        let owner = self.owner.clone();
        let id = self.message.id;
        move |_, window, cx| {
            let _ = owner.update(cx, |a, cx| {
                let Some(i) = a.chat.messages.iter().position(|m| m.id == id) else {
                    return;
                };
                if !a.workspace.expanded_services.remove(&key) {
                    a.workspace.expanded_services.insert(key.clone());
                }
                if !key.starts_with("panel-") {
                    a.resize_disclosure(i, window, cx);
                }
                cx.notify();
            });
        }
    }

    pub(super) fn services(&self, key: String, snapshot: &Snapshot, history: bool) -> Div {
        div()
            .w_full()
            .min_w(px(0.))
            .my(px(8.))
            .child(self.inventory(key, snapshot, history, None))
    }

    pub(super) fn inventory(
        &self,
        key: String,
        snapshot: &Snapshot,
        history: bool,
        panel: Option<(&str, f32)>,
    ) -> Div {
        let side = panel.is_some();
        let width = panel.map_or_else(
            || {
                self.app
                    .workspace
                    .reading
                    .inner(self.app.workspace.center_width)
            },
            |(_, width)| width,
        );
        let p = self.p;
        let l = self.lang;
        let server = snapshot.server;
        let owner = self.owner.clone();
        let name = if snapshot.label.is_empty() {
            l.pick("服务列表", "Services")
        } else {
            &snapshot.label
        };
        let saved = history || (!self.message.streaming && self.app.file_target().is_none());
        let docker_only = snapshot.docker_only;
        let instances = self
            .presentation()
            .instances_for(key.strip_prefix("panel-").unwrap_or(&key))
            .is_some();
        let subtitle = if instances {
            l.pick("Nginx 实例", "Nginx instances")
        } else if docker_only {
            l.pick("Docker 容器", "Docker containers")
        } else {
            l.pick("服务清单", "Services")
        };
        let partial = snapshot.partial || snapshot.items.len() < snapshot.count;
        let search = self
            .app
            .workspace
            .card_search
            .as_ref()
            .filter(|(_, k, _)| *k == key);
        let query = panel
            .map(|(query, _)| query)
            .unwrap_or_else(|| search.map_or("", |(_, _, q)| q.as_str()));
        let page = self
            .app
            .workspace
            .service_pages
            .get(&key)
            .cloned()
            .unwrap_or_default();
        let filter = page.status.as_str();
        let expanded = page.expanded;
        let kind = page.kind.as_str();
        let mut rows = snapshot
            .items
            .iter()
            .enumerate()
            .filter(|(_, r)| kind.is_empty() || group(&r.kind) == kind)
            .filter(|(_, r)| matches_text(r, query, l))
            .collect::<Vec<_>>();
        let changed = if history {
            Default::default()
        } else {
            self.changed_services(snapshot)
        };
        let matches = |i: usize, r: &Observed, f: &str| {
            if f == "!changed" {
                changed.contains_key(&i)
            } else {
                f.is_empty() || state_group(r) == f
            }
        };
        rows.sort_by_key(|(i, r)| {
            if r.attention() {
                0
            } else if changed.contains_key(i) {
                1
            } else if r.stopped() {
                2
            } else {
                3
            }
        });
        let n = |f: &str| rows.iter().filter(|(i, r)| matches(*i, r, f)).count();
        let count = n(filter);
        let narrowed = !kind.is_empty() || !filter.is_empty() || !query.is_empty();
        let total = if !partial && narrowed {
            format!("{count} / {}", snapshot.count)
        } else if snapshot.items.len() < snapshot.count {
            format!(
                "{} {} / {}",
                l.pick("仅保留", "Saved"),
                snapshot.items.len(),
                snapshot.count
            )
        } else if partial {
            format!(
                "{} · {}",
                snapshot.items.len(),
                l.pick("部分结果", "Partial")
            )
        } else {
            snapshot.count.to_string()
        };
        let mut header = div()
            .flex()
            .items_center()
            .min_w(px(0.))
            .gap(px(8.))
            .px(px(10.))
            .pt(px(5.))
            .pb(px(10.))
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .child(if instances { Icon::Globe } else { Icon::Server }.tinted(20., p.ai))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .text_size(p.text(14.))
                    .line_height(p.text(22.))
                    .child(subtitle),
            )
            .child(
                div()
                    .id(format!("snapshot-total-{key}"))
                    .min_w(px(20.))
                    .truncate()
                    .tooltip(crate::gpui_chrome::hint(p, &total))
                    .text_color(p.fg_subtle)
                    .text_size(p.text(12.))
                    .child(total),
            )
            .child(div().flex_1())
            .when(saved, |h| {
                h.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .flex_none()
                        .child(Icon::History.symbol(13., p.fg_subtle))
                        .when(width >= 380. * p.scale, |d| {
                            d.child(l.pick("历史快照", "Snapshot"))
                        }),
                )
            })
            .child(
                div()
                    .id(format!("snapshot-host-{key}"))
                    .min_w(px(0.))
                    .truncate()
                    .text_size(p.text(12.))
                    .tooltip(crate::gpui_chrome::hint(p, name))
                    .child(
                        self.app
                            .servers
                            .iter()
                            .find(|s| s.id == server)
                            .map(|s| s.name.clone())
                            .unwrap_or_else(|| name.to_owned()),
                    ),
            );
        if !side {
            let id = self.message.id;
            let item_key = key.clone();
            let owner = self.owner.clone();
            header = header.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("side-{key}"))
                    .flex_none()
                    .px(px(5.))
                    .py(px(0.))
                    .line_height(p.text(19.))
                    .font_weight(FontWeight::NORMAL)
                    .text_size(p.text(12.))
                    .h(px(24.))
                    .motion_icon(Icon::RightPanel, 14., p.icon())
                    .aria_label(l.pick("在右侧查看", "Open in panel"))
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        l.pick("在右侧查看", "Open in panel"),
                    ))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner
                            .update(cx, |a, cx| a.preview_services(id, &item_key, None, w, cx));
                    }),
            );
        }
        if !instances
            && self.app.selected_server == Some(server)
            && !history
            && self.app.file_target().is_some_and(|t| t.1 == server)
        {
            header = header.child(
                rust_ops_ui::widgets::icon_button(p)
                    .id(format!("live-services-{key}"))
                    .motion_icon(Icon::Refresh, 14., p.icon())
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        l.pick("更新清单", "Refresh live services"),
                    ))
                    .on_click(move |_: &ClickEvent, _, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if a.file_target().is_some_and(|t| t.1 == server) {
                                a.open_live_services(server, docker_only, cx);
                            }
                        });
                    }),
            );
        }
        let mut card = frame(p).child(header.flex_none());
        if side || !instances || snapshot.items.len() > PREVIEW || narrowed {
            if let Some(types) = self.service_kinds(&key, snapshot, kind) {
                card = card.child(types);
            }
        }
        let filters = [
            (
                "",
                if partial {
                    l.pick("已保存", "Saved")
                } else {
                    l.pick("全部", "All")
                },
                rows.len(),
            ),
            ("!running", l.pick("运行中", "Running"), n("!running")),
            (
                "!issues",
                l.pick("异常/停止", "Issues/stopped"),
                n("!issues"),
            ),
            ("!enabled", l.pick("已启用", "Enabled"), n("!enabled")),
            (
                "!restarting",
                l.pick("重启中", "Restarting"),
                n("!restarting"),
            ),
            ("!other", l.pick("其他", "Other"), n("!other")),
            ("!changed", l.pick("状态变化", "Changed"), n("!changed")),
        ];
        if side || snapshot.items.len() >= PREVIEW || narrowed || search.is_some() {
            let mut strip = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(4.))
                .px(px(8.))
                .pb(px(7.));
            if side {
                card = card.child(
                    div()
                        .id(format!("panel-field-{key}"))
                        .mx(px(8.))
                        .mb(px(8.))
                        .flex_none()
                        .overflow_hidden()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(6.))
                        .h(p.text(30.))
                        .px(px(9.))
                        .bg(p.content)
                        .in_focus(|style| style.bg(p.accent_soft))
                        .child(Icon::Search.symbol(13., p.fg_muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .child(self.app.workspace.service_query.clone()),
                        )
                        .when(!query.is_empty(), |d| {
                            let owner = self.owner.clone();
                            d.child(
                                rust_ops_ui::widgets::icon_button(p)
                                    .id("clear-panel-search")
                                    .p(px(3.))
                                    .aria_label(l.pick("清除搜索", "Clear search"))
                                    .motion_icon(Icon::Close, 12., p.icon())
                                    .on_click(move |_: &ClickEvent, w, cx| {
                                        let _ = owner.update(cx, |a, cx| {
                                            a.workspace
                                                .service_query
                                                .update(cx, |input, cx| input.reset_text(cx));
                                            w.focus(
                                                &a.workspace
                                                    .service_query
                                                    .read(cx)
                                                    .focus_handle_clone(),
                                                cx,
                                            );
                                        });
                                    }),
                            )
                        }),
                );
            } else {
                let narrow = width < 475. * p.scale;
                let activate = self.toggle_card_search(key.clone());
                let mut field = div()
                    .id(format!("filter-field-{key}"))
                    .min_w(px(0.))
                    .when(narrow, |d| d.w_full())
                    .when(!narrow, |d| d.flex_1().min_w(px(130.)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(6.))
                    .px(px(9.))
                    .h(p.text(30.))
                    .bg(p.content)
                    .in_focus(|style| style.bg(p.accent_soft))
                    .text_size(p.text(12.))
                    .text_color(p.fg_subtle)
                    .child(Icon::Search.symbol(13., p.fg_muted));
                if search.is_some() {
                    field = field
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .child(self.app.workspace.card_query.clone()),
                        )
                        .child(
                            rust_ops_ui::widgets::icon_button(p)
                                .id(format!("clear-search-{key}"))
                                .p(px(3.))
                                .aria_label(l.pick("清除搜索", "Clear search"))
                                .motion_icon(Icon::Close, 12., p.icon())
                                .on_click(activate),
                        );
                } else {
                    field = field
                        .cursor_text()
                        .child(
                            div()
                                .min_w(px(0.))
                                .truncate()
                                .child(l.pick("搜索服务、路径或端口…", "Name, path or port…")),
                        )
                        .on_click(activate);
                }
                strip = strip.child(field);
            }
            for (i, (mode, title, count)) in filters.into_iter().enumerate() {
                if count == 0 && mode != filter && !mode.is_empty() {
                    continue;
                }
                let selected = filter == mode;
                strip = strip.child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("service-tab-{key}-{i}"))
                        .relative()
                        .px(px(if side { 6. } else { 9. }))
                        .when(side, |b| b.gap(px(4.)).rounded(px(6.)))
                        .h(p.text(if side { 27. } else { 30. }))
                        .py(px(0.))
                        .flex_none()
                        .text_size(p.text(13.))
                        .text_color(if selected { p.fg } else { p.fg_muted })
                        .when(selected, |b| {
                            b.bg(p.accent_soft)
                                .text_color(p.accent)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(title)
                        .child(
                            div()
                                .text_size(p.text(12.))
                                .text_color(if mode == "!issues" {
                                    p.danger
                                } else {
                                    p.fg_muted
                                })
                                .child(count.to_string()),
                        )
                        .on_click(self.service_filter(key.clone(), Selection::Status(mode))),
                );
            }
            let issues = rows
                .iter()
                .filter(|(i, r)| matches(*i, r, filter) && r.attention())
                .map(|(_, r)| *r)
                .collect::<Vec<_>>();
            if side
                && filter == "!issues"
                && !history
                && !issues.is_empty()
                && self.app.selected_server == Some(server)
            {
                let prompt = investigate(&issues, l);
                let owner = self.owner.clone();
                let id = self.message.id;
                strip = strip.child(div().flex_1()).child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("investigate-{key}"))
                        .motion_icon(Icon::Chat, 14., p.icon())
                        .child(format!(
                            "{} {} {}",
                            l.pick("排查", "Investigate"),
                            issues.len(),
                            l.pick("项异常", if issues.len() == 1 { "issue" } else { "issues" })
                        ))
                        .tooltip(crate::gpui_chrome::hint(
                            p,
                            l.pick("将只读排查请求填入对话", "Draft a read-only investigation"),
                        ))
                        .on_click(move |_: &ClickEvent, w, cx| {
                            let _ = owner
                                .update(cx, |a, cx| a.service_draft(server, id, &prompt, w, cx));
                        }),
                );
            }
            card = card.child(strip.flex_none());
        }
        let visible = shown(count, expanded);
        if count == 0 {
            card = card.child(
                div()
                    .p(px(10.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .text_color(p.fg_muted)
                    .text_size(p.text(12.))
                    .child(if docker_only && snapshot.count == 0 {
                        l.pick(
                            "这台服务器上没有 Docker 容器",
                            "No Docker containers on this server",
                        )
                    } else {
                        l.pick("没有匹配的服务", "No matching services")
                    })
                    .when(narrowed, |d| {
                        d.child(
                            button(p, ButtonKind::Ghost)
                                .id(format!("service-reset-{key}"))
                                .text_color(p.accent)
                                .child(l.pick("清除全部筛选", "Clear all filters"))
                                .on_click(self.service_filter(key.clone(), Selection::Reset)),
                        )
                    }),
            );
        }
        if let Some((_, width)) = panel {
            if count == 0 {
                return card;
            }
            let positions = rows
                .into_iter()
                .filter(|(i, r)| matches(*i, r, filter))
                .map(|(i, _)| (i, changed.get(&i).cloned()))
                .collect();
            return card.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pr(px(9.))
                    .child(self.panel_service_rows(key, positions, width))
                    .child(rust_ops_ui::motion::list_scrollbar(
                        "service-list-scrollbar",
                        &self.app.workspace.service_scroll,
                        p,
                    )),
            );
        }
        for (index, item) in rows
            .into_iter()
            .filter(|(i, r)| matches(*i, r, filter))
            .take(visible)
        {
            card = card.child(self.service_row(
                ServiceSurface::Chat(&key),
                index,
                item,
                server,
                history,
                changed.get(&index).map(String::as_str),
            ));
        }
        if count > PREVIEW {
            let label = if expanded {
                l.pick("收起服务列表", "Show fewer services").to_owned()
            } else if l == Language::En {
                format!("Show all {count} services")
            } else {
                format!("展开全部 {count} 个服务")
            };
            card = card.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("more-{key}"))
                    .w_full()
                    .justify_center()
                    .mt(px(4.))
                    .h(px(32.))
                    .py(px(0.))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(p.ai)
                    .child(if expanded { Icon::Up } else { Icon::Down }.symbol(12., p.ai))
                    .child(label)
                    .on_click(self.service_filter(key, Selection::Expand(!expanded))),
            );
        }
        card
    }
}

// Only place observed identifiers in a draft. No generated command, no automatic dispatch.
pub(super) fn investigate(items: &[&Observed], l: Language) -> String {
    let names = items
        .iter()
        .take(8)
        .map(|row| {
            let state = state_label(row.display_state(), l);
            let mut target = format!("{} {}", row.kind, row.name);
            if !row.identity.is_empty() && row.identity != row.name {
                target.push_str(&format!(" ({})", row.identity));
            }
            if l == Language::En {
                format!("{target} (previously {state})")
            } else {
                format!("{target}（上次状态为{state}）")
            }
        })
        .collect::<Vec<_>>();
    if l == Language::En {
        let scope = if items.len() > names.len() {
            format!("all {} observed issues, including ", items.len())
        } else {
            String::new()
        };
        format!("Check {scope}{} read-only. Verify current status and actual configuration paths without revealing credentials, then use recent logs to explain the cause, impact and next steps. Do not make changes.",names.join(", "))
    } else {
        let scope = if items.len() > names.len() {
            format!("清单中的 {} 项异常，包括 ", items.len())
        } else {
            String::new()
        };
        format!("请排查 {scope}{}。先确认现状和实际配置路径，隐藏凭据，再结合近期日志说明原因、影响和处理建议。只读检查，不做修改。",names.join("、"))
    }
}
impl DesktopApp {
    pub(super) fn service_draft(
        &mut self,
        server: rust_ops_common::ids::ServerId,
        id: MessageId,
        prompt: &str,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_server != Some(server) || !self.chat.messages.iter().any(|m| m.id == id) {
            return;
        }
        self.composer.update(cx, |input, cx| {
            if !input.text().lines().any(|line| line == prompt) {
                input.append_line(prompt, w, cx);
            }
        });
        self.workspace.replying_to = None;
        self.focus_composer(w, cx);
        cx.notify();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follow_up_uses_observed_target_and_status_without_copying_logs() {
        let item = Observed {
            kind: "systemd".into(),
            name: "custom.service".into(),
            identity: "custom.service".into(),
            state: "failed".into(),
            evidence: "do not copy raw logs".into(),
            ..Default::default()
        };
        let prompt = investigate(&[&item], Language::Zh);
        assert!(prompt.contains("custom.service（上次状态为失败）"));
        assert!(!prompt.contains(&item.evidence));
        assert!(matches_text(&item, "custom 失败", Language::Zh));
        assert!(!matches_text(&item, "custom 运行中", Language::Zh));
    }
    #[test]
    fn shell_or_failed_call_cannot_render_an_action() {
        let id = rust_ops_common::ids::ServerId::new();
        let mut step=AgentToolStep {context:None,tool:"run_command".into(),summary:"test".into(),content_offset:0,elapsed_ms:None,
            step_id:ToolCallId::new(),status:AgentToolStatus::Succeeded,output:serde_json::json!({"server":id,"label":"test","count":1,"partial":false,"items":[{"name":"worker","identity":"worker.service","kind":"systemd","state":"running","evidence":"worker.service loaded active running"}]}).to_string()};
        assert!(from_step(&step).is_none());
        step.tool = "service_snapshot".into();
        assert_eq!(from_step(&step).unwrap().1.server, id);
        step.output=serde_json::json!({"docker_only":true,"server":id,"label":"test","count":0,"partial":false,"items":[]}).to_string();
        let (_, empty) = from_step(&step).unwrap();
        assert!(empty.docker_only && empty.items.is_empty());
        step.status = AgentToolStatus::Failed;
        assert!(from_step(&step).is_none());
    }

    #[test]
    fn service_groups_do_not_count_unhealthy_containers_as_running() {
        let mut item = Observed {
            kind: "docker".into(),
            name: "custom-api".into(),
            state: "running".into(),
            identity: "api".into(),
            evidence: "Up 3 days (unhealthy)".into(),
            ..Default::default()
        };
        assert_eq!(state_group(&item), "!issues");
        item.evidence.clear();
        for (s, group) in [
            ("running", "!running"),
            ("restarting", "!restarting"),
            ("exited", "!issues"),
            ("inactive", "!issues"),
            ("enabled", "!enabled"),
            ("unknown", "!other"),
        ] {
            item.state = s.into();
            assert_eq!(state_group(&item), group);
        }
        item.kind = "systemd".into();
        item.state = "exited".into();
        assert_eq!(state_group(&item), "!other");
    }

    #[test]
    fn preview_counts_filtered_services_before_expansion() {
        for (count, hidden) in [(0, 0), (1, 0), (6, 0), (7, 1), (39, 33)] {
            assert_eq!(count - shown(count, false), hidden);
            assert_eq!(shown(count, true), count);
        }
    }
}
