//! A single reading pane for the source and proposed changes. The prompt and
//! actions stay put while the user scrolls a long review.
use super::*;
use gpui::{relative, Animation, AnimationExt, Div};
use rust_ops_ui::{icons::Icon, motion, theme::OpsPalette};
use std::time::Duration;

fn progress(p: &OpsPalette, ticket: Option<Uuid>, animate: bool) -> Div {
    let track = div()
        .relative()
        .w_full()
        .h(px(2.))
        .flex_none()
        .overflow_hidden()
        .rounded_full();
    let Some(ticket) = ticket else {
        return track.bg(p.line);
    };
    if !animate {
        return track.bg(p.ai);
    }
    track.bg(p.ai.opacity(0.14)).child(
        div()
            .absolute()
            .top_0()
            .w(relative(0.28))
            .h(px(2.))
            .rounded_full()
            .bg(p.ai)
            .with_animation(
                format!("rewrite-progress-{ticket}"),
                Animation::new(Duration::from_millis(1700)).repeat(),
                |el, t| el.left(relative(0.36 * (1. - (std::f32::consts::TAU * t).cos()))),
            ),
    )
}

impl DesktopApp {
    pub(crate) fn inline_panel(
        &self,
        owner: Owner,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let i = self.workspace.editors.inline_for(owner)?;
        let p = self.palette();
        let l = self.lang();
        let animate = self.config.ui.interface_motion && !cx.reduce_motion();
        let ready = i.proposal.is_some();
        let busy = i.request.is_some();
        let revision = i.revision;
        let scope = if i.selection.len() == i.source.len() {
            l.pick(
                "将全文和要求发给当前模型，仅生成草稿",
                "Send the full text and instructions to the current model for a draft",
            )
        } else {
            l.pick(
                "将选区和要求发给当前模型，仅生成草稿",
                "Send the selection and instructions to the current model for a draft",
            )
        };
        let mut heading = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .text_color(p.fg_muted)
            .child(Icon::Sparkles.tinted(16., p.ai))
            .child(div().flex_1().min_w_0().child(scope));
        if busy {
            heading = heading
                .child(crate::gpui_chat::activity(&p, !animate))
                .child(
                    div()
                        .text_color(p.ai)
                        .child(l.pick("正在改写", "Rewriting")),
                );
        }
        let prompt = div()
            .w_full()
            .px(px(11.))
            .py(px(9.))
            .rounded_lg()
            .border_1()
            .border_color(if busy {
                p.ai.opacity(0.5)
            } else {
                p.line_strong
            })
            .bg(p.surface1)
            .child(i.prompt.clone());
        let mut actions = div().w_full().flex().flex_wrap().items_center().gap(px(6.));
        if let Some(review) = &i.proposal {
            for (original, label, id) in [
                (false, l.pick("修改对比", "Changes"), "inline-diff"),
                (true, l.pick("原稿", "Original"), "inline-source"),
            ] {
                let selected = original == i.show_original;
                actions = actions.child(
                    button(&p, ButtonKind::Ghost)
                        .id(id)
                        .when(selected, |d| d.bg(p.active).text_color(p.fg))
                        .child(label)
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if let Some(edit) = a.workspace.editors.inline.as_mut().filter(|v| {
                                v.owner == owner && v.revision == revision && v.proposal.is_some()
                            }) {
                                edit.show_original = original;
                                cx.notify()
                            }
                        })),
                );
            }
            actions = actions.child(review.line_summary(&p, l));
            if review.newline_changed && review.counts != Some((0, 0)) {
                actions = actions.child(l.pick("末尾换行有变化", "Final newline changed"));
            }
        } else {
            actions = actions.child(
                div()
                    .text_color(p.fg_muted)
                    .child(l.pick("原稿", "Original")),
            );
        }
        actions = actions.child(div().flex_1()).child(
            button(&p, ButtonKind::Ghost)
                .id("inline-cancel")
                .child(l.pick("取消", "Cancel"))
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    a.workspace.editors.cancel_inline_for(owner);
                    cx.notify()
                })),
        );
        if let Some(ticket) = i.request {
            actions = actions.child(
                button(&p, ButtonKind::Secondary)
                    .id("inline-stop")
                    .gap(px(5.))
                    .child(Icon::StopSquare.tinted(14., p.fg))
                    .child(l.pick("停止生成", "Stop"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        if let Some(edit) = a
                            .workspace
                            .editors
                            .inline
                            .as_mut()
                            .filter(|v| v.owner == owner && v.request == Some(ticket))
                        {
                            edit.reset_preview();
                            w.focus(&edit.prompt.read(cx).focus_handle_clone(), cx);
                            cx.notify()
                        }
                    })),
            );
        } else {
            let empty = i.prompt.read(cx).text().trim().is_empty();
            actions = actions.child(
                button(
                    &p,
                    if ready {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Primary
                    },
                )
                .id("inline-generate")
                .child(if ready {
                    l.pick("重新生成", "Regenerate")
                } else {
                    l.pick("生成预览", "Generate preview")
                })
                .when(empty, |el| el.opacity(0.5))
                .when(!empty, |el| {
                    el.on_click(
                        cx.listener(move |a, _: &ClickEvent, _, cx| a.generate_inline(owner, cx)),
                    )
                }),
            );
        }
        if ready {
            actions = actions.child(
                button(&p, ButtonKind::Primary)
                    .id("inline-apply")
                    .child(l.pick("应用到草稿", "Apply to draft"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        if a.workspace
                            .editors
                            .inline_for(owner)
                            .is_some_and(|v| v.revision == revision)
                        {
                            a.apply_inline(owner, w, cx)
                        }
                    })),
            );
        }
        let diff = i.proposal.as_ref().filter(|_| !i.show_original);
        let content = match diff {
            Some(review) => motion::enter_slide(
                format!("rewrite-ready-{revision}"),
                0.,
                4.,
                motion::NORMAL,
                animate,
                div()
                    .w_full()
                    .child(review.render_lines(&p, 0, review.rows.len()))
                    .when(review.rows.is_empty() && review.newline_changed, |d| {
                        d.p(px(12.))
                            .child(l.pick("仅文件末尾换行有变化", "Only the final newline changed"))
                    }),
            ),
            None => self.preview_text(&i.language, &i.source),
        };
        let key = format!("rewrite-{revision}-{}", diff.is_some());
        let viewport = motion::ScrollRegion::new(
            key.clone(),
            div()
                .id(format!("{key}-body"))
                .h(px(height))
                .w_full()
                .overflow_y_scroll()
                .pr(px(12.))
                .bg(p.code_bg)
                .rounded_md()
                .child(content),
            gpui_kit::base::ScrollbarAxis::Vertical,
            &p,
        );
        Some(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(8.))
                .text_size(p.text(12.))
                .child(heading)
                .child(prompt)
                .when_some(i.error.clone(), |d, e| {
                    d.child(div().text_color(p.danger).child(e))
                })
                .child(actions)
                .child(progress(&p, i.request, animate))
                .child(viewport)
                .into_any_element(),
        )
    }
}
