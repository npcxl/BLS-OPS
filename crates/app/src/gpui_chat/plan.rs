//! One live plan per answer. Repeated calls update the same snapshot.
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
impl DesktopApp {
    pub(super) fn live_plan(&self, cx: &Context<Self>) -> Option<Div> {
        if self.pending_approval() {
            return None;
        }
        let id = self.chat.current_active()?.message_id;
        let message = self
            .chat
            .messages
            .last()
            .filter(|m| m.id == id && m.streaming)?;
        let plan = read(&message.steps)?;
        Some(panel(self, cx.weak_entity(), id, &plan, true))
    }
}
fn line(p: &OpsPalette, l: Language, status: Status, title: &str, nested: bool, live: bool) -> Div {
    let (color, label) = match status {
        Status::Completed => (p.success, l.pick("完成", "Done")),
        Status::Blocked => (p.warning, l.pick("受阻", "Blocked")),
        Status::Pending => (p.fg_subtle, l.pick("待执行", "Pending")),
        Status::InProgress if live => (p.ai, l.pick("进行中", "Active")),
        Status::InProgress => (p.fg_muted, l.pick("未完成", "Unfinished")),
    };
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .py(px(5.))
        .pl(px(if nested { 21. } else { 3. }))
        .text_size(p.text(if nested { 12. } else { 13. }))
        .text_color(if nested { p.fg_muted } else { p.fg })
        .child(rust_ops_ui::widgets::dot(color))
        .child(div().flex_1().min_w(px(0.)).child(title.to_owned()))
        .child(div().text_size(p.text(11.)).text_color(color).child(label))
}
pub(super) fn panel(
    app: &DesktopApp,
    owner: WeakEntity<DesktopApp>,
    id: MessageId,
    plan: &Plan,
    live: bool,
) -> Div {
    let p = app.palette();
    let l = app.lang();
    let done = plan
        .phases
        .iter()
        .filter(|phase| phase.status == Status::Completed)
        .count();
    let total = plan.phases.len();
    let children = plan.phases.iter().map(|s| s.checks.len()).sum::<usize>();
    let active = plan
        .phases
        .iter()
        .find(|s| s.status == Status::InProgress)
        .or_else(|| plan.phases.iter().find(|s| s.status != Status::Completed));
    let expanded = app.workspace.expanded_plans.contains(&id);
    let mut panel = div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(11.))
        .mb(px(5.))
        .border_1()
        .border_color(p.hairline)
        .bg(p.fg.opacity(0.022))
        .overflow_hidden()
        .child(
            div()
                .id(format!("phase-list-{id}"))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .px(px(12.))
                .h(px(38.))
                .hover(move |s| s.bg(p.hover))
                .text_size(p.text(12.5))
                .text_color(p.fg_muted)
                .child(if expanded { Icon::Down } else { Icon::Next }.tinted(13., p.fg_muted))
                .child(format!("{}  {done}/{total}", l.pick("主计划", "Plan")))
                .when(children > 0, |row| {
                    row.child(div().text_color(p.fg_subtle).child(format!(
                        "{} {}",
                        children,
                        l.pick("个子步骤", "checks")
                    )))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .child(active.map(|phase| phase.title.clone()).unwrap_or_default()),
                )
                .when(!live && done < total, |row| {
                    row.child(
                        div()
                            .text_color(p.warning)
                            .child(l.pick("未全部完成", "Incomplete")),
                    )
                })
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
    if expanded {
        let mut details = div()
            .id(format!("phase-tree-{id}"))
            .max_h(px(220.))
            .overflow_y_scroll()
            .px(px(12.))
            .pb(px(8.))
            .border_t_1()
            .border_color(p.hairline);
        for phase in &plan.phases {
            details = details.child(line(&p, l, phase.status, &phase.title, false, live));
            for child in &phase.checks {
                details = details.child(line(&p, l, child.status, &child.title, true, live));
            }
        }
        panel = panel.child(
            details.child(
                div()
                    .text_size(p.text(11.))
                    .py(px(5.))
                    .text_color(p.fg_subtle)
                    .child(l.pick(
                        "计划由模型更新，执行结果见操作记录。",
                        "The model updates the plan. See individual actions for evidence.",
                    )),
            ),
        );
    }
    panel
}
