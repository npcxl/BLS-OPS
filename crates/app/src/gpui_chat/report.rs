//! Fold only a repeated service breakdown. Keep original text, warnings and evidence.
use super::*;
use gpui::Div;
use rust_ops_ui::markdown::MarkdownBlock;
use std::collections::BTreeSet;

pub(super) fn service_totals(block: &MarkdownBlock, kinds: &BTreeSet<String>) -> bool {
    let MarkdownBlock::Table { rows, .. } = block else {
        return false;
    };
    if rows.len() < 2 || kinds.len() < 2 {
        return false;
    }
    let mut seen = BTreeSet::new();
    for row in rows {
        let Some(cell) = row.first() else {
            return false;
        };
        let kind = cell
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(['*', '~', '\x60'])
            .to_lowercase();
        if !kinds.contains(&kind)
            || !seen.insert(kind)
            || !row
                .get(1)
                .is_some_and(|s| s.chars().any(|c| c.is_ascii_digit()))
        {
            return false;
        }
    }
    true
}
impl timeline::Timeline<'_> {
    pub(super) fn path_handler(&self) -> Option<OpenPath> {
        let session = self.app.chat.current_session?;
        let m = self.message;
        let target = self.app.panel_server().filter(|&server| {
            if self.app.cluster().is_some()
                && (m.steps.is_empty() || m.steps.iter().any(|s| s.context.is_none()))
            {
                return false;
            }

            !self.app.config.ui.database_targets.contains_key(&session)
                && m.steps
                    .iter()
                    .filter_map(|s| s.context.as_ref())
                    .all(|c| c.server == server)
                && m.history_layout
                    .cards
                    .iter()
                    .chain(m.service_cards.values())
                    .all(|s| s.server == server)
        });
        let owner = self.owner.clone();
        let id = m.id;
        Some(std::sync::Arc::new(move |path, w, cx| {
            let _ = owner.update(cx, |app, cx| {
                if app.chat.current_session != Some(session)
                    || !app.chat.messages.iter().any(|m| m.id == id)
                {
                    return;
                }
                if !path.starts_with('/') {
                    app.open_web_page(path, w, cx);
                } else if target.is_some()
                    && app.panel_server() == target
                    && !app.config.ui.database_targets.contains_key(&session)
                {
                    app.reveal_reply_path(path, cx);
                } else {
                    app.notify_error("请切回文件所属的服务器后再打开。");
                }
            });
        }))
    }

    pub(super) fn report(
        &self,
        part: usize,
        blocks: &[MarkdownBlock],
        showing_services: bool,
    ) -> AnyElement {
        let p = self.p;
        let l = self.lang;
        let m = self.message;
        let open = self.path_handler();
        let copy = l.pick("复制", "Copy");
        let prepared = m.prepared_text(part);
        let render_slice = |start_item: usize, end_item: usize| -> Div {
            if let Some(prep) = prepared {
                rust_ops_ui::markdown_gpui::render_prepared_slice(
                    p,
                    &prep.items[start_item..end_item],
                    copy,
                    open.as_ref(),
                )
            } else {
                markdown_with_paths(
                    p,
                    blocks,
                    copy,
                    open.as_ref().map(|h| (m.paths.as_ref(), h)),
                )
            }
        };
        let Some(prep) = prepared else {
            return markdown_with_paths(
                p,
                blocks,
                copy,
                open.as_ref().map(|h| (m.paths.as_ref(), h)),
            )
            .into_any_element();
        };
        if !showing_services
            || m.service_kinds.len() < 2
            || !blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::Table { .. }))
        {
            if m.streaming
                && self.app.config.ui.interface_motion
                && !self.reduce
                && part + 1 == m.parts.len()
                && !prep.items.is_empty()
            {
                let mut col = div().flex().flex_col().w_full().min_w(px(0.));
                let last_ix = prep.items.len() - 1;
                for (pos, item) in prep.items.iter().enumerate() {
                    if pos > 0 && item.gap_above > 0. {
                        col = col.child(div().flex_none().h(p.text(item.gap_above)));
                    }
                    col = col.child(
                        rust_ops_ui::markdown_gpui::render_prepared_block_with_motion(
                            item.block_index,
                            p,
                            &item.block,
                            copy,
                            open.as_ref(),
                            pos == last_ix,
                        ),
                    );
                }
                return col.into_any_element();
            }
            return rust_ops_ui::markdown_gpui::render_prepared_markdown(
                p,
                prep,
                copy,
                open.as_ref(),
            )
            .into_any_element();
        }
        let kinds = m.service_kinds.as_ref();
        let mut body = div().flex().flex_col().w_full().min_w(px(0.)).gap(px(10.));
        let mut start = 0;
        for (item_ix, item) in prep.items.iter().enumerate() {
            let Some(raw_block) = blocks.get(item.block_index) else {
                continue;
            };
            if !service_totals(raw_block, kinds) {
                continue;
            }
            let id = format!("summary-{}-{part}-{}", m.id, item.block_index);
            let expanded = self.app.workspace.expanded_services.contains(&id);
            if start < item_ix {
                body = body.child(
                    div()
                        .id(format!("before-{id}"))
                        .child(render_slice(start, item_ix)),
                );
            }
            body = body.child(self.service_totals_toggle(id.clone(), expanded));
            if expanded {
                body = body.child(
                    div()
                        .id(format!("table-{id}"))
                        .child(render_slice(item_ix, item_ix + 1)),
                );
            }
            start = item_ix + 1;
        }
        if start == 0 {
            return rust_ops_ui::markdown_gpui::render_prepared_markdown(
                p,
                prep,
                copy,
                open.as_ref(),
            )
            .into_any_element();
        }
        if start < prep.items.len() {
            body = body.child(
                div()
                    .id("after-totals")
                    .child(render_slice(start, prep.items.len())),
            );
        }
        body.into_any_element()
    }

    pub(super) fn service_totals_toggle(&self, id: String, expanded: bool) -> gpui::Stateful<Div> {
        let p = self.p;
        let l = self.lang;
        div()
            .id(id.clone())
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_size(p.text(12.5))
            .text_color(p.fg_muted)
            .hover(move |d| d.text_color(p.fg))
            .child(rust_ops_ui::motion::AnimatedChevron::new(
                format!("tot-ch-{id}"),
                expanded,
                13.,
                p.fg_muted,
                self.app.config.ui.interface_motion && !self.reduce,
            ))
            .child(l.pick("分组统计明细", "Breakdown by service type"))
            .on_click(self.expand_card(id))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_tables_remain_expanded() {
        let kinds = BTreeSet::from(["alpha".into(), "beta".into()]);
        let table = |a: &str, b: &str| MarkdownBlock::Table {
            header: vec![],
            rows: vec![
                vec![a.into(), "2 running".into()],
                vec![b.into(), "1 failed".into()],
            ],
        };
        assert!(service_totals(&table("alpha 服务", "Beta"), &kinds));
        assert!(!service_totals(&table("alpha", "database"), &kinds));
        assert!(!service_totals(&table("alpha", "alpha"), &kinds));
    }
}
