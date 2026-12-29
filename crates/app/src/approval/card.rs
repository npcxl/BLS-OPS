//! Antigravity-style inline review cards for implementation plans, file diffs, and commands.
use super::*;
use gpui::{Animation, AnimationExt, FontWeight};
use rust_ops_ui::icons::Icon;

impl DesktopApp {
    pub fn approval_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.stopping_reply() {
            return None;
        }
        let key = self.review_target()?;
        let l = self.lang();
        let p = self.palette();
        let inbox = &self.workspace.native.approvals;
        if let Some((session, server, id, receipt)) = inbox
            .receipt
            .filter(|(s, v, _, _)| (*s, *v) == key && !self.pending_approval())
        {
            let _ = (session, server);
            let ok = matches!(
                receipt,
                Decision::Approved | Decision::Batch | Decision::Git
            );
            let color = if ok { p.success } else { p.fg_muted };
            let note = div()
                .flex()
                .w_full()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .text_size(p.text(12.))
                .text_color(color)
                .child(if ok { Icon::Check } else { Icon::Close }.tinted(14., color))
                .child(match receipt {
                    Decision::Batch => l.pick("已允许本组操作", "Batch approved"),
                    Decision::Git => l.pick(
                        "本次任务已允许该仓库的 Git 查询",
                        "Git checks allowed for this run",
                    ),
                    Decision::Approved => l.pick("已确认并继续", "Approved"),
                    Decision::Declined => l.pick("已取消", "Declined"),
                    Decision::Stale => l.pick("确认请求已失效", "Request no longer active"),
                });
            if cx.reduce_motion() {
                return Some(note.into_any_element());
            }
            return Some(
                note.with_animation(
                    format!("reviewed-{id}"),
                    Animation::new(Duration::from_millis(700)),
                    move |el, t| {
                        let offset = if ok { (1. - t) * (1. - t) * 15. } else { 0. };
                        let shake = if ok {
                            0.
                        } else {
                            (t * std::f32::consts::TAU * 3.).sin() * (1. - t) * 5.
                        };
                        el.relative()
                            .top(px(offset))
                            .left(px(shake))
                            .opacity(((1. - t) * 2.5).min(1.))
                    },
                )
                .into_any_element(),
            );
        }
        let r = self
            .workspace
            .native
            .approvals
            .pending
            .iter()
            .find(|r| (r.session, r.server) == key && r.live())?;
        let seconds = r
            .expires
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        let id = r.id;
        let name = self
            .servers
            .iter()
            .find(|s| s.id == r.server)
            .map(|s| format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port))?;
        let is_plan = matches!(r.review, Review::Plan(_));
        let name = if is_plan && self.cluster().is_some() {
            self.cluster_title()
        } else {
            name
        };
        let is_files = matches!(r.review, Review::Files(_));
        let accent_border = if is_plan || is_files {
            p.accent.opacity(0.34)
        } else {
            p.warning.opacity(0.36)
        };
        let mut actions = vec![
            (
                Decision::Declined,
                if is_plan {
                    l.pick("取消计划", "Cancel plan")
                } else {
                    l.pick("拒绝", "Reject")
                }
                .to_string(),
            ),
            (
                Decision::Approved,
                match &r.review {
                    Review::Plan(_) => l.pick("确认并执行", "Proceed").to_owned(),
                    Review::Files(files) => format!(
                        "{} ({})",
                        l.pick("应用已选", "Apply selected"),
                        inbox.count(r.id, files.len())
                    ),
                    Review::Command => l.pick("允许本次", "Allow once").to_string(),
                },
            ),
        ];
        let mut preview = r.command.clone();
        if !r.group.is_empty() {
            let n = r.group.len() + 1;
            preview = format!("1. {preview}");
            for (i, (_, cmd)) in r.group.iter().enumerate() {
                preview.push_str(&format!("\n{}. {}", i + 2, cmd));
            }
            actions.push((
                Decision::Batch,
                format!("{} ({n})", l.pick("全部允许", "Allow all")),
            ));
        }
        if git_checkout(&r.command).is_some() {
            actions.push((
                Decision::Git,
                l.pick("本任务允许该仓库 Git 查询", "Allow repo Git checks")
                    .to_string(),
            ));
        }
        let count = actions.len();
        let mut row = div()
            .tab_group()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(6.));
        for (pos, (choice, label)) in actions.into_iter().enumerate() {
            let ok = choice == Decision::Approved;
            let secondary = matches!(choice, Decision::Batch | Decision::Git);
            row = row.child(
                button(
                    &p,
                    if ok {
                        ButtonKind::Primary
                    } else if secondary {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(format!("{id}-{pos}"))
                .tab_index(pos as isize)
                .h(px(28.))
                .px(px(11.))
                .py(px(0.))
                .rounded(px(7.))
                .text_size(p.text(12.5))
                .border_1()
                .border_color(p.content.opacity(0.))
                .focus(move |s| {
                    s.border_color(if is_plan || is_files {
                        p.accent
                    } else {
                        p.warning
                    })
                })
                .on_key_down(cx.listener(move |a, e: &gpui::KeyDownEvent, w, cx| {
                    if !a.decision_keys_enabled() || e.keystroke.modifiers.modified() {
                        return;
                    }
                    match e.keystroke.key.as_str() {
                        "left" if pos > 0 => w.focus_prev(cx),
                        "right" if pos + 1 < count => w.focus_next(cx),
                        "escape" => a.focus_composer(w, cx),
                        "enter" if !e.is_held => a.decide_once(key, id, choice, w, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                    a.decide_once(key, id, choice, w, cx);
                })),
            );
        }
        let header_bg = if is_plan {
            p.accent.opacity(0.055)
        } else if is_files {
            p.fg.opacity(0.025)
        } else {
            p.warning.opacity(0.055)
        };
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(10.))
            .bg(header_bg)
            .border_b_1()
            .border_color(p.hairline)
            .text_size(p.text(12.5))
            .child(match &r.review {
                Review::Plan(_) => Icon::Tasks.tinted(15., p.accent),
                Review::Files(_) => Icon::Pencil.tinted(14., p.accent),
                Review::Command => Icon::Terminal.tinted(14.5, p.warning),
            })
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(match &r.review {
                        Review::Files(_) => l.pick("审阅文件变更", "Review changes"),
                        Review::Plan(_) => l.pick("实施计划", "Implementation Plan"),
                        Review::Command => l.pick("等待你的确认", "Review command"),
                    }),
            )
            .when(is_plan, |h| {
                h.child(
                    div()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(p.accent_soft)
                        .text_size(p.text(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent)
                        .child(l.pick("待确认", "Review")),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(name),
            );
        if is_files {
            header = header.child(
                button(&p, ButtonKind::Ghost)
                    .id(format!("changes-{id}"))
                    .h(px(24.))
                    .px(px(7.))
                    .py(px(0.))
                    .rounded(px(6.))
                    .text_size(p.text(11.5))
                    .text_color(p.accent)
                    .child(l.pick("在右侧审阅", "Open panel"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.approval_for(id) {
                            a.show_inspector(crate::gpui_app::AuxTab::Changes, cx)
                        }
                    })),
            );
        }
        header = header.child(
            div()
                .flex_none()
                .text_size(p.text(11.5))
                .text_color(if seconds <= 60 { p.danger } else { p.fg_subtle })
                .child(format!(
                    "{} {}:{:02}",
                    l.pick("剩余", "Left"),
                    seconds / 60,
                    seconds % 60
                )),
        );

        let footer_note = match &r.review {
            Review::Plan(plan) => {
                let kept = inbox.kept_phases(id, plan.phases.len());
                let notes = inbox.comment_count(id, cx);
                if notes > 0 {
                    format!(
                        "{} {kept}/{} · {} {notes}",
                        l.pick("保留阶段", "Keeping"),
                        plan.phases.len(),
                        l.pick("批注", "Notes")
                    )
                } else {
                    format!(
                        "{} {kept}/{} · {}",
                        l.pick("保留阶段", "Keeping"),
                        plan.phases.len(),
                        self.access_label()
                    )
                }
            }
            Review::Files(files) => format!(
                "{} {}/{}",
                l.pick("已选文件", "Selected"),
                inbox.count(id, files.len()),
                files.len()
            ),
            Review::Command => l
                .pick("批准后仅执行当前列出的操作", "Runs only the listed command")
                .to_owned(),
        };

        let content = match &r.review {
            Review::Files(files) => self.diff_review(id, files, false, cx),
            Review::Plan(plan) => div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(14.))
                        .pt(px(9.))
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .child(if l == rust_ops_ui::theme::Language::En {
                            format!(
                                "Uncheck steps to skip or add inline notes. Proceed runs with {}.",
                                self.access_label()
                            )
                        } else {
                            format!(
                                "可取消勾选不需要的步骤或补充批注；确认后将按当前权限（{}）继续执行。",
                                self.access_label()
                            )
                        }),
                )
                .child(self.plan_review(id, plan, cx))
                .into_any_element(),
            Review::Command => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(14.))
                .py(px(11.))
                .child(
                    div()
                        .id(format!("approval-{id}"))
                        .max_h(px(136.))
                        .overflow_scroll()
                        .px(px(11.))
                        .py(px(9.))
                        .rounded(px(8.))
                        .bg(p.surface2)
                        .border_1()
                        .border_color(p.hairline)
                        .font(mono_font())
                        .text_size(p.text(12.5))
                        .line_height(gpui::relative(1.5))
                        .text_color(p.fg)
                        .child(rust_ops_common::redact::redact_str(&preview)),
                )
                .when(!r.reason.trim().is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child(r.reason.clone()),
                    )
                })
                .into_any_element(),
        };

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(8.))
            .px(px(14.))
            .py(px(9.))
            .border_t_1()
            .border_color(p.hairline)
            .bg(p.fg.opacity(0.015))
            .child(
                div()
                    .text_size(p.text(11.5))
                    .text_color(p.fg_subtle)
                    .child(footer_note),
            )
            .child(row);

        let card = div()
            .w_full()
            .max_w(px(self.workspace.reading.max))
            .rounded(px(12.))
            .border_1()
            .border_color(accent_border)
            .bg(p.surface1)
            .shadow(vec![gpui::BoxShadow::new(
                px(0.),
                px(2.),
                gpui::black().opacity(if p.dark { 0.14 } else { 0.05 }),
            )
            .blur_radius(px(10.))])
            .overflow_hidden()
            .flex()
            .flex_col()
            .text_size(p.text(13.))
            .child(header)
            .child(content)
            .child(footer);
        Some(
            div()
                .flex()
                .w_full()
                .justify_center()
                .flex_none()
                .min_w(px(0.))
                .child(card)
                .into_any_element(),
        )
    }
}
