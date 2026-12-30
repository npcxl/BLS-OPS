//! A schedule is an explicit, target-specific instruction, not a reusable
//! conversation grant. Recheck the saved login, content and current policy at dispatch.
use super::*;
use crate::{job_store::Authority, publication::Publication};
use anyhow::{bail, Context as _};
use rust_ops_agent::{rules::Policy, Decision, ToolInvocation};
use rust_ops_common::{events::ServerConnectionState, ids::SessionId};
use sha2::{Digest, Sha256};

impl Authority {
    // Detect stale reviews and edits. This is not a signature over the local database.
    pub(super) fn bind(j: &Job, identity: String, session: Option<SessionId>) -> Result<Self> {
        let scope = serde_json::to_vec(&(
            &identity,
            session,
            &j.id,
            j.server,
            j.page,
            j.ai,
            &j.prompt,
            &j.name,
            j.every,
            &j.cron,
            (!j.recurring()).then_some(j.next),
            &j.publication,
        ))?;
        Ok(Self {
            identity,
            session,
            scope: format!("{:x}", Sha256::digest(scope)),
        })
    }
    pub(super) fn validate(&self, j: &Job, identity: &str) -> Result<()> {
        ensure!(
            self.identity == identity,
            "服务器身份或登录凭据已变更，请重新核对任务"
        );
        ensure!(
            self == &Self::bind(j, identity.into(), self.session)?,
            "任务内容已变化，请重新核对授权"
        );
        Ok(())
    }
}

fn publication_rules(rules: &Policy, destination: &str, mode: PermissionMode) -> Result<()> {
    crate::publication::validate_path(destination)?;
    // A manually confirmed schedule covers ordinary Ask-mode file changes only.
    // It cannot answer a forced review or a severe-operation prompt.
    let report = rules.report(
        mode,
        &ToolInvocation::FileChange {
            path: destination.into(),
            old: Some(String::new()),
            text: String::new(),
        },
    );
    if report.ordinary_review() {
        return Ok(());
    }
    match report.decision {
        Decision::Allow => Ok(()),
        Decision::Deny(s) => bail!("{s}"),
        Decision::Confirm(s) => bail!("此操作需要现场确认，无法定时发布。{s}"),
    }
}

fn bundle_rules(rules: &Policy, mode: PermissionMode, git: bool, command: &str) -> Result<()> {
    if rules.deny.is_empty() && rules.ask.is_empty() {
        return Ok(());
    }
    // This is a fixed, version-checked deployment program. Its file scope and
    // user mode are evaluated above; never treat the program as a read-only probe.
    let check = |cmd: &str| {
        use rust_ops_agent::rules::Origin;
        let evaluation = rules.report(
            mode,
            &ToolInvocation::RunCommand {
                command: cmd.to_owned(),
                timeout_seconds: 600,
            },
        );
        if evaluation.ordinary_review() {
            return Ok(());
        }
        match evaluation.decision {
            Decision::Allow => Ok(()),
            Decision::Deny(s) => bail!("{s}"),
            // Unknown shell intent applies to arbitrary commands. Only the
            // application-owned program and its fixed argv are handled here.
            Decision::Confirm(_) if evaluation.source == Origin::Uncertain => Ok(()),
            Decision::Confirm(s) => bail!("发布命中强制确认规则，请在当前对话手动处理。{s}"),
        }
    };
    check(command)?;
    if git {
        // The embedded Python program invokes git through argv, not the shell.
        for sub in ["clone", "rev-parse", "archive"] {
            check(&format!("git {sub}"))?;
            check(&format!("git -c core.hooksPath=/dev/null -c protocol.file.allow=never -c credential.interactive=false {sub}"))?;
        }
    }
    Ok(())
}

