//! In-place connection actions for SSH tools and progress for directory reads.
use super::*;
impl DesktopApp {
    pub(crate) fn inspector_offline(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.connection_placeholder(false, cx)
    }

    pub(super) fn connection_placeholder(
        &self,
        opening_home: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.palette();
        let l = self.lang();
        let (icon, title) = self.aux_tab.presentation(l);
        let (pick, after) = match self.aux_tab {
            AuxTab::Monitor => (
                l.pick("选择服务器以查看监控", "Choose a server to monitor"),
                l.pick("连接后将开始采集", "Monitoring will start when connected"),
            ),
            AuxTab::Docker => (
                l.pick("选择服务器以查看容器", "Choose a server to view containers"),
                l.pick("连接后可查看容器状态", "Connect to view container status"),
            ),
            AuxTab::Services => (
                l.pick(
                    "选择服务器以查看服务",
                    "Choose a server to inspect services",
                ),
                l.pick(
                    "连接后可查看服务状态、配置路径与端口",
                    "Connect to inspect services, paths and ports",
                ),
            ),
            AuxTab::Terminal => (
                l.pick("选择服务器以打开终端", "Choose a server to open a terminal"),
                l.pick(
                    "连接服务器后可打开 SSH 终端",
                    "Connect to open an SSH terminal",
                ),
            ),
            AuxTab::Logs => (
                l.pick("选择服务器以查看日志", "Choose a server to view logs"),
                l.pick("连接后可选择日志来源", "Connect to select a log source"),
            ),
            _ => (
                l.pick("选择服务器以浏览文件", "Choose a server to browse files"),
                l.pick("连接后可浏览远程文件", "Connect to browse remote files"),
            ),
        };
        let mut view = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .flex_1()
            .min_h(px(180.))
            .min_w(px(0.))
            .w_full()
            .justify_center()
            .text_color(p.fg_muted)
            .text_size(p.text(13.))
            .text_center()
            .child(icon.tinted(26., p.fg_subtle))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(title),
            );
        if self.bound_database().is_some() {
            return view
                .child(l.pick(
                    "当前是数据库会话，请切换到服务器对话。",
                    "Switch to a server chat to use this tool.",
                ))
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("offline-history")
                        .child(l.pick("选择对话", "Choose chat"))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.open_picker(Picker::History, w, cx)
                        })),
                );
        }
        let Some(server) = self
            .panel_server()
            .and_then(|id| self.servers.iter().find(|s| s.id == id))
        else {
            let empty = self.servers.is_empty();
            let tab = self.aux_tab;
            return view
                .child(if empty {
                    l.pick(
                        "添加 SSH 连接后即可使用此工具",
                        "Add an SSH connection to use this tool",
                    )
                } else {
                    pick
                })
                .child(
                    button(&p, ButtonKind::Primary)
                        .id("files-pick-server")
                        .child(if empty {
                            l.pick("添加服务器", "Add server")
                        } else {
                            l.pick("选择服务器", "Select server")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            if a.aux_tab == tab {
                                a.pick_remote_target(tab, w, cx)
                            }
                        })),
                );
        };
        let id = server.id;
        view = view.child(
            div()
                .min_w(px(0.))
                .truncate()
                .text_color(p.fg)
                .font_weight(FontWeight::MEDIUM)
                .child(server.name.clone()),
        );
        if self.panel_identity_changed(id) {
            return view
                .child(l.pick(
                    "服务器身份已变更，请重新建立集群。",
                    "Server identity changed. Create a new cluster.",
                ))
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("cluster-review")
                        .child(l.pick("查看成员", "Review members"))
                        .on_click(
                            cx.listener(|a, _: &ClickEvent, w, cx| a.open_cluster(true, w, cx)),
                        ),
                );
        }
        if opening_home || self.panel_connecting() {
            let generation = self.workspace.files.generation;
            return view
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(p.text(12.))
                        .child(crate::gpui_chat::activity(&p, !self.motion_enabled(cx)))
                        .child(if opening_home {
                            l.pick("正在打开主目录…", "Opening home directory…")
                        } else {
                            l.pick("正在连接服务器…", "Connecting to server…")
                        }),
                )
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("cancel-remote-connect")
                        .child(if opening_home {
                            l.pick("取消读取", "Cancel loading")
                        } else {
                            l.pick("取消连接", "Cancel connection")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            if a.panel_server() != Some(id) {
                                return;
                            }
                            if opening_home {
                                let files = &mut a.workspace.files;
                                if files.generation == generation && files.opening_home() {
                                    files.stop_read();
                                    cx.notify();
                                }
                            } else if a.panel_connecting() {
                                a.cancel_connection(id, cx)
                            }
                        })),
                );
        }
        if matches!(
            self.server_states.get(&id),
            Some(
                ServerConnectionState::HostKeyUnknown { .. }
                    | ServerConnectionState::HostKeyChanged { .. }
            )
        ) {
            return view.child(
                button(&p, ButtonKind::Secondary)
                    .id("files-trust")
                    .child(l.pick("核对主机指纹", "Review host key"))
                    .on_click(
                        cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.show_inspector(AuxTab::Server, cx)
                        }),
                    ),
            );
        }
        let missing = self.needs_ssh_setup(id);
        let reason = match self.server_states.get(&id) {
            _ if missing => l
                .pick(
                    "请先配置服务器的 SSH 凭据",
                    "Set up SSH credentials for this server",
                )
                .to_owned(),
            Some(ServerConnectionState::Failed { message }) => {
                rust_ops_common::redact::redact_str(message)
            }
            _ => after.to_owned(),
        };
        view.child(
            div()
                .id("offline-reason")
                .max_w_full()
                .truncate()
                .text_size(p.text(12.))
                .text_color(p.fg_subtle)
                .tooltip(crate::gpui_chrome::hint(&p, &reason))
                .child(reason),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_wrap()
                .justify_center()
                .when(!missing, |row| {
                    row.child(
                        button(&p, ButtonKind::Primary)
                            .id("files-connect")
                            .child(l.pick("连接服务器", "Connect"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                if a.panel_server() == Some(id) && !a.panel_connecting() {
                                    a.spawn_connect_server(id, cx)
                                }
                            })),
                    )
                })
                .child(
                    button(
                        &p,
                        if missing {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Ghost
                        },
                    )
                    .id("files-edit")
                    .child(if missing {
                        l.pick("配置连接", "Set up connection")
                    } else {
                        l.pick("编辑连接", "Edit connection")
                    })
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        if a.panel_server() == Some(id) {
                            a.edit_server(id, w, cx)
                        }
                    })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_first_home_load_keeps_the_connection_placeholder() {
        let mut files = FilesState {
            pending: true,
            request: Some((None, ReadMode::Folder)),
            ..Default::default()
        };
        assert!(files.opening_home());
        files.stop_read();
        assert!(!files.opening_home());
        files.pending = true;
        files.request = Some((Some("/tmp".into()), ReadMode::Folder));
        assert!(!files.opening_home());
    }

    #[tokio::test]
    async fn cancel_invalidates_late_read_and_leaves_folder_state() {
        let task = tokio::spawn(std::future::pending::<()>());
        let mut state = FilesState {
            pending: true,
            generation: 4,
            page: 2,
            request: Some((Some("/var".into()), ReadMode::Folder)),
            reader: Some(task.abort_handle()),
            ..Default::default()
        };
        state.stop_read();
        assert_eq!(state.generation, 5);
        assert!(!state.pending && state.request.is_none());
        assert_eq!(state.page, 2);
        assert!(task.await.unwrap_err().is_cancelled());
    }
}

