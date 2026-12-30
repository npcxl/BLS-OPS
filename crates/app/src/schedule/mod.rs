//! Local Work conversations. No prompt, credentials, or deployment paths
//! need to go to a model to create, review or schedule a task.
mod card;
mod persistence;
mod plan;
#[cfg(test)]
mod tests;
mod time;
pub(crate) use card::render;

use super::{run_background, DesktopApp, Job, Page};
use crate::{
    gpui_app::{AuxTab, SettingsTab},
    gpui_picker::Picker,
    publication::Publication,
};
use chrono::Local;
use gpui::{Context, Window};
use persistence::{Change, Receipt};
use plan::{Command, Kind, Plan, Stage};
use rust_ops_agent::PermissionMode;
use rust_ops_common::{
    events::NoticeLevel,
    ids::{MessageId, ServerId, SessionId},
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Conversation {
    busy: HashSet<SessionId>,
    errors: HashMap<SessionId, String>,
}
#[derive(Clone, Copy)]
enum Action {
    Confirm,
    Cancel,
    Select,
    Bind,
    Basic,
    ArchiveRoot,
    Provider,
    View,
    Access,
    Connect,
    Retry,
    Input,
}
impl DesktopApp {
    pub(crate) fn scheduling(&self, id: SessionId) -> bool {
        self.workspace.native.jobs.conversation.busy.contains(&id)
    }

    fn latest_plan(&self) -> Option<&str> {
        self.chat
            .messages
            .iter()
            .rev()
            .find(|m| m.role == "work_plan")
            .map(|m| m.content.as_str())
    }

    fn plan_target(&self, text: &str) -> Option<ServerId> {
        let t = text.to_ascii_lowercase();
        let mut servers = self.servers.iter().filter(|s| {
            [&s.host, &s.name]
                .iter()
                .any(|v| v.chars().count() > 1 && t.contains(&v.to_ascii_lowercase()))
        });
        if let Some(s) = servers.next() {
            if servers.next().is_some() || Some(s.id) != self.selected_server {
                return None;
            }
        }
        self.selected_server
    }
    pub(crate) fn schedule_from_chat(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .chat
            .current_session
            .is_some_and(|id| self.scheduling(id))
        {
            self.notify_error("正在处理本次自动化请求，请稍候");
            return true;
        }
        if text == "/cron" || text.starts_with("/cron ") {
            if self.schedule_draft(text, w, cx) && self.workspace.native.page.is_some() {
                self.composer.update(cx, |i, cx| i.clear(w, cx));
            }
            return true;
        }
        let last = self.latest_plan();
        let pending = last
            .and_then(|v| serde_json::from_str::<Plan>(v).ok())
            .is_some_and(|p| p.stage == Stage::Draft);
        let Some(cmd) = plan::classify(text, pending, last.is_some()) else {
            return false;
        };
        if pending
            && !self
                .chat
                .messages
                .last()
                .is_some_and(|m| m.role == "work_plan")
            && matches!(cmd, Command::Confirm | Command::Cancel)
        {
            self.notify_error("这条草稿后还有其他对话，请在原卡片上确认或取消。");
            return true;
        }
        if !pending && matches!(text, "/发布" | "/自动化" | "/schedule" | "/值守") {
            let handled = self.schedule_draft(text, w, cx);
            if handled && self.workspace.native.page.is_some() {
                self.composer.update(cx, |i, cx| i.clear(w, cx));
            }
            return handled;
        }
        let mut attached = None;
        if let Some(id) = self.chat.current_session {
            match self.schedule_attachment(id) {
                Ok(None) => (),
                Ok(Some(path))
                    if matches!(cmd, Command::New | Command::Change)
                        && ["发布", "部署", "上线", "/release"]
                            .iter()
                            .any(|s| text.contains(s)) =>
                {
                    match plan::attached_request(text, path) {
                        Ok(input) => attached = Some(input),
                        Err(e) => {
                            self.notify_error(e.to_string());
                            return true;
                        }
                    }
                }
                Ok(Some(_)) => {
                    self.notify_error("请先移除附件，或明确说明要使用附件发布。");
                    return true;
                }
                Err(reason) => {
                    self.notify_error(reason);
                    return true;
                }
            }
        }
        let text = attached.as_deref().unwrap_or(text);
        if text.len() > 16384
            || rust_ops_common::redact::redact_str(text) != text
            || !plan::safe_urls(text)
        {
            self.notify_error("请使用简短的任务描述，移除密钥、账号和网页链接中的查询参数。");
            return true;
        }
        if attached.is_some() {
            self.composer
                .update(cx, |i, cx| i.set_text(text.to_owned(), w, cx));
        }
        self.handle_schedule(cmd, Some(text.to_owned()), w, cx);
        if attached.is_some() {
            if let Some(id) = self.chat.current_session {
                if self.composer.read(cx).is_empty() {
                    self.workspace.attachments.remove(&id);
                }
            }
        }
        true
    }

    fn card_action(
        &mut self,
        id: MessageId,
        expected: &str,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self
            .chat
            .messages
            .iter()
            .find(|m| m.id == id && m.role == "work_plan" && m.content == expected)
            .and_then(|m| serde_json::from_str::<Plan>(&m.content).ok())
        else {
            return;
        };
        if matches!(action, Action::View) {
            self.open_schedule(&p, cx);
            return;
        }
        if matches!(action, Action::Retry) {
            let jobs = &self.workspace.native.jobs;
            let Some(job) = jobs
                .items
                .iter()
                .find(|j| j.id == p.key.to_string() && j.retryable())
                .cloned()
            else {
                return;
            };
            if self
                .file_target()
                .is_some_and(|(_, server)| server == job.server)
            {
                self.run_job(job, cx);
            } else {
                self.notify_error("请先连接本次巡检使用的服务器");
            }
            return;
        }
        if matches!(action, Action::Connect) {
            self.show_inspector(AuxTab::Server, cx);
            return;
        }
        if self.latest_plan() != Some(expected) || p.stage != Stage::Draft {
            return;
        }
        match action {
            Action::Select => self.open_picker(Picker::Servers, w, cx),
            Action::Access => self.show_inspector(AuxTab::Access, cx),
            Action::Provider => self.open_settings(SettingsTab::Model, cx),

            Action::Input => self.focus_composer(w, cx),
            Action::Confirm => self.handle_schedule(Command::Confirm, None, w, cx),
            Action::Cancel => self.handle_schedule(Command::Cancel, None, w, cx),
            Action::Bind => {
                self.handle_schedule(Command::Change, Some("使用当前服务器".into()), w, cx)
            }
            Action::ArchiveRoot => {
                if p.kind == Kind::Site
                    && p.source.ends_with(".zip")
                    && p.bundle.as_ref().is_some_and(|b| b.output.is_empty())
                {
                    self.handle_schedule(Command::Change, Some("产物目录 .".into()), w, cx)
                }
            }
            Action::Basic => {
                self.handle_schedule(Command::Change, Some("改用基础巡检".into()), w, cx)
            }
            Action::View | Action::Retry | Action::Connect => {}
        }
    }

    fn open_schedule(&mut self, p: &Plan, cx: &mut Context<Self>) {
        let native = &mut self.workspace.native;
        native.page = Some(p.page());
        native.jobs.editing = None;
        native.jobs.details = Some(p.key.to_string());
        native.jobs.error = None;
        native.jobs.deleting = None;
        cx.notify()
    }

    fn handle_schedule(
        &mut self,
        cmd: Command,
        text: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.chat.current_session else {
            self.notify_error("请先新建对话");
            return;
        };
        if self.scheduling(session) || self.chat.active_in_current() {
            self.notify_error("当前对话仍在处理，请稍候");
            return;
        }
        let before = self.latest_plan().map(str::to_owned);
        let previous = before
            .as_deref()
            .and_then(|s| serde_json::from_str::<Plan>(s).ok());
        let raw = text.as_deref().unwrap_or_default();
        let now = Local::now();
        if cmd == Command::Explain {
            self.notify_error(
                "请明确选择 Work 自动化任务或独立 Shell 脚本。当前没有创建或执行任何任务。",
            );
            return;
        }
        if cmd == Command::Choose
            || (cmd == Command::New && previous.as_ref().is_some_and(|p| p.stage == Stage::Draft))
        {
            self.notify_error(
                "本对话还有未提交的草稿。请先确认或取消，也可以在新对话中安排另一项任务。",
            );
            return;
        }
        let mut plan = if cmd == Command::New {
            Plan::from_text(raw, self.plan_target(raw), now)
        } else if let Some(plan) = previous {
            plan
        } else {
            self.notify_error("未找到草稿，请重新打开对话");
            return;
        };
        if cmd == Command::Status || plan.stage != Stage::Draft {
            if plan.stage == Stage::Scheduled {
                self.open_schedule(&plan, cx)
            } else if plan.stage == Stage::Cancelled {
                self.runtime
                    .events()
                    .notify(NoticeLevel::Info, "这条草稿已取消");
            } else {
                self.runtime.events().notify(
                    NoticeLevel::Info,
                    self.lang().pick(
                        "计划仍是草稿，尚未提交。可在计划卡片上确认或取消。",
                        "The plan is still a draft. Confirm or cancel it on the plan card.",
                    ),
                );
                self.follow_output();
                cx.notify()
            }
            if self.composer.read(cx).text().trim() == raw {
                self.composer.update(cx, |i, cx| i.clear(w, cx))
            }
            return;
        }
        let mut preview = false;
        let attach_grant = |plan: &mut Plan| {
            if let Some(spec) = &mut plan.bundle {
                spec.grant = self.git_grant(plan.server, &plan.source);
            }
        };
        if cmd == Command::New {
            attach_grant(&mut plan)
        }
        match cmd {
            Command::Change => {
                let original = plan.clone();
                if raw.trim() == "使用当前服务器" {
                    plan.server = self.selected_server;
                } else if self.plan_target(raw).is_none() && self.selected_server.is_some() {
                    self.notify_error("请先选择目标服务器，再点卡片中的「使用当前服务器」");
                    return;
                }
                plan.revise(raw, now);
                attach_grant(&mut plan);
                if original == plan {
                    self.notify_error("未识别到变更。请直接写执行时间、文件路径，或用「任务内容改为…」指定巡检内容。");
                    return;
                }
            }
            Command::Cancel => {
                plan.stage = Stage::Cancelled;
                plan.review = None;
            }
            Command::Confirm => {
                if let Some(spec) = &plan.bundle {
                    if self.git_grant(plan.server, &plan.source) != spec.grant {
                        self.notify_error("仓库授权已变化，请在对话中重新填写分支，再核对发布。");
                        return;
                    }
                }
                let issue = plan.missing(now.timestamp()).or_else(|| {
                    if !self.workspace.native.jobs.loaded {
                        Some("任务列表尚未载入，请稍后重试".into())
                    } else if plan.server != self.selected_server
                        || !self.servers.iter().any(|s| Some(s.id) == plan.server)
                    {
                        Some("请确认当前对话与任务使用同一台服务器".into())
                    } else if plan.ai && self.default_provider.is_none() {
                        Some("请先设置默认模型，或选择基础巡检".into())
                    } else if matches!(plan.kind, Kind::File | Kind::Site)
                        && self.access() == PermissionMode::ReadOnly
                    {
                        Some("当前为只读权限，不能安排发布".into())
                    } else {
                        None
                    }
                });
                if let Some(reason) = issue {
                    self.notify_error(reason);
                    self.follow_output();
                    cx.notify();
                    return;
                }
                preview = matches!(plan.kind, Kind::File | Kind::Site)
                    && (plan.review.is_none()
                        || plan
                            .review
                            .as_ref()
                            .and_then(|r| r.reviewed_identity.as_deref())
                            .is_none()
                        || plan
                            .review
                            .as_ref()
                            .and_then(|r| r.reviewed_identity.clone())
                            != plan.server.and_then(|id| self.access_identity(id)));
            }
            _ => {}
        }
        let key = plan.key;
        let mut change = Change {
            session,
            before,
            text: text.clone(),
            plan,
            submit: cmd == Command::Confirm && !preview,
        };
        let authorized = if change.submit {
            let mut job = match change.plan.job(now.timestamp()) {
                Ok(job) => job,
                Err(e) => {
                    self.notify_error(e.to_string());
                    return;
                }
            };
            if let Err(e) = self.authorize_job(&mut job) {
                self.notify_error(e.to_string());
                return;
            }
            job.authority.map(|auth| (auth, now.timestamp()))
        } else {
            None
        };
        let verify = if preview {
            let Some(rt) = self.runtime.handle() else {
                self.notify_error("连接服务尚未启动");
                return;
            };
            let p = change.plan.clone();
            let Some(id) = p.server else { return };
            let (ssh, identity) = match self.publication_preview(
                id,
                &p.destination,
                p.bundle.is_some(),
                !p.source.starts_with('/'),
            ) {
                Ok(bound) => bound,
                Err(e) => {
                    self.notify_error(e.to_string());
                    return;
                }
            };
            Some(rt.spawn(async move {
                anyhow::ensure!(
                    ssh.is_connected(id).await,
                    "请先连接到发布服务器，再重试核对"
                );
                let mut plan =
                    tokio::time::timeout(std::time::Duration::from_secs(30), async move {
                        if let Some(spec) = p.bundle {
                            return Publication::preview_bundle(
                                &ssh,
                                id,
                                spec,
                                p.source,
                                p.destination,
                                p.url,
                            )
                            .await;
                        }
                        Publication::preview(
                            &ssh,
                            id,
                            &p.source,
                            &p.destination,
                            p.test.then(|| p.key.to_string()),
                            p.url,
                        )
                        .await
                    })
                    .await
                    .map_err(|_| anyhow::anyhow!("核对文件超时，请检查 SSH 连接"))??;
                plan.reviewed_identity = Some(identity);
                Ok::<_, anyhow::Error>(plan)
            }))
        } else {
            None
        };
        let state = &mut self.workspace.native.jobs.conversation;
        state.busy.insert(session);
        state.errors.remove(&session);
        self.refresh_schedule_cards();
        let path = self.paths.config_file("jobs.db");
        let store = self.store.clone();
        let sent = text.filter(|s| self.composer.read(cx).text().trim() == s);
        if sent.is_some() {
            self.composer.update(cx, |i, cx| i.clear(w, cx))
        }
        run_background(
            cx,
            async move {
                if let Some(task) = verify {
                    change.plan.review = Some(task.await??);
                }
                change.save(&store, &path, authorized)
            },
            move |app, result, cx| {
                let state = &mut app.workspace.native.jobs.conversation;
                state.busy.remove(&session);
                match result {
                    Ok(receipt) => app.apply_receipt(session, key, receipt),
                    Err(e) => {
                        let error = rust_ops_common::redact::redact_str(&e.to_string());
                        state.errors.insert(session, error.clone());
                        app.notify_error(error);
                        if let Some(text) = sent {
                            if app.chat.current_session == Some(session) {
                                if app.composer.read(cx).is_empty() {
                                    app.composer.update(cx, |i, cx| i.restore_draft(text, cx));
                                }
                            } else {
                                let draft = app.workspace.drafts.entry(session).or_default();
                                if draft.is_empty() {
                                    *draft = text.into();
                                }
                            }
                        }
                    }
                }
                app.refresh_schedule_cards();
            },
        );
        cx.notify()
    }

    fn apply_receipt(&mut self, session: SessionId, key: MessageId, r: Receipt) {
        if let Some(j) = r.job {
            let jobs = &mut self.workspace.native.jobs;
            jobs.items.retain(|item| item.id != j.id);
            jobs.items.insert(0, j);
        }
        if let Some(item) = self.chat.sessions.iter_mut().find(|s| s.id == session) {
            item.title = r.title.clone();
            item.updated_at = r.messages.last().map_or(item.updated_at, |m| m.created_at);
            self.chat
                .sessions
                .sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        }
        if self.chat.current_session == Some(session) {
            self.chat.current_title = r.title;
            self.chat
                .messages
                .retain(|m| m.id != key && !r.messages.iter().any(|new| new.id == m.id));
            self.chat.messages.extend(
                r.messages
                    .into_iter()
                    .map(crate::chat_state::ChatMessageView::from),
            );
            self.reset_chat_snapshot();
            self.follow_output();
        }
    }

    pub(super) fn refresh_schedule_cards(&self) {
        for (i, m) in self.chat.messages.iter().enumerate() {
            if m.role == "work_plan" {
                self.remeasure_message(i);
            }
        }
    }
}
