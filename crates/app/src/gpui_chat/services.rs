//! A card is created only from the dedicated executor's typed result. Never
//! use an assistant's markdown or arbitrary shell output to create actions.
use super::*;
use crate::resources::{Observed, Snapshot};
use gpui::Div;
use rust_ops_common::ids::ToolCallId;
use rust_ops_ui::theme::mono_font;
pub(super) fn from_step(s: &AgentToolStep) -> Option<(ToolCallId, Snapshot)> {
    if s.status != AgentToolStatus::Succeeded || s.tool != "service_snapshot" {
        return None;
    }
    let data: Snapshot = serde_json::from_str(&s.output).ok()?;
    if data.items.is_empty() || data.items.len() > data.count {
        return None;
    }
    Some((s.step_id, data))
}

fn kind_label(kind: &str) -> &str {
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

fn state_label(state: &str, l: Language) -> &str {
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

const PAGE: usize = 5;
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
    ]
    .join(" ")
    .to_lowercase();
    query.split_whitespace().all(|word| fields.contains(word))
}
fn matches_filter(item: &Observed, filter: &str) -> bool {
    match filter {
        "" => true,
        "!issues" => item.attention(),
        "!stopped" => item.stopped(),
        kind => kind_label(&item.kind) == kind,
    }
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
                        a.chat_list.remeasure_items(j..j + 1);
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
    fn service_page(
        &self,
        key: String,
        filter: String,
        page: usize,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut App) + 'static {
        let owner = self.owner.clone();
        let id = self.message.id;
        move |_, window, cx| {
            let _ = owner.update(cx, |a, cx| {
                let Some(i) = a.chat.messages.iter().position(|m| m.id == id) else {
                    return;
                };
                a.workspace
                    .service_pages
                    .insert(key.clone(), (filter.clone(), page));
                a.resize_disclosure(i, window, cx);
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
                a.resize_disclosure(i, window, cx);
                cx.notify();
            });
        }
    }

    pub(super) fn services(&self, key: String, snapshot: &Snapshot, history: bool) -> Div {
        let p = self.p;
        let l = self.lang;
        let server = snapshot.server;
        let owner = self.owner.clone();
        let name = if snapshot.label.is_empty() {
            l.pick("服务列表", "Services")
        } else {
            &snapshot.label
        };
        let subtitle = if history || (!self.message.streaming && self.app.file_target().is_none()) {
            l.pick("历史快照", "History")
        } else {
            l.pick("服务列表", "Services")
        };
        let partial = snapshot.partial || snapshot.items.len() < snapshot.count;
        let total = if snapshot.items.len() < snapshot.count {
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
            .gap(px(7.))
            .px(px(9.))
            .pb(px(6.))
            .pt(px(4.))
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .child(Icon::Server.tinted(14., p.fg_muted))
            .child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(name.to_owned()),
            )
            .child(format!("{subtitle} · {total}"))
            .child(div().flex_1());
        let search = self
            .app
            .workspace
            .card_search
            .as_ref()
            .filter(|(_, k, _)| *k == key);
        let query = search.map_or("", |(_, _, q)| q.as_str());
        if snapshot.items.len() > PAGE {
            let toggle = self.toggle_card_search(key.clone());
            header = header.child(
                rust_ops_ui::widgets::icon_button(p)
                    .id(format!("find-services-{key}"))
                    .motion_icon(
                        if search.is_some() {
                            Icon::Close
                        } else {
                            Icon::Search
                        },
                        14.,
                        p.icon(),
                    )
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        if search.is_some() {
                            l.pick("关闭筛选", "Close filter")
                        } else {
                            l.pick("搜索这份清单", "Search snapshot")
                        },
                    ))
                    .on_click(toggle),
            );
        }
        if self.app.selected_server == Some(server) {
            let connected = self.app.file_target().is_some_and(|t| t.1 == server);
            header = header.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("live-services-{key}"))
                    .px(px(6.))
                    .py(px(3.))
                    .motion_icon(
                        if connected {
                            Icon::Refresh
                        } else {
                            Icon::Server
                        },
                        13.,
                        p.icon(),
                    )
                    .child(if connected {
                        l.pick("更新清单", "Refresh")
                    } else {
                        l.pick("服务器详情", "Server")
                    })
                    .on_click(move |_: &ClickEvent, _, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if a.selected_server != Some(server) {
                                return;
                            }
                            if a.file_target().is_some_and(|t| t.1 == server) {
                                a.open_live_services(server, cx)
                            } else {
                                a.show_inspector(crate::gpui_app::AuxTab::Server, cx);
                            }
                        });
                    }),
            );
        }
        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .p(px(6.))
            .rounded(px(12.))
            .bg(p.fg.opacity(if p.dark { 0.055 } else { 0.035 }))
            .child(header);
        if search.is_some() {
            card = card.child(
                div()
                    .mx(px(7.))
                    .mb(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded_md()
                    .px(px(8.))
                    .py(px(5.))
                    .bg(p.content)
                    .child(Icon::Search.tinted(14., p.fg_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.app.workspace.card_query.clone()),
                    ),
            );
        }
        let (filter, page) = self
            .app
            .workspace
            .service_pages
            .get(&key)
            .map(|(f, p)| (f.as_str(), *p))
            .unwrap_or(("", 0));
        let mut rows = snapshot
            .items
            .iter()
            .enumerate()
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
                matches_filter(r, f)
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
        let mut kinds = std::collections::BTreeMap::new();
        for item in &snapshot.items {
            let kind = kind_label(&item.kind);
            if !kind.is_empty() {
                *kinds.entry(kind).or_insert(0usize) += 1;
            }
        }
        let n = |f: &str| rows.iter().filter(|(i, r)| matches(*i, r, f)).count();
        let mut filters = vec![
            (
                "",
                if !query.is_empty() {
                    l.pick("匹配", "Matches")
                } else if partial {
                    l.pick("已保存", "Saved")
                } else {
                    l.pick("全部", "All")
                },
                rows.len(),
            ),
            ("!issues", l.pick("异常", "Issues"), n("!issues")),
            ("!changed", l.pick("状态变化", "Changed"), n("!changed")),
            ("!stopped", l.pick("已停止", "Stopped"), n("!stopped")),
        ];
        if kinds.len() > 1 {
            filters.extend(kinds.into_keys().map(|kind| (kind, kind, n(kind))));
        }
        if snapshot.items.len() > PAGE || filters.iter().skip(1).any(|(_, _, n)| *n > 0) {
            let mut strip = div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(5.))
                .px(px(7.))
                .pb(px(5.));
            for (i, (mode, title, count)) in filters.into_iter().enumerate() {
                if count == 0 && mode != filter && !mode.is_empty() {
                    continue;
                }
                let selected = filter == mode;
                let tone = if mode == "!issues" {
                    p.danger
                } else if selected {
                    p.fg
                } else {
                    p.fg_muted
                };
                strip = strip.child(
                    button(
                        p,
                        if selected {
                            ButtonKind::Secondary
                        } else {
                            ButtonKind::Ghost
                        },
                    )
                    .id(format!("service-tab-{key}-{i}"))
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(p.text(12.))
                    .text_color(tone)
                    .child(format!("{title} {count}"))
                    .on_click(self.service_page(
                        key.clone(),
                        mode.to_owned(),
                        0,
                    )),
                );
            }
            let issues = rows
                .iter()
                .filter(|(i, r)| matches(*i, r, filter) && r.attention())
                .map(|(_, r)| *r)
                .collect::<Vec<_>>();
            if !history && !issues.is_empty() && self.app.selected_server == Some(server) {
                let prompt = investigate(&issues, l);
                let owner = self.owner.clone();
                let id = self.message.id;
                strip = strip.child(div().flex_1()).child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("investigate-{key}"))
                        .motion_icon(Icon::Chat, 13., p.icon())
                        .child(format!(
                            "{} {} {}",
                            l.pick("排查", "Investigate"),
                            issues.len(),
                            l.pick("项异常", "issues")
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
            card = card.child(strip);
        }
        let count = n(filter);
        let page = page.min(count.saturating_sub(1) / PAGE);
        let start = page * PAGE;
        if count == 0 {
            card = card.child(
                div()
                    .p(px(10.))
                    .text_color(p.fg_muted)
                    .text_size(p.text(12.))
                    .child(l.pick("没有匹配的服务", "No matching services")),
            );
        }
        let multiple_issues = rows
            .iter()
            .filter(|(i, r)| matches(*i, r, filter) && r.attention())
            .take(2)
            .count()
            > 1;
        for (index, item) in rows
            .into_iter()
            .filter(|(i, r)| matches(*i, r, filter))
            .skip(start)
            .take(PAGE)
        {
            card = card.child(self.service_row(
                format!("{key}-{index}"),
                item,
                server,
                history,
                multiple_issues,
                changed.get(&index).map(String::as_str),
            ));
        }
        if count > PAGE {
            let mut footer = div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(8.))
                .pt(px(4.))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(format!(
                    "{}–{} / {}",
                    start + 1,
                    (start + PAGE).min(count),
                    count
                ))
                .child(div().flex_1());
            if page > 0 {
                footer = footer.child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("prev-{key}"))
                        .child(l.pick("上一页", "Previous"))
                        .on_click(self.service_page(key.clone(), filter.to_owned(), page - 1)),
                );
            }
            if start + PAGE < count {
                footer = footer.child(
                    button(p, ButtonKind::Ghost)
                        .id(format!("next-{key}"))
                        .child(l.pick("下一页", "Next"))
                        .child(Icon::Next.tinted(12., p.fg_muted))
                        .on_click(self.service_page(key.clone(), filter.to_owned(), page + 1)),
                );
            }
            card = card.child(footer);
        }
        card
    }

    fn service_row(
        &self,
        key: String,
        item: &Observed,
        server: rust_ops_common::ids::ServerId,
        history: bool,
        multiple_issues: bool,
        prior: Option<&str>,
    ) -> Div {
        let p = self.p;
        let l = self.lang;
        let color = match item.display_state() {
            "failed" | "dead" | "unhealthy" | "error" => p.danger,
            "running" | "active" | "enabled" => p.success,
            "restarting" => p.warning,
            _ => p.fg_subtle,
        };
        let expanded = self.app.workspace.expanded_services.contains(&key);
        let badge = |label: String| {
            div()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(5.))
                .flex_none()
                .text_size(p.text(11.))
                .text_color(p.fg_muted)
                .bg(p.fg.opacity(0.055))
                .child(label)
        };
        let kind = kind_label(&item.kind);
        let name = div()
            .flex()
            .min_w(px(0.))
            .items_center()
            .flex_wrap()
            .gap(px(5.))
            .child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(p.text(13.))
                    .font(mono_font())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(item.name.clone()),
            )
            .when(!kind.is_empty(), |d| d.child(badge(kind.to_owned())))
            .when_some(prior, |d, s| {
                d.child(
                    div()
                        .text_size(p.text(11.5))
                        .text_color(p.fg_muted)
                        .child(format!("{} →", state_label(s, l))),
                )
            })
            .child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded_full()
                    .bg(color.opacity(if p.dark { 0.15 } else { 0.075 }))
                    .text_size(p.text(11.5))
                    .text_color(color)
                    .child(state_label(item.display_state(), l).to_owned()),
            );
        let description = item.description();
        let row = div()
            .id(format!("svc-{key}"))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .px(px(10.))
            .py(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .child(div().size(px(6.)).rounded_full().flex_none().bg(color))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(23.))
                    .child(name)
                    .when(!description.is_empty() && !expanded, |d| {
                        d.child(
                            div()
                                .min_w(px(0.))
                                .flex_1()
                                .text_color(p.fg_muted)
                                .text_size(p.text(12.))
                                .truncate()
                                .child(description),
                        )
                    }),
            )
            .child(if expanded { Icon::Down } else { Icon::Next }.tinted(14., p.fg_muted))
            .on_click(self.expand_card(key.clone()));
        let current =
            !history && !item.identity.is_empty() && self.app.selected_server == Some(server);
        let message_id = self.message.id;
        let mut outer = div().w_full().min_w(px(0.)).child(row);
        if expanded {
            let proof = item.evidence.clone();
            let recheck = self.owner.clone();
            let target = (
                server,
                item.kind.clone(),
                item.identity.clone(),
                item.name.clone(),
            );
            let previous = item.state.clone();
            let owner = self.owner.clone();
            let prompt = investigate(&[item], l);
            let mut details = div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .mx(px(10.))
                .ml(px(22.))
                .pb(px(8.))
                .text_size(p.text(12.5))
                .line_height(relative(1.65))
                .text_color(p.fg_muted);
            if history {
                details = details.child(l.pick(
                    "历史记录，仅供参考。当前状态需重新采集。",
                    "Historical status. Check live data for the current state.",
                ));
            } else if item.identity != item.name
                && !item.identity.is_empty()
                && !proof.contains(&item.identity)
            {
                details = details.child(div().font(mono_font()).child(item.identity.clone()));
            }
            if !proof.is_empty() {
                let evidence = if history {
                    proof.clone()
                } else {
                    proof.split_whitespace().collect::<Vec<_>>().join(" ")
                };
                details = details.child(
                    gpui_kit::base::SelectableText::new(format!("service-proof-{key}"), evidence)
                        .in_paint_order(),
                );
            }
            let actions = div()
                .flex()
                .gap(px(6.))
                .flex_wrap()
                .when(
                    current && self.app.file_target().is_some_and(|t| t.1 == server),
                    |d| {
                        d.child(
                            button(p, ButtonKind::Secondary)
                                .id(format!("recheck-{key}"))
                                .motion_icon(Icon::Refresh, 13., p.icon())
                                .child(l.pick("重新核验", "Recheck"))
                                .on_click(move |_: &ClickEvent, _, cx| {
                                    let _ = recheck.update(cx, |a, cx| {
                                        a.recheck_service(&target, &previous, cx)
                                    });
                                }),
                        )
                    },
                )
                .when(!proof.is_empty(), |d| {
                    d.child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("proof-{key}"))
                            .motion_icon(Icon::Copy, 13., p.icon())
                            .child(l.pick("复制依据", "Copy evidence"))
                            .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                                cx.write_to_clipboard(ClipboardItem::new_string(proof.clone()))
                            }),
                    )
                })
                .when(current && (!item.attention() || multiple_issues), |d| {
                    d.child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("inspect-{key}"))
                            .motion_icon(Icon::Chat, 13., p.icon())
                            .child(l.pick("追问", "Ask"))
                            .on_click(move |_: &ClickEvent, w, cx| {
                                let _ = owner.update(cx, |a, cx| {
                                    a.service_draft(server, message_id, &prompt, w, cx);
                                });
                            }),
                    )
                });
            outer = outer.child(details.child(actions));
        }
        outer
    }
}

