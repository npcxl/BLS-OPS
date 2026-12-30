use super::*;
use gpui::{Animation, AnimationExt};
use rust_ops_ui::theme::ui_font;

impl Alert {
    fn title(self, l: Language) -> &'static str {
        if self.test {
            return l.pick("桌面通知预览", "Desktop notification preview");
        }
        match self.target {
            Destination::Approval(..) => l.pick("有操作等待确认", "Approval required"),
            Destination::Question(..) => l.pick("任务等待你的答复", "A task needs your input"),
            Destination::Review(_, _, finish) => finish.label(l),
            Destination::Reply(..) if self.level == NoticeLevel::Success => {
                l.pick("回复已完成", "Reply ready")
            }
            Destination::Job(_) if self.level == NoticeLevel::Success => {
                l.pick("自动化任务已完成", "Automation complete")
            }
            Destination::Background(_) if self.level == NoticeLevel::Success => {
                l.pick("后台任务已完成", "Task complete")
            }
            Destination::Reply(..) if self.level == NoticeLevel::Error => {
                l.pick("回复失败", "Reply failed")
            }
            Destination::Job(_) if self.level == NoticeLevel::Error => {
                l.pick("自动化任务失败", "Automation failed")
            }
            Destination::Background(_) if self.level == NoticeLevel::Error => {
                l.pick("后台任务失败", "Task failed")
            }
            _ => label(self.level, l),
        }
    }

    fn action(self, l: Language) -> &'static str {
        match self.target {
            Destination::Approval(..) => l.pick("查看审批", "Review"),
            Destination::Question(..) => l.pick("去答复", "Reply"),
            Destination::Reply(..) | Destination::Review(..) => l.pick("查看对话", "Open chat"),
            Destination::Job(_) => l.pick("查看报告", "View report"),
            Destination::Background(_) => l.pick("查看任务", "View task"),
            Destination::Inbox => l.pick("通知中心", "Notifications"),
        }
    }
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // WM_MOUSELEAVE updates the window even when the pointer crosses
        // the edge without a final mouse move inside the card.
        self.queue.hover(window.is_window_hovered(), Instant::now());
        let p = self.p;
        let l = self.lang;
        let item = self.queue.current;
        let serial = self.serial;
        let close = l.pick("关闭通知", "Dismiss alert");
        let close_button = div()
            .id(("dismiss", serial))
            .role(gpui::Role::Button)
            .aria_label(close)
            .flex_none()
            .size(p.text(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .hover(move |s| s.bg(p.active))
            .child(Icon::Close.tinted(13., p.fg_muted))
            .on_click(cx.listener(move |card, _: &ClickEvent, w, cx| {
                cx.stop_propagation();
                if serial == card.serial {
                    card.dismiss(w, cx);
                }
            }));
        let brand = div()
            .flex_none()
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.fg_muted)
            .child("Airlock");
        let title = div()
            .min_w_0()
            .truncate()
            .text_color(if item.level == NoticeLevel::Error {
                p.danger
            } else {
                p.fg
            })
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(p.text(14.))
            .child(item.title(l));
        let header = div()
            .flex()
            .w_full()
            .items_center()
            .gap(p.text(9.))
            .child(brand);
        let heading = if self.compact {
            header.child(title.flex_1()).child(close_button)
        } else {
            div()
                .flex()
                .flex_col()
                .gap(p.text(5.))
                .child(
                    header
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_color(p.fg_subtle)
                                .child(item.time.format("%H:%M").to_string()),
                        )
                        .child(close_button),
                )
                .child(title)
        };
        let action = item.action(l);
        let waiting = self.queue.waiting.len();
        let link = div()
            .id(("notice-action", serial))
            .flex()
            .px(p.text(7.))
            .h(p.text(24.))
            .rounded(px(6.))
            .hover(move |s| s.bg(p.active))
            .items_center()
            .gap(px(3.))
            .text_color(p.accent)
            .font_weight(FontWeight::MEDIUM)
            .text_size(p.text(12.))
            .child(action)
            .child(Icon::Next.tinted(11., p.accent));
        let actions = div()
            .flex()
            .items_center()
            .gap(p.text(6.))
            .when(waiting > 0, |d| {
                d.child(div().text_color(p.fg_muted).child(if l == Language::Zh {
                    format!("还有 {waiting} 条")
                } else {
                    format!("{waiting} more")
                }))
            })
            .child(div().flex_1())
            .when(item.target != Destination::Inbox, |d| {
                let inbox = l.pick("通知中心", "Notifications");
                d.child(
                    div()
                        .id(("open-inbox", serial))
                        .role(gpui::Role::Button)
                        .aria_label(inbox)
                        .flex()
                        .items_center()
                        .px(p.text(7.))
                        .h(p.text(24.))
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .rounded(px(6.))
                        .hover(move |s| s.bg(p.active).text_color(p.fg))
                        .child(inbox)
                        .on_click(cx.listener(move |card, _: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            if serial == card.serial {
                                (card.activate)(Destination::Inbox);
                                w.remove_window();
                            }
                        })),
                )
            })
            .child(link);
        let surface = div()
            .id(("desktop-notice", serial))
            .role(gpui::Role::Button)
            .aria_label(format!("Airlock · {} · {action}", item.title(l)))
            .cursor_pointer()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(p.text(6.))
            .px(p.text(15.))
            .bg(p.surface1)
            .text_color(p.fg)
            .text_size(p.text(11.5))
            .child(heading)
            .when(!self.compact, |d| d.child(actions))
            .on_click(cx.listener(move |card, _: &ClickEvent, w, cx| {
                cx.stop_propagation();
                if serial == card.serial {
                    (card.activate)(item.target);
                    w.remove_window();
                }
            }));
        // Let Windows provide the outer corners and shadow only once.
        let frame = div().size_full().font(ui_font()).bg(p.surface1);
        if cx.reduce_motion() {
            return frame.child(surface);
        }
        frame.child(surface.with_animation(
            ("desktop-notice-enter", serial),
            Animation::new(Duration::from_millis(160)),
            |el, t| el.opacity(1. - (1. - t).powi(2)),
        ))
    }
}
