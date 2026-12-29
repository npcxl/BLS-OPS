//! Keep the original observation and load current config metadata separately.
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
                // The list field is about to unmount. Keep shortcuts on a visible focus path.
                self.focus_composer(w, cx);
                self.load_selected_config(cx);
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
                    .aria_label(l.pick("复制依据", "Copy evidence"))
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("复制依据", "Copy evidence"),
                    ))
                    .when(
                        !online
                            || self.workspace.expanded
                            || self.config.ui.right_panel_width >= 440. * p.scale,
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
                                            .rounded(px(4.))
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

impl timeline::Timeline<'_> {
    // Keep the header fixed. Resolve visible rows by original snapshot index.
    pub(super) fn panel_service_rows(
        &self,
        key: String,
        rows: Vec<(usize, Option<String>)>,
    ) -> AnyElement {
        let owner = self.owner.clone();
        let id = self.message.id;
        let reduce = self.reduce;
        gpui::uniform_list(
            format!("services-{key}"),
            rows.len(),
            move |range, _, cx| {
                let Some(entity) = owner.upgrade() else {
                    return vec![];
                };
                let app = entity.read(cx);
                let messages = app.render_messages.borrow();
                let Some((index, message)) = messages.iter().enumerate().find(|(_, m)| m.id == id)
                else {
                    return vec![];
                };
                let Some((snapshot, history)) = lookup(message, key.trim_start_matches("panel-"))
                else {
                    return vec![];
                };
                let p = app.palette();
                let timeline = timeline::Timeline {
                    p: &p,
                    lang: app.lang(),
                    app,
                    owner: owner.clone(),
                    message,
                    index,
                    reduce,
                };
                range
                    .map(|pos| {
                        let (idx, previous) = &rows[pos];
                        let Some(item) = snapshot.items.get(*idx) else {
                            return div();
                        };
                        timeline.service_row(
                            &key,
                            *idx,
                            item,
                            snapshot.server,
                            history,
                            previous.as_deref(),
                        )
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(&self.app.workspace.service_scroll)
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .into_any_element()
    }
    pub(super) fn service_row(
        &self,
        list: &str,
        index: usize,
        item: &Observed,
        server: rust_ops_common::ids::ServerId,
        history: bool,
        prior: Option<&str>,
    ) -> Div {
        let p = self.p;
        let l = self.lang;
        let id = self.message.id;
        let owner = self.owner.clone();
        let key = format!("{list}/{index}");
        let source = list.strip_prefix("panel-").unwrap_or(list);
        let selected = self.app.config.ui.right_panel_visible
            && self.app.aux_tab == crate::gpui_app::AuxTab::Services
            && self.app.selected_service() == Some((id, source, index));
        let side = list.starts_with("panel-");
        let compact = if side {
            !self.app.workspace.expanded && self.app.config.ui.right_panel_width < 380. * p.scale
        } else {
            self.app
                .workspace
                .reading
                .inner(self.app.workspace.center_width)
                < 380. * p.scale
        };
        let kind = kind_label(&item.kind);
        let desc = item.description();
        let paths = item.recorded_paths();
        let subline = if kind.is_empty() {
            desc.to_owned()
        } else if desc.is_empty() {
            kind.to_owned()
        } else {
            format!("{kind}  ·  {desc}")
        };
        let mut hint = if subline.is_empty() {
            item.name.clone()
        } else {
            format!("{}\n{}", item.name, subline)
        };
        for value in paths
            .iter()
            .copied()
            .chain(item.ports.first().map(String::as_str))
            .take(3)
        {
            hint.push('\n');
            hint.push_str(value);
        }
        // The panel uses fixed-height virtual rows. Prioritise an actual location
        // over a long tag or container ID; the tooltip retains the full detail.
        let location = paths
            .first()
            .copied()
            .or_else(|| item.ports.first().map(String::as_str));
        let subline = if let Some(value) = location.filter(|_| side || compact) {
            let short = abbreviated_location(value);
            if kind.is_empty() {
                short
            } else {
                format!("{kind}  ·  {short}")
            }
        } else {
            subline
        };
        let body = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(p.text(14.))
                    .line_height(p.text(20.))
                    .child(item.name.clone()),
            )
            .when(!subline.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .truncate()
                        .text_color(p.fg_subtle)
                        .text_size(p.text(12.))
                        .line_height(p.text(17.))
                        .child(subline),
                )
            });
        let body = body.when(!side && !compact, |d| {
            let info = [
                (Icon::Network, item.ports.first().map(String::as_str)),
                (Icon::File, paths.first().copied()),
            ];
            d.when(!paths.is_empty() || !item.ports.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .gap(px(8.))
                        .mt(px(2.))
                        .children(info.into_iter().filter_map(|(icon, value)| {
                            Some(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .min_w_0()
                                    .when(icon == Icon::Network, |d| d.flex_none().max_w(px(160.)))
                                    .text_size(p.text(11.5))
                                    .text_color(p.fg_muted)
                                    .child(icon.symbol(12., p.fg_muted))
                                    .child(div().min_w_0().truncate().child(value?.to_owned())),
                            )
                        })),
                )
            })
        });
        let action = |icon: Icon, label: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .px(px(if compact || side { 5. } else { 7. }))
                .h(p.text(28.))
                .rounded(px(4.))
                .flex_none()
                .cursor_pointer()
                .hover(move |s| s.bg(p.fg.opacity(0.065)))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .line_height(p.text(17.))
                .child(icon.symbol(if icon == Icon::Next { 11. } else { 14. }, p.fg_muted))
                .when(!side && !compact && icon != Icon::Next, |d| d.child(label))
        };
        let list = list.to_owned();
        let mut row = div()
            .id(format!("svc-{key}"))
            .when(side, |d| d.h(p.text(54.)).overflow_hidden())
            .flex()
            .items_center()
            .w_full()
            .min_w(px(0.))
            .relative()
            .rounded(px(5.))
            .px(px(9.))
            .py(px(7.))
            .gap(px(if compact || side { 6. } else { 10. }))
            .cursor_pointer()
            .when(selected, |r| {
                r.bg(p.active).child(rust_ops_ui::widgets::selection_bar(p))
            })
            .hover(move |r| r.bg(if selected { p.active } else { p.hover }))
            .aria_label(format!("{} {}", l.pick("详情", "Details"), item.name))
            .tooltip(crate::gpui_chrome::hint(p, &hint))
            .when(!compact, |r| {
                r.child(
                    div()
                        .flex_none()
                        .size(px(30.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if selected { p.surface1 } else { p.surface2 })
                        .child(
                            service_icon(&item.kind)
                                .tinted(17., if selected { p.ai } else { p.fg_muted }),
                        ),
                )
            })
            .child(body)
            .when_some(prior, |d, s| {
                d.child(
                    div()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .child(format!("{} →", state_label(s, l))),
                )
            })
            .child(
                state_badge(p, item, l)
                    .w(p.text(if l == Language::En { 103. } else { 65. }))
                    .flex_none(),
            )
            .when(!side, |r| {
                r.child(
                    action(Icon::Next, l.pick("详情", "Details"))
                        .id(format!("open-{key}"))
                        .aria_label(l.pick("详情", "Details"))
                        .tooltip(crate::gpui_chrome::hint(
                            p,
                            l.pick("在右侧查看详情", "View details"),
                        )),
                )
            })
            .on_click(move |_: &ClickEvent, w, cx| {
                let _ = owner.update(cx, |a, cx| a.inspect_snapshot(id, &list, index, w, cx));
            });
        if !history
            && !item.identity.is_empty()
            && self.app.selected_server == Some(server)
            && self.app.file_target().is_some_and(|t| t.1 == server)
        {
            let target = (
                server,
                item.kind.clone(),
                item.identity.clone(),
                item.name.clone(),
            );
            let previous = item.state.clone();
            let owner = self.owner.clone();
            row = row.child(
                action(Icon::Refresh, l.pick("重新核验", "Recheck"))
                    .id(format!("recheck-{key}"))
                    .tooltip(crate::gpui_chrome::hint(p, l.pick("重新核验", "Recheck")))
                    .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                        cx.stop_propagation();
                        let _ = owner.update(cx, |a, cx| a.recheck_service(&target, &previous, cx));
                    }),
            );
        }
        div().w_full().min_w(px(0.)).my(px(1.)).child(row)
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

fn abbreviated_location(value: &str) -> String {
    if value.chars().count() <= 31 || !value.starts_with('/') {
        return value.to_owned();
    }
    let last = value
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(value);
    if last.chars().count() > 26 {
        let end = last
            .chars()
            .skip(last.chars().count() - 22)
            .collect::<String>();
        return format!("/…/…{end}");
    }
    let mut path = last;
    for (i, _) in value.rmatch_indices('/').skip(1) {
        let candidate = &value[i + 1..];
        if candidate.chars().count() > 27 {
            break;
        }
        path = candidate;
    }
    format!("/…/{path}")
}

#[test]
fn panel_locations_keep_the_filename_and_never_change_the_actual_path() {
    let full = "/opt/project/very/long/deployment/路径/compose.yml";
    let shown = abbreviated_location(full);
    assert!(shown.ends_with("/路径/compose.yml") && shown.chars().count() <= 31);
    assert_eq!(abbreviated_location("/opt/app"), "/opt/app");
    assert_eq!(abbreviated_location("127.0.0.1:3000"), "127.0.0.1:3000");
    assert!(
        abbreviated_location("/custom/生产环境/服务配置文件超长名字测试abcdef1234567890.yaml")
            .ends_with(".yaml")
    );
}
