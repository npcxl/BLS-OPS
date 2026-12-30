use super::*;
use crate::{gpui_app::AuxTab, gpui_management::note};
use rust_ops_common::ids::SessionId;

fn step_status_label(status: AgentToolStatus, l: Language) -> &'static str {
    match status {
        AgentToolStatus::Running => l.pick("执行中", "Running"),
        AgentToolStatus::Succeeded => l.pick("完成", "Done"),
        AgentToolStatus::Failed => l.pick("失败", "Failed"),
        AgentToolStatus::Blocked => l.pick("受限", "Blocked"),
        AgentToolStatus::Unapproved => l.pick("未获批准", "Not approved"),
    }
}

fn step_status_color(status: AgentToolStatus, p: &OpsPalette) -> gpui::Rgba {
    match status {
        AgentToolStatus::Running => p.accent,
        AgentToolStatus::Succeeded => p.success,
        AgentToolStatus::Failed => p.danger,
        AgentToolStatus::Blocked => p.warning,
        AgentToolStatus::Unapproved => p.fg_muted,
    }
}

impl DesktopApp {
    pub(crate) fn needs_attention(&self, id: SessionId) -> bool {
        self.workspace.native.approvals.waiting(id)
            || (self.chat.active_for(id).is_none()
                && (self.workspace.work.interrupted.contains(&id)
                    || self.chat.current_session == Some(id)
                        && self.chat.messages.last().is_some_and(|m| {
                            self.workspace.interruptions.can_resume(
                                &self.chat.messages,
                                self.selected_server,
                                m.id,
                            )
                        })))
    }

    pub(crate) fn overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let mut page = div()
            .id("work-overview")
            .size_full()
            .overflow_y_scroll()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(p.text(13.));
        let cluster_title = self.cluster().map(|g| self.cluster_label(g));
        let target = cluster_title
            .as_deref()
            .or_else(|| {
                self.servers
                    .iter()
                    .find(|s| Some(s.id) == self.selected_server)
                    .map(|s| s.name.as_str())
            })
            .unwrap_or_else(|| l.pick("本地", "Local"));
        let wait = self.pending_approval();
        let state = self.turn_label(l);
        let card = || {
            div()
                .w_full()
                .flex_none()
                .rounded(px(10.))
                .bg(p.surface1)
                .border_1()
                .border_color(p.hairline)
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(6.))
        };
        let heading = |label: String| {
            div()
                .text_size(p.text(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.fg)
                .child(label)
        };
        let mut summary = card()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(p.text(14.))
                    .child(crate::display::session_title(l, &self.chat.current_title)),
            )
            .child(note(
                &p,
                format!("{target}  ·  {state}  ·  {}", self.access_label()),
            ));
        if wait {
            summary = summary.child(
                div().pt(px(2.)).child(
                    button(&p, ButtonKind::Primary)
                        .id("overview-review")
                        .child(l.pick("跳到待确认操作", "Jump to pending review"))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.workspace.expanded = false;
                            a.follow_output();
                            cx.notify()
                        })),
                ),
            );
        }
        page = page.child(summary);
        let cache = self.render_messages.borrow();
        if let Some(m) = cache.iter().rev().find(|m| !m.is_user()) {
            let total = m.steps.iter().filter_map(|s| s.elapsed_ms).sum::<u64>();
            let ops_title = if l == Language::En {
                format!("{} actions this turn", m.steps.len())
            } else {
                format!("本轮 {} 项操作", m.steps.len())
            };
            let elapsed_text = if l == Language::En {
                format!("Cumulative step duration {:.1}s", total as f64 / 1000.)
            } else {
                format!("步骤累计耗时 {:.1} 秒", total as f64 / 1000.)
            };
            let mut turn_card = card()
                .child(heading(ops_title))
                .child(note(&p, elapsed_text));
            if let Some(plan) = &m.plan {
                turn_card = turn_card
                    .child(div().h(px(1.)).my(px(4.)).bg(p.hairline))
                    .child(heading(l.pick("计划进度", "Plan progress").to_owned()));
                let reduce = cx.reduce_motion();
                for (i, phase) in plan.phases.iter().enumerate() {
                    turn_card = turn_card.child(plan::line(
                        &p,
                        l,
                        phase.status,
                        &format!("{}. {}", i + 1, phase.title),
                        false,
                        m.streaming,
                        reduce,
                        None,
                    ));
                    for item in &phase.checks {
                        turn_card = turn_card.child(plan::line(
                            &p,
                            l,
                            item.status,
                            &item.title,
                            true,
                            m.streaming,
                            reduce,
                            None,
                        ))
                    }
                }
            }
            page = page.child(turn_card);
            let team = m
                .steps
                .iter()
                .filter(|s| s.tool == "parallel_inspections")
                .collect::<Vec<_>>();
            if !team.is_empty() {
                let mut sub = card().child(heading(format!(
                    "{} · {}",
                    l.pick("子任务", "Subtasks"),
                    team.len()
                )));
                for step in team {
                    let badge_color = step_status_color(step.status, &p);
                    sub = sub.child(
                        div()
                            .p(px(9.))
                            .rounded(px(8.))
                            .bg(p.surface2)
                            .border_1()
                            .border_color(p.hairline)
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(step.summary.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(p.text(11.5))
                                            .text_color(badge_color)
                                            .child(step_status_label(step.status, l)),
                                    ),
                            )
                            .when(!step.output.trim().is_empty(), |box_el| {
                                box_el.child(note(
                                    &p,
                                    rust_ops_common::opskey::mask(&step.output)
                                        .chars()
                                        .take(1000)
                                        .collect::<String>(),
                                ))
                            }),
                    )
                }
                page = page.child(sub);
            }
        }
        let paths = self.changed_paths();
        let mut files_card = card().child(heading(format!(
            "{} · {}",
            l.pick("文件变更", "File changes"),
            paths.len()
        )));
        if paths.is_empty() {
            files_card = files_card.child(note(
                &p,
                l.pick("本轮暂无文件变更。", "No file changes in this turn."),
            ));
        } else {
            for path in paths {
                files_card = files_card.child(note(&p, rust_ops_common::redact::redact_str(path)))
            }
        }
        page = page.child(files_card);
        let mut actions = div().flex().flex_wrap().gap(px(6.)).pt(px(2.));
        for (i, tab) in [AuxTab::Changes, AuxTab::Output, AuxTab::Tasks]
            .into_iter()
            .enumerate()
        {
            let (icon, label) = tab.presentation(l);
            actions = actions.child(
                button(&p, ButtonKind::Secondary)
                    .id(("overview-jump", i))
                    .child(icon.tinted(14., p.fg_muted))
                    .child(label)
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, _, cx| a.show_inspector(tab, cx)),
                    ),
            );
        }
        page.child(actions).into_any_element()
    }
}
