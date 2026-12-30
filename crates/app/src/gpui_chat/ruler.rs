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
    pub(crate) fn jump_to_message(&mut self, msg_ix: usize, offset_in_item: gpui::Pixels) {
        self.jump_to_message_row(msg_ix, 0, offset_in_item);
    }

    pub(crate) fn jump_to_message_row(
        &mut self,
        msg_ix: usize,
        row_in_msg: usize,
        offset_in_item: gpui::Pixels,
    ) {
        let Some(range) = self.chat_rows.borrow().message_range(msg_ix) else {
            return;
        };
        let item_ix = (range.start + row_in_msg).min(range.end.saturating_sub(1));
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
        if messages
            .iter()
            .filter(|m| m.role == "user")
            .nth(1)
            .is_none()
        {
            return None;
        }
        let rail = div()
            .id("turn-ruler")
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .h_full()
            .w(px(16.))
            .flex()
            .flex_col()
            .justify_center()
            .on_hover(cx.listener(|a, over: &bool, _, cx| {
                if a.workspace.ruler_hovered != *over {
                    a.workspace.ruler_hovered = *over;
                    cx.notify();
                }
            }));
        // Inactive rails should not build every tick and parse every excerpt
        // on every frame of an unrelated animation or streamed response.
        if !self.workspace.ruler_hovered {
            return Some(rail.into_any_element());
        }
        let users = messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role == "user")
            .collect::<Vec<_>>();
        let current_row = self.chat_list.logical_scroll_top().item_ix;
        let current = self
            .chat_rows
            .borrow()
            .row_to_message(current_row)
            .map_or(0, |(msg_ix, _)| msg_ix);
        let selected = users.iter().rposition(|(i, _)| *i <= current).unwrap_or(0);
        let motion = self.motion_enabled(cx);
        let mut ticks = div()
            .id("turn-ticks")
            .w(px(16.))
            .max_h(px((height - 310.).max(80.)))
            .overflow_y_scroll();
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
                    .child(RulerTick {
                        id: SharedString::from(format!("turn-tick-{id}")),
                        selected: n == selected,
                        active_color: p.fg_muted,
                        idle_color: p.fg.opacity(0.23),
                        hover_color: p.fg,
                        enabled: motion,
                    })
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                            a.jump_to_message(i, px(0.));
                            cx.notify();
                        }
                    })),
            );
        }
        Some(
            rail.child(rust_ops_ui::motion::enter_fade(
                "turn-ticks-fade",
                rust_ops_ui::motion::FAST,
                motion,
                div().w_full().child(ticks),
            ))
            .into_any_element(),
        )
    }
}

#[derive(IntoElement)]
struct RulerTick {
    id: SharedString,
    selected: bool,
    active_color: gpui::Rgba,
    idle_color: gpui::Rgba,
    hover_color: gpui::Rgba,
    enabled: bool,
}

impl RenderOnce for RulerTick {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let t = gpui_kit::base::motion::transition(
            self.id,
            if self.selected { 1.0_f32 } else { 0.0_f32 },
            rust_ops_ui::motion::transition_policy(rust_ops_ui::motion::FAST, self.enabled),
            window,
            cx,
        )
        .clamp(0.0, 1.0);
        let width = 6.0 + 5.0 * t;
        let bg = rust_ops_ui::motion::mix_rgba(self.idle_color, self.active_color, t);
        let hover = self.hover_color;
        div()
            .w(px(width))
            .h(px(2.))
            .rounded_full()
            .bg(bg)
            .group_hover("turn-mark", move |s| s.w(px(13.)).bg(hover))
    }
}

#[test]
fn preview_is_compact_plain_text() {
    assert_eq!(excerpt("**注意**  \n命令", 10), "注意 命令");
    assert_eq!(excerpt("运维任务🟢继续", 5), "运维任务🟢…");
}
