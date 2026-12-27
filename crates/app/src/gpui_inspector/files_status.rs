//! Keep file browsing in the files tab across a connection transition.
use super::*;
impl DesktopApp {
    pub(super) fn files_offline(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.palette();
        let l = self.lang();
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
            .child(Icon::Folder.tinted(26., p.fg_subtle));
        let Some(server) = self
            .selected_server
            .and_then(|id| self.servers.iter().find(|s| s.id == id))
        else {
            return view
                .child(l.pick("选择服务器以浏览文件", "Choose a server to browse files"))
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("files-pick-server")
                        .child(l.pick("选择服务器", "Select server"))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.open_picker(Picker::Servers, w, cx)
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
        if self.connecting() {
            return view.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(crate::gpui_chat::activity_dots(&p, cx.reduce_motion()))
                    .child(l.pick(
                        "连接成功后将打开主目录",
                        "Opening the home folder once connected",
                    )),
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
                    "需先配置 SSH 凭据才能浏览文件",
                    "Set up SSH credentials to browse files",
                )
                .to_owned(),
            Some(ServerConnectionState::Failed { message }) => {
                rust_ops_common::redact::redact_str(message)
            }
            _ => l
                .pick("连接后可浏览远程文件", "Connect to browse remote files")
                .to_owned(),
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
                                if a.selected_server == Some(id) && !a.connecting() {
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
                        if a.selected_server == Some(id) {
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
        if self.aux_tab != AuxTab::Files || !state.pending || !state.show_progress {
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
        let label = if *mode == ReadMode::Locate {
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
                        .child(crate::gpui_chat::activity_dots(&p, cx.reduce_motion()))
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
