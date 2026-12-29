//! Interactive GPUI regression using a synthetic grid and a local channel.
//! No SSH session, model, clipboard or saved account is required.
use super::*;
use gpui::{Entity, WindowBounds, WindowOptions};
use rust_ops_common::{
    events::{EventBus, ServerConnectionState},
    paths::AppPaths,
};

struct Host(Entity<DesktopApp>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |app, cx| {
            let p = app.palette();
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(p.content)
                .text_color(p.fg)
                .font(rust_ops_ui::theme::ui_font())
                .p(px(12.))
                .child(app.terminal_pane(cx))
        })
    }
}

#[test]
#[ignore = "requires a desktop and a fresh isolated data directory"]
fn move_shell_and_restore() {
    let paths = AppPaths::discover().unwrap();
    assert!(std::env::var_os(AppPaths::DATA_DIR_ENV).is_some() && !paths.data_dir().exists());
    paths.ensure_dirs().unwrap();
    let store = rust_ops_storage::Store::new(paths.db_file());
    store.init().unwrap();
    let chat = crate::chat_state::ChatState::load(&store, store.default_workspace().unwrap().id);
    let events = EventBus::new();
    let receiver = events.subscribe();
    let rt = crate::runtime::AppRuntime::new(events.clone()).unwrap();
    let service = crate::server_service::ServerService::new(store.clone(), events);
    let (tx, mut rx) = channel(128);
    let (done, completed) = std::sync::mpsc::channel();
    let platform = gpui_platform::current_platform(false);
    gpui::Application::with_platform(platform).run(move |cx| {
        #[cfg(windows)]
        rust_ops_ui::theme::init_windows_fonts(cx);
        gpui_kit::init(cx);
        rust_ops_ui::text_input::bind_keys(cx);
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::gpui_app::CloseModal,
            None,
        )]);
        let id = ServerId::new();
        let host = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui::Bounds::centered(
                    None,
                    gpui::size(px(440.), px(340.)),
                    cx,
                ))),
                focus: false,
                ..Default::default()
            },
            move |w, cx| {
                let config_store = crate::config::ConfigStore::new(
                    paths.config_file(crate::config::UI_STATE_FILE),
                );
                let app = cx.new(|cx| {
                    DesktopApp::new(
                        cx,
                        paths,
                        config_store,
                        Default::default(),
                        rt,
                        store,
                        receiver,
                        crate::model::UiModel::new(),
                        chat,
                        vec![],
                        vec![],
                        None,
                        service,
                    )
                });
                app.update(cx, |app, cx| {
                    app.config.ui.right_panel_visible = true;
                    app.aux_tab = crate::gpui_app::AuxTab::Terminal;
                    app.selected_server = Some(id);
                    app.server_states.insert(
                        id,
                        ServerConnectionState::Connected {
                            fingerprint: "fixture".into(),
                            key_type: "fixture".into(),
                        },
                    );
                    app.attach_shell(id, Size(50, 12), tx, w, cx);
                    let s = app.workspace.native.terminals.live.get_mut(&id).unwrap();
                    s.parser.advance(
                        &mut s.term,
                        "demo $ status\r\n服务运行中\r\ndemo $ ".as_bytes(),
                    );
                    s.received = true;
                });
                cx.new(|cx: &mut Context<Host>| {
                    cx.observe(&app, |_, _, cx| cx.notify()).detach();
                    Host(app)
                })
            },
        );
        cx.spawn(async move |cx| {
            let result = async {
                let host = host.await?;
                let pause = Duration::from_millis(450);
                cx.background_executor().timer(pause).await;
                cx.update_window(host.into(), |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-shift-a").unwrap(), cx);
                })?;
                let gen = host.update(cx, |view, _, cx| {
                    view.0.read(cx).workspace.native.terminals.generation
                })?;
                cx.update_window(host.into(), |_, w, cx| {
                    w.dispatch_event(
                        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                            button: MouseButton::Right,
                            position: gpui::point(px(120.), px(108.)),
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                cx.background_executor().timer(pause).await;
                let menu_open = host.update(cx, |view, _, cx| {
                    view.0.read(cx).workspace.native.terminals.live[&id]
                        .menu
                        .is_some()
                })?;
                anyhow::ensure!(menu_open, "right-click did not open menu");
                cx.update_window(host.into(), |_, w, cx| {
                    w.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
                })?;
                let popup = host.update(cx, |host, w, cx| {
                    host.0.update(cx, |a, cx| {
                        let s = a.shell_at(id, gen, w).unwrap();
                        anyhow::ensure!(s.menu.is_none(), "Escape did not dismiss menu");
                        anyhow::ensure!(
                            s.term.renderable_content().selection.is_some(),
                            "keyboard did not select"
                        );
                        anyhow::ensure!(s.text().contains("服务运行中"));
                        a.shell_action(id, gen, controls::Action::Detach, w, cx);
                        Ok::<_, anyhow::Error>(())
                    })
                })?;
                popup?;
                cx.background_executor().timer(pause).await;
                let handle = host
                    .update(cx, |host, w, cx| {
                        host.0.update(cx, |app, _| {
                            let s = &app.workspace.native.terminals.live[&id];
                            let handle = s.popup;
                            app.selected_server = None;
                            assert!(app.shell_at(id, gen, w).is_none());
                            handle
                        })
                    })?
                    .ok_or_else(|| anyhow::anyhow!("missing popout"))?;
                handle.update(cx, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.dispatch_keystroke(gpui::Keystroke::parse("up").unwrap(), cx);
                })?;
                let mut data = vec![];
                while let Ok(input) = rx.try_recv() {
                    if let ShellInput::Data(bytes) = input {
                        data.push(bytes)
                    }
                }
                anyhow::ensure!(
                    data == [b"\x1b[A".to_vec()],
                    "unexpected PTY input {data:?}"
                );
                handle.update(cx, |_, w, _| w.remove_window())?;
                cx.background_executor().timer(pause).await;
                host.update(cx, |host, w, cx| {
                    host.0.update(cx, |app, cx| {
                        app.selected_server = Some(id);
                        let s = app.shell_at(id, gen, w).unwrap();
                        anyhow::ensure!(
                            s.popup.is_none() && s.visible_text().contains("服务运行中")
                        );
                        s.pending_paste = Some("one\ntwo\n".into());
                        app.shell_action(id, gen + 1, controls::Action::Confirm, w, cx);
                        anyhow::ensure!(app.shell_at(id, gen, w).unwrap().pending_paste.is_some());
                        cx.notify();
                        Ok::<(), anyhow::Error>(())
                    })
                })??;
                cx.background_executor().timer(pause).await;
                host.update(cx, |host, w, cx| {
                    host.0.update(cx, |app, cx| {
                        app.shell_action(id, gen, controls::Action::Cancel, w, cx);
                        anyhow::ensure!(app.shell_at(id, gen, w).unwrap().pending_paste.is_none());
                        Ok::<(), anyhow::Error>(())
                    })
                })??;
                while let Ok(input) = rx.try_recv() {
                    anyhow::ensure!(!matches!(input, ShellInput::Data(_)));
                }
                host.update(cx, |view, w, cx| {
                    view.0.update(cx, |app, cx| {
                        app.shell_at(id, gen, w).unwrap().pending_paste = Some("one\ntwo\n".into());
                        app.shell_action(id, gen, controls::Action::Confirm, w, cx);
                        app.shell_action(id, gen, controls::Action::Confirm, w, cx);
                    })
                })?;
                let mut confirmed = vec![];
                while let Ok(input) = rx.try_recv() {
                    if let ShellInput::Data(bytes) = input {
                        confirmed.push(bytes)
                    }
                }
                anyhow::ensure!(confirmed == [b"one\rtwo".to_vec()]);
                Ok::<(), anyhow::Error>(())
            }
            .await;
            done.send(result).unwrap();
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    completed.try_recv().unwrap().unwrap();
}
