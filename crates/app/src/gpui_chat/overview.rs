use super::*;
use crate::{gpui_app::AuxTab, gpui_management::note};
use rust_ops_common::ids::SessionId;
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
            .unwrap_or("本地");
        let wait = self.pending_approval();
        let state = if wait {
            "等待确认"
        } else if self.chat.active_in_current() {
            "运行中"
        } else if self
            .chat
            .current_session
            .is_some_and(|id| self.needs_attention(id))
        {
            "已中断"
        } else {
            "空闲"
        };
        let section = |label: String| {
            div()
                .mt(px(12.))
                .mb(px(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label)
        };
        page = page
            .child(section(crate::display::session_title(
                l,
                &self.chat.current_title,
            )))
            .child(note(
                &p,
                format!("{target}  ·  {state}  ·  {}", self.access_label()),
            ));
        if wait {
            page = page.child(
                button(&p, ButtonKind::Secondary)
                    .id("overview-review")
                    .child("跳到待确认操作")
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        a.workspace.expanded = false;
                        a.follow_output();
                        cx.notify()
                    })),
            );
        }
        let cache = self.render_messages.borrow();
        if let Some(m) = cache.iter().rev().find(|m| !m.is_user()) {
            let total = m.steps.iter().filter_map(|s| s.elapsed_ms).sum::<u64>();
            page = page
                .child(section(format!("本轮 {} 项操作", m.steps.len())))
                .child(note(
                    &p,
                    format!("步骤累计耗时 {:.1} 秒", total as f64 / 1000.),
                ));
            if let Some(plan) = &m.plan {
                page = page.child(section("计划进度".into()));
                let reduce = cx.reduce_motion();
                for (i, phase) in plan.phases.iter().enumerate() {
                    page = page.child(plan::line(
                        &p,
                        l,
                        phase.status,
                        &format!("{}. {}", i + 1, phase.title),
                        false,
                        m.streaming,
                        reduce,
                    ));
                    for item in &phase.checks {
                        page = page.child(plan::line(
                            &p,
                            l,
                            item.status,
                            &item.title,
                            true,
                            m.streaming,
                            reduce,
                        ))
                    }
                }
            }
            let team = m
                .steps
                .iter()
                .filter(|s| s.tool == "parallel_inspections")
                .collect::<Vec<_>>();
            if !team.is_empty() {
                page = page.child(section(format!("子代理 · {}", team.len())));
                for step in team {
                    page = page.child(
                        div()
                            .mt(px(6.))
                            .p(px(9.))
                            .rounded_md()
                            .bg(p.surface1)
                            .child(step.summary.clone())
                            .child(note(
                                &p,
                                format!(
                                    "{:?}  ·  {}",
                                    step.status,
                                    rust_ops_common::opskey::mask(&step.output)
                                        .chars()
                                        .take(1000)
                                        .collect::<String>()
                                ),
                            )),
                    )
                }
            }
        }
        let paths = self.changed_paths();
        page = page.child(section(format!(
            "{} · {}",
            l.pick("文件变更", "File changes"),
            paths.len()
        )));
        for path in paths {
            page = page.child(note(&p, rust_ops_common::redact::redact_str(path)))
        }
        let mut actions = div().flex().flex_wrap().gap(px(6.)).mt(px(14.));
        for (i, tab) in [AuxTab::Changes, AuxTab::Output, AuxTab::Tasks]
            .into_iter()
            .enumerate()
        {
            actions = actions.child(
                button(&p, ButtonKind::Secondary)
                    .id(("overview-jump", i))
                    .child(tab.presentation(l).1)
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, _, cx| a.show_inspector(tab, cx)),
                    ),
            );
        }
        page.child(actions).into_any_element()
    }
}
