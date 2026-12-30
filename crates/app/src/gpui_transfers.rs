//! Manual SFTP transfers. The picker is bound to a specific listing, while
//! a confirmed transfer belongs to the scheduler and can outlive its view.
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    model::TaskStatus,
};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Entity, PathPromptOptions};
use rust_ops_common::ids::{ServerId, SessionId, TaskId};
use rust_ops_ssh::{TransferFolder, TransferProgress};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    text_input::{TextInput, TextInputEvent},
    theme::OpsPalette,
    widgets::{button, icon_button, progress_bar, ButtonKind},
};
use std::{collections::VecDeque, path::PathBuf};

type Target = (SessionId, ServerId);

pub(crate) struct Transfers {
    pub query: Entity<TextInput>,
    pub rename: Entity<TextInput>,
    recent: VecDeque<Job>,
}

struct Job {
    id: TaskId,
    owner: Target,
    dir: String,
    local: PathBuf,
    name: String,
    upload: bool,
}

impl Transfers {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let field =
            |cx: &mut Context<TextInput>| TextInput::new("", false, p.fg.into(), p.text(13.), cx);
        let query = cx.new(field);
        let rename = cx.new(field);
        cx.subscribe(&query, |app, _, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Changed) {
                app.workspace.files.select_location(None);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&rename, |app, _, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Submit) && app.workspace.files.renaming.is_some() {
                app.submit_file_rename(cx);
            }
            cx.notify()
        })
        .detach();
        Self {
            query,
            rename,
            recent: VecDeque::new(),
        }
    }

    pub fn forget(&mut self, session: SessionId) {
        self.recent.retain(|job| job.owner.0 != session);
    }
}

