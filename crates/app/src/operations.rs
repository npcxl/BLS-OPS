//! Automation and defensive monitoring. Uses existing trusted SSH connections only.
pub(crate) use crate::job_store::Page;
mod authorization;
#[path = "job_drafts.rs"]
mod drafts;
#[path = "job_editor.rs"]
mod editor;
#[path = "job_history.rs"]
mod job_history;
#[path = "job_report.rs"]
mod report;
#[path = "schedule/mod.rs"]
pub(crate) mod schedule;
use crate::{
    gpui_app::{run_background, DesktopApp},
    job_store::{self, Job},
    server_service::{ServerService, ServerToolExecutor},
};
use anyhow::{ensure, Result};
use chrono::{Local, Utc};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Entity, FontWeight, Window};
use rust_ops_agent::{run_agent, AgentObserver, PermissionMode};
use rust_ops_ai::{AiClientConfig, ChatTurn, OpenAiClient};
use rust_ops_common::{
    events::{AgentToolStatus, AgentToolStep, NoticeLevel},
    ids::ServerId,
};
use rust_ops_ui::icons::Icon;
use rust_ops_ui::{
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};
use std::{collections::HashSet, time::Duration};
use tokio_util::sync::CancellationToken;

const CHECKS: &str = r#"export LC_ALL=C
printf '系统运行\n'; uptime
printf '\n失败的服务\n'; systemctl --failed --no-pager --no-legend
printf '\n最近 15 分钟 SSH 失败登录次数\n'
journalctl -u ssh -u sshd --since '15 min ago' --quiet --no-pager | awk '/Failed password|Invalid user/{n++}END{print n+0}'
printf '\nWeb 请求抽样 · 最近 3000 条\n'
if test -r /var/log/nginx/access.log; then
tail -n 3000 /var/log/nginx/access.log | awk '{if($9>=500 && $9<600)e++;if($9==401||$9==403)r++;if(tolower($0)~/union(%20|[+]| )+select|%27(%20|[+])+or|%2e%2e%2f/)s++}END{print "5xx",e+0,"401/403",r+0,"疑似异常参数",s+0}'
else printf '无法读取 Nginx 日志\n'; fi
printf '\n文件系统\n'; df -hP -x tmpfs -x devtmpfs | head -15"#;

#[derive(Default)]
struct Observer {
    success: usize,
    failed: usize,
}
impl Observer {
    fn report(self, content: String) -> Result<String> {
        ensure!(
            self.success > 0,
            "没有取得可核实的巡检结果（{} 项检查失败），请检查连接、权限和模型工具支持",
            self.failed
        );
        ensure!(!content.trim().is_empty(), "AI 未返回报告");
        if self.failed > 0 {
            Ok(format!(
                "部分检查失败 · {} 项成功，{} 项失败\n{content}",
                self.success, self.failed
            ))
        } else {
            Ok(content)
        }
    }
}
impl AgentObserver for Observer {
    fn on_delta(&mut self, _: &str) {}
    fn on_step(&mut self, step: &AgentToolStep) {
        match step.status {
            AgentToolStatus::Succeeded if step.tool != "server_info" => self.success += 1,
            AgentToolStatus::Succeeded => {}
            AgentToolStatus::Blocked | AgentToolStatus::Unapproved | AgentToolStatus::Failed => {
                self.failed += 1
            }
            AgentToolStatus::Running => {}
        }
    }
}

// No approval dialog exists in a background inspection. Never turn an
// explicit "always ask" into silent approval or a fabricated healthy report.
fn unattended_probe(rules: &rust_ops_agent::rules::Policy, cmd: &str) -> Result<()> {
    match rules.inspection(cmd) {
        rust_ops_agent::Decision::Allow => Ok(()),
        rust_ops_agent::Decision::Confirm(_) => Err(anyhow::anyhow!(
            "巡检命中始终询问规则，未执行。请在对话中手动核对。"
        )),
        rust_ops_agent::Decision::Deny(reason) => Err(anyhow::anyhow!("{reason}")),
    }
}

