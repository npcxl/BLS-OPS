//! Conversation turns are independent of the tool disclosures in a reply.
use super::*;

fn excerpt(text: &str, limit: usize) -> String {
    let raw = text
        .trim_start()
        .chars()
        .take(limit * 3)
        .collect::<String>();
    let plain = rust_ops_ui::markdown::plain_text(&raw);
    let clean = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let mut result: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() || raw.len() < text.trim_start().len() {
        result.push('…');
    }
    result
}

impl DesktopApp {
    pub(crate) fn jump_to_message(&mut self, item_ix: usize, offset_in_item: gpui::Pixels) {
        if item_ix >= self.chat.messages.len() {
            return;
        }
        self.following = false;
        self.chat_list.pause_following_tail();
        self.chat_list.scroll_to(gpui::ListOffset {
            item_ix,
            offset_in_item,
        });
    }

    pub(super) fn turn_ruler(&self, height: f32, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.palette();
        let messages = &self.chat.messages;
        let users = messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role == "user")
            .collect::<Vec<_>>();
        if users.len() < 2 {
            return None;
        }
        let current = self.chat_list.logical_scroll_top().item_ix;
        let selected = users.iter().rposition(|(i, _)| *i <= current).unwrap_or(0);
        let mut ticks = div()
            .id("turn-ticks")
            .w(px(16.))
            .max_h(px((height - 310.).max(80.)))
            .overflow_y_scroll()
            .opacity(0.)
            .group_hover("turn-ruler", |s| s.opacity(1.));
        for (n, (ix, item)) in users.into_iter().enumerate() {
            let id = item.id;
            let mut preview = excerpt(&item.content, 70);
            if let Some(m) = messages
                .get(ix + 1)
                .filter(|m| m.role == "assistant" && !m.content.trim().is_empty())
            {
                preview.push('\n');
                preview.push_str(&excerpt(&m.content, 95));
            }
            ticks = ticks.child(
                div()
                    .id(format!("turn-{id}"))
                    .w(px(16.))
                    .h(px(13.))
                    .flex()
                    .items_center()
                    .pl(px(2.))
                    .cursor_pointer()
                    .group("turn-mark")
                    .tooltip(crate::gpui_chrome::hint(&p, &preview))
                    .child(
                        div()
                            .w(px(if n == selected { 11. } else { 6. }))
                            .h(px(2.))
                            .rounded_full()
                            .bg(if n == selected {
                                p.fg_muted
                            } else {
                                p.fg.opacity(0.23)
                            })
                            .group_hover("turn-mark", move |s| s.w(px(13.)).bg(p.fg)),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                            a.jump_to_message(i, px(0.));
                            cx.notify();
                        }
                    })),
            );
        }
        Some(
            div()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .h_full()
                .w(px(16.))
                .flex()
                .flex_col()
                .justify_center()
                .group("turn-ruler")
                .child(ticks)
                .into_any_element(),
        )
    }
}

#[test]
fn preview_is_compact_plain_text() {
    assert_eq!(excerpt("**注意**  \n命令", 10), "注意 命令");
    assert_eq!(excerpt("运维任务🟢继续", 5), "运维任务🟢…");
}