impl FilesState {
    pub(super) fn opening_home(&self) -> bool {
        self.pending
            && self.folder.is_none()
            && matches!(self.request, Some((None, ReadMode::Folder)))
    }

    pub(super) fn reveal_progress(&mut self, generation: u64) -> bool {
        if self.generation != generation || !self.pending || self.request.is_none() {
            return false;
        }
        self.show_progress = true;
        true
    }
}

impl DesktopApp {
    // Position independently of both scroll containers. Only the indicator
    // consumes clicks, so a different selection can supersede a slow read.
    pub(crate) fn file_loader(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let state = &self.workspace.files;
        if self.aux_tab != AuxTab::Files
            || !state.pending
            || !state.show_progress
            || state.opening_home()
        {
            return None;
        }
        let target = self.file_target()?;
        if state.target != Some(target) {
            return None;
        }
        let (path, mode) = state.request.as_ref()?;
        let path = path.as_deref().unwrap_or("~");
        let generation = state.generation;
        let p = self.palette();
        let l = self.lang();
        let label = if mode.locates() {
            l.pick("正在定位", "Locating")
        } else if mode.reads_file() {
            l.pick("正在打开文件", "Opening file")
        } else if state.folder.as_ref().is_some_and(|f| f.path() == path) {
            l.pick("正在刷新", "Refreshing")
        } else {
            l.pick("正在打开目录", "Opening folder")
        };
        let name = path
            .rsplit('/')
            .next()
            .filter(|v| !v.is_empty())
            .unwrap_or(path);
        Some(
            div()
                .absolute()
                .top(px(46.))
                .bottom_0()
                .left_0()
                .right_0()
                .px(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("files-loading")
                        .occlude()
                        .max_w(gpui::relative(1.))
                        .min_w(px(0.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded_lg()
                        .shadow_md()
                        .border_1()
                        .border_color(p.line)
                        .bg(p.content)
                        .pl(px(12.))
                        .pr(px(5.))
                        .py(px(6.))
                        .text_size(p.text(12.))
                        .text_color(p.fg_muted)
                        .tooltip(crate::gpui_chrome::hint(&p, path))
                        .child(crate::gpui_chat::activity(&p, !self.motion_enabled(cx)))
                        .child(div().flex_none().child(label))
                        .child(
                            div()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(p.fg)
                                .child(name.to_owned()),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("cancel-files-read")
                                .child(l.pick("取消", "Cancel"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    if a.file_target() == Some(target)
                                        && a.workspace.files.generation == generation
                                        && a.workspace.files.pending
                                    {
                                        a.workspace.files.stop_read();
                                        cx.notify();
                                    }
                                })),
                        ),
                ),
        )
    }
}

#[test]
fn progress_timer_never_resurrects_a_finished_or_superseded_read() {
    let mut f = FilesState {
        generation: 3,
        page: 4,
        pending: true,
        request: Some((Some("/tmp/a".into()), ReadMode::Preview)),
        ..Default::default()
    };
    let scroll = f.scroll_key();
    assert!(!f.show_progress);
    assert!(!f.reveal_progress(2));
    f.pending = false;
    assert!(!f.reveal_progress(3));
    f.pending = true;
    assert!(f.reveal_progress(3));
    f.stop_read();
    assert!(!f.show_progress && !f.reveal_progress(3));
    assert_eq!(f.scroll_key(), scroll);
}
