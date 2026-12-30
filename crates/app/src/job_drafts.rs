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
        ("/cron", Page::Automation, false),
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
        let mut attached = None;
        if publish && body.is_empty() {
            if let Some(id) = self.chat.current_session {
                match self.schedule_attachment(id) {
                    Ok(path) => attached = path.map(str::to_owned),
                    Err(e) => {
                        self.notify_error(e);
                        return true;
                    }
                }
            }
        }
        self.workspace.native.page = Some(page);
        self.job_form(page, None, w, cx);
        let jobs = &mut self.workspace.native.jobs;
        jobs.target = self.selected_server;
        let body = if text.starts_with("/cron") {
            let mut parts = body.split_whitespace();
            let expr = parts.by_ref().take(5).collect::<Vec<_>>().join(" ");
            jobs.cron_mode = true;
            jobs.every.update(cx, |i, cx| {
                i.set_text(
                    if expr.is_empty() {
                        "0 9 * * 1-5".into()
                    } else {
                        expr
                    },
                    w,
                    cx,
                )
            });
            parts.collect::<Vec<_>>().join(" ")
        } else {
            body.to_owned()
        };
        let body = body.as_str();
        jobs.ai = !publish && (!jobs.cron_mode || !body.is_empty());
        jobs.publish = publish;
        if publish {
            let mut args = body.split_whitespace();
            let src = attached.unwrap_or_else(|| args.next().unwrap_or("").to_owned());
            let dst = args.next().unwrap_or("").to_owned();
            jobs.src.update(cx, |i, cx| i.set_text(src, w, cx));
            jobs.dst.update(cx, |i, cx| i.set_text(dst, w, cx));
            jobs.name
                .update(cx, |i, cx| i.set_text("定时文件发布", w, cx));
        } else if !body.is_empty() {
            jobs.prompt
                .update(cx, |i, cx| i.set_text(body.to_owned(), w, cx));
            jobs.name.update(cx, |i, cx| {
                i.set_text(body.chars().take(28).collect::<String>(), w, cx)
            });
        }
        let initial = if jobs.cron_mode {
            &jobs.every
        } else {
            &jobs.delay
        };
        w.focus(&initial.read(cx).focus_handle_clone(), cx);
        cx.notify();
        true
    }
    pub(super) fn review_publication(&mut self, mut job: Job, cx: &mut Context<Self>) {
        let identity = self.access_identity(job.server);
        let readonly = self.access_for(Some(job.server)) == PermissionMode::ReadOnly;
        let jobs = &mut self.workspace.native.jobs;
        if readonly {
            jobs.error =
                Some("当前对话对目标服务器为只读，请先在该服务器对话中确认写入权限。".into());
            cx.notify();
            return;
        }
        if jobs.preparing {
            return;
        }
        if job.recurring() || job.ai {
            jobs.error = Some("文件发布仅支持一次，重复间隔请填 0".to_owned());
            cx.notify();
            return;
        }
        if jobs
            .reviewed(cx)
            .is_some_and(|plan| plan.reviewed_identity != identity)
        {
            jobs.review = None;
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
        let (ssh, identity) = match self.publication_preview(server, &dst, false, false) {
            Ok(bound) => bound,
            Err(e) => {
                self.workspace.native.jobs.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        let jobs = &mut self.workspace.native.jobs;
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
                        Ok(mut plan) => {
                            plan.reviewed_identity = Some(identity);
                            jobs.review = Some((server, plan));
                        }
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
