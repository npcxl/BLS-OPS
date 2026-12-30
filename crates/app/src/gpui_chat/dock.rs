//! Keep live progress in the transcript. When reading older messages, show
//! the current state on the return button without reserving a footer row.
use super::*;
use rust_ops_ui::widgets::icon_button;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Jump {
    Latest,
    Running,
    Stopping,
    Review,
    Question,
}

impl Jump {
    fn state(running: bool, stopping: bool, review: bool, question: bool) -> Self {
        if stopping {
            Self::Stopping
        } else if review {
            Self::Review
        } else if question {
            Self::Question
        } else if running {
            Self::Running
        } else {
            Self::Latest
        }
    }

    fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Latest => lang.pick("回到最新", "Jump to latest"),
            Self::Running => lang.pick("运行中 · 回到最新", "Running · Jump to latest"),
            Self::Stopping => lang.pick("正在停止 · 回到最新", "Stopping · Jump to latest"),
            Self::Review => lang.pick("查看待确认操作", "Review pending action"),
            Self::Question => lang.pick("查看待回答问题", "View question"),
        }
    }
}

pub(crate) fn bouncing_dots(ink: gpui::Rgba, reduce: bool) -> gpui::Div {
    use gpui::{Animation, AnimationExt};
    use std::time::Duration;

    let mut dots = div().flex().items_center().gap(px(3.));
    for index in 0..3usize {
        let dot = div().size(px(4.)).rounded_full().bg(ink);
        dots = if reduce {
            dots.child(dot)
        } else {
            dots.child(dot.with_animation(
                ("live-jump-dot", index),
                Animation::new(Duration::from_millis(1050)).repeat(),
                move |el, t| {
                    let phase = ((t - index as f32 * 0.13) / 0.44).clamp(0., 1.);
                    let rise = (std::f32::consts::PI * phase).sin();
                    el.relative()
                        .top(px(1. - 4. * rise))
                        .opacity(0.58 + 0.42 * rise)
                },
            ))
        };
    }
    dots
}

impl DesktopApp {
    pub(super) fn jump_to_latest(
        &self,
        p: &OpsPalette,
        lang: Language,
        presence: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let state = Jump::state(
            self.chat.active_in_current(),
            self.stopping_reply(),
            self.pending_approval(),
            self.pending_question().is_some(),
        );
        let label = state.label(lang);
        let progress = (state == Jump::Running)
            .then(|| {
                let current = self.chat.current_active()?;
                let cache = self.render_messages.borrow();
                let message = cache.last().filter(|m| m.id == current.message_id)?;
                plan::active_summary(message.plan.as_ref()?)
            })
            .flatten()
            .filter(|(done, total, _)| done < total)
            .map(|(done, total, title)| format!("{label} · {done}/{total} · {title}"));
        let attention = matches!(state, Jump::Review | Jump::Question);
        let ink = match state {
            Jump::Review | Jump::Question => p.warning,
            Jump::Running => p.accent,
            Jump::Stopping => p.fg_muted,
            Jump::Latest => p.fg,
        };
        let hover = p.surface2;
        let jump = div()
            .id("scroll-to-bottom")
            .role(gpui::Role::Button)
            .occlude()
            .aria_label(label)
            .tooltip(crate::gpui_chrome::hint(
                p,
                progress.as_deref().unwrap_or(label),
            ))
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .when(attention, |el| {
                el.h(px(32.))
                    .px(px(12.))
                    .gap(px(6.))
                    .text_size(p.text(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
            })
            .when(!attention, |el| el.size(px(34.)))
            .rounded_full()
            .border_1()
            .border_color(if attention {
                p.warning.opacity(0.5)
            } else {
                p.hairline
            })
            .bg(p.content)
            .shadow_md()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(|s| s.relative().top(px(0.5)).opacity(0.84))
            .child(if matches!(state, Jump::Running | Jump::Stopping) {
                bouncing_dots(ink, cx.reduce_motion()).into_any_element()
            } else {
                Icon::ArrowDown.tinted(14., ink).into_any_element()
            })
            .when(attention, |el| el.child(label))
            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                a.follow_output();
                cx.notify()
            }));
        let t = presence.clamp(0., 1.);
        div()
            .absolute()
            .bottom(px(12. - 8. * (1. - t)))
            .left(px(0.))
            .w_full()
            .flex()
            .justify_center()
            .opacity(t)
            .child(jump)
    }

    pub(super) fn change_shortcut(
        &self,
        p: &OpsPalette,
        lang: Language,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let count = self.changed_paths().len();
        if count == 0 {
            return None;
        }
        let label = format!("{} · {count}", lang.pick("文件变更", "File changes"));
        Some(
            icon_button(p)
                .id("chat-changes")
                .flex_none()
                .h(px(28.))
                .px(px(6.))
                .justify_center()
                .rounded(px(6.))
                .tooltip(crate::gpui_chrome::hint(p, &label))
                .aria_label(label)
                .motion_icon(Icon::Diff, 16., p.icon())
                .child(div().text_size(p.text(12.)).child(count.to_string()))
                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                    a.show_inspector(crate::gpui_app::AuxTab::Changes, cx)
                }))
                .into_any_element(),
        )
    }
}

#[test]
fn jump_button_reflects_actionable_state_before_activity() {
    assert_eq!(Jump::state(false, false, false, false), Jump::Latest);
    assert_eq!(Jump::state(true, false, false, false), Jump::Running);
    assert_eq!(Jump::state(true, false, true, false), Jump::Review);
    assert_eq!(Jump::state(false, false, false, true), Jump::Question);
    assert_eq!(Jump::state(true, true, true, false), Jump::Stopping);
}
