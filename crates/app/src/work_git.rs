//! Git read access for a single static-site release source on one SSH account.
//! Only the path is stored. The private key remains on that server.
use crate::{gpui_app::DesktopApp, publication::Bundle};
use anyhow::{ensure, Result};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, Entity, Window};
use rust_ops_common::ids::ServerId;
use rust_ops_storage::ServerRecord;
use rust_ops_ui::{
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    pub(crate) id: Uuid,
    pub(crate) server: ServerId,
    host: String,
    port: u16,
    account: String,
    pub repo: String,
    pub key_path: String,
}
impl Grant {
    fn bound(&self, s: &ServerRecord) -> bool {
        self.server == s.id
            && self.host == s.host
            && self.port == s.port
            && self.account == s.username
    }
    pub fn valid_for(&self, src: &str) -> bool {
        normalize_repo(src).is_ok_and(|name| name == self.repo) && allowed_key(&self.key_path)
    }
}
fn normalize_repo(src: &str) -> Result<String> {
    let src = src.trim().trim_end_matches('/');
    ensure!(
        crate::publication::repo_ok(src),
        "请填写 HTTPS 或 SSH 仓库地址，地址中不要包含凭据"
    );
    let repo = if let Some(rest) = src.strip_prefix("https://") {
        let (host, path) = rest.split_once('/').unwrap();
        ensure!(
            !host.contains(':'),
            "带自定义端口的地址请改用标准 SSH 仓库地址"
        );
        format!("git@{host}:{path}")
    } else {
        src.to_owned()
    };
    ensure!(crate::publication::repo_ok(&repo), "仓库地址格式不正确");
    Ok(if repo.ends_with(".git") {
        repo
    } else {
        format!("{repo}.git")
    })
}
fn allowed_key(path: &str) -> bool {
    let parts = path.split('/').collect::<Vec<_>>();
    let leaf = match parts.as_slice() {
        ["", "root", ".ssh", file] => *file,
        ["", "home", user, ".ssh", file] if crate::publication::segment(user) => *file,
        _ => return false,
    };
    path.len() < 1024
        && crate::publication::segment(leaf)
        && !leaf.ends_with(".pub")
        && !matches!(
            leaf,
            "authorized_keys" | "config" | "known_hosts" | "environment"
        )
}
pub(crate) struct Form {
    pub repo: Entity<TextInput>,
    pub path: Entity<TextInput>,
    remove: Option<Uuid>,
}
impl Form {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let mut field =
            |hint| cx.new(|cx| TextInput::new(hint, false, p.fg.into(), p.text(13.), cx));
        Self {
            repo: field("https://github.com/owner/repo 或 git@host:owner/repo"),
            path: field("服务器私钥路径，例如 /home/deploy/.ssh/id_ed25519"),
            remove: None,
        }
    }
}
fn git_fields(raw: &str) -> (Option<String>, Option<String>) {
    let mut repos = vec![];
    let mut keys = vec![];
    for value in raw.split(|c: char| c.is_whitespace() || "，。,；、;：　`".contains(c)) {
        if value.is_empty() {
            continue;
        }
        if let Ok(repo) = normalize_repo(value) {
            repos.push(repo)
        }
        if allowed_key(value) {
            keys.push(value.to_owned())
        }
    }
    (
        if repos.len() == 1 { repos.pop() } else { None },
        if keys.len() == 1 { keys.pop() } else { None },
    )
}
impl DesktopApp {
    pub(crate) fn git_from_chat(
        &mut self,
        raw: &str,
        normalized: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = normalized.to_ascii_lowercase();
        if ![
            "添加git密钥",
            "配置git密钥",
            "保存git密钥",
            "设置git密钥",
            "添加git授权",
            "添加仓库授权",
            "配置仓库授权",
            "添加到设置的git密钥",
            "把这个密钥添加到设置的git密钥",
            "把这个密钥添加到git密钥",
        ]
        .iter()
        .any(|s| t.starts_with(*s))
        {
            return false;
        }
        let (repo, path) = git_fields(raw);
        self.open_settings(crate::gpui_app::SettingsTab::Git, cx);
        let form = &self.workspace.native.git;
        form.repo
            .update(cx, |i, cx| i.set_text(repo.unwrap_or_default(), w, cx));
        form.path
            .update(cx, |i, cx| i.set_text(path.unwrap_or_default(), w, cx));
        true
    }
    pub(crate) fn git_grant(&self, server: Option<ServerId>, src: &str) -> Option<Grant> {
        let s = self.servers.iter().find(|s| Some(s.id) == server)?;
        self.config
            .ui
            .git_grants
            .iter()
            .find(|g| g.bound(s) && g.valid_for(src))
            .cloned()
    }
    pub(crate) fn grant_current(&self, server: ServerId, src: &str, spec: &Bundle) -> bool {
        spec.grant.is_none() || spec.grant == self.git_grant(Some(server), src)
    }
    fn save_git(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let s = self
            .servers
            .iter()
            .find(|s| Some(s.id) == self.selected_server)
            .ok_or_else(|| anyhow::anyhow!("先选择目标服务器"))?;
        let form = &mut self.workspace.native.git;
        let repo = normalize_repo(&form.repo.read(cx).text())?;
        let path = form.path.read(cx).text().trim().to_owned();
        ensure!(
            allowed_key(&path),
            "请填写服务器用户 .ssh 目录中的私钥文件路径"
        );
        ensure!(
            !self
                .config
                .ui
                .git_grants
                .iter()
                .any(|g| g.bound(s) && g.repo == repo),
            "此仓库已有授权，更换密钥前请先移除旧授权"
        );
        self.config.ui.git_grants.push(Grant {
            id: Uuid::new_v4(),
            server: s.id,
            host: s.host.clone(),
            port: s.port,
            account: s.username.clone(),
            repo,
            key_path: path,
        });
        form.repo.update(cx, |i, cx| i.set_text("", w, cx));
        form.path.update(cx, |i, cx| i.set_text("", w, cx));
        self.persist_config();
        cx.notify();
        Ok(())
    }
    pub(crate) fn git_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let form = &self.workspace.native.git;
        let mut ui=div().flex().flex_col().mt(px(12.)).gap(px(9.)).text_size(p.text(13.)).child("静态发布 · Git 密钥")
            .child(div().text_color(p.fg_muted).child("限本次选择的服务器账户和指定仓库，用于读取已构建的分支。仅保存远端私钥路径。移除授权后，尚未开始的关联发布将停止。"));
        if let Some(s) = self
            .servers
            .iter()
            .find(|s| Some(s.id) == self.selected_server)
        {
            ui = ui
                .child(format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port))
                .child(div().text_color(p.fg_muted).child("仓库地址"))
                .child(
                    div()
                        .bg(p.hover)
                        .rounded_md()
                        .p(px(9.))
                        .child(form.repo.clone()),
                )
                .child(div().text_color(p.fg_muted).child("服务器私钥路径"))
                .child(
                    div()
                        .bg(p.hover)
                        .rounded_md()
                        .p(px(9.))
                        .child(form.path.clone()),
                )
                .child(
                    div().flex().child(
                        button(&p, ButtonKind::Secondary)
                            .id("git-add-grant")
                            .child("保存仓库授权")
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                if let Err(e) = a.save_git(w, cx) {
                                    a.notify_error(e.to_string())
                                }
                            })),
                    ),
                );
        } else {
            ui = ui.child("请先在会话中选择服务器。")
        }
        for g in &self.config.ui.git_grants {
            let id = g.id;
            ui = ui.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(g.repo.clone())
                            .child(div().text_color(p.fg_muted).child(format!(
                                "{}@{}:{} · {}",
                                g.account, g.host, g.port, g.key_path
                            ))),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id(format!("git-remove-{id}"))
                            .child(if form.remove == Some(id) {
                                "确认移除"
                            } else {
                                "移除"
                            })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.workspace.native.git.remove == Some(id) {
                                    a.config.ui.git_grants.retain(|g| g.id != id);
                                    a.workspace.native.git.remove = None;
                                    a.persist_config();
                                } else {
                                    a.workspace.native.git.remove = Some(id);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        ui
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chat_prefills_only_unambiguous_non_secret_fields() {
        let (repo, path) =
            git_fields("设置 Git 密钥 https://example.org/team/repo，/root/.ssh/id_ed25519");
        assert_eq!(repo.unwrap(), "git@example.org:team/repo.git");
        assert_eq!(path.unwrap(), "/root/.ssh/id_ed25519");
        assert!(git_fields("https://a.invalid/a/b https://a.invalid/a/c")
            .0
            .is_none());
        assert!(git_fields("https://secret@a.invalid/b/c").0.is_none());
    }
    #[test]
    fn github_links_map_to_the_exact_ssh_repository() {
        assert_eq!(
            normalize_repo("https://github.com/team/app/").unwrap(),
            "git@github.com:team/app.git"
        );
        assert_eq!(
            normalize_repo("git@github.com:team/app.git").unwrap(),
            "git@github.com:team/app.git"
        );
        for s in [
            "https://token@repo.invalid/a/b",
            "git@repo.invalid:../app",
            "https://a.invalid/one/two?q=3",
        ] {
            assert!(normalize_repo(s).is_err());
        }
        assert!(allowed_key("/home/deploy/.ssh/id_ed25519"));
        for p in [
            "/etc/key",
            "/root/.ssh/key.pub",
            "/home/../.ssh/key",
            "/root/.ssh/id;bad",
            "/root/.ssh/authorized_keys",
        ] {
            assert!(!allowed_key(p));
        }
    }
}
