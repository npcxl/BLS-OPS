use super::*;
use rust_ops_agent::plan::{Plan, Status};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Dock {
    Queue,
    Plan,
    Changes,
}

fn completed(plan: &Plan) -> usize {
    plan.phases
        .iter()
        .filter(|p| {
            p.status == Status::Completed && p.checks.iter().all(|c| c.status == Status::Completed)
        })
        .count()
}
impl DesktopApp {
    pub(super) fn render_dock(
        &self,
        p: &OpsPalette,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.chat.current_session?;
        let l = self.lang();
        let plan = self
            .chat
            .current_active()
            .and_then(|r| {
                self.chat
                    .messages
                    .last()
                    .filter(|m| m.id == r.message_id && m.streaming)
            })
            .and_then(|m| plan::read(&m.steps));
        let pending = self.workspace.pending.get(&id);
        let queue = pending.map_or(0, |q| q.len());
        let review = pending.map_or(0, |q| q.iter().filter(|item| item.needs_review()).count());
        let changes = self.changed_file_count();
        let mut tabs = Vec::new();
        if queue > 0 {
            tabs.push((
                Dock::Queue,
                format!("{} {queue}", l.pick("发送队列", "Queue")),
            ));
        }
        if let Some(plan) = &plan {
            tabs.push((
                Dock::Plan,
                format!(
                    "{} {}/{}",
                    l.pick("任务列表", "Plan"),
                    completed(plan),
                    plan.phases.len()
                ),
            ));
        }
        if changes > 0 {
            tabs.push((
                Dock::Changes,
                format!("{} {changes}", l.pick("变更文件", "Changes")),
            ));
        }
        let default = tabs.first()?.0;
        let (selected, open) = self
            .workspace
            .dock
            .get(&id)
            .copied()
            .filter(|(tab, _)| tabs.iter().any(|(t, _)| t == tab))
            .unwrap_or((default, default == Dock::Queue));
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(3.))
            .px(px(5.))
            .py(px(4.));
        for (tab, title) in tabs {
            let here = tab == selected;
            bar = bar.child(
                button(
                    p,
                    if here && open {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                )
                .id(format!("dock-{tab:?}"))
                .text_size(p.text(12.5))
                .py(px(5.))
                .when(here, |b| {
                    b.child(if open { Icon::Down } else { Icon::Up }.tinted(12., p.fg_muted))
                })
                .child(title)
                .when(tab == Dock::Queue && review > 0, |d| {
                    d.child(
                        div()
                            .text_color(p.warning)
                            .text_size(p.text(11.5))
                            .child(format!("{} {review}", l.pick("待处理", "Review"))),
                    )
                })
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if a.chat.current_session == Some(id) {
                        a.workspace.dock.insert(id, (tab, !here || !open));
                        cx.notify();
                    }
                })),
            );
        }
        let mut panel = div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .mb(px(5.))
            .border_1()
            .border_color(p.hairline)
            .bg(p.fg.opacity(0.02))
            .text_color(p.fg_muted)
            .text_size(p.text(12.5))
            .child(bar);
        if open {
            match selected {
                Dock::Queue => panel = panel.child(self.pending_bar(p, width, cx)?),
                Dock::Plan => {
                    let mut goals = div()
                        .id("active-goals")
                        .max_h(px(158.))
                        .overflow_y_scroll()
                        .px(px(12.))
                        .pb(px(6.));
                    for phase in &plan?.phases {
                        goals =
                            goals.child(plan::line(p, l, phase.status, &phase.title, false, true));
                        for check in &phase.checks {
                            goals = goals.child(plan::line(
                                p,
                                l,
                                check.status,
                                &check.title,
                                true,
                                true,
                            ));
                        }
                    }
                    panel = panel.child(goals);
                }
                Dock::Changes => {
                    panel = panel.child(
                        div()
                            .id("draft-changes")
                            .max_h(px(158.))
                            .overflow_y_scroll()
                            .px(px(12.))
                            .child(self.render_changes(cx))
                            .child(
                                button(p, ButtonKind::Ghost)
                                    .id("show-all-changes")
                                    .child(l.pick("在右侧查看", "Open in panel"))
                                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                        a.show_inspector(crate::gpui_app::AuxTab::Changes, cx)
                                    })),
                            ),
                    )
                }
            }
        }
        Some(panel.into_any_element())
    }
}