#[test]
fn scheduled_inspection_cannot_acknowledge_mandatory_checks() {
    let mut rules = rust_ops_agent::rules::Policy::default();
    assert!(unattended_probe(&rules, CHECKS).is_ok());
    rules.ask.push("uptime".into());
    assert!(unattended_probe(&rules, CHECKS).is_err());
    rules.deny.push("df".into());
    assert!(unattended_probe(&rules, crate::data_tools::METRICS).is_err());
}

async fn perform(
    ssh: ServerService,
    j: &Job,
    rules: rust_ops_agent::rules::Policy,
) -> Result<String> {
    ensure!(
        ssh.is_connected(j.server).await,
        "未连接到指定服务器，请连接后重试"
    );
    if let Some(plan) = &j.publication {
        ensure!(
            j.page == Page::Automation && !j.ai && !j.recurring() && j.updated == 0,
            "发布任务仅可执行一次，请重新核对文件"
        );
        ensure!(
            Utc::now().timestamp().abs_diff(j.next) <= 90,
            "已错过发布时段，请核对现场后重新安排"
        );
        return plan.publish(&ssh, j.server).await;
    }
    let cmd = if j.page == Page::Security {
        CHECKS
    } else {
        crate::data_tools::METRICS
    };
    if !j.ai {
        unattended_probe(&rules, cmd)?;
        let r = ssh.exec(j.server, cmd, Duration::from_secs(30)).await?;
        ensure!(
            r.exit_code == Some(0) && !r.truncated,
            "采集不完整 · {}\n{}",
            r.stderr,
            r.stdout
        );
        return Ok(if r.stderr.is_empty() {
            r.stdout
        } else {
            format!("部分数据未采集\n{}\n{}", r.stderr, r.stdout)
        });
    }
    let store = ssh.store.clone();
    let client = tokio::task::spawn_blocking(move || -> Result<_> {
        let p = store
            .default_provider()?
            .ok_or_else(|| anyhow::anyhow!("请先设置默认 AI 模型"))?;
        let api_key = crate::legacy::provider_key(&p).map_err(anyhow::Error::msg)?;
        Ok(OpenAiClient::new(AiClientConfig {
            api_key,
            base_url: p.base_url,
            model: p.model,
            allow_insecure_http: p.allow_insecure_http,
            timeout_seconds: 120,
        })?)
    })
    .await??;
    let executor = ServerToolExecutor {
        cluster: false,
        inspectors: Default::default(),
        planning: false,
        rules,
        reviewed_files: Default::default(),
        hints: String::new(),
        server_id: j.server,
        service: ssh,
        gate: None,
    };
    let cancel = CancellationToken::new();
    let mut observer = Observer::default();
    let prompt=format!("这是已到执行时间的只读巡检。请立即用只读工具核实，按证据给出结果和未检查项。不要创建任务、安排定时或修改服务器。原始要求如下。\n{}",j.prompt);
    let response = tokio::time::timeout(
        Duration::from_secs(600),
        run_agent(
            &client,
            &executor,
            PermissionMode::ReadOnly,
            vec![ChatTurn::new("user", if j.page==Page::Security {format!("{prompt}\n请以 [OK]、[ALERT] 或 [UNKNOWN] 之一开头。仅当每项均有实测依据且未发现异常时选 [OK]。")}else{prompt})],
            &cancel,
            &mut observer,
        ),
    )
    .await??;
    observer.report(response.content)
}

