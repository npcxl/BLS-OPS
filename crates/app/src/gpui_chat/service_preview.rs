//! Inspect the exact message snapshot without triggering a fresh SSH sample.
use super::services::{investigate, kind_label};
use super::*;
use crate::{
    gpui_app::AuxTab,
    resources::{Observed, Snapshot},
};
use rust_ops_common::ids::ServerId;
use rust_ops_ui::theme::mono_font;

pub(crate) struct ServicePreview {
    message: MessageId,
    key: String,
    server: ServerId,
    detail: Option<usize>,
}

impl ServicePreview {
    fn selected(&self, snapshot: &Snapshot) -> Option<usize> {
        // Store the original row index, never its position in a sorted/filtered result.
        self.detail
            .filter(|&index| self.server == snapshot.server && index < snapshot.items.len())
    }
}

fn lookup<'a>(message: &'a RenderMessage, key: &str) -> Option<(&'a Snapshot, bool)> {
    for (i, snapshot) in message.history_layout.cards.iter().enumerate() {
        if key == format!("archive-{}-{i}", message.id) {
            return Some((snapshot, true));
        }
    }
    message
        .service_cards
        .iter()
        .find(|(id, _)| id.to_string() == key)
        .map(|(_, s)| (s, false))
}

impl DesktopApp {
    pub(super) fn preview_services(
        &mut self,
        id: MessageId,
        key: &str,
        detail: Option<usize>,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let server = {
            let messages = self.render_messages.borrow();
            let Some((source, _)) = messages
                .iter()
                .find(|m| m.id == id)
                .and_then(|m| lookup(m, key))
            else {
                return;
            };
            if detail.is_some_and(|index| index >= source.items.len()) {
                return;
            }
            source.server
        };
        let query = self
            .workspace
            .card_search
            .as_ref()
            .filter(|(i, k, _)| *i == id && k == key)
            .map(|(_, _, q)| q.clone())
            .unwrap_or_default();
        let filter = self
            .workspace
            .service_pages
            .get(key)
            .cloned()
            .unwrap_or_default();
        self.workspace
            .service_pages
            .insert(format!("panel-{key}"), filter);
        self.workspace.service_preview = Some(ServicePreview {
            message: id,
            key: key.to_owned(),
            server,
            detail,
        });
        self.workspace
            .service_query
            .update(cx, |input, cx| input.set_text(query, w, cx));
        self.show_inspector(AuxTab::Services, cx);
        if detail.is_none() {
            w.focus(
                &self.workspace.service_query.read(cx).focus_handle_clone(),
                cx,
            );
        }
    }
    pub(crate) fn selected_service(&self) -> Option<(MessageId, &str, usize)> {
        let view = self.workspace.service_preview.as_ref()?;
        Some((view.message, &view.key, view.detail?))
    }

    pub(super) fn inspect_snapshot(
        &mut self,
        id: MessageId,
        key: &str,
        index: usize,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = key.strip_prefix("panel-") {
            // A click inside the panel must not overwrite its own search with the chat's.
            if let Some(panel) = self
                .workspace
                .service_preview
                .as_mut()
                .filter(|p| p.key == key && p.message == id)
            {
                panel.detail = Some(index);
                cx.notify();
            }
        } else {
            self.preview_services(id, key, Some(index), w, cx);
        }
    }

    pub(crate) fn render_service_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.workspace.service_preview.as_ref()?;
        let id = view.message;
        let key = &view.key;
        let messages = self.render_messages.borrow();
        let (index, m) = messages.iter().enumerate().find(|(_, m)| m.id == id)?;
        let (snapshot, history) = lookup(m, key)?;
        if snapshot.server != view.server {
            return None;
        }
        if let Some(row) = view.selected(snapshot) {
            return Some(self.snapshot_detail(view, snapshot, &snapshot.items[row], history, cx));
        }
        let p = self.palette();
        let l = self.lang();
        let query = self
            .workspace
            .service_query
            .read(cx)
            .text()
            .trim()
            .to_lowercase();
        let view = timeline::Timeline {
            p: &p,
            lang: l,
            app: self,
            owner: cx.weak_entity(),
            message: m,
            index,
            reduce: cx.reduce_motion(),
        };
        let card = view.inventory(format!("panel-{key}"), snapshot, history, Some(&query));
        Some(card.flex_none().into_any_element())
    }
}

