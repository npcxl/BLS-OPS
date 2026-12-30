//! User-confirmed rename, bound to the listing and its original SSH connection.
use super::*;
use gpui::Window;
use rust_ops_agent::PermissionMode;
use rust_ops_common::events::NoticeLevel;
use rust_ops_ui::theme::Language;

pub(crate) struct Rename {
    source: RemoteFileEntry,
    pub(super) busy: bool,
}

fn stem_len(name: &str, file: bool) -> usize {
    if file {
        if let Some(i) = name.rfind('.').filter(|&i| i > 0 && i + 1 < name.len()) {
            return i;
        }
    }
    name.len()
}

fn problem<'a>(
    name: &str,
    old: &str,
    names: impl Iterator<Item = &'a str>,
    l: Language,
) -> Option<&'static str> {
    let mut names = names;
    if name == old {
        Some(l.pick("请输入新名称", "Enter a different name"))
    } else if name.trim().is_empty()
        || matches!(name, "." | "..")
        || name.contains('/')
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        Some(l.pick(
            "名称无效，请只输入名称，不要填写路径。",
            "Enter a valid name without a path.",
        ))
    } else if names.any(|n| n == name) {
        Some(l.pick(
            "已有同名文件或目录，请换一个名称。",
            "This name is already in use.",
        ))
    } else {
        None
    }
}

impl DesktopApp {
    pub(crate) fn begin_file_rename(
        &mut self,
        target: (SessionId, ServerId),
        generation: u64,
        path: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = &self.workspace.files;
        if self.file_target() != Some(target)
            || files.target != Some(target)
            || files.generation != generation
            || files.pending
            || files.upload.is_some()
            || files.renaming.is_some()
            || files.folder.is_none()
            || self.aux_tab != AuxTab::Files
            || !self.config.ui.right_panel_visible
        {
            return;
        }
        let Some(source) = files
            .entries
            .iter()
            .find(|e| e.path == path && matches!(e.kind.as_str(), KIND_DIRECTORY | KIND_FILE))
            .cloned()
        else {
            return;
        };
        let input = &self.workspace.transfers.rename;
        input.update(cx, |field, cx| {
            field.set_text(source.name.clone(), w, cx);
            field.select_prefix(stem_len(&source.name, source.kind == KIND_FILE), w, cx);
        });
        w.focus(&input.read(cx).focus_handle_clone(), cx);
        let files = &mut self.workspace.files;
        files.error = None;
        files.renaming = Some(Rename {
            source,
            busy: false,
        });
        cx.notify();
    }

