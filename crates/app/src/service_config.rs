//! One session-bound panel. Changing the row, task or SSH connection invalidates late results.
#[path = "service_controls.rs"]
mod controls;
use super::{
    files::{self, Details, DiscoveryError, Source},
    Identity,
};
use crate::{gpui_app::DesktopApp, workflow::PanelPolicy};
use gpui::{div, prelude::*, px, App, ClickEvent, ClipboardItem, Context, Div, FontWeight};
use rust_ops_agent::Decision;
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    icons::Icon,
    theme::{mono_font, Language},
    widgets::{button, ButtonKind},
};
use std::time::Duration;
use uuid::Uuid;

pub(crate) struct ConfigPanel {
    owner: (SessionId, ServerId),
    key: Identity,
    request: Uuid,
    status: Check,
    controls: Option<controls::Controls>,
    review: Option<(PanelPolicy, Decision)>,
    data: Option<Details>,
    preview: Option<(usize, Uuid, Preview)>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    AwaitingReview,
    Loading,
    Complete,
    Failed(DiscoveryError),
}

enum Update {
    Controls(controls::Controls),
    Located(Details),
    Finished(Result<Details, DiscoveryError>),
    End(DiscoveryError),
}

// A worker can exit without sending Finished. Bound the wait on the UI
// executor too, including connection acquisition and SSH channel shutdown.
async fn next_update(
    recv: &mut tokio::sync::mpsc::UnboundedReceiver<Update>,
    deadline: impl std::future::Future<Output = ()>,
) -> Update {
    tokio::select! {
        biased;
        value = recv.recv() => value.unwrap_or(Update::End(DiscoveryError::Interrupted)),
        _ = deadline => Update::End(DiscoveryError::TimedOut),
    }
}

fn discovery_message(error: DiscoveryError, l: Language) -> &'static str {
    match error {
        DiscoveryError::Unsupported => l.pick("当前服务记录缺少可核验的标识，或暂不支持读取此类配置。请重新获取服务列表。", "Missing or unsupported service identity. Reload the service list."),
        DiscoveryError::Connection => l.pick("SSH 连接不可用，请检查连接后刷新。", "SSH unavailable. Check the connection and refresh."),
        DiscoveryError::ReadFailed => l.pick("未能读取服务信息，请检查连接和读取权限后刷新。", "Could not read service information. Check the connection and read permissions, then refresh."),
        DiscoveryError::Incomplete => l.pick("返回的服务信息不完整，请刷新重试。", "Incomplete service response. Refresh to try again."),
        DiscoveryError::Identity => l.pick("返回信息与当前服务不匹配，请重新获取服务列表。", "Could not match this service to the response. Reload the service list."),
        DiscoveryError::TimedOut => l.pick("核对超时，请刷新重试。", "Check timed out. Refresh to try again."),
        DiscoveryError::Interrupted => l.pick("核对中断，请刷新重试。", "Check interrupted. Refresh to try again."),
    }
}

enum Preview {
    Loading,
    Ready(String),
    Unavailable,
}
impl ConfigPanel {
    fn loading(&self) -> bool {
        self.status == Check::Loading
    }

    fn apply(&mut self, update: Update) -> bool {
        match update {
            Update::Controls(controls) => self.controls = Some(controls),
            Update::Located(data) => self.data = Some(data),
            Update::Finished(Ok(data)) => {
                self.status = Check::Complete;
                self.data = Some(data);
            }
            Update::Finished(Err(error)) => self.status = Check::Failed(error),
            Update::End(error) => {
                if self.loading() {
                    self.status = Check::Failed(error);
                }
                return false;
            }
        }
        true
    }

    pub(crate) fn reusable_for(
        &self,
        owner: Option<(SessionId, ServerId)>,
        server: ServerId,
        service: &super::Observed,
    ) -> bool {
        owner == Some(self.owner)
            && self.owner.1 == server
            && self.key.0 == server
            && self.key.1 == service.kind
            && !service.identity.is_empty()
            && self.key.2 == service.identity
            && self.key.3 == service.name
            && matches!(self.status, Check::Loading | Check::Complete)
    }

