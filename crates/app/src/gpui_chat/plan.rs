//! A single progress row. Opening the checklist is always a user choice.
use super::*;
use gpui::{Div, WeakEntity};
use rust_ops_agent::plan::{Plan, Status};

pub(super) fn snapshot(steps: &[AgentToolStep]) -> Option<&str> {
    steps
        .iter()
        .rev()
        .find(|s| s.tool == rust_ops_agent::plan::NAME && s.status == AgentToolStatus::Succeeded)
        .map(|s| s.output.as_str())
}
pub(super) fn read(steps: &[AgentToolStep]) -> Option<Plan> {
    snapshot(steps).and_then(Plan::parse)
}

pub(super) fn active_summary(plan: &Plan) -> Option<(usize, usize, String)> {
    let total = plan.phases.len();
    if total == 0 {
        return None;
    }
    let done = plan
        .phases
        .iter()
        .filter(|phase| phase.status == Status::Completed)
        .count();
    let current = plan
        .phases
        .iter()
        .find(|phase| phase.status == Status::InProgress)
        .or_else(|| {
            plan.phases
                .iter()
                .find(|phase| phase.status != Status::Completed)
        })
        .or_else(|| plan.phases.last())?;
    let active_child = current
        .checks
        .iter()
        .find(|c| c.status == Status::InProgress)
        .map(|c| c.title.as_str());
    let title = match active_child {
        Some(child) => format!("{} · {child}", current.title),
        None => current.title.clone(),
    };
    Some((done, total, title))
}

pub(super) fn line(
    p: &OpsPalette,
    l: Language,
    status: Status,
    title: &str,
    nested: bool,
    live: bool,
    reduce: bool,
) -> Div {
    let marker: AnyElement = match status {
        Status::Completed => div()
            .flex_none()
            .size(px(if nested { 13. } else { 15. }))
            .rounded_full()
            .bg(p.success.opacity(0.14))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::Check.tinted(if nested { 9. } else { 10. }, p.success))
            .into_any_element(),
        Status::InProgress if live => div()
            .flex_none()
            .w(px(if nested { 13. } else { 15. }))
            .flex()
            .items_center()
            .justify_center()
            .child(timeline::activity_ring(14., p.ai, reduce))
            .into_any_element(),
        Status::Blocked => div()
            .flex_none()
            .size(px(if nested { 13. } else { 15. }))
            .rounded_full()
            .bg(p.warning.opacity(0.16))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::Info.tinted(if nested { 9. } else { 10. }, p.warning))
            .into_any_element(),
        Status::Pending | Status::InProgress => Icon::Clock
            .tinted(if nested { 12. } else { 14. }, p.fg_subtle)
            .into_any_element(),
    };

    let active_now = live && status == Status::InProgress;
    let text_color = match status {
        Status::Completed => p.fg_subtle,
        Status::InProgress if live => p.fg,
        Status::Blocked => p.warning,
        _ if nested => p.fg_muted,
        _ => p.fg_muted,
    };
    let trailing: Option<(gpui::Rgba, &'static str)> = match status {
        Status::InProgress if live => Some((p.ai, l.pick("进行中", "Active"))),
        Status::InProgress => Some((p.fg_subtle, l.pick("未完成", "Unfinished"))),
        Status::Blocked => Some((p.warning, l.pick("受阻", "Blocked"))),
        _ => None,
    };

    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(if nested { 3.5 } else { 5. }))
        .pl(px(if nested { 23. } else { 2. }))
        .text_size(p.text(if nested { 12. } else { 12.5 }))
        .text_color(text_color)
        .when(active_now && !nested, |d| d.font_weight(FontWeight::MEDIUM))
        .child(marker)
        .child(div().flex_1().min_w(px(0.)).child(title.to_owned()))
        .when_some(trailing, |row, (color, label)| {
            row.child(
                div()
                    .flex_none()
                    .text_size(p.text(11.))
                    .text_color(color)
                    .child(label),
            )
        })
}

pub(super) fn checklist_rows(
    p: &OpsPalette,
    l: Language,
    plan: &Plan,
    live: bool,
    reduce: bool,
) -> Div {
    let mut list = div().w_full().flex().flex_col();
    for phase in &plan.phases {
        list = list.child(line(p, l, phase.status, &phase.title, false, live, reduce));
        for child in &phase.checks {
            list = list.child(line(p, l, child.status, &child.title, true, live, reduce));
        }
    }
    list
}

