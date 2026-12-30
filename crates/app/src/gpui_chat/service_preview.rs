//! Keep the original observation and load current config metadata separately.
mod rows;
use super::services::{investigate, kind_label, service_icon, state_badge, state_label};
use super::*;
use crate::{
    gpui_app::AuxTab,
    resources::{Observed, Snapshot},
};
use gpui::Div;
use rust_ops_common::ids::ServerId;
use rust_ops_ui::theme::mono_font;

pub(crate) struct ServicePreview {
    message: MessageId,
    key: String,
    server: ServerId,
    detail: Option<usize>,
}

impl ServicePreview {
    fn same_list(&self, message: MessageId, key: &str, server: ServerId) -> bool {
        self.message == message && self.key == key && self.server == server
    }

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
        // A detail opened from chat and the same row opened from the panel
        // share one selection. Keep the panel's search and scroll position.
        if let Some(index) = detail {
            if self
                .workspace
                .service_preview
                .as_ref()
                .is_some_and(|view| view.same_list(id, key, server))
            {
                self.select_snapshot_detail(id, key, index, w, cx);
                return;
            }
        }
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
        self.workspace.service_scroll = gpui::UniformListScrollHandle::new();
        self.workspace.service_preview = Some(ServicePreview {
            message: id,
            key: key.to_owned(),
            server,
            detail,
        });
        self.workspace
            .service_query
            .update(cx, |input, cx| input.set_text(query, w, cx));
        self.workspace.native.data.config_files = None;
        self.show_inspector(AuxTab::Services, cx);
        if detail.is_some() {
            self.focus_composer(w, cx);
        } else {
            w.focus(
                &self.workspace.service_query.read(cx).focus_handle_clone(),
                cx,
            );
        }
    }
    pub(crate) fn load_selected_config(&mut self, cx: &mut Context<Self>) {
        self.workspace.native.data.config_files = None;
        let Some((id, key, index)) = self.selected_service() else {
            return;
        };
        let identity = {
            let messages = self.render_messages.borrow();
            let Some((snapshot, false)) = messages
                .iter()
                .find(|m| m.id == id)
                .and_then(|m| lookup(m, key))
            else {
                return;
            };
            let Some(service) = snapshot.items.get(index) else {
                return;
            };
            (
                snapshot.server,
                service.kind.clone(),
                service.identity.clone(),
                service.name.clone(),
            )
        };
        self.discover_service_config(identity, cx);
    }

    pub(crate) fn selected_service(&self) -> Option<(MessageId, &str, usize)> {
        let view = self.workspace.service_preview.as_ref()?;
        Some((view.message, &view.key, view.detail?))
    }

    fn select_snapshot_detail(
        &mut self,
        id: MessageId,
        key: &str,
        index: usize,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let reusable = {
            let messages = self.render_messages.borrow();
            let Some((source, archived)) = messages
                .iter()
                .find(|m| m.id == id)
                .and_then(|m| lookup(m, key))
            else {
                return;
            };
            let Some(service) = source.items.get(index) else {
                return;
            };
            let Some(view) = self
                .workspace
                .service_preview
                .as_ref()
                .filter(|v| v.same_list(id, key, source.server))
            else {
                return;
            };
            view.detail == Some(index)
                && (archived
                    || self
                        .workspace
                        .native
                        .data
                        .config_files
                        .as_ref()
                        .is_some_and(|panel| {
                            panel.reusable_for(self.file_target(), source.server, service)
                        }))
        };
        if !reusable {
            if let Some(view) = self.workspace.service_preview.as_mut() {
                view.detail = Some(index);
            }
            self.workspace.native.data.config_files = None;
        }
        // refresh_inspector starts discovery only if there is no current request.
        self.show_inspector(AuxTab::Services, cx);
        self.focus_composer(w, cx);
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
            self.select_snapshot_detail(id, key, index, w, cx);
        } else {
            self.preview_services(id, key, Some(index), w, cx);
        }
    }

    pub(crate) fn render_service_preview(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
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
            return Some(self.snapshot_detail(
                view,
                snapshot,
                &snapshot.items[row],
                history,
                width,
                cx,
            ));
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
        let card = view.inventory(
            format!("panel-{key}"),
            snapshot,
            history,
            Some((&query, width)),
        );
        Some(
            card.flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .into_any_element(),
        )
    }
}