impl DesktopApp {
    fn target_identity(&self, id: ServerId) -> Result<String> {
        self.access_identity(id)
            .context("请先连接目标服务器并核实身份")
    }
    fn check_publication(
        &self,
        j: &Job,
        plan: &Publication,
        session: SessionId,
        identity: &str,
        rules: &Policy,
    ) -> Result<()> {
        ensure!(
            j.page == Page::Automation && !j.ai && !j.recurring() && j.updated == 0 && !j.failed,
            "不能重放已执行或结果不明确的发布，请重新创建"
        );
        ensure!(
            self.config.ui.targets.get(&session) == Some(&j.server)
                && !self.config.ui.clusters.contains_key(&session)
                && !self.config.ui.database_targets.contains_key(&session),
            "原授权对话已移除或切换目标，请在对应服务器对话重新核对发布"
        );
        let server = self
            .servers
            .iter()
            .find(|s| s.id == j.server)
            .context("服务器已移除")?;
        let Some(ServerConnectionState::Connected { fingerprint, .. }) =
            self.server_states.get(&j.server)
        else {
            bail!("请重新连接发布目标")
        };
        ensure!(
            plan.endpoint
                == serde_json::to_string(&(
                    &server.host,
                    server.port,
                    &server.username,
                    fingerprint
                ))?
                && plan.reviewed_identity.as_deref() == Some(identity),
            "发布预览与当前登录不匹配，请重新核对版本"
        );
        let mode = self.config.ui.access.lookup(session, j.server, identity);
        publication_rules(rules, &plan.destination, mode)?;
        if let Some(spec) = &plan.bundle {
            ensure!(
                self.grant_current(j.server, &plan.source, spec),
                "Git 授权已变化，请重新安排发布"
            );
            if !rules.deny.is_empty() || !rules.ask.is_empty() {
                bundle_rules(
                    rules,
                    mode,
                    !plan.source.starts_with('/'),
                    &plan.bundle_command(false)?,
                )?;
            }
        }
        Ok(())
    }

    fn task_rules(&self, j: &Job, authority: &Authority) -> Result<Policy> {
        let identity = self.target_identity(j.server)?;
        authority.validate(j, &identity)?;
        let rules = self
            .inspection_rules(j.server)
            .context("未能核对服务器权限")?;
        if let Some(plan) = &j.publication {
            self.check_publication(
                j,
                plan,
                authority.session.context("发布授权已过期，请重新确认")?,
                &identity,
                &rules,
            )?;
        } else if !j.ai {
            unattended_probe(
                &rules,
                if j.page == Page::Security {
                    CHECKS
                } else {
                    crate::data_tools::METRICS
                },
            )?;
        }
        Ok(rules)
    }
    pub(super) fn authorize_job(&self, j: &mut Job) -> Result<()> {
        let identity = self.target_identity(j.server)?;
        let session = if j.publication.is_some() {
            ensure!(
                self.cluster().is_none() && self.selected_server == Some(j.server),
                "请切换到发布目标的单服务器对话再确认"
            );
            Some(
                self.chat
                    .current_session
                    .context("请先打开目标服务器对话")?,
            )
        } else {
            None
        };
        let authority = Authority::bind(j, identity, session)?;
        self.task_rules(j, &authority)?;
        j.authority = Some(authority);
        Ok(())
    }

    pub(super) fn job_context(&self, j: &Job) -> Result<(ServerService, Policy)> {
        let authority = j
            .authority
            .as_ref()
            .context("该任务尚未绑定登录身份，请先核对并授权")?;
        let rules = self.task_rules(j, authority)?;
        let ssh = self
            .pinned_work_service(j.server)
            .context("连接已变化或忙碌，请核对后重试")?;
        Ok((ssh, rules))
    }

    pub(super) fn publication_preview(
        &self,
        id: ServerId,
        dst: &str,
        bundle: bool,
        git: bool,
    ) -> Result<(ServerService, String)> {
        let identity = self.target_identity(id)?;
        ensure!(
            self.cluster().is_none() && self.selected_server == Some(id),
            "请先切换到目标服务器对话"
        );
        let rules = self.inspection_rules(id).context("未能核对发布权限")?;
        let mode = self.access_for(Some(id));
        publication_rules(&rules, dst, mode)?;
        if bundle {
            bundle_rules(&rules, mode, git, "python3 -I -c")?;
        }
        Ok((
            self.pinned_work_service(id)
                .context("请先连接服务器并核对身份")?,
            identity,
        ))
    }
}

