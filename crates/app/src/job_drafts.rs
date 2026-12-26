//! Schedule entry points share the visible form, with no implicit scheduling or remote writes.
use super::*;
use crate::publication::Publication;

impl Jobs {
    pub(super) fn reviewed(&self, cx: &Context<DesktopApp>) -> Option<&Publication> {
        let (server, plan) = self.review.as_ref()?;
        (Some(*server) == self.target
            && self.src.read(cx).text().trim() == plan.source
            && self.dst.read(cx).text().trim() == plan.destination)
            .then_some(plan)
    }
}
fn draft(text: &str) -> Option<(Page, &str, bool)> {
    for (prefix, page, html) in [
        ("/自动化", Page::Automation, false),
        ("/值守", Page::Security, false),
        ("/发布", Page::Automation, true),
        ("/schedule", Page::Automation, false),
    ] {
        if let Some(body) = text.strip_prefix(prefix) {
            return Some((page, body.trim(), html));
        }
    }
    None
}
impl DesktopApp {
    pub(crate) fn schedule_draft(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((page, body, publish)) = draft(text) else {
            return false;
        };
        self.workspace.native.page = Some(page);
        self.job_form(page, None, w, cx);
        let jobs = &mut self.workspace.native.jobs;
        jobs.target = self.selected_server;
        jobs.ai = !publish;
        jobs.publish = publish;
        if publish {
            let mut args = body.split_whitespace();
            let src = args.next().unwrap_or("").to_owned();
            let dst = args.next().unwrap_or("").to_owned();
            jobs.src.update(cx, |i, cx| i.set_text(src, w, cx));
            jobs.dst.update(cx, |i, cx| i.set_text(dst, w, cx));
            jobs.name
                .update(cx, |i, cx| i.set_text("静态页面发布", w, cx));
        } else if !body.is_empty() {
            jobs.prompt
                .update(cx, |i, cx| i.set_text(body.to_owned(), w, cx));
            jobs.name.update(cx, |i, cx| {
                i.set_text(body.chars().take(28).collect::<String>(), w, cx)
            });
        }
        w.focus(&jobs.delay.read(cx).focus_handle_clone(), cx);
        cx.notify();
        true
    }
    pub(super) fn review_publication(&mut self, mut job: Job, cx: &mut Context<Self>) {
        let jobs = &mut self.workspace.native.jobs;
        if jobs.preparing {
            return;
        }
        if job.every != 0 || job.ai {
            jobs.error = Some("HTML 发布仅支持一次，重复间隔请填 0".to_owned());
            cx.notify();
            return;
        }
        if let Some(plan) = jobs.reviewed(cx).cloned() {
            job.publication = Some(plan);
            job.prompt.clear();
            self.store_job(job, false, cx);
            return;
        }
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let src = jobs.src.read(cx).text().trim().to_owned();
        let dst = jobs.dst.read(cx).text().trim().to_owned();
        let server = job.server;
        let ssh = self.server_service.clone();
        let task = rt.spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(30),
                Publication::prepare(&ssh, server, &src, &dst),
            )
            .await?
        });
        jobs.error = None;
        jobs.preparing = true;
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|x| x);
            let _ = this.update(cx, |a, cx| {
                let jobs = &mut a.workspace.native.jobs;
                jobs.preparing = false;
                if jobs.editing.is_some() && jobs.publish && jobs.target == Some(server) {
                    match result {
                        Ok(plan) => jobs.review = Some((server, plan)),
                        Err(e) => jobs.error = Some(e.to_string()),
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_chat_is_not_scheduled() {
        assert_eq!(draft("解释自动化发布"), None);
        assert_eq!(
            draft("/值守 检查异常"),
            Some((Page::Security, "检查异常", false))
        );
        assert_eq!(
            draft("/发布 /a.html /b.html"),
            Some((Page::Automation, "/a.html /b.html", true))
        );
    }
}