impl DesktopApp {
    fn snapshot_detail(
        &self,
        preview: &ServicePreview,
        snapshot: &Snapshot,
        service: &Observed,
        archived: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.lang();
        let p = self.palette();
        let server = snapshot.server;
        let source = preview.message;
        let bound =
            !archived && self.selected_server == Some(server) && !service.identity.is_empty();
        let connected = self.file_target().is_some_and(|t| t.1 == server);
        let online = bound && connected;
        let target = (
            server,
            service.kind.clone(),
            service.identity.clone(),
            service.name.clone(),
        );
        let back = button(&p, ButtonKind::Ghost)
            .id("back-to-snapshot")
            .px(px(3.))
            .motion_icon(Icon::Back, 14., p.icon())
            .font_weight(FontWeight::NORMAL)
            .child(l.pick("返回服务列表", "Back to services"))
            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                if let Some(panel) = a.workspace.service_preview.as_mut() {
                    panel.detail = None;
                    let search = a.workspace.service_query.read(cx).focus_handle_clone();
                    w.focus(&search, cx);
                    a.workspace.native.data.config_files = None;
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
            let target = target.clone();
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
        if connected && !bound {
            let docker_only = snapshot.docker_only || service.kind.eq_ignore_ascii_case("docker");
            actions = actions.child(
                button(&p, ButtonKind::Secondary)
                    .id("live-from-history")
                    .motion_icon(Icon::Refresh, 14., p.icon())
                    .child(l.pick("重新采集服务", "Refresh inventory"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.open_live_services(server, docker_only, cx)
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
                    .motion_icon(Icon::Chat, 14., IconInk::solid(p.on_accent))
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
                    .aria_label(l.pick("复制依据", "Copy evidence"))
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("复制依据", "Copy evidence"),
                    ))
                    .when(
                        !online || self.workspace.expanded || width >= 440. * p.scale,
                        |b| b.child(l.pick("复制依据", "Copy evidence")),
                    )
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
                    .when(
                        bound || connected || !service.evidence.trim().is_empty(),
                        |d| d.child(actions.mt(px(8.))),
                    ),
            )
            .when(!online || !self.has_service_paths(&target), |d| {
                let paths = service.recorded_paths();
                let offline = bound && !connected;
                d.when(offline || !paths.is_empty() || !service.ports.is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.line)
                            .bg(p.surface1)
                            .p(px(14.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(Icon::FolderOpen.symbol(16., p.accent))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(l.pick("路径与端口", "Paths and ports")),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .text_color(p.fg_muted)
                                            .text_size(p.text(11.))
                                            .child(l.pick("采集时记录", "At capture")),
                                    ),
                            )
                            .when(offline && paths.is_empty(), |c|c.child(div().text_color(p.fg_muted).text_size(p.text(12.5))
                                .child(l.pick("本次快照未记录路径。连接服务器后会自动查找配置文件和运行目录。","This snapshot has no paths. Connect to discover configuration files and working directories."))))
                            .when(!service.ports.is_empty(), |c| {
                                c.child(div().flex().flex_wrap().gap(px(5.)).children(
                                    service.ports.iter().map(|s| {
                                        div()
                                            .rounded(px(6.))
                                            .bg(p.surface2)
                                            .px(px(7.))
                                            .py(px(4.))
                                            .text_size(p.text(12.))
                                            .child(s.clone())
                                    }),
                                ))
                            })
                            .children(paths.into_iter().enumerate().map(|(i, path)| {
                                let text = path.to_owned();
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(Icon::File.symbol(14., p.fg_muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .font(mono_font())
                                            .text_size(p.text(12.5))
                                            .child(
                                                gpui_kit::base::SelectableText::new(
                                                    format!("recorded-path-{i}"),
                                                    text.clone(),
                                                )
                                                .in_paint_order(),
                                            ),
                                    )
                                    .child(
                                        button(&p, ButtonKind::Ghost)
                                            .id(("copy-recorded-path", i))
                                            .child(Icon::Copy.symbol(14., p.fg_muted))
                                            .aria_label(l.pick("复制路径", "Copy path"))
                                            .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    text.clone(),
                                                ))
                                            }),
                                    )
                            })),
                    )
                })
            })
            .when(online, |d| d.child(self.service_config(&target, cx)))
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
            ..Default::default()
        };
        let mut snapshot = Snapshot {
            docker_only: false,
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
        assert!(view.same_list(id, "test", server));
        assert!(!view.same_list(MessageId::new(), "test", server));
        assert!(!view.same_list(id, "different", server));
        assert!(!view.same_list(id, "test", ServerId::new()));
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
            docker_only: false,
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
                ..Default::default()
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
            previews: Default::default(),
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
