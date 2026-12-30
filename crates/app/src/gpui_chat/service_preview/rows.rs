use super::*;

impl timeline::Timeline<'_> {
    // Keep the header fixed. Resolve visible rows by original snapshot index.
    pub(in crate::gpui_chat) fn panel_service_rows(
        &self,
        key: String,
        rows: Vec<(usize, Option<String>)>,
        width: f32,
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
                            ServiceSurface::Panel(&key, width),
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

    pub(in crate::gpui_chat) fn service_row(
        &self,
        surface: ServiceSurface<'_>,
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
        let chat_width = self
            .app
            .workspace
            .reading
            .inner(self.app.workspace.center_width);
        let (list, side, compact) = surface.layout(chat_width, p.scale);
        let key = format!("{list}/{index}");
        let source = list.strip_prefix("panel-").unwrap_or(list);
        let selected = self.app.config.ui.right_panel_visible
            && self.app.aux_tab == crate::gpui_app::AuxTab::Services
            && self.app.selected_service() == Some((id, source, index));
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
            let short = service_surface::abbreviated_location(value, compact);
            if compact || kind.is_empty() {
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
                .rounded(px(6.))
                .flex_none()
                .cursor_pointer()
                .hover(move |s| s.bg(p.fg.opacity(0.065)))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .line_height(p.text(17.))
                .child(icon.symbol(if icon == Icon::Next { 12. } else { 14. }, p.fg_muted))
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
            .rounded(px(8.))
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
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if selected { p.surface1 } else { p.surface2 })
                        .child(
                            service_icon(&item.kind)
                                .tinted(16., if selected { p.ai } else { p.fg_muted }),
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