pub(super) fn panel(
    app: &DesktopApp,
    owner: WeakEntity<DesktopApp>,
    id: MessageId,
    plan: &Plan,
    live: bool,
    reduce: bool,
) -> Div {
    let p = app.palette();
    let l = app.lang();
    let done = plan
        .phases
        .iter()
        .filter(|phase| phase.status == Status::Completed)
        .count();
    let total = plan.phases.len();
    let all_done = total > 0 && done == total;
    let active = plan
        .phases
        .iter()
        .find(|s| s.status == Status::InProgress)
        .or_else(|| plan.phases.iter().find(|s| s.status != Status::Completed));
    let expanded = app.workspace.expanded_plans.contains(&id);
    let ratio = if total == 0 {
        0.
    } else {
        (done as f32 / total as f32).clamp(0., 1.)
    };
    let icon_color = if live {
        p.ai
    } else if all_done {
        p.success
    } else {
        p.fg_subtle
    };
    let title_label = if live {
        l.pick("任务进度", "Task progress").to_owned()
    } else if all_done {
        if l == Language::En {
            format!("Completed {total} steps")
        } else {
            format!("已完成全部 {total} 个阶段")
        }
    } else {
        l.pick("计划进度", "Plan progress").to_owned()
    };

    let mut card = div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(10.))
        .border_1()
        .border_color(if live {
            p.accent.opacity(0.24)
        } else {
            p.hairline
        })
        .bg(if live {
            p.surface1
        } else {
            p.fg.opacity(0.018)
        })
        .overflow_hidden()
        .child(
            div()
                .id(format!("phase-list-{id}"))
                .flex()
                .items_center()
                .gap(px(7.))
                .cursor_pointer()
                .px(px(11.))
                .h(px(36.))
                .hover(move |s| s.bg(p.hover))
                .text_size(p.text(12.5))
                .child(
                    if all_done && !live {
                        Icon::Check
                    } else {
                        Icon::Tasks
                    }
                    .tinted(13.5, icon_color),
                )
                .child(
                    div()
                        .font_weight(if live {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if live { p.fg } else { p.fg_muted })
                        .child(title_label),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(if all_done {
                            p.success.opacity(0.12)
                        } else if live {
                            p.accent_soft
                        } else {
                            p.surface2
                        })
                        .text_size(p.text(11.))
                        .text_color(if all_done {
                            p.success
                        } else if live {
                            p.accent
                        } else {
                            p.fg_muted
                        })
                        .child(format!("{done}/{total}")),
                )
                .when(!expanded, |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(p.text(12.))
                            .text_color(p.fg_subtle)
                            .child(active.map(|phase| phase.title.clone()).unwrap_or_default()),
                    )
                })
                .when(expanded, |row| row.child(div().flex_1()))
                .when(!live && !all_done, |row| {
                    row.child(
                        div()
                            .text_size(p.text(11.5))
                            .text_color(p.fg_subtle)
                            .child(l.pick("未完成", "Incomplete")),
                    )
                })
                .child(if expanded { Icon::Down } else { Icon::Next }.tinted(12., p.fg_subtle))
                .on_click(move |_: &ClickEvent, window, cx| {
                    let _ = owner.update(cx, |a, cx| {
                        if !a.workspace.expanded_plans.remove(&id) {
                            a.workspace.expanded_plans.insert(id);
                        }
                        if let Some(i) = a.chat.messages.iter().position(|m| m.id == id) {
                            a.resize_disclosure(i, window, cx);
                        }
                        cx.notify()
                    });
                }),
        );

    if live || expanded {
        card = card.child(
            div().w_full().h(px(2.)).bg(p.hairline).child(
                div()
                    .h_full()
                    .w(gpui::relative(ratio))
                    .bg(if all_done { p.success } else { p.ai }),
            ),
        );
    }

    if expanded {
        card = card.child(
            div()
                .id(format!("phase-tree-{id}"))
                .max_h(px(250.))
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(7.))
                .child(checklist_rows(&p, l, plan, live, reduce)),
        );
    }
    card
}