impl DesktopApp {
    fn snapshot_detail(
        &self,
        preview: &ServicePreview,
        snapshot: &Snapshot,
        service: &Observed,
        archived: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.lang();
        let p = self.palette();
        let server = snapshot.server;
        let source = preview.message;
        let bound =
            !archived && self.selected_server == Some(server) && !service.identity.is_empty();
        let online = bound && self.file_target().is_some_and(|t| t.1 == server);
        let back = button(&p, ButtonKind::Ghost)
            .id("back-to-snapshot")
            .px(px(3.))
            .motion_icon(Icon::Back, 14., p.icon())
            .font_weight(FontWeight::NORMAL)
            .child(l.pick("返回服务列表", "Back to services"))
            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                if let Some(panel) = a.workspace.service_preview.as_mut() {
                    panel.detail = None;
                }
                cx.notify();
            }));
        let label = self
            .servers
            .iter()
            .find(|s| s.id == server)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| snapshot.label.clone());
        let section = |title: &'static str, text: String, key: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .min_w(px(0.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(p.text(14.))
                        .child(title),
                )
                .child(
                    div()
                        .w_full()
                        .p(px(14.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.line)
                        .bg(p.surface1)
                        .font(mono_font())
                        .text_size(p.text(12.5))
                        .line_height(relative(1.65))
                        .child(gpui_kit::base::SelectableText::new(key, text).in_paint_order()),
                )
        };
        let mut actions = div().flex().flex_wrap().gap(px(6.));
        if online {
            let target = (
                server,
                service.kind.clone(),
                service.identity.clone(),
                service.name.clone(),
            );
            let previous = service.state.clone();
            actions = actions.child(
                button(&p, ButtonKind::Secondary)
                    .id("service-check")
                    .motion_icon(Icon::Refresh, 14., p.icon())
                    .child(l.pick("重新核验", "Recheck"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.recheck_service(&target, &previous, cx)
                    })),
            );
        }
        if bound {
            let draft = investigate(&[service], l);
            actions = actions.child(
                button(&p, ButtonKind::Primary)
                    .id("service-follow-up")
                    .min_h(px(32.))
                    .px(px(14.))
                    .motion_icon(Icon::Chat, 15., IconInk::solid(p.on_accent))
                    .child(l.pick("在对话中追问", "Ask in chat"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.workspace.expanded = false;
                        a.service_draft(server, source, &draft, w, cx)
                    })),
            );
        }
        if !service.evidence.trim().is_empty() {
            let evidence = service.evidence.clone();
            actions = actions.child(
                button(&p, ButtonKind::Secondary)
                    .id("service-proof")
                    .min_h(px(32.))
                    .motion_icon(Icon::Copy, 14., p.icon())
                    .child(l.pick("复制依据", "Copy evidence"))
                    .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                        cx.write_to_clipboard(ClipboardItem::new_string(evidence.clone()))
                    }),
            );
        }
        let field = |key: &'static str, value: AnyElement| {
            div()
                .flex()
                .items_center()
                .min_w(px(0.))
                .gap(px(12.))
                .py(px(9.))
                .text_size(p.text(13.))
                .border_t_1()
                .border_color(p.hairline)
                .child(
                    div()
                        .w(p.text(if l == Language::En { 100. } else { 76. }))
                        .flex_none()
                        .text_color(p.fg_muted)
                        .child(key),
                )
                .child(div().min_w(px(0.)).flex_1().child(value))
        };
        let kind = kind_label(&service.kind);
        let title = div()
            .flex()
            .items_center()
            .min_w(px(0.))
            .gap(px(12.))
            .mb(px(16.))
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded(px(8.))
                    .bg(p.ai_soft)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(services::service_icon(&service.kind).tinted(22., p.ai)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(p.text(19.))
                    .line_height(relative(1.35))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        gpui_kit::base::SelectableText::new("snapshot-name", service.name.clone())
                            .in_paint_order(),
                    ),
            );
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .pb(px(12.))
            .child(div().flex().items_center().child(back))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .rounded(px(8.))
                    .p(px(16.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.surface1)
                    .child(title)
                    .child(field(
                        l.pick("服务状态", "Service status"),
                        services::state_badge(&p, service, l).into_any_element(),
                    ))
                    .when(!label.is_empty(), |d| {
                        d.child(field(
                            l.pick("服务器", "Server"),
                            div().truncate().child(label).into_any_element(),
                        ))
                    })
                    .when(!kind.is_empty(), |d| {
                        d.child(field(
                            l.pick("服务类型", "Type"),
                            div().truncate().child(kind.to_owned()).into_any_element(),
                        ))
                    })
                    .when(!online, |d| {
                        d.child(field(
                            l.pick("数据来源", "Source"),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(Icon::History.symbol(14., p.fg_muted))
                                .child(l.pick("历史快照", "Saved snapshot"))
                                .into_any_element(),
                        ))
                    })
                    .when(bound || !service.evidence.trim().is_empty(), |d| {
                        d.child(actions.mt(px(8.)))
                    }),
            )
            .when(
                !service.identity.is_empty() && service.identity != service.name,
                |d| {
                    d.child(section(
                        l.pick("对象标识", "Identity"),
                        service.identity.clone(),
                        "snapshot-identity",
                    ))
                },
            )
            .when(!service.evidence.is_empty(), |d| {
                d.child(section(
                    l.pick("采集依据", "Evidence"),
                    service.evidence.clone(),
                    "snapshot-evidence",
                ))
            })
            .when(!bound, |d| {
                d.child(
                    div()
                        .text_size(p.text(12.))
                        .line_height(relative(1.65))
                        .text_color(p.fg_subtle)
                        .child(l.pick(
                            "仅展示保存的记录。请重新采集以确认当前状态。",
                            "Saved data only. Refresh the inventory to verify current status.",
                        )),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::cards::Layout;
    use rust_ops_common::ids::ToolCallId;

    #[test]
    fn detail_uses_original_row_and_rejects_missing_or_cross_server_targets() {
        let id = MessageId::new();
        let server = ServerId::new();
        let item = |name: &str| Observed {
            name: name.to_owned(),
            kind: "custom".into(),
            identity: name.into(),
            state: "unknown".into(),
            evidence: "observed".into(),
        };
        let mut snapshot = Snapshot {
            server,
            label: "test".into(),
            partial: false,
            count: 2,
            items: vec![item("worker"), item("custom-runner")],
        };
        let view = ServicePreview {
            message: id,
            key: "test".into(),
            server,
            detail: Some(1),
        };
        assert_eq!(
            snapshot.items[view.selected(&snapshot).unwrap()].name,
            "custom-runner"
        );
        snapshot.server = ServerId::new();
        assert_eq!(view.selected(&snapshot), None);
        snapshot.server = server;
        snapshot.items.pop();
        assert_eq!(view.selected(&snapshot), None);
    }

    #[test]
    fn archived_cards_stay_read_only_even_with_a_current_snapshot_in_the_same_message() {
        let id = MessageId::new();
        let server = ServerId::new();
        let snapshot = Snapshot {
            server,
            label: "test".into(),
            partial: false,
            count: 1,
            items: vec![Observed {
                name: "unfamiliar".into(),
                kind: "custom".into(),
                identity: "verified-id".into(),
                state: "running".into(),
                evidence: "custom".into(),
            }],
        };
        let step_id = ToolCallId::new();
        let source = ChatMessageView {
            id,
            role: "assistant".into(),
            content: "Status".into(),
            model: String::new(),
            created_at: 0,
            streaming: false,
            cancelled: false,
            error: None,
            sent_access: None,
            steps: vec![AgentToolStep {
                context: None,
                step_id,
                tool: "service_snapshot".into(),
                summary: "test".into(),
                content_offset: 0,
                elapsed_ms: None,
                status: AgentToolStatus::Succeeded,
                output: serde_json::to_string(&snapshot).unwrap(),
            }],
            history_layout: std::sync::Arc::new(Layout {
                cards: vec![snapshot],
                segments: vec![],
            }),
        };
        let rendered = build_render_message(&source);
        assert!(lookup(&rendered, &format!("archive-{id}-0")).unwrap().1);
        assert!(!lookup(&rendered, &step_id.to_string()).unwrap().1);
        assert!(lookup(&rendered, &format!("archive-{}-0", MessageId::new())).is_none());
        assert!(lookup(&rendered, &ToolCallId::new().to_string()).is_none());
    }
}