    pub(crate) fn server(&self) -> ServerId {
        self.owner.1
    }
    fn matches(&self, owner: Option<(SessionId, ServerId)>, request: Uuid) -> bool {
        owner == Some(self.owner) && request == self.request
    }
}
fn label(source: Source, l: Language) -> &'static str {
    match source {
        Source::Compose => l.pick("Compose 配置", "Compose file"),
        Source::Unit => l.pick("服务单元", "Unit file"),
        Source::Override => l.pick("覆盖配置", "Drop-in"),
        Source::Argument => l.pick("启动配置", "Startup config"),
        Source::Project => l.pick("项目目录", "Project directory"),
        Source::Volume => l.pick("Docker 数据卷", "Docker volume"),
        Source::WorkingDirectory => l.pick("工作目录", "Working directory"),
        Source::Executable => l.pick("启动程序", "Executable"),
        Source::Bind => l.pick("宿主机挂载", "Bind mount"),
    }
}
impl DesktopApp {
    pub(crate) fn discover_service_config(&mut self, key: Identity, cx: &mut Context<Self>) {
        self.start_config_discovery(key, None, cx);
    }
    fn start_config_discovery(
        &mut self,
        key: Identity,
        approved: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.file_target().filter(|t| t.1 == key.0) else {
            return;
        };
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let Some(policy) = self.panel_policy(owner) else {
            self.notify_error("无法核实服务器身份与权限，请重新连接后再检查。");
            return;
        };
        if let Some(request) = approved {
            if !self
                .workspace
                .native
                .data
                .config_files
                .as_ref()
                .is_some_and(|panel| {
                    panel.matches(Some(owner), request)
                        && panel.key == key
                        && panel.review.as_ref().is_some_and(|(prior, gate)| {
                            prior == &policy && matches!(gate, Decision::Confirm(_))
                        })
                })
            {
                self.notify_error("权限或目标已变化，请重新核对服务。");
                return;
            }
        }
        let decision = controls::discovery_policy(&policy.rules, &key);
        let review = match decision {
            Decision::Allow => None,
            Decision::Confirm(_) if approved.is_some() => None,
            other => Some((policy, other)),
        };
        let request = Uuid::new_v4();
        self.workspace.native.data.config_files = Some(ConfigPanel {
            owner,
            key: key.clone(),
            request,
            status: if review.is_none() {
                Check::Loading
            } else {
                Check::AwaitingReview
            },
            review,
            controls: None,
            data: None,
            preview: None,
        });
        if self
            .workspace
            .native
            .data
            .config_files
            .as_ref()
            .is_some_and(|v| v.review.is_some())
        {
            cx.notify();
            return;
        }
        let Some(ssh) = self.pinned_work_service(owner.1) else {
            if let Some(panel) = self.workspace.native.data.config_files.as_mut() {
                panel.status = Check::Failed(DiscoveryError::Connection);
            }
            self.notify_error("服务器连接变化或忙碌，请刷新后重试。");
            cx.notify();
            return;
        };
        // Config enumeration can block on slow SFTP directories. It must not hold up
        // identity checks or prevent log access when there are no readable files.
        let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
        let worker = rt.spawn(async move {
            let Ok(connection) = ssh
                .sessions
                .log_connection(&crate::server_service::server_session_key(key.0))
                .await
            else {
                let _ = send.send(Update::Finished(Err(DiscoveryError::Connection)));
                return;
            };
            let control_connection = connection.clone();
            tokio::join!(
                async {
                    let mut details = files::discover(&connection, &key).await;
                    if let Ok(ref mut data) = details {
                        if send.send(Update::Located(data.clone())).is_err() {
                            return;
                        }
                        if tokio::time::timeout(
                            Duration::from_secs(12),
                            files::verify(&ssh, &key, data),
                        )
                        .await
                        .is_err()
                        {
                            data.partial = true;
                        }
                    }
                    let _ = send.send(Update::Finished(details));
                },
                async {
                    if let Some(controls) = controls::Controls::load(control_connection, &key).await
                    {
                        let _ = send.send(Update::Controls(controls));
                    }
                }
            );
        });
        let mut deadline = cx.background_executor().timer(Duration::from_secs(12));
        cx.spawn(async move |weak, cx| {
            loop {
                let update = next_update(&mut recv, &mut deadline).await;
                if matches!(update, Update::Located(_)) {
                    // Verification has its own 12-second SFTP budget. Let its
                    // partial results arrive before the outer deadline.
                    deadline = cx.background_executor().timer(Duration::from_secs(13));
                }
                let applied = weak.update(cx, |a, cx| {
                    let current = a.file_target();
                    let slot = &mut a.workspace.native.data.config_files;
                    let Some(panel) = slot.as_mut().filter(|panel| panel.request == request) else {
                        return false;
                    };
                    if current != Some(panel.owner) {
                        // Never leave a reusable loading panel behind on a target change.
                        *slot = None;
                        cx.notify();
                        return false;
                    }
                    let keep = panel.apply(update);
                    cx.notify();
                    keep
                });
                if !matches!(applied, Ok(true)) {
                    worker.abort();
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn preview_config(&mut self, request: Uuid, index: usize, cx: &mut Context<Self>) {
        let current = self.file_target();
        let Some(ssh) = current.and_then(|(_, id)| self.pinned_work_service(id)) else {
            self.notify_error("连接不可用，请刷新服务卡后重试。");
            return;
        };
        let Some(panel) = self
            .workspace
            .native
            .data
            .config_files
            .as_mut()
            .filter(|s| s.matches(current, request))
        else {
            return;
        };
        let Some(entry) = panel
            .data
            .as_ref()
            .and_then(|d| d.entries.get(index))
            .filter(|e| e.previewable())
            .cloned()
        else {
            return;
        };
        if matches!(&panel.preview,Some((i,_,Preview::Loading|Preview::Ready(_))) if *i==index) {
            panel.preview = None;
            cx.notify();
            return;
        }
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let key = panel.key.clone();
        let nonce = Uuid::new_v4();
        panel.preview = Some((index, nonce, Preview::Loading));
        let task = rt.spawn(async move {
            tokio::time::timeout(Duration::from_secs(12), files::preview(&ssh, &key, &entry))
                .await
                .ok()
                .flatten()
        });
        cx.spawn(async move |weak, cx| {
            let text = task.await.ok().flatten();
            let _ = weak.update(cx, |a, cx| {
                let current = a.file_target();
                if let Some((_, pending, state)) = a
                    .workspace
                    .native
                    .data
                    .config_files
                    .as_mut()
                    .filter(|s| s.matches(current, request))
                    .and_then(|p| p.preview.as_mut())
                {
                    if *pending == nonce {
                        *state = text.map_or(Preview::Unavailable, Preview::Ready);
                        cx.notify()
                    }
                }
            });
        })
        .detach();
        cx.notify()
    }
    pub(crate) fn has_service_paths(&self, key: &Identity) -> bool {
        self.workspace
            .native
            .data
            .config_files
            .as_ref()
            .filter(|s| Some(s.owner) == self.file_target() && &s.key == key)
            .and_then(|s| s.data.as_ref())
            .is_some_and(|d| !d.entries.is_empty())
    }
    pub(crate) fn service_config(&self, key: &Identity, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let current = self.file_target();
        let view = self
            .workspace
            .native
            .data
            .config_files
            .as_ref()
            .filter(|s| Some(s.owner) == current && &s.key == key);
        let mut title = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(Icon::File.symbol(16., p.accent))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(p.text(14.))
                    .child(l.pick("操作与配置", "Actions and configuration")),
            );
        if !view.is_some_and(|s| s.loading() || s.controls.as_ref().is_some_and(|c| c.busy())) {
            let identity = key.clone();
            title = title.child(
                button(&p, ButtonKind::Ghost)
                    .id("reload-config")
                    .child(Icon::Refresh.symbol(14., p.fg_muted))
                    .child(l.pick("刷新", "Refresh"))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.discover_service_config(identity.clone(), cx)
                    })),
            );
        }
        let mut card = div()
            .w_full()
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .bg(p.surface1)
            .p(px(14.))
            .gap(px(8.))
            .text_size(p.text(12.5))
            .child(title);
        let note = |s: &'static str| div().text_color(p.fg_muted).child(s);
        let Some(view) = view else {
            return card.child(note(
                l.pick("刷新以查找当前配置。", "Refresh to locate current files."),
            ));
        };
        if let Some((_, decision)) = &view.review {
            let request = view.request;
            let key = view.key.clone();
            return match decision {
                Decision::Deny(reason) => {
                    card.child(div().text_color(p.warning).child(reason.clone()))
                }
                Decision::Confirm(reason) => card
                    .child(div().text_color(p.warning).child(reason.clone()))
                    .child(format!(
                        "{} · {}",
                        key.3,
                        l.pick(
                            "只读核对运行状态与配置路径",
                            "Read service state and configuration paths"
                        )
                    ))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("approve-service-discovery")
                            .child(l.pick("允许本次核对", "Allow this check"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.start_config_discovery(key.clone(), Some(request), cx)
                            })),
                    ),
                Decision::Allow => card,
            };
        }
        if let Some(controls) = view.controls.as_ref() {
            card = card.child(self.service_controls(view, controls, cx));
        }
        if let Check::Failed(error) = view.status {
            card = card.child(
                div()
                    .text_color(p.warning)
                    .child(discovery_message(error, l)),
            );
            if view.data.is_none() {
                return card;
            }
        }
        if view.loading() && view.data.is_none() {
            return card.child(note(
                l.pick("正在核对配置路径…", "Checking configuration paths…"),
            ));
        }
        let Some(details) = &view.data else {
            return card.child(note(l.pick("未能核实当前对象或读取配置路径。请重新核验服务，或在对话中继续检查。","Could not verify this service or read its paths. Recheck it or investigate in chat.")));
        };
        let request = view.request;
        if !details.ports.is_empty() {
            card = card.child(div().flex().flex_wrap().gap(px(5.)).children(
                details.ports.iter().map(|port| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(5.))
                        .bg(p.surface2)
                        .px(px(8.))
                        .py(px(5.))
                        .child(Icon::Network.symbol(13., p.accent))
                        .child(port.clone())
                }),
            ));
        }
        if view.loading() {
            card = card.child(note(l.pick("正在核验远程文件…", "Verifying remote files…")));
        } else if view.status == Check::Complete && !details.partial && details.entries.is_empty() {
            card = card.child(note(l.pick("未发现宿主机路径。可在对话中继续检查启动参数和配置来源。","No host paths found. Ask in chat to investigate startup arguments and configuration.")));
        }
        if details.partial {
            card = card.child(note(l.pick(
                "部分路径已隐藏或未完成核验。",
                "Some paths were hidden or could not be verified.",
            )))
        }
        let group = |e: &files::Entry| match e.source {
            Source::Project | Source::WorkingDirectory | Source::Executable => 1,
            Source::Bind | Source::Volume if e.destination.is_some() => 2,
            _ => 0,
        };
        for (section, title) in [
            l.pick("配置文件", "Configuration files"),
            l.pick("目录与启动程序", "Directories and executable"),
            l.pick("挂载映射", "Mounts"),
        ]
        .into_iter()
        .enumerate()
        {
            let entries = details
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| group(e) == section);
            let count = entries.clone().count()
                + usize::from(section == 1 && details.container_dir.is_some());
            if count == 0 {
                continue;
            }
            card = card.child(
                div()
                    .mt(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(p.text(13.))
                    .child(title)
                    .child(
                        div()
                            .text_size(p.text(11.))
                            .text_color(p.fg_muted)
                            .child(count.to_string()),
                    ),
            );
            if let Some(dir) = details.container_dir.as_ref().filter(|_| section == 1) {
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(9.))
                        .bg(p.surface2)
                        .rounded(px(6.))
                        .child(note(
                            l.pick("容器内工作目录", "Container working directory"),
                        ))
                        .child(
                            div().font(mono_font()).child(
                                gpui_kit::base::SelectableText::new(
                                    "container-working-dir",
                                    dir.clone(),
                                )
                                .in_paint_order(),
                            ),
                        ),
                );
            }
            for (index, e) in entries {
                let copy = e.path.clone();
                let preview = view
                    .preview
                    .as_ref()
                    .filter(|(i, _, _)| *i == index)
                    .map(|(_, _, s)| s);
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .min_w_0()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(p.surface2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                if e.folder
                                    || matches!(
                                        e.source,
                                        Source::Volume | Source::Project | Source::WorkingDirectory
                                    )
                                {
                                    Icon::Folder
                                } else {
                                    Icon::File
                                }
                                .symbol(14., p.fg_muted),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(label(e.source, l)),
                            )
                            .child(div().flex_1())
                            .child(
                                button(&p, ButtonKind::Ghost)
                                    .id(("copy-config-path", index))
                                    .child(Icon::Copy.symbol(13., p.fg_muted))
                                    .child(l.pick("复制路径", "Copy path"))
                                    .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy.clone(),
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        div().min_w_0().font(mono_font()).child(
                            gpui_kit::base::SelectableText::new(
                                format!("config-path-{index}"),
                                e.path.clone(),
                            )
                            .in_paint_order(),
                        ),
                    );
                if let Some(dest) = &e.destination {
                    row = row.child(div().text_color(p.fg_muted).child(format!(
                        "→ {}  {}",
                        l.pick("容器内", "Container"),
                        dest
                    )))
                }
                if !e.verified {
                    card = card.child(row.when(!view.loading(), |r| {
                        r.child(note(
                            l.pick("未核验或不可访问", "Unverified or inaccessible"),
                        ))
                    }));
                    continue;
                }
                let mut tools = div().flex().items_center().flex_wrap().gap(px(4.));
                if e.previewable() {
                    tools = tools.child(
                        button(&p, ButtonKind::Secondary)
                            .id(("open-config", index))
                            .child(match preview {
                                None => l.pick("脱敏预览", "Preview"),
                                Some(Preview::Unavailable) => l.pick("重试", "Retry"),
                                _ => l.pick("收起", "Collapse"),
                            })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.preview_config(request, index, cx)
                            })),
                    );
                }
                let path = e.path.clone();
                tools = tools.child(
                    button(&p, ButtonKind::Ghost)
                        .id(("locate-config", index))
                        .child(Icon::FolderOpen.symbol(14., p.fg_muted))
                        .child(l.pick("远程文件", "Show in files"))
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.workspace
                                .native
                                .data
                                .config_files
                                .as_ref()
                                .is_some_and(|s| s.matches(a.file_target(), request))
                            {
                                a.reveal_reply_path(&path, cx)
                            }
                        })),
                );
                if let Some(Preview::Ready(text)) = preview {
                    let masked = text.clone();
                    tools = tools.child(
                        button(&p, ButtonKind::Ghost)
                            .id(("copy-config", index))
                            .child(Icon::Copy.symbol(14., p.fg_muted))
                            .child(l.pick("复制预览", "Copy preview"))
                            .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                                cx.write_to_clipboard(ClipboardItem::new_string(masked.clone()))
                            }),
                    );
                }
                row = row.child(tools);
                if let Some(s) = preview {
                    row = row.child(match s {
                        Preview::Loading => note(l.pick("正在读取…", "Reading…")),
                        Preview::Unavailable => note(l.pick(
                            "无法预览，请检查权限、文件类型和大小（上限 128 KiB）。",
                            "Preview unavailable. Check permissions, type and size (128 KiB max).",
                        )),
                        Preview::Ready(text) => div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(note(l.pick(
                                "仅显示部分配置项，敏感和未知内容已隐藏。",
                                "Selected directives only. Sensitive and unknown content hidden.",
                            )))
                            .child(rust_ops_ui::motion::ScrollRegion::new(
                                format!("config-preview-{request}-{index}"),
                                div()
                                    .id(("config-text", index))
                                    .w_full()
                                    .max_h(px(300.))
                                    .overflow_y_scroll()
                                    .rounded_md()
                                    .p(px(10.))
                                    .pr(px(15.))
                                    .bg(p.surface2)
                                    .font(mono_font())
                                    .child(
                                        gpui_kit::base::SelectableText::new(
                                            format!("config-preview-{index}"),
                                            text.clone(),
                                        )
                                        .in_paint_order(),
                                    ),
                                gpui_kit::base::ScrollbarAxis::Vertical,
                                &p,
                            )),
                    })
                }
                card = card.child(row);
            }
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn a_dropped_or_stalled_worker_ends_the_check() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        drop(tx);
        assert!(matches!(
            next_update(&mut rx, std::future::pending()).await,
            Update::End(DiscoveryError::Interrupted)
        ));
        let (_tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(matches!(
            next_update(&mut rx, std::future::ready(())).await,
            Update::End(DiscoveryError::TimedOut)
        ));
    }

    #[test]
    fn a_late_config_reply_cannot_cross_session_or_refresh() {
        let server = ServerId::new();
        let request = Uuid::new_v4();
        let mut view = ConfigPanel {
            owner: (SessionId::new(), server),
            key: (server, "Docker".into(), "id".into(), "name".into()),
            request,
            status: Check::Loading,
            review: None,
            controls: None,
            data: None,
            preview: None,
        };
        assert!(view.matches(Some(view.owner), request));
        assert!(!view.matches(Some(view.owner), Uuid::new_v4()));
        assert!(!view.matches(Some((SessionId::new(), server)), request));
        assert!(!view.matches(None, request));
        let mut observed = crate::resources::Observed {
            kind: "Docker".into(),
            identity: "id".into(),
            name: "name".into(),
            ..Default::default()
        };
        assert!(view.reusable_for(Some(view.owner), server, &observed));
        assert!(!view.reusable_for(None, server, &observed));
        assert!(!view.reusable_for(Some((SessionId::new(), server)), server, &observed));
        assert!(view.apply(Update::Located(Details {
            ports: vec!["8080".into()],
            ..Default::default()
        })));
        assert!(!view.apply(Update::End(DiscoveryError::TimedOut)));
        assert!(!view.loading());
        assert_eq!(view.data.as_ref().unwrap().ports, ["8080"]);
        assert!(!view.reusable_for(Some(view.owner), server, &observed));
        view.status = Check::Loading;
        assert!(view.apply(Update::Finished(Ok(Details::default()))));
        assert!(!view.apply(Update::End(DiscoveryError::Interrupted)));
        assert_eq!(view.status, Check::Complete);
        assert!(view.reusable_for(Some(view.owner), server, &observed));
        observed.identity = "recreated".into();
        assert!(!view.reusable_for(Some(view.owner), server, &observed));
    }
}