impl DesktopApp {
    // A blocked publication needs a new explicit confirmation even if the
    // application is restarted within the allowed scheduling window.
    fn suspend_publication(&mut self, job: &Job, cx: &mut Context<Self>) {
        let jobs = &mut self.workspace.native.jobs;
        if !jobs.busy.insert(job.id.clone()) {
            return;
        }
        let path = self.paths.config_file("jobs.db");
        let before = job.clone();
        let id = job.id.clone();
        run_background(
            cx,
            async move { job_store::suspend_publication(&path, &before) },
            move |a, result, _| {
                let jobs = &mut a.workspace.native.jobs;
                jobs.busy.remove(&id);
                match result {
                    Ok(next) => {
                        if let Some(item) = jobs.items.iter_mut().find(|j| j.id == id) {
                            *item = next;
                        }
                    }
                    Err(e) => {
                        jobs.error = Some(format!(
                            "发布已在本次运行中拦停。暂停状态未能保存，请重新核对任务。{e}"
                        ))
                    }
                }
                a.refresh_schedule_cards();
            },
        );
    }

    pub(super) fn dispatch_ready(
        &mut self,
        j: &Job,
        cx: &mut Context<Self>,
    ) -> Option<ServerService> {
        // Do not silently retry a blocked publication on reconnect or a later
        // permission change. Only an explicit, fresh confirmation clears the hold.
        if j.publication.is_some() && self.workspace.native.jobs.holds.contains_key(&j.id) {
            return None;
        }
        let result = if j.publication.is_some() && Utc::now().timestamp().abs_diff(j.next) > 90 {
            Err(anyhow::anyhow!("已错过发布时段，请重新确认时间"))
        } else {
            self.job_context(j).map(|(ssh, _)| ssh)
        };
        let jobs = &mut self.workspace.native.jobs;
        if let Err(e) = result {
            let message = e.to_string();
            if jobs.holds.get(&j.id) != Some(&message) {
                jobs.holds.insert(j.id.clone(), message);
                if j.publication.is_some() {
                    self.suspend_publication(j, cx);
                }
                cx.notify();
            }
            return None;
        }
        jobs.holds.remove(&j.id);
        result.ok()
    }

