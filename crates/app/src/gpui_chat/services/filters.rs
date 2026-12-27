//! Filter the observed snapshot in place. Row indices continue to refer to the
//! original snapshot, including for unknown services without a dedicated adapter.
use super::*;
use crate::gpui_workspace::ServicePage;

pub(super) fn group(kind: &str) -> &str {
    match kind {
        "Docker" | "docker" | "container" => "docker",
        "" | "unknown" => "unknown",
        other => other,
    }
}

pub(super) enum Selection {
    Kind(String),
    Status(&'static str),
    Expand(bool),
    Reset,
}

impl Selection {
    fn apply(&self, page: &mut ServicePage) {
        match self {
            Self::Kind(kind) => {
                page.kind.clone_from(kind);
                page.expanded = false;
            }
            Self::Status(status) => page.status = status.to_string(),
            Self::Expand(expand) => page.expanded = *expand,
            Self::Reset => *page = ServicePage::default(),
        }
    }
}

impl timeline::Timeline<'_> {
    pub(super) fn service_filter(
        &self,
        key: String,
        selection: Selection,
    ) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut App) + 'static {
        let owner = self.owner.clone();
        let id = self.message.id;
        move |_, window, cx| {
            let _ = owner.update(cx, |a, cx| {
                let Some(i) = a.chat.messages.iter().position(|m| m.id == id) else {
                    return;
                };
                let panel = key.starts_with("panel-");
                selection.apply(a.workspace.service_pages.entry(key.clone()).or_default());
                if matches!(selection, Selection::Reset) {
                    if panel {
                        a.workspace
                            .service_query
                            .update(cx, |input, cx| input.reset_text(cx));
                    } else if a
                        .workspace
                        .card_search
                        .as_ref()
                        .is_some_and(|(_, active, _)| active == &key)
                    {
                        a.workspace
                            .card_query
                            .update(cx, |input, cx| input.reset_text(cx));
                    }
                }
                if panel {
                    a.workspace
                        .service_scroll
                        .scroll_to_item(0, gpui::ScrollStrategy::Nearest);
                } else {
                    a.resize_disclosure(i, window, cx);
                }
                cx.notify();
            });
        }
    }

    pub(super) fn service_kinds(
        &self,
        key: &str,
        snapshot: &Snapshot,
        selected: &str,
    ) -> Option<Div> {
        let mut counts = std::collections::BTreeMap::new();
        for row in &snapshot.items {
            *counts.entry(group(&row.kind)).or_insert(0usize) += 1;
        }
        if counts.len() < 2 && selected.is_empty() {
            return None;
        }
        let p = self.p;
        let l = self.lang;
        let mut strip = div()
            .flex_none()
            .flex()
            .items_center()
            .flex_wrap()
            .px(px(8.))
            .pb(px(7.))
            .gap(px(4.));
        // Type totals reflect the stored rows. Status totals below account for text and type.
        for (i, (kind, count)) in std::iter::once(("", snapshot.items.len()))
            .chain(counts)
            .enumerate()
        {
            let label = match kind {
                "" => l.pick("全部类型", "All types"),
                "unknown" => l.pick("其他类型", "Other types"),
                other => kind_label(other),
            };
            let active = selected == kind;
            strip = strip.child(
                button(p, ButtonKind::Ghost)
                    .id(format!("service-type-{key}-{i}"))
                    .flex_none()
                    .h(p.text(25.))
                    .px(px(8.))
                    .py(px(0.))
                    .rounded(px(5.))
                    .gap(px(5.))
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .when(active, |b| {
                        b.bg(p.accent_soft)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(div().max_w(px(128.)).truncate().child(label.to_owned()))
                    .child(count.to_string())
                    .on_click(
                        self.service_filter(key.to_owned(), Selection::Kind(kind.to_owned())),
                    ),
            );
        }
        Some(strip)
    }
}

#[test]
fn service_type_and_status_are_independent_and_reset_together() {
    let mut page = ServicePage::default();
    Selection::Status("!issues").apply(&mut page);
    Selection::Expand(true).apply(&mut page);
    Selection::Kind("docker".into()).apply(&mut page);
    assert!(!page.expanded);
    assert_eq!(group("container"), page.kind);
    assert_eq!(group("docker"), page.kind);
    assert_eq!(group("Docker"), page.kind);
    assert_ne!(group("custom-worker"), page.kind);
    assert_ne!(group("systemd"), page.kind);
    assert_eq!(page.status, "!issues");
    Selection::Reset.apply(&mut page);
    assert!(page.kind.is_empty() && page.status.is_empty());
}