// Only place observed identifiers in a draft. No generated command, no automatic dispatch.
fn investigate(items: &[&Observed], l: Language) -> String {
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
        format!("Check {scope}{} read-only. Verify current status, then use recent logs to explain the cause, impact and next steps. Do not make changes.",names.join(", "))
    } else {
        let scope = if items.len() > names.len() {
            format!("清单中的 {} 项异常，包括 ", items.len())
        } else {
            String::new()
        };
        format!("请排查 {scope}{}。先确认现状，再结合近期日志说明原因、影响和处理建议。只读检查，不做修改。",names.join("、"))
    }
}
impl DesktopApp {
    fn service_draft(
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
            let mut text = input.text();
            if !text.lines().any(|line| line == prompt) {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(prompt);
                input.set_text(text, w, cx);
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
        let mut step=AgentToolStep{tool:"run_command".into(),summary:"test".into(),content_offset:0,elapsed_ms:None,
            step_id:ToolCallId::new(),status:AgentToolStatus::Succeeded,output:serde_json::json!({"server":id,"label":"test","count":1,"partial":false,"items":[{"name":"worker","identity":"worker.service","kind":"systemd","state":"running","evidence":"worker.service loaded active running"}]}).to_string()};
        assert!(from_step(&step).is_none());
        step.tool = "service_snapshot".into();
        assert_eq!(from_step(&step).unwrap().1.server, id);
        step.status = AgentToolStatus::Failed;
        assert!(from_step(&step).is_none());
    }
}