    pub(super) fn renewal_control(
        &self,
        card: gpui::Div,
        j: &Job,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let jobs = &self.workspace.native.jobs;
        if j.publication.is_some() && (j.failed || j.updated != 0) {
            return card;
        }
        let legacy = j.authority.is_none() && (j.updated == 0 || j.recurring());
        let Some(reason) = jobs
            .holds
            .get(&j.id)
            .map(String::as_str)
            .or_else(|| legacy.then_some("任务已暂停，需要核对目标和授权"))
        else {
            return card;
        };
        let identity = self.access_identity(j.server);
        let pending = jobs
            .renewal
            .as_ref()
            .is_some_and(|(id, login)| id == &j.id && Some(login) == identity.as_ref());
        let p = self.palette();
        let mut card = card.child(
            div()
                .text_size(p.text(13.))
                .text_color(p.warning)
                .child(format!("未执行 · {reason}")),
        );
        let Some(identity) = identity else {
            return card.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child("请先连接并核实目标服务器"),
            );
        };
        let Some(s) = self.servers.iter().find(|s| s.id == j.server) else {
            return card;
        };
        if pending {
            let detail = if let Some(plan) = &j.publication {
                format!(
                    "仅发布一次 · {} → {} · 版本 {} → {}{}\n{}",
                    if plan.source.is_empty() {
                        "内置测试页"
                    } else {
                        &plan.source
                    },
                    plan.destination,
                    plan.previous,
                    plan.version,
                    plan.verify_url
                        .as_ref()
                        .map(|url| format!(" · 验证 {url}"))
                        .unwrap_or_default(),
                    "若原定时间已到，改为确认后 5 分钟执行。版本不一致时停止。"
                )
            } else if j.ai {
                format!("AI 只读巡检 · {}", j.prompt)
            } else {
                "只读巡检".to_owned()
            };
            card = card.child(div().text_size(p.text(13.)).child(format!(
                "核对并启用 · {}@{}:{} · 原定 {}\n{detail}",
                s.username,
                s.host,
                s.port,
                clock(j.next)
            )));
        }
        let job = j.clone();
        card.child(
            div().flex().child(
                button(&p, ButtonKind::Ghost)
                    .id(format!("renew-{}", j.id))
                    .child(if pending {
                        "确认并启用"
                    } else {
                        "核对任务授权"
                    })
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if a.access_identity(job.server).as_ref() != Some(&identity) {
                            a.notify_error("服务器身份已更改，请重新核对。");
                            return;
                        }
                        let key = (job.id.clone(), identity.clone());
                        let jobs = &mut a.workspace.native.jobs;
                        if jobs.editing.is_some()
                            || jobs.busy.contains(&job.id)
                            || !jobs.items.iter().any(|current| {
                                current.id == job.id
                                    && serde_json::to_vec(current).ok()
                                        == serde_json::to_vec(&job).ok()
                            })
                        {
                            return;
                        }
                        if !pending || jobs.renewal.as_ref() != Some(&key) {
                            jobs.renewal = Some(key);
                            cx.notify();
                            return;
                        }
                        jobs.renewal = None;
                        let mut next = job.clone();
                        next.enabled = true;
                        if let Some(plan) = &mut next.publication {
                            // This confirmation covers only the displayed versions and original endpoint.
                            plan.reviewed_identity = Some(identity.clone());
                            let now = Utc::now().timestamp();
                            if next.next <= now {
                                next.next = now + 300;
                            }
                        }
                        if let Err(e) = a.authorize_job(&mut next) {
                            a.notify_error(e.to_string());
                            cx.notify();
                            return;
                        }
                        a.store_job(next, false, cx);
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Job {
        Job::new(
            Page::Automation,
            ServerId::new(),
            "inspect".into(),
            "disk".into(),
            5,
            0,
            true,
        )
        .unwrap()
    }
    #[test]
    fn scheduled_authority_cannot_follow_target_time_or_instruction_changes() {
        let j = sample();
        let grant = Authority::bind(&j, "login-a".into(), None).unwrap();
        assert!(grant.validate(&j, "login-a").is_ok());
        assert!(grant.validate(&j, "login-b").is_err());
        let mut other = j.clone();
        other.server = ServerId::new();
        assert!(grant.validate(&other, "login-a").is_err());
        let mut other = j.clone();
        other.next += 1;
        assert!(grant.validate(&other, "login-a").is_err());
        let mut other = j;
        other.prompt.push('!');
        assert!(grant.validate(&other, "login-a").is_err());
    }
    #[test]
    fn scheduled_authority_keeps_periodic_slots_without_reusing_changed_cron() {
        let mut j = sample();
        j.every = 300;
        let grant = Authority::bind(&j, "test".into(), None).unwrap();
        j.next += 300;
        j.report = "sample".into();
        assert!(grant.validate(&j, "test").is_ok());
        j.every = 0;
        j.cron = Some("0 0 * * *".into());
        assert!(grant.validate(&j, "test").is_err());
    }
    #[test]
    fn scheduled_publication_only_accepts_ordinary_explicit_review() {
        let p = Policy::default();
        let path = "/srv/app/index.html";
        assert!(publication_rules(&p, path, PermissionMode::Full).is_ok());
        assert!(publication_rules(&p, path, PermissionMode::Ask).is_ok());
        assert!(publication_rules(&p, path, PermissionMode::ReadOnly).is_err());
        assert!(publication_rules(&p, "/etc/fstab", PermissionMode::Full).is_err());
        let mut protected = p.clone();
        protected.paths.push("/srv/app".into());
        assert!(publication_rules(&protected, path, PermissionMode::Full).is_err());
        let mut review = p;
        review.review = true;
        assert!(publication_rules(&review, path, PermissionMode::Ask).is_err());
    }
    #[test]
    fn scheduled_bundle_rechecks_interpreter_and_git_subcommands() {
        let mut p = Policy::default();
        p.ask.push("git clone".into());
        assert!(bundle_rules(&p, PermissionMode::Full, true, "python3 -I -c").is_err());
        assert!(bundle_rules(&p, PermissionMode::Full, false, "python3 -I -c").is_ok());
        p.deny.push("python3".into());
        assert!(bundle_rules(&p, PermissionMode::Full, false, "python3 -I -c").is_err());
    }
    #[test]
    fn scheduled_legacy_rows_have_no_inferred_authority_and_keep_wire_format() {
        let mut j = sample();
        let old = serde_json::to_string(&j).unwrap();
        assert!(!old.contains("authority"));
        let recovered: Job = serde_json::from_str(&old).unwrap();
        assert!(recovered.authority.is_none());
        assert_eq!(serde_json::to_string(&recovered).unwrap(), old);
        j.authority = Some(Authority::bind(&j, "test".into(), None).unwrap());
        let bytes = serde_json::to_vec(&j).unwrap();
        let restored: Job = serde_json::from_slice(&bytes).unwrap();
        assert!(restored
            .authority
            .as_ref()
            .unwrap()
            .validate(&restored, "test")
            .is_ok());
    }
}
