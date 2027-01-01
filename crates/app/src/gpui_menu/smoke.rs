//! Native regression with an isolated store, no model requests or SSH.
use super::*;
use crate::gpui_chat::chat_bottom_clipped;
use gpui::{
    point, size, EntityInputHandler, PlatformInput, ScrollDelta, ScrollEvent, WindowBounds,
    WindowOptions,
};
use rust_ops_common::{
    events::{EventBus, ServerConnectionState},
    paths::AppPaths,
};
use rust_ops_ui::theme::{Language, ThemeMode};

#[test]
#[ignore = "requires Windows GPUI and a fresh isolated data directory"]
fn scroll_draft_and_open_access_menu() {
    let paths = AppPaths::discover().unwrap();
    assert!(std::env::var_os(AppPaths::DATA_DIR_ENV).is_some() && !paths.data_dir().exists());
    paths.ensure_dirs().unwrap();
    let store = rust_ops_storage::Store::new(paths.db_file());
    store.init().unwrap();
    let mut chat =
        crate::chat_state::ChatState::load(&store, store.default_workspace().unwrap().id);
    chat.new_session(&store).unwrap();
    let events = EventBus::new();
    let receiver = events.subscribe();
    let rt = crate::runtime::AppRuntime::new(events.clone()).unwrap();
    let service = crate::server_service::ServerService::new(store.clone(), events);
    let (done, completed) = std::sync::mpsc::channel();
    let platform = gpui_platform::current_platform(false);
    gpui::Application::with_platform(platform.clone()).run(move |cx| {
        #[cfg(windows)]
        {
            cx.set_global(crate::browser::BrowserHost(platform));
            rust_ops_ui::theme::init_windows_fonts(cx);
        }
        gpui_kit::init(cx);
        rust_ops_ui::text_input::bind_keys(cx);
        rust_ops_ui::text_area::bind_keys(cx);
        let host = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui::Bounds::centered(
                    None,
                    size(px(920.), px(650.)),
                    cx,
                ))),
                // Windows applies initial placement only to visible windows.
                show: true,
                focus: false,
                ..Default::default()
            },
            move |w, cx| {
                let config = crate::config::ConfigStore::new(
                    paths.config_file(crate::config::UI_STATE_FILE),
                );
                let app = cx.new(|cx| {
                    DesktopApp::new(
                        cx,
                        paths,
                        config,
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
                app.update(cx, |a, cx| {
                    let id = ServerId::new();
                    // Render the real composer immediately instead of the cached startup screen.
                    a.workspace.started_at -= std::time::Duration::from_secs(1);
                    a.config.ui.right_panel_visible = false;
                    a.selected_server = Some(id);
                    a.server_states.insert(
                        id,
                        ServerConnectionState::Connected {
                            fingerprint: "fixture".into(),
                            key_type: "fixture".into(),
                        },
                    );
                    a.focus_composer(w, cx);
                    let draft = (0..20)
                        .map(|n| format!("第{n:02}行"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    a.composer
                        .update(cx, |input, cx| input.set_text(draft, w, cx));
                });
                app
            },
        );
        cx.spawn(async move |cx| {
            let result = async {
                let host = host.await?;
                let input = host.update(cx, |a, _, _| a.composer.clone())?;
                cx.update_window(host.into(), |_, w, cx| check_scroll(&input, w, cx))??;
                crate::gpui_editor::inline::check_rewrite(host, cx)?;
                for (theme, lang, scale) in [
                    (ThemeMode::Light, Language::Zh, 1.),
                    (ThemeMode::Dark, Language::En, 1.25),
                ] {
                    let scroll = host
                        .update(cx, |a, w, cx| {
                            a.config.ui.theme = theme;
                            a.config.ui.language = lang;
                            a.config.ui.font_scale = scale;
                            a.access_menu_at(
                                point(
                                    w.viewport_size().width - px(40.),
                                    w.viewport_size().height - px(80.),
                                ),
                                cx,
                            );
                            let menu = a.workspace.menu.as_mut()?;
                            menu.trigger = Some(Dropdown::Access);
                            Some(menu.scroll.clone())
                        })?
                        .ok_or_else(|| anyhow::anyhow!("no menu"))?;
                    cx.update_window(host.into(), |_, w, cx| check_popup(&scroll, w, cx))??;
                }
                // Reuse the same isolated native window for the agent stream.
                let run = host.update(cx, crate::gpui_events::smoke::Scenario::start)??;
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                host.update(cx, |a, _, cx| {
                    a.jump_to_message(250, px(3.));
                    cx.notify();
                })?;
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                let list = host.update(cx, |a, _, _| a.chat_list.clone())?;
                anyhow::ensure!(chat_bottom_clipped(&list), "missing jump from history");
                let anchor = list.logical_scroll_top();
                anyhow::ensure!(
                    anchor.item_ix.abs_diff(250) < 3,
                    "history jump failed: {anchor:?}"
                );
                for frame in 0..24 {
                    host.update(cx, |a, w, cx| run.frame(frame, a, w, cx))??;
                    cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                    host.update(cx, |a, _, _| {
                        let at = a.chat_list.logical_scroll_top();
                        anyhow::ensure!(
                            anchor.item_ix == at.item_ix
                                && anchor.offset_in_item == at.offset_in_item,
                            "history moved at frame {frame}: {anchor:?} -> {at:?}"
                        );
                        Ok::<(), anyhow::Error>(())
                    })??;
                }
                host.update(cx, |a, _, cx| {
                    a.follow_output();
                    cx.notify();
                })?;
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                anyhow::ensure!(
                    !chat_bottom_clipped(&list),
                    "jump still visible after following"
                );
                // Exercise both title-bar endpoints and reflow the conversation at the tail.
                for visible in [false, true] {
                    host.update(cx, |a, w, cx| {
                        a.config.ui.interface_motion = false;
                        a.config.ui.sidebar_visible = visible;
                        if visible {
                            a.close_palette(w, cx);
                        } else {
                            a.open_palette(w, cx);
                        }
                        cx.notify();
                    })?;
                    cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                    anyhow::ensure!(
                        !chat_bottom_clipped(&list),
                        "jump appeared on sidebar resize"
                    );
                }
                // Disclosures pause following without necessarily moving the viewport.
                list.pause_following_tail();
                anyhow::ensure!(
                    !list.is_following_tail() && list.max_offset_for_scrollbar().y > px(2.)
                );
                anyhow::ensure!(
                    !chat_bottom_clipped(&list),
                    "jump still visible at the paused tail"
                );
                list.scroll_by(px(-48.));
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                anyhow::ensure!(
                    chat_bottom_clipped(&list),
                    "missing jump after scrolling up"
                );
                list.scroll_by(px(48.));
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                anyhow::ensure!(
                    !chat_bottom_clipped(&list),
                    "jump remained after scrolling down"
                );
                host.update(cx, |a, _, cx| run.finish(a, cx))??;
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                #[cfg(windows)]
                crate::browser::windows_smoke::check_browser(host, cx).await?;
                let saved = host.update(cx, DesktopApp::exercise_failed_write)?;
                anyhow::ensure!(!saved.await?, "unrecorded request passed the send gate");
                cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
                host.update(cx, DesktopApp::check_failed_write)??;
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

fn check_scroll(
    input: &gpui::Entity<text_area::TextArea>,
    w: &mut Window,
    cx: &mut gpui::App,
) -> anyhow::Result<()> {
    w.refresh();
    w.draw(cx).clear(cx);
    w.draw(cx).clear(cx);
    let at = input
        .update(cx, |field, cx| {
            (0..f32::from(w.viewport_size().height) as usize).find_map(|y| {
                let pos = point(w.viewport_size().width * 0.6, px(y as f32));
                field.character_index_for_point(pos, w, cx).map(|_| pos)
            })
        })
        .ok_or_else(|| {
            anyhow::anyhow!("composer not laid out, viewport {:?}", w.viewport_size())
        })?;
    let index = |w: &mut Window, cx: &mut gpui::App| {
        input.update(cx, |field, cx| field.character_index_for_point(at, w, cx))
    };
    let wheel = |lines: f32, w: &mut Window, cx: &mut gpui::App| {
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: at + point(px(0.), px(4.)),
                delta: ScrollDelta::Lines(point(0., lines)),
                ..Default::default()
            }),
            cx,
        );
        w.draw(cx).clear(cx);
    };
    let bottom = index(w, cx);
    anyhow::ensure!(
        bottom.is_some_and(|i| i >= 60),
        "expected line 12, got {bottom:?}"
    );
    wheel(3., w, cx);
    w.draw(cx).clear(cx);
    anyhow::ensure!(
        index(w, cx) == bottom.map(|i| i - 15),
        "up: {:?}, was {bottom:?}",
        index(w, cx)
    );
    wheel(-3., w, cx);
    anyhow::ensure!(index(w, cx) == bottom, "down did not return to last page");
    wheel(30., w, cx);
    anyhow::ensure!(
        index(w, cx).is_some_and(|i| i < 5),
        "cannot reach first line"
    );
    input.update(cx, |field, cx| {
        field.replace_text_in_range(None, "。", w, cx)
    });
    w.draw(cx).clear(cx);
    anyhow::ensure!(index(w, cx) == bottom, "edits did not reveal the caret");
    wheel(30., w, cx);
    w.dispatch_keystroke(gpui::Keystroke::parse("left").unwrap(), cx);
    w.draw(cx).clear(cx);
    anyhow::ensure!(
        index(w, cx) == bottom,
        "keyboard motion did not reveal the caret"
    );

    let wrapped = "自动换行，检查输入框滚动。".repeat(90);
    input.update(cx, |field, cx| field.set_text(wrapped, w, cx));
    w.draw(cx).clear(cx);
    let end = index(w, cx);
    wheel(40., w, cx);
    anyhow::ensure!(
        index(w, cx).is_some_and(|i| Some(i) < end),
        "wrapped text did not scroll"
    );
    Ok(())
}

fn check_popup(
    scroll: &gpui::ScrollHandle,
    w: &mut Window,
    cx: &mut gpui::App,
) -> anyhow::Result<()> {
    w.draw(cx).clear(cx);
    let bounds = scroll.bounds();
    let first = scroll
        .bounds_for_item(0)
        .ok_or_else(|| anyhow::anyhow!("no first row"))?;
    let last = scroll
        .bounds_for_item(3)
        .ok_or_else(|| anyhow::anyhow!("no footer"))?;
    anyhow::ensure!(first.size.height > px(60.) && last.size.height < first.size.height);
    anyhow::ensure!(bounds.left() >= px(0.) && bounds.right() <= w.viewport_size().width);
    anyhow::ensure!(bounds.top() >= px(0.) && bounds.bottom() <= w.viewport_size().height);
    anyhow::ensure!(last.bottom() <= bounds.bottom() + px(1.));
    Ok(())
}