pub(crate) fn size_label(size: u64) -> String {
    let mut value = size as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if value < 1024. || unit == "TiB" {
            return if unit == "B" {
                format!("{size} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.;
    }
    unreachable!()
}

// Never pass remote path components or Windows device names to the native
// save dialog. The actual destination always comes from the local user.
fn suggested_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let stem = clean
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if clean.is_empty() {
        return "download".into();
    }
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.ends_with(|c: char| c.is_ascii_digit())
    {
        return format!("_{clean}");
    }
    clean.into()
}

impl DesktopApp {
    fn listing_matches(&self, owner: Target, generation: u64) -> bool {
        let files = &self.workspace.files;
        self.file_target() == Some(owner)
            && files.target == Some(owner)
            && files.generation == generation
            && files.renaming.is_none()
            && !files.pending
            && files.folder.is_some()
    }

    // A drop prepares the same confirmation form as the native file picker.
    // The existing upload path still rechecks the target and destination.
    pub(crate) fn stage_upload(
        &mut self,
        owner: Target,
        generation: u64,
        files: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        if !self.listing_matches(owner, generation) || self.workspace.files.upload.is_some() {
            return;
        }
        let [file] = files else {
            self.workspace.files.error = Some(
                self.lang()
                    .pick("请一次拖入一个文件", "Drop one file at a time")
                    .to_owned(),
            );
            cx.notify();
            return;
        };
        self.workspace
            .transfers
            .rename
            .update(cx, |field, cx| field.reset_text(cx));
        self.workspace.files.upload = Some(file.clone());
        self.workspace.files.error = None;
        cx.notify();
    }

    pub(crate) fn pick_upload(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.file_target() else {
            return;
        };
        let generation = self.workspace.files.generation;
        if !self.listing_matches(owner, generation) {
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.lang()
                    .pick("选择要上传的文件", "Select file to upload")
                    .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |app, cx| {
                if !app.listing_matches(owner, generation) {
                    return;
                }
                match result {
                    Ok(Ok(Some(files))) => app.stage_upload(owner, generation, &files, cx),
                    Ok(Ok(None)) => return,
                    _ => {
                        app.workspace.files.error = Some(
                            app.lang()
                                .pick("无法选择文件", "File picker unavailable")
                                .into(),
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn pick_download(
        &mut self,
        owner: Target,
        generation: u64,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if !self.listing_matches(owner, generation) {
            return;
        }
        let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) else {
            self.notify_error(
                self.lang()
                    .pick("找不到本地下载目录", "No local downloads folder"),
            );
            return;
        };
        let picker = cx.prompt_for_new_path(&dir, Some(&suggested_name(&name)));
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |app, cx| {
                if !app.listing_matches(owner, generation) {
                    return;
                }
                match result {
                    Ok(Ok(Some(path))) => {
                        app.schedule_file(owner, path, name, false, cx);
                    }
                    Ok(Ok(None)) => return,
                    _ => {
                        app.workspace.files.error = Some(
                            app.lang()
                                .pick("无法选择保存位置", "Save dialog unavailable")
                                .into(),
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // The attachment chip and the file picker each confirm the exact path.
    // Re-evaluate at submission, before either route can schedule remote I/O.
    pub(crate) fn schedule_file(
        &mut self,
        owner: Target,
        local: PathBuf,
        name: String,
        upload: bool,
        cx: &mut Context<Self>,
    ) -> Option<TaskId> {
        let folder = self.workspace.files.folder.clone()?;
        if self.file_target() != Some(owner) || self.workspace.files.target != Some(owner) {
            return None;
        }
        if upload {
            let result = folder
                .child_path(&name)
                .map_err(|_| "无效的远程文件名".to_owned())
                .and_then(|destination| {
                    if self.workspace.files.entries.iter().any(|e| e.name == name) {
                        return Err("目标文件已存在，请更换名称。".into());
                    }
                    let policy = self
                        .panel_policy(owner)
                        .ok_or_else(|| "无法核实当前目标与权限，未上传。".to_owned())?;
                    policy.confirmed_file(&destination, false)
                });
            if let Err(reason) = result {
                self.workspace.files.error = Some(reason.clone());
                self.notify_error(reason);
                cx.notify();
                return None;
            }
        }
        let server = self.servers.iter().find(|s| s.id == owner.1)?;
        let l = self.lang();
        let action = if upload {
            l.pick("上传", "Upload")
        } else {
            l.pick("下载", "Download")
        };
        let title = format!("{action} · {} · {name}", server.name);
        let dir = folder.path().to_owned();
        let path = local.clone();
        let remote = name.clone();
        let task = self
            .runtime
            .scheduler()
            .spawn(title, move |ctx| async move {
                let cancel = ctx.cancellation_token();
                let mut progress = |event| {
                    match event {
                        TransferProgress::Copying { done, total } => {
                            let fraction = if total == 0 {
                                0.
                            } else {
                                (done as f32 / total as f32).min(0.99)
                            };
                            ctx.progress(
                                format!("{} / {}", size_label(done), size_label(total)),
                                Some(fraction),
                            );
                        }
                        TransferProgress::Publishing { bytes } => {
                            ctx.begin_publish()?;
                            ctx.progress(
                                format!("{} · {}", l.pick("正在保存", "Saving"), size_label(bytes)),
                                Some(0.99),
                            );
                        }
                    }
                    Ok(())
                };
                let bytes = if upload {
                    folder
                        .upload_new(&path, &remote, &cancel, &mut progress)
                        .await?
                } else {
                    folder
                        .download_new(&remote, &path, &cancel, &mut progress)
                        .await?
                };
                ctx.progress(
                    format!("{} · {}", l.pick("已完成", "Complete"), size_label(bytes)),
                    Some(1.),
                );
                Ok(())
            });
        let started = task.as_ref().ok().copied();
        match task {
            Ok(id) => {
                let recent = &mut self.workspace.transfers.recent;
                recent.push_front(Job {
                    id,
                    owner,
                    dir,
                    local,
                    name,
                    upload,
                });
                recent.retain(|job| job.id == id || self.model.task(job.id).is_some());
                self.workspace.files.error = None;
                if upload {
                    self.workspace.files.upload = None;
                }
            }
            Err(e) => {
                let error = e.to_string();
                if upload {
                    self.notify_error(error.clone());
                }
                self.workspace.files.error = Some(error);
            }
        }
        cx.notify();
        started
    }

    pub(crate) fn refresh_after_upload(&mut self, id: TaskId, cx: &mut Context<Self>) {
        let files = &self.workspace.files;
        let Some(job) = self
            .workspace
            .transfers
            .recent
            .iter()
            .find(|job| job.id == id && job.upload)
        else {
            return;
        };
        if self.file_target() == Some(job.owner)
            && files.folder.as_ref().map(TransferFolder::path) == Some(job.dir.as_str())
            && !files.pending
            && files.preview.is_none()
            && files.upload.is_none()
            && files.renaming.is_none()
        {
            self.load_remote(Some(job.dir.clone()), false, cx);
        }
    }

    pub(crate) fn upload_prompt(&self, owner: Target, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let files = &self.workspace.files;
        let (Some(local), Some(folder)) = (&files.upload, &files.folder) else {
            return div().into_any_element();
        };
        let generation = files.generation;
        let rename = &self.workspace.transfers.rename;
        let mut name = rename.read(cx).text();
        if name.is_empty() {
            name = local
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
        }
        let valid = folder.child_path(&name).is_ok();
        let conflict = files.entries.iter().any(|entry| entry.name == name);
        let path = local.clone();
        let destination = folder.child_path(&name).unwrap_or_default();
        let blocked = self
            .panel_policy(owner)
            .ok_or_else(|| {
                l.pick(
                    "请刷新目录并核实服务器身份。",
                    "Refresh and check the server identity.",
                )
                .to_owned()
            })
            .and_then(|policy| policy.confirmed_file(&destination, false))
            .err();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(10.))
            .bg(p.surface2)
            .rounded_md()
            .child(l.pick("上传新文件", "Upload new file"))
            .child(
                div()
                    .text_color(p.fg_muted)
                    .child(local.display().to_string()),
            )
            .child(
                div()
                    .bg(p.surface1)
                    .rounded_md()
                    .p(px(7.))
                    .child(rename.clone()),
            )
            .child(
                div()
                    .text_color(if conflict || !valid || blocked.is_some() {
                        p.warning
                    } else {
                        p.ai
                    })
                    .child(if conflict {
                        l.pick(
                            "已有同名文件，请输入新名称。",
                            "File exists. Choose a new name.",
                        )
                        .to_owned()
                    } else if !valid {
                        l.pick("请输入有效文件名", "Enter a valid filename")
                            .to_owned()
                    } else if let Some(reason) = &blocked {
                        reason.clone()
                    } else {
                        format!("→ {destination}")
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("upload-cancel")
                            .child(l.pick("取消", "Cancel"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.workspace.files.upload = None;
                                cx.notify();
                            })),
                    )
                    .when(valid && !conflict && blocked.is_none(), |el| {
                        el.child(
                            button(&p, ButtonKind::Primary)
                                .id("upload-confirm")
                                .child(l.pick("确认上传", "Upload"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if this.listing_matches(owner, generation)
                                        && this.workspace.files.upload.as_ref() == Some(&path)
                                    {
                                        this.schedule_file(
                                            owner,
                                            path.clone(),
                                            name.clone(),
                                            true,
                                            cx,
                                        );
                                    }
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn transfer_summary(
        &self,
        owner: Target,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let l = self.lang();
        let mut jobs = self
            .workspace
            .transfers
            .recent
            .iter()
            .filter(|job| job.owner == owner)
            .filter_map(|job| self.model.task(job.id).map(|task| (job, task)));
        let (job, task) = jobs
            .clone()
            .find(|(_, task)| task.status.is_running())
            .or_else(|| jobs.next())?;
        let (color, status) = match &task.status {
            TaskStatus::Running => (p.ai, task.progress_message.clone()),
            TaskStatus::Succeeded => (p.success, task.progress_message.clone()),
            TaskStatus::Cancelled => (p.fg_subtle, l.pick("已取消", "Cancelled").to_owned()),
            TaskStatus::Failed { message } => (p.danger, message.clone()),
            TaskStatus::Unknown => (p.warning, l.pick("结果未确认", "Unverified").to_owned()),
        };
        let id = task.id;
        let local = job.local.clone();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .rounded_md()
                .p(px(8.))
                .bg(p.surface2)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            if job.upload {
                                Icon::Upload
                            } else {
                                Icon::Download
                            }
                            .tinted(15., color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .child(job.name.clone()),
                        )
                        .when(task.status.is_running(), |el| {
                            el.child(
                                icon_button(&p)
                                    .id("transfer-stop")
                                    .text_color(p.danger)
                                    .child(l.pick("取消", "Cancel"))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.cancel_task(id, cx)
                                    })),
                            )
                        })
                        .when(
                            !job.upload && matches!(task.status, TaskStatus::Succeeded),
                            |el| {
                                el.child(
                                    icon_button(&p)
                                        .id("transfer-show")
                                        .child(l.pick("定位", "Show"))
                                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                            cx.reveal_path(&local)
                                        })),
                                )
                            },
                        )
                        .when(!task.status.is_running(), |el| {
                            el.child(
                                icon_button(&p)
                                    .id(format!("transfer-dismiss-{id}"))
                                    .motion_icon(Icon::Close, 14., p.icon())
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.workspace.transfers.recent.retain(|job| job.id != id);
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .when(task.status.is_running(), |el| {
                    el.child(progress_bar(&p, task.progress.unwrap_or(0.), color))
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .items_center()
                        .child(div().text_size(p.text(11.)).text_color(color).child(status))
                        .child(
                            icon_button(&p)
                                .id("transfer-tasks")
                                .child(l.pick("全部任务", "Tasks"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.show_inspector(AuxTab::Tasks, cx)
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_dialog_only_receives_a_filename() {
        assert_eq!(suggested_name("中文.bin"), "中文.bin");
        assert_eq!(suggested_name(r"dir\bad:name?"), "dir_bad_name_");
        assert_eq!(suggested_name("CON.txt"), "_CON.txt");
        assert_eq!(suggested_name(".."), "download");
        assert_eq!(size_label(1024), "1.0 KiB");
    }
}