pub struct Jobs {
    conversation: schedule::Conversation,
    loaded: bool,
    started: bool,
    items: Vec<Job>,
    archive: crate::legacy::archive::Archive,
    busy: HashSet<String>,
    holds: std::collections::HashMap<String, String>,
    renewal: Option<(String, String)>,
    pub editing: Option<String>,
    target: Option<ServerId>,
    pub(crate) name: Entity<TextInput>,
    pub(crate) delay: Entity<TextInput>,
    pub(crate) every: Entity<TextInput>,
    cron_mode: bool,
    pub(crate) prompt: Entity<TextInput>,
    ai: bool,
    publish: bool,
    pub(crate) src: Entity<TextInput>,
    pub(crate) dst: Entity<TextInput>,
    preparing: bool,
    saving: bool,
    baseline: Option<Job>,
    review: Option<(ServerId, crate::publication::Publication)>,
    details: Option<String>,
    report_view: report::View,
    history: job_history::History,
    deleting: Option<String>,
    error: Option<String>,
}
impl Jobs {
    pub(crate) fn blocks_update(&self) -> bool {
        !self.busy.is_empty() || self.preparing || self.saving || self.review.is_some()
    }

    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let mut field = |placeholder: &'static str| {
            cx.new(|cx| TextInput::new(placeholder, false, p.fg.into(), p.text(13.), cx))
        };
        Self {
            conversation: Default::default(),
            loaded: false,
            started: false,
            items: vec![],
            archive: Default::default(),
            busy: HashSet::new(),
            holds: Default::default(),
            renewal: None,
            editing: None,
            target: None,
            name: field("任务名称"),
            delay: field("几分钟后执行"),
            cron_mode: false,
            every: field("重复间隔，0 表示仅一次"),
            prompt: field("描述希望执行的检查…"),
            ai: false,
            publish: false,
            src: field("源文件绝对路径，例如 /staging/app.yaml"),
            dst: field("已有目标文件，例如 /etc/app/app.yaml"),
            preparing: false,
            saving: false,
            baseline: None,
            review: None,
            details: None,
            report_view: Default::default(),
            history: Default::default(),
            deleting: None,
            error: None,
        }
    }
    pub(crate) fn requires_server(&self, id: ServerId) -> bool {
        self.items
            .iter()
            .any(|job| job.server == id && (job.enabled || self.busy.contains(&job.id)))
    }
    pub fn count(&self, page: Page) -> usize {
        self.items.iter().filter(|j| j.page == page).count()
    }
}
fn clock(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|t| t.with_timezone(&Local).format("%m/%d %H:%M").to_string())
        .unwrap_or_default()
}
impl DesktopApp {
    pub fn init_job_loop(&mut self, cx: &mut Context<Self>) {
        if self.workspace.native.jobs.started {
            return;
        }
        self.workspace.native.jobs.started = true;
        self.observe_job_editor(cx);
        let path = self.paths.config_file("jobs.db");
        let linked = self.config.ui.import_report.is_some();
        run_background(
            cx,
            async move {
                let native = job_store::list(&path)?;
                let archive = if linked {
                    crate::legacy::archive::Archive::load()
                } else {
                    Default::default()
                };
                Ok::<_, anyhow::Error>((native, archive))
            },
            |a, r, _| {
                let jobs = &mut a.workspace.native.jobs;
                match r {
                    Ok((items, archive)) => {
                        jobs.archive = archive;
                        jobs.items = items;
                        jobs.loaded = true
                    }
                    Err(e) => jobs.error = Some(e.to_string()),
                }
                a.refresh_schedule_cards();
            },
        );
        let mut last_minute = Utc::now().timestamp().div_euclid(60);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if this
                .update(cx, |a, cx| {
                    #[cfg(windows)]
                    a.poll_tray(!a.workspace.native.jobs.busy.is_empty(), cx);
                    a.watch_transports(cx);
                    a.sample_tick(cx);
                    let jobs = &a.workspace.native.jobs;
                    let now = Utc::now().timestamp();
                    let minute = now.div_euclid(60);
                    if minute != last_minute {
                        last_minute = minute;
                        if jobs.editing.is_some() && a.workspace.native.page.is_some() {
                            cx.notify();
                        }
                    }
                    let available = 3usize.saturating_sub(jobs.busy.len());
                    let due = jobs
                        .items
                        .iter()
                        .filter(|j| j.due(now) && !jobs.busy.contains(&j.id))
                        .filter(|j| j.authority.is_some())
                        .cloned()
                        .collect::<Vec<_>>();
                    let mut slots = available;
                    for j in due {
                        if slots == 0 {
                            break;
                        }
                        let before = a.workspace.native.jobs.busy.len();
                        a.run_job(j, cx);
                        if a.workspace.native.jobs.busy.len() > before {
                            slots -= 1;
                        }
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
    }
    pub(crate) fn open_job_report(&mut self, id: uuid::Uuid, cx: &mut Context<Self>) {
        let jobs = &mut self.workspace.native.jobs;
        let key = id.to_string();
        let Some(job) = jobs.items.iter().find(|item| item.id == key) else {
            self.open_settings(crate::gpui_app::SettingsTab::Notifications, cx);
            return;
        };
        self.workspace.native.page = Some(job.page);
        jobs.report_view = Default::default();
        jobs.history = Default::default();
        jobs.details = Some(key);
        cx.notify();
    }

    fn run_job(&mut self, j: Job, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let Some(pinned) = self.dispatch_ready(&j, cx) else {
            return;
        };
        if !self.workspace.native.jobs.busy.insert(j.id.clone()) {
            return;
        }
        let path = self.paths.config_file("jobs.db");
        let id = j.id.clone();
        let claim = rt.spawn({
            let j = j.clone();
            let path = path.clone();
            async move { job_store::claim(&path, &j) }
        });
        cx.spawn(async move |weak, cx| {
            let r = match claim.await.map_err(anyhow::Error::from).and_then(|v| v) {
                Err(e) => Err(e),
                Ok(()) => {
                    // The database lock may have waited for seconds. Recheck
                    // authorization, but never switch away from the original transport.
                    let context = weak
                        .update(cx, |app, _| app.job_context(&j))
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("工作台已关闭，未执行")));
                    rt.spawn(async move {
                        let result = match context {
                            Ok((_, rules)) => perform(pinned, &j, rules).await,
                            Err(e) => Err(e),
                        };
                        job_store::finish(&path, j, result)
                    })
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|v| v)
                }
            };
            let _ = weak.update(cx, |a, cx| {
                let jobs = &mut a.workspace.native.jobs;
                jobs.busy.remove(&id);
                let mut finished = None;
                if let Some(old) = jobs.items.iter_mut().find(|j| j.id == id) {
                    match r {
                        Ok(j) => {
                            let (level, msg) = if j.failed {
                                (NoticeLevel::Error, j.failure_title())
                            } else if j.warning {
                                (NoticeLevel::Warning, "需关注")
                            } else {
                                (NoticeLevel::Info, "报告已生成")
                            };
                            let sent = a
                                .runtime
                                .events()
                                .notify(level, format!("{} · {msg}", j.name));
                            a.workspace.notices.track_job(sent.seq, &j.id);
                            finished = Some(j.clone());
                            *old = j
                        }
                        Err(e) => {
                            old.enabled = false;
                            old.failed = true;
                            old.recovery = None;
                            old.report = e.to_string();
                            jobs.error = Some(e.to_string());
                            let sent = a.runtime.events().notify(
                                NoticeLevel::Error,
                                format!("{} · {}", old.name, old.report),
                            );
                            a.workspace.notices.track_job(sent.seq, &old.id);
                        }
                    }
                }
                if let Some(job) = finished {
                    if jobs.history.open_for(&job.id) {
                        a.fetch_history(job.id.clone(), cx);
                    }
                    a.alert_job(&job, cx);
                }
                a.refresh_schedule_cards();
                cx.notify()
            });
        })
        .detach();
        self.refresh_schedule_cards();
        cx.notify();
    }
    fn store_job(&mut self, mut job: Job, remove: bool, cx: &mut Context<Self>) {
        if !remove && self.workspace.native.jobs.editing.is_some() {
            if let Err(e) = self.authorize_job(&mut job) {
                self.workspace.native.jobs.error = Some(e.to_string());
                cx.notify();
                return;
            }
        }
        let id = job.id.clone();
        let jobs = &mut self.workspace.native.jobs;
        if !jobs.loaded || !jobs.busy.insert(id.clone()) {
            return;
        }
        let from_form = jobs.editing.is_some();
        if from_form {
            jobs.saving = true
        }
        let before = if from_form {
            jobs.baseline.clone()
        } else {
            jobs.items.iter().find(|j| j.id == id).cloned()
        };
        let path = self.paths.config_file("jobs.db");
        let item = job.clone();
        run_background(
            cx,
            async move {
                if remove {
                    job_store::remove(&path, &item)
                } else {
                    job_store::save(&path, &item, before.as_ref())
                }
            },
            move |a, r, _| {
                let jobs = &mut a.workspace.native.jobs;
                jobs.busy.remove(&id);
                jobs.deleting = None;
                if from_form {
                    jobs.saving = false;
                }
                match r {
                    Ok(()) => {
                        jobs.holds.remove(&id);
                        jobs.renewal = None;
                        jobs.items.retain(|j| j.id != id);
                        if !remove {
                            jobs.items.insert(0, job);
                        }
                        if from_form {
                            jobs.editing = None;
                        }
                        jobs.error = None;
                    }
                    Err(e) => jobs.error = Some(e.to_string()),
                }
                a.refresh_schedule_cards();
            },
        );
        cx.notify()
    }
    pub(crate) fn draft_check(
        &mut self,
        page: Page,
        id: ServerId,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.native.page != Some(page) || self.workspace.native.jobs.saving {
            return;
        }
        if !self.servers.iter().any(|s| s.id == id) {
            self.notify_error("原服务器已移除，请重新选择目标。");
            return;
        }
        if self
            .workspace
            .native
            .jobs
            .items
            .iter()
            .any(|j| j.server == id && j.name == name && j.page == page)
        {
            self.notify_error("本机已有同名任务，请在任务列表核对，避免重复执行。");
            return;
        }
        self.job_form(page, None, w, cx);
        let jobs = &mut self.workspace.native.jobs;
        jobs.target = Some(id);
        jobs.name
            .update(cx, |input, cx| input.set_text(name, w, cx));
        cx.notify();
    }
    fn job_form(&mut self, page: Page, old: Option<Job>, w: &mut Window, cx: &mut Context<Self>) {
        let jobs = &mut self.workspace.native.jobs;
        let sec = page == Page::Security;
        if jobs.saving {
            return;
        }
        jobs.baseline = old.clone();
        jobs.cron_mode = old.as_ref().is_some_and(|j| j.cron.is_some());
        jobs.editing = Some(old.as_ref().map(|j| j.id.clone()).unwrap_or_default());
        jobs.error = None;
        jobs.target = old
            .as_ref()
            .map(|j| j.server)
            .or(self.selected_server)
            .or_else(|| self.servers.first().map(|s| s.id));
        jobs.ai = old.as_ref().is_some_and(|j| j.ai);
        let plan = old.as_ref().and_then(|j| j.publication.as_ref());
        jobs.publish = plan.is_some();
        jobs.review = None;
        jobs.src.update(cx, |i, cx| {
            i.set_text(plan.map(|x| x.source.clone()).unwrap_or_default(), w, cx)
        });
        jobs.dst.update(cx, |i, cx| {
            i.set_text(
                plan.map(|x| x.destination.clone()).unwrap_or_default(),
                w,
                cx,
            )
        });
        let default = if sec {
            "综合安全值守"
        } else {
            "服务器巡检"
        };
        let prompt = if sec {
            "只读检查异常登录、可疑 Web 请求、服务故障及资源异常，按风险分级并说明缺失的证据。"
        } else {
            "只读检查服务器磁盘、内存与服务状态，汇总异常和建议。"
        };
        for (input, value) in [
            (
                &jobs.name,
                old.as_ref().map_or(default.into(), |j| j.name.clone()),
            ),
            (
                &jobs.prompt,
                old.as_ref().map_or(prompt.into(), |j| j.prompt.clone()),
            ),
            (
                &jobs.every,
                old.as_ref()
                    .map_or(if sec { "15" } else { "0" }.into(), |j| {
                        j.cron.clone().unwrap_or_else(|| (j.every / 60).to_string())
                    }),
            ),
            (
                &jobs.delay,
                old.as_ref()
                    .map_or(if sec { "0" } else { "5" }.into(), |j| {
                        (((j.next - Utc::now().timestamp()).max(0) + 59) / 60).to_string()
                    }),
            ),
        ] {
            input.update(cx, |i, cx| i.set_text(value, w, cx))
        }
        w.focus(&jobs.name.read(cx).focus_handle_clone(), cx);
        cx.notify()
    }
    fn save_job(&mut self, page: Page, cx: &mut Context<Self>) {
        let state = &self.workspace.native.jobs;
        if state.saving || state.preparing || state.editing.is_none() {
            return;
        }
        let make = || -> Result<Job> {
            let target = state
                .target
                .filter(|id| self.servers.iter().any(|s| s.id == *id))
                .ok_or_else(|| anyhow::anyhow!("请先选择服务器"))?;
            let (delay, every, cron) = state.timing(self.lang(), cx)?;
            let mut j = Job::new(
                page,
                target,
                state.name.read(cx).text().trim().into(),
                state.prompt.read(cx).text(),
                delay,
                every,
                state.ai,
            )?;
            if let Some((expression, next)) = cron {
                j.cron = Some(expression);
                j.next = next;
            }
            if let Some(id) = state.editing.as_ref().filter(|id| !id.is_empty()) {
                j.id = id.clone()
            }
            Ok(j)
        };
        match make() {
            Ok(j) if state.publish && page == Page::Automation => self.review_publication(j, cx),
            Ok(j) => self.store_job(j, false, cx),
            Err(e) => {
                self.workspace.native.jobs.error = Some(e.to_string());
                cx.notify()
            }
        }
    }
    pub fn render_operations(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let jobs = &self.workspace.native.jobs;
        let page = self.workspace.native.page.unwrap();
        if jobs.editing.is_some() {
            return self.job_editor(page, width, cx);
        }
        let sec = page == Page::Security;
        let l = self.lang();
        let title = if sec {
            l.pick("安全中心", "Security")
        } else {
            l.pick("自动化任务", "Automations")
        };
        let create_label = if sec {
            l.pick("新建值守", "New watch")
        } else {
            l.pick("新建任务", "New task")
        };
        let mut inner = div()
            .w_full()
            .max_w(px(980.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(p.text(24.))
                            .child(title),
                    )
                    .when(jobs.loaded, |el| {
                        el.child(
                            button(&p, ButtonKind::Primary)
                                .id("add-job").min_h(px(32.)).px(px(14.))
                                .child(Icon::Plus.symbol(14.,p.on_accent)).child(create_label)
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    a.job_form(page, None, w, cx)
                                })),
                        )
                    }),
            )
            .child(div().text_color(p.fg_muted).text_size(p.text(13.)).child(
                 l.pick("客户端运行且服务器已连接时才会执行任务。报告保存在本机，执行结果会在后台任务与通知中显示。",
                 "Tasks run while the app is open and the server is connected. Reports are saved locally. Results appear in Tasks & Notifications.")))
            .when_some(jobs.error.clone(), |el, s| {
                el.child(div().text_color(p.danger).child(s))
            });
        if jobs.count(page) == 0 && jobs.archive.count(page) == 0 && jobs.loaded {
            inner = inner.child(
                div()
                    .h(px(240.))
                    .rounded(px(10.)).bg(p.surface1)
                    .border_1()
                    .border_color(p.hairline)
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap(px(10.))
                    .child(div().size(px(44.)).rounded(px(10.)).flex().items_center().justify_center().bg(p.ai_soft)
                        .child(if sec {Icon::Shield} else {Icon::CalendarClock}.symbol(24.,p.ai)))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_size(p.text(17.)).child(
                        if sec {l.pick("还没有安全值守","No security watches")} else {l.pick("还没有自动化任务","No automations yet")}))
                    .child(div().text_color(p.fg_subtle).text_size(p.text(14.)).child(if sec {
                        l.pick("选择一台服务器，定期检查登录、Web 请求与服务异常。","Select a server to monitor logins, web requests and service issues.")
                    } else {
                        l.pick("选择一台服务器，设置首次执行时间和重复间隔。","Select a server and choose when and how often the task should run.")
                    })),
            )
        }
        let mut visible = jobs
            .items
            .iter()
            .filter(|j| j.page == page)
            .collect::<Vec<_>>();
        visible.sort_by_key(|j| jobs.details.as_ref() != Some(&j.id));
        for j in visible {
            let busy = jobs.busy.contains(&j.id);
            let target = self
                .servers
                .iter()
                .find(|s| s.id == j.server)
                .map(|s| format!("{} · {}", s.name, s.host))
                .unwrap_or_else(|| "服务器已移除".into());
            let status = if busy {
                "处理中".into()
            } else if jobs.holds.contains_key(&j.id)
                || (j.authority.is_none() && (j.updated == 0 || j.recurring()))
            {
                "待核对".into()
            } else if j.enabled {
                format!(
                    "{}下次 {}",
                    if j.failed {
                        "执行失败 · "
                    } else if j.warning {
                        "需关注 · "
                    } else {
                        ""
                    },
                    clock(j.next)
                )
            } else if j.failed {
                j.failure_title().into()
            } else if j.warning {
                "需关注".into()
            } else if j.updated != 0 && !j.recurring() {
                "已结束".into()
            } else {
                "已暂停".into()
            };
            let mut card = div()
                .flex_none()
                .w_full()
                .rounded(px(8.))
                .bg(p.surface1)
                .border_1()
                .border_color(p.hairline)
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(j.name.clone()),
                        )
                        .child(
                            div()
                                .text_color(if j.failed {
                                    p.danger
                                } else if j.warning {
                                    p.warning
                                } else {
                                    p.fg_muted
                                })
                                .child(status),
                        ),
                )
                .child(
                    div()
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .child(format!(
                            "{}   ·   {}",
                            target,
                            if let Some(rule) = &j.cron {
                                format!("Cron · {rule} · 本地时间")
                            } else if !j.recurring() {
                                "仅一次".into()
                            } else {
                                format!("每 {} 分钟", j.every / 60)
                            }
                        )),
                );
            if let Some(plan) = &j.publication {
                card = card.child(div().text_size(p.text(12.)).text_color(p.fg_muted).child(
                    format!(
                        "{} · {} → {}",
                        if plan.bundle.is_some() {
                            "静态站点"
                        } else {
                            crate::publication::category(&plan.destination).0
                        },
                        if plan.test_id.is_some() {
                            "内置测试页"
                        } else {
                            &plan.source
                        },
                        plan.destination
                    ),
                ))
            }
            if jobs.details.as_ref() == Some(&j.id) && !j.report.is_empty() {
                if j.updated > 0 {
                    card = card.child(div().text_color(p.fg_muted).text_size(p.text(12.)).child(
                        format!("{}  {}", l.pick("最近执行", "Last run"), clock(j.updated)),
                    ));
                }
                card = card.child(self.inspection_report(
                    &j.report,
                    width - 100.,
                    !j.failed && !j.ai && j.publication.is_none(),
                    cx,
                ));
            }
            if jobs.history.open_for(&j.id) {
                card = card.child(self.history_body(width - 124., cx));
            }
            if !busy {
                card = self.renewal_control(card, j, cx);
                let mut row = div()
                    .border_t_1()
                    .border_color(p.hairline)
                    .pt(px(8.))
                    .flex()
                    .flex_wrap()
                    .gap(px(4.));
                for (action, label) in [
                    (
                        "details",
                        if jobs.details.as_ref() == Some(&j.id) {
                            "收起报告"
                        } else {
                            "最新报告"
                        },
                    ),
                    (
                        "history",
                        if jobs.history.open_for(&j.id) {
                            "收起记录"
                        } else {
                            "执行记录"
                        },
                    ),
                    ("run", "执行一次"),
                    ("edit", "编辑"),
                    ("toggle", if j.enabled { "暂停" } else { "启用" }),
                    (
                        "delete",
                        if jobs.deleting.as_ref() == Some(&j.id) {
                            "确认删除"
                        } else {
                            "删除"
                        },
                    ),
                ] {
                    if (matches!(action, "run" | "toggle") && j.authority.is_none())
                        || (j.publication.is_some()
                            && (action == "run" || (action == "toggle" && !j.enabled)))
                        || (action == "edit"
                            && j.publication.as_ref().is_some_and(|p| {
                                p.test_id.is_some() || p.verify_url.is_some() || p.bundle.is_some()
                            }))
                        || (action == "details" && j.report.is_empty())
                        || (action == "toggle" && !j.recurring() && j.updated > 0)
                    {
                        continue;
                    }
                    let job = j.clone();
                    row = row.child(
                        button(&p, ButtonKind::Ghost)
                            .id(format!("{action}-{}", j.id))
                            .child(label)
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                let st = &mut a.workspace.native.jobs;
                                let mut job = job.clone();
                                match action {
                                    "history" => {
                                        st.details = None;
                                        if st.history.open_for(&job.id) {
                                            st.history = Default::default();
                                        } else {
                                            a.fetch_history(job.id, cx)
                                        }
                                    }
                                    "details" => {
                                        st.report_view = Default::default();
                                        st.history = Default::default();
                                        st.details = if st.details.as_ref() == Some(&job.id) {
                                            None
                                        } else {
                                            Some(job.id)
                                        }
                                    }
                                    "edit" => a.job_form(page, Some(job), w, cx),
                                    "run" => a.run_job(job, cx),
                                    "toggle" => {
                                        job.enabled = !job.enabled;
                                        if job.enabled && job.next <= Utc::now().timestamp() {
                                            if let Err(error) = job.advance(Utc::now().timestamp())
                                            {
                                                a.notify_error(error.to_string());
                                                return;
                                            }
                                        }
                                        a.store_job(job, false, cx)
                                    }
                                    _ if st.deleting.as_ref() == Some(&job.id) => {
                                        a.store_job(job, true, cx)
                                    }
                                    _ => st.deleting = Some(job.id),
                                }
                                cx.notify()
                            })),
                    )
                }
                card = card.child(row)
            }
            inner = inner.child(card)
        }
        let inner = inner.when_some(jobs.archive.panel(page, &p, cx), |el, archive| {
            el.child(archive)
        });
        div()
            .id(format!(
                "jobs-{}",
                jobs.details.as_deref().unwrap_or_default()
            ))
            .bg(p.surface2)
            .size_full()
            .flex_1()
            .min_w(px(0.))
            .overflow_y_scroll()
            .px(px(28.))
            .py(px(24.))
            .child(inner)
            .into_any_element()
    }
}
