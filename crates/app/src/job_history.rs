//! An individual execution report belongs to the server at run time, even
//! if the job is later edited or moved to a different server.
use super::*;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct History {
    job: Option<String>,
    revision: Uuid,
    loading: bool,
    error: bool,
    rows: Vec<job_store::Run>,
    selected: usize,
}
impl History {
    pub fn open_for(&self, id: &str) -> bool {
        self.job.as_deref() == Some(id)
    }
}
impl DesktopApp {
    pub(super) fn fetch_history(&mut self, id: String, cx: &mut Context<Self>) {
        let revision = Uuid::new_v4();
        let path = self.paths.config_file("jobs.db");
        self.workspace.native.jobs.report_view = Default::default();
        self.workspace.native.jobs.history = History {
            job: Some(id.clone()),
            revision,
            loading: true,
            ..Default::default()
        };
        run_background(
            cx,
            async move { job_store::history(&path, &id) },
            move |a, result, cx| {
                let h = &mut a.workspace.native.jobs.history;
                if h.revision != revision {
                    return;
                }
                h.loading = false;
                match result {
                    Ok(rows) => h.rows = rows,
                    Err(_) => h.error = true,
                }
                cx.notify()
            },
        );
    }
    pub(super) fn history_body(&self, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.palette();
        let h = &self.workspace.native.jobs.history;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded_md()
            .p(px(12.))
            .border_1()
            .border_color(p.hairline);
        let Some(row) = h.rows.get(h.selected) else {
            return panel.child(if h.loading {
                "正在读取记录…"
            } else if h.error {
                "读取失败，请重新打开执行记录"
            } else {
                "还没有归档记录。后续执行会保留最近 30 次报告。"
            });
        };
        let server = self
            .servers
            .iter()
            .find(|s| s.id == row.server)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "原服务器已移除".into());
        let status = if row.failed {
            "失败"
        } else if row.warning {
            "需关注"
        } else {
            "成功"
        };
        let mut header = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .child(format!(
                "{} / {}   ·   {}   ·   {}",
                h.selected + 1,
                h.rows.len(),
                clock(row.finished),
                server
            ))
            .child(
                div()
                    .text_color(if row.failed {
                        p.danger
                    } else if row.warning {
                        p.warning
                    } else {
                        p.fg
                    })
                    .child(status),
            );
        for (label, target) in [
            ("较新", h.selected.checked_sub(1)),
            ("较早", Some(h.selected + 1)),
        ] {
            let Some(target) = target.filter(|&i| i < h.rows.len()) else {
                continue;
            };
            let request = h.revision;
            header = header.child(
                button(&p, ButtonKind::Ghost)
                    .id(label)
                    .child(label)
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        let h = &mut a.workspace.native.jobs.history;
                        if h.revision == request {
                            h.selected = target;
                            a.workspace.native.jobs.report_view = Default::default();
                            cx.notify()
                        }
                    })),
            );
        }
        panel = panel.child(header);
        panel.child(self.inspection_report(&row.report, width, !row.failed, cx))
    }
}
