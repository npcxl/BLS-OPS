//! A card is created only from the dedicated executor's typed result. Never
//! use an assistant's markdown or arbitrary shell output to create actions.
use super::*;
use crate::resources::{Observed, Snapshot};
use gpui::Div;
use rust_ops_common::ids::ToolCallId;
pub(super) fn from_step(s: &AgentToolStep) -> Option<(ToolCallId, Snapshot)> {
    if s.status != AgentToolStatus::Succeeded || s.tool != "service_snapshot" {
        return None;
    }
    let data: Snapshot = serde_json::from_str(&s.output).ok()?;
    if data.items.is_empty() || data.items.len() > 48 || data.items.len() > data.count {
        return None;
    }
    Some((s.step_id, data))
}

impl timeline::Timeline<'_> {
    pub(super) fn services(&self, key: ToolCallId, snapshot: Snapshot) -> Div {
        let p = self.p;
        let lang = self.lang;
        let server = snapshot.server;
        let owner = self.owner.clone();
        let enabled = self.app.selected_server == Some(server);
        let label = if snapshot.partial {
            format!(
                "{} / {} · {}",
                snapshot.items.len(),
                snapshot.count,
                lang.pick("部分结果", "Partial results")
            )
        } else {
            format!("{} {}", snapshot.count, lang.pick("项服务", "services"))
        };
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .p(px(10.))
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .child(Icon::Server.tinted(14., p.fg_muted))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(snapshot.label),
            )
            .child(label);
        if enabled {
            header = header.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("live-services-{key}"))
                    .child(if snapshot.partial {
                        lang.pick("查看和搜索", "Browse & filter")
                    } else {
                        lang.pick("查看当前状态", "Live view")
                    })
                    .on_click(move |_: &ClickEvent, _, cx| {
                        let _ = owner.update(cx, |a, cx| a.open_live_services(server, cx));
                    }),
            );
        }
        let mut rows = div()
            .id(format!("snapshots-{key}"))
            .max_h(px(255.))
            .overflow_y_scroll();
        for (index, item) in snapshot.items.into_iter().enumerate() {
            rows = rows.child(self.service_row(format!("{key}-{index}"), item, server))
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.hairline)
            .overflow_hidden()
            .bg(p.fg.opacity(0.016))
            .child(header)
            .child(rows)
    }
    fn service_row(
        &self,
        key: String,
        item: Observed,
        server: rust_ops_common::ids::ServerId,
    ) -> Div {
        let p = self.p;
        let color = match item.state.as_str() {
            "failed" | "dead" => p.danger,
            "running" | "active" => p.success,
            "restarting" => p.warning,
            _ => p.fg_subtle,
        };
        let mut row = div()
            .border_t_1()
            .border_color(p.hairline)
            .flex()
            .items_center()
            .w_full()
            .gap(px(8.))
            .px(px(11.))
            .py(px(8.))
            .text_size(p.text(12.))
            .child(rust_ops_ui::widgets::dot(color))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(item.name.clone()),
                    )
                    .child(
                        div()
                            .text_color(p.fg_muted)
                            .text_size(p.text(11.))
                            .truncate()
                            .child(format!("{} · {}", item.kind, item.state)),
                    ),
            );
        let expanded = self.app.workspace.expanded_services.contains(&key);
        let owner = self.owner.clone();
        let id = self.message.id;
        let selected = key.clone();
        row = row.child(
            button(p, ButtonKind::Ghost)
                .id(format!("detail-{key}"))
                .child(if expanded {
                    self.lang.pick("收起", "Hide")
                } else {
                    self.lang.pick("详情", "Details")
                })
                .on_click(move |_: &ClickEvent, _, cx| {
                    let _ = owner.update(cx, |a, cx| {
                        let Some(i) = a.chat.messages.iter().position(|m| m.id == id) else {
                            return;
                        };
                        if !a.workspace.expanded_services.remove(&selected) {
                            a.workspace.expanded_services.insert(selected.clone());
                        }
                        a.chat_list.remeasure_items(i..i + 1);
                        cx.notify();
                    });
                }),
        );
        if self.app.selected_server == Some(server) {
            let owner = self.owner.clone();
            let prompt = format!(
                "只读核实 {} 服务 {}（标识 {}）当前状态及最近异常。",
                item.kind, item.name, item.identity
            );
            row = row.child(
                button(p, ButtonKind::Secondary)
                    .id(format!("inspect-{key}"))
                    .child(self.lang.pick("追问", "Ask"))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        let _ = owner.update(cx, |a, cx| {
                            if a.selected_server == Some(server) {
                                a.composer.update(cx, |input, cx| {
                                    let mut text = input.text();
                                    if !text.is_empty() {
                                        text.push('\n')
                                    }
                                    text.push_str(&prompt);
                                    input.set_text(text, w, cx)
                                });
                                a.focus_composer(w, cx)
                            }
                        });
                    }),
            );
        }
        if !expanded {
            return row;
        }
        let owner = self.owner.clone();
        let proof = item.evidence.clone();
        let mut actions = div().flex().items_center().flex_wrap().gap(px(6.)).child(
            button(p, ButtonKind::Ghost)
                .id(format!("proof-{key}"))
                .child(self.lang.pick("复制依据", "Copy evidence"))
                .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(proof.clone()))
                }),
        );
        if self.app.selected_server == Some(server) {
            let target = (server, item.kind, item.identity.clone(), item.name);
            let previous = item.state;
            actions = actions.child(
                button(p, ButtonKind::Secondary)
                    .id(format!("recheck-{key}"))
                    .child(self.lang.pick("重新核验", "Recheck"))
                    .on_click(move |_: &ClickEvent, _, cx| {
                        let _ = owner.update(cx, |a, cx| a.recheck_service(&target, &previous, cx));
                    }),
            );
        }
        div().w_full().child(row).child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(14.))
                .pb(px(8.))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(format!(
                    "{} · {}",
                    self.lang.pick("采集时的标识", "Observed identity"),
                    item.identity
                ))
                .child(item.evidence)
                .child(actions),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
