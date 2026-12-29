//! Fold only a repeated service breakdown. Keep original text, warnings and evidence.
use super::*;
use rust_ops_ui::markdown::MarkdownBlock;
use std::collections::BTreeSet;

fn service_totals(block: &MarkdownBlock, kinds: &BTreeSet<String>) -> bool {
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
    fn path_handler(&self) -> Option<OpenPath> {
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
        let render = |piece: &[MarkdownBlock]| {
            markdown_with_paths(
                p,
                piece,
                l.pick("复制", "Copy"),
                open.as_ref().map(|h| (m.paths.as_ref(), h)),
            )
        };
        if !showing_services
            || m.service_cards.is_empty()
            || !blocks
                .iter()
                .any(|b| matches!(b, MarkdownBlock::Table { .. }))
        {
            return render(blocks).into_any_element();
        }
        let kinds = m
            .service_cards
            .values()
            .flat_map(|s| s.items.iter().map(|item| item.kind.to_lowercase()))
            .collect::<BTreeSet<_>>();
        let mut body = div().flex().flex_col().w_full().min_w(px(0.)).gap(px(10.));
        let mut start = 0;
        for (index, block) in blocks.iter().enumerate() {
            if !service_totals(block, &kinds) {
                continue;
            }
            let id = format!("summary-{}-{part}-{index}", m.id);
            let expanded = self.app.workspace.expanded_services.contains(&id);
            if start < index {
                body = body.child(
                    div()
                        .id(format!("before-{id}"))
                        .child(render(&blocks[start..index])),
                );
            }
            body = body.child(
                div()
                    .id(id.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_size(p.text(12.5))
                    .text_color(p.fg_muted)
                    .hover(move |d| d.text_color(p.fg))
                    .child(if expanded { Icon::Down } else { Icon::Next }.tinted(13., p.fg_muted))
                    .child(l.pick("分组统计明细", "Breakdown by service type"))
                    .on_click(self.expand_card(id.clone())),
            );
            if expanded {
                body = body.child(
                    div()
                        .id(format!("table-{id}"))
                        .child(render(&blocks[index..=index])),
                );
            }
            start = index + 1;
        }
        if start == 0 {
            return render(blocks).into_any_element();
        }
        if start < blocks.len() {
            body = body.child(div().id("after-totals").child(render(&blocks[start..])));
        }
        body.into_any_element()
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