    pub(crate) fn cancel_file_rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .workspace
            .files
            .renaming
            .as_ref()
            .is_some_and(|e| !e.busy)
        {
            self.workspace.files.renaming = None;
            self.workspace.files.error = None;
            self.focus_composer(w, cx);
            cx.notify();
        }
    }

    fn rename_problem(&self, edit: &Rename, name: &str) -> Option<&'static str> {
        let l = self.lang();
        if self.access() == PermissionMode::ReadOnly {
            return Some(l.pick(
                "当前为只读，请先切换到「按需确认」再重命名。",
                "Read only. Switch to Ask before renaming.",
            ));
        }
        if self
            .workspace
            .files
            .target
            .is_some_and(|(_, id)| self.workspace.editors.editing_path(id, &edit.source.path))
        {
            return Some(l.pick(
                "请先关闭对应文件的编辑器，再重命名。",
                "Close the affected editor before renaming.",
            ));
        }
        problem(
            name,
            &edit.source.name,
            self.workspace.files.entries.iter().map(|e| e.name.as_str()),
            l,
        )
    }

    pub(crate) fn submit_file_rename(&mut self, cx: &mut Context<Self>) {
        let files = &self.workspace.files;
        let (Some(target), Some(edit), Some(folder)) =
            (files.target, files.renaming.as_ref(), files.folder.clone())
        else {
            return;
        };
        let name = self.workspace.transfers.rename.read(cx).text();
        if edit.busy
            || files.pending
            || self.file_target() != Some(target)
            || self.aux_tab != AuxTab::Files
            || !self.config.ui.right_panel_visible
            || self.rename_problem(edit, &name).is_some()
        {
            return;
        }
        let Some(handle) = self.runtime.handle() else {
            return;
        };
        let generation = files.generation;
        let source = edit.source.clone();
        let dir = folder.path().to_owned();
        let Ok(destination) = folder.child_path(&name) else {
            return;
        };
        // Both sides matter: moving a protected file out is still a change.
        let Some(policy) = self.panel_policy(target) else {
            self.notify_error("无法核实当前服务器的权限，未重命名。");
            return;
        };
        if folder.child_path(&source.name).ok().as_deref() != Some(source.path.as_str()) {
            self.notify_error("源目录已变化，请刷新后重试。");
            return;
        }
        if let Err(reason) = policy
            .confirmed_file(&source.path, true)
            .and_then(|_| policy.confirmed_file(&destination, false))
        {
            self.notify_error(reason);
            return;
        }
        let l = self.lang();
        let files = &mut self.workspace.files;
        files.error = None;
        if let Some(edit) = files.renaming.as_mut() {
            edit.busy = true;
        }
        cx.notify();
        let task = handle.spawn(async move {
            tokio::time::timeout(
                std::time::Duration::from_secs(25),
                folder.rename_entry(&source, &name),
            )
            .await
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |app, cx| {
                let current = app.file_target() == Some(target)
                    && app.workspace.files.target == Some(target)
                    && app.workspace.files.generation == generation
                    && app
                        .workspace
                        .files
                        .renaming
                        .as_ref()
                        .is_some_and(|e| e.busy);
                let error = match result {
                    Ok(Ok(Ok(()))) => None,
                    Ok(Ok(Err(e))) => Some(e.to_string()),
                    _ => Some(
                        l.pick(
                            "未收到重命名结果，请先刷新目录核对。",
                            "Rename result unknown. Refresh and verify first.",
                        )
                        .to_owned(),
                    ),
                };
                if current {
                    app.workspace.files.renaming = None;
                    app.load_remote(Some(dir), false, cx);
                    if error.is_none() {
                        app.workspace.files.reveal_renamed = Some(destination);
                    }
                }
                if let Some(error) = error {
                    app.notify_error(format!(
                        "{} · {error}",
                        l.pick("重命名未确认", "Rename not confirmed")
                    ));
                } else {
                    app.runtime
                        .events()
                        .notify(NoticeLevel::Info, l.pick("已重命名", "Renamed"));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn rename_prompt(&self, edit: &Rename, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let input = &self.workspace.transfers.rename;
        let name = input.read(cx).text();
        let reason = self.rename_problem(edit, &name);
        let file = edit.source.kind == KIND_FILE;
        let panel = div()
            .flex()
            .flex_col()
            .p(px(12.))
            .gap(px(10.))
            .rounded_md()
            .bg(p.surface2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if file { Icon::File } else { Icon::Folder }.tinted(15., p.fg_muted))
                    .child(if file {
                        l.pick("重命名文件", "Rename file")
                    } else {
                        l.pick("重命名目录", "Rename folder")
                    }),
            )
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(edit.source.path.clone()),
            );
        if edit.busy {
            return panel
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .items_center()
                        .child(crate::gpui_chat::activity(&p, cx.reduce_motion()))
                        .child(format!("{} · {name}", l.pick("正在重命名", "Renaming"))),
                )
                .into_any_element();
        }
        panel
            .child(
                div()
                    .bg(p.surface1)
                    .border_1()
                    .border_color(p.line)
                    .rounded_md()
                    .p(px(8.))
                    .child(input.clone()),
            )
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(if reason.is_some() && name != edit.source.name {
                        p.warning
                    } else {
                        p.fg_muted
                    })
                    .child(reason.unwrap_or(l.pick(
                        "仅修改名称，不覆盖已有文件或目录。",
                        "Rename in place without overwriting existing entries.",
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("rename-cancel")
                            .child(l.pick("取消", "Cancel"))
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, w, cx| a.cancel_file_rename(w, cx)),
                            ),
                    )
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("rename-confirm")
                            .child(l.pick("确认重命名", "Rename"))
                            .when(reason.is_some(), |b| b.opacity(0.45).cursor_default())
                            .when(reason.is_none(), |b| {
                                b.on_click(
                                    cx.listener(|a, _: &ClickEvent, _, cx| {
                                        a.submit_file_rename(cx)
                                    }),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_preserves_extensions_but_not_dotfiles_or_directory_suffixes() {
        for (name, file, expected) in [
            ("页面.html", true, "页面"),
            ("archive.tar.gz", true, "archive.tar"),
            (".bashrc", true, ".bashrc"),
            ("release.v2", false, "release.v2"),
        ] {
            assert_eq!(&name[..stem_len(name, file)], expected);
        }
    }
    #[test]
    fn reject_unchanged_names_paths_and_collisions() {
        let check = |name: &str| problem(name, "old", ["old", "taken"].into_iter(), Language::Zh);
        for name in ["old", "taken", " ", "..", "folder/file", "a\n", "a\u{202e}"] {
            assert!(check(name).is_some());
        }
        assert!(check("更新 1.conf").is_none());
    }
}
