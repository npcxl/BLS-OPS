//! Run separately with a fresh WEBVIEW2_USER_DATA_FOLDER. No external navigation.
use super::*;
use std::time::Instant;

struct SmokePane {
    field: Entity<TextInput>,
    clicks: usize,
    opened: Vec<String>,
    path_hit: Rc<std::cell::Cell<gpui::Point<Pixels>>>,
    button_center: Rc<std::cell::Cell<gpui::Point<Pixels>>>,
}

impl Render for SmokePane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use rust_ops_ui::icons::{Icon, MotionIcon};
        let p = OpsPalette::light();
        let center = self.button_center.clone();
        let hit = self.path_hit.clone();
        use rust_ops_ui::markdown_gpui::{
            render_prepared_markdown, OpenPath, PathLinks, PreparedMarkdown,
        };
        let blocks = rust_ops_ui::markdown::parse_blocks("`/srv/demo/index.html` 是文件路径");
        let prepared = PreparedMarkdown::compile(&blocks, &PathLinks::new(blocks.iter()));
        let pane = cx.weak_entity();
        let open: OpenPath = std::sync::Arc::new(move |s, _, cx| {
            let _ = pane.update(cx, |p, _| p.opened.push(s.to_owned()));
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_children_prepainted(move |bounds, _, _| {
                center.set(bounds[0].center());
                hit.set(gpui::point(
                    bounds[2].origin.x + px(25.),
                    bounds[2].center().y,
                ));
            })
            .child(
                button(&p, ButtonKind::Secondary)
                    .id("smoke-refresh")
                    .w(px(60.))
                    .h(px(32.))
                    .motion_icon(Icon::Refresh, 16., p.icon())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, _| this.clicks += 1)),
            )
            .child(self.field.clone())
            .child(render_prepared_markdown(&p, &prepared, "Copy", Some(&open)))
    }
}

// Exercise the actual input phase. Drawing a button alone cannot catch a
// request_animation_frame made by a mouse listener outside a render pass.
fn press_button(position: gpui::Point<Pixels>, w: &mut Window, cx: &mut gpui::App) {
    use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    w.dispatch_event(
        PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position,
            ..Default::default()
        }),
        cx,
    );
    w.draw(cx).clear(cx);
    w.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    w.draw(cx).clear(cx);
    w.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    w.draw(cx).clear(cx);
}

// Exercise a real WebView2 redirect followed by a second document navigation.
// Only serve these fixed responses on loopback, with a bounded lifetime.
fn local_navigation() -> std::io::Result<(String, String)> {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let origin = format!("http://{}", listener.local_addr()?);
    listener.set_nonblocking(true)?;
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            let (mut stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(_) => break,
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let mut data = [0u8; 2048];
            let Ok(n) = stream.read(&mut data) else {
                continue;
            };
            let (status, body) = if data[..n].starts_with(b"GET /start ") {
                ("302 Found\r\nLocation: /ready", "")
            } else if data[..n].starts_with(b"GET /ready ") {
                (
                    "200 OK",
                    "<script>location.replace('/arrived?stage=2')</script>",
                )
            } else if data[..n].starts_with(b"GET /arrived?stage=2 ") {
                ("200 OK", "<title>Arrived</title>")
            } else {
                ("404 Not Found", "")
            };
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
            if body.contains("Arrived") {
                break;
            }
        }
    });
    Ok((
        format!("{origin}/start"),
        format!("{origin}/arrived?stage=2"),
    ))
}

// Run only with both a fresh application store (provided by the caller) and
// an explicit temporary WebView2 profile. Exercise the real window and its
// active address field while the synthetic conversation is still populated.
pub(crate) async fn check_browser(
    host: gpui::WindowHandle<DesktopApp>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<()> {
    use std::time::Duration;
    let Some(profile) = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER") else {
        return Ok(());
    };
    anyhow::ensure!(
        !std::path::Path::new(&profile).exists(),
        "use a fresh WebView2 profile"
    );
    let field = host.update(cx, |a, w, cx| {
        a.show_inspector(AuxTab::Browser, cx);
        let field = a.workspace.native.browser.address.clone();
        w.focus(&field.read(cx).focus_handle_clone(), cx);
        field
    })?;
    cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    let start = Instant::now();
    while !host.update(cx, |a, _, _| a.workspace.native.browser.ready.is_some())? {
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(5),
            "blank tab did not warm up"
        );
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    let (url, expected) = local_navigation()?;
    let submit = Instant::now();
    host.update(cx, |a, w, cx| {
        field.update(cx, |input, cx| input.set_text(url, w, cx));
        a.browse(w, cx);
    })?;
    eprintln!("warm attach and submit {:?}", submit.elapsed());
    let route = navigation_url("/settings?tab=files#folder", &expected).unwrap();
    for target in [&expected, &route] {
        let start = Instant::now();
        while cx.update(|cx| field.read(cx).text()) != *target {
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(5),
                "address did not reach {target}"
            );
            cx.background_executor()
                .timer(Duration::from_millis(15))
                .await;
        }
        eprintln!("address reached {target} in {:?}", start.elapsed());
        host.update(cx, |a, _, _| {
            let b = &a.workspace.native.browser;
            anyhow::ensure!(
                b.placement.shown && b.pages.views.len() == 1,
                "expected one visible page"
            );
            if target == &expected {
                b.pages.views[0]
                    .evaluate_script("history.pushState({}, '', '/settings?tab=files#folder')")?;
            }
            Ok::<(), anyhow::Error>(())
        })??;
    }
    // A fragment typed over the full URL must navigate the current page,
    // not open another controller or turn the path into a new host.
    host.update(cx, |a, w, cx| {
        field.update(cx, |input, cx| input.set_text("#details", w, cx));
        a.browse(w, cx);
    })?;
    let details = navigation_url("#details", &route).unwrap();
    let start = Instant::now();
    while !host.update(cx, |a, _, cx| {
        let b = &a.workspace.native.browser;
        b.pages.views.len() == 1
            && b.pages.views[0].url().ok().as_ref() == Some(&details)
            && field.read(cx).text() == details
    })? {
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(3),
            "fragment did not navigate"
        );
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
    let start = Instant::now();
    host.update(cx, |_, w, cx| {
        w.focus(&field.read(cx).focus_handle_clone(), cx);
        field.update(cx, |input, cx| input.set_text("", w, cx));
    })?;
    let typed = cx.update_window(host.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        for key in ["d", "e", "m", "o", ".", "t", "e", "s", "t"] {
            w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            w.draw(cx).clear(cx);
        }
        field.read(cx).text()
    })?;
    anyhow::ensure!(typed == "demo.test", "input mismatch: {typed:?}");
    eprintln!(
        "nine keystrokes with full window draws {:?}",
        start.elapsed()
    );
    host.update(cx, |a, _, _| {
        a.workspace.native.browser.pages.views[0]
            .evaluate_script("history.replaceState({}, '', '/moved')")
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(650))
        .await;
    host.update(cx, |a, w, cx| {
        let b = &a.workspace.native.browser;
        anyhow::ensure!(
            b.pages.location.ends_with("/moved") && field.read(cx).text() == "demo.test",
            "navigation overwrote draft"
        );
        anyhow::ensure!(!a.close_browser_page(w, cx));
        Ok::<(), anyhow::Error>(())
    })??;
    cx.update_window(host.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    anyhow::ensure!(host.update(cx, |a, _, _| a
        .workspace
        .native
        .browser
        .location_watch
        .is_none())?);
    Ok(())
}

#[test]
#[ignore = "requires a Windows desktop and an isolated WebView2 profile"]
fn blank_tab_creation() {
    let profile = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").expect("set an isolated profile");
    assert!(
        !std::path::Path::new(&profile).exists(),
        "use a fresh profile"
    );
    let platform = gpui_platform::current_platform(false);
    let (tx, rx) = std::sync::mpsc::channel();
    gpui::Application::with_platform(platform.clone()).run(move |cx| {
        let p = OpsPalette::light();
        gpui_kit::init(cx);
        rust_ops_ui::text_input::bind_keys(cx);
        let field = cx.new(|cx| TextInput::new("https://", false, p.fg.into(), p.text(13.), cx));
        let input = field.clone();
        let window = cx.open_window(
            gpui::WindowOptions {
                focus: false,
                // Windows only gives a visible top-level window a usable hit-test area.
                show: true,
                window_bounds: Some(gpui::WindowBounds::Windowed(Bounds::centered(
                    None,
                    gpui::size(px(450.), px(240.)),
                    cx,
                ))),
                ..Default::default()
            },
            move |w, cx| {
                w.focus(&input.read(cx).focus_handle_clone(), cx);
                cx.new(|_| SmokePane {
                    field: input,
                    clicks: 0,
                    button_center: Default::default(),
                    path_hit: Default::default(),
                    opened: Vec::new(),
                })
            },
        );
        cx.spawn(async move |cx| {
            let window = window.await.unwrap();
            let handle = window.into();
            let host = BrowserHost(platform);
            let result = async {
                let mut pages = WebPages::default();
                cx.update_window(handle, |_, w, cx| w.draw(cx).clear(cx))?;
                let (center, path) = window.update(cx, |pane, _, _| {
                    (pane.button_center.get(), pane.path_hit.get())
                })?;
                cx.update_window(handle, |_, w, cx| {
                    press_button(center, w, cx);
                    press_button(path, w, cx);
                    w.focus(&field.read(cx).focus_handle_clone(), cx);
                    w.draw(cx).clear(cx);
                })?;
                let (clicks, opened) =
                    window.update(cx, |pane, _, _| (pane.clicks, pane.opened.clone()))?;
                anyhow::ensure!(
                    opened == ["/srv/demo/index.html"],
                    "path click at {path:?}: {opened:?}"
                );
                anyhow::ensure!(clicks == 1, "got {clicks} clicks at {center:?}");
                let start = Instant::now();
                let delay = std::time::Duration::from_millis(30);
                let timer = cx.background_executor().timer(delay);
                let key = cx.spawn(async move |cx| {
                    timer.await;
                    cx.update_window(handle, |_, w, cx| {
                        w.dispatch_keystroke(gpui::Keystroke::parse("d").unwrap(), cx);
                        w.draw(cx).clear(cx);
                        eprintln!(
                            "input dispatch past 30ms target {:?}",
                            start.elapsed().saturating_sub(delay)
                        );
                    })
                });
                let host = Rc::new(host);
                let initial = host.clone();
                let builder = pages.builder();
                let (staging, first) =
                    creation::schedule(move || initial.prepare(handle, None, builder)).await?;
                anyhow::ensure!(
                    cx.update(|cx| field.read(cx).text()) == "d",
                    "first keystroke was starved until WebView2 initialization finished"
                );
                eprintln!("prepare blank tab {:?}", start.elapsed());
                let first = window.update(cx, |_, w, _| attach(first, w, "about:blank"))??;
                pages.views.push(first);
                key.await?;
                for reuse in [false, true, true, false, false, true] {
                    let start = Instant::now();
                    let builder = if reuse {
                        pages.builder()
                    } else {
                        WebPages::default().builder()
                    };
                    let (parent, view) = if reuse {
                        let parent = staging.clone();
                        let host = host.clone();
                        creation::schedule(move || host.prepare(handle, Some(parent), builder))
                            .await?
                    } else {
                        host.prepare(handle, None, builder)?
                    };
                    let view = window.update(cx, |_, w, _| attach(view, w, "about:blank"))??;
                    eprintln!("blank tab reuse={reuse} {:?}", start.elapsed());
                    anyhow::ensure!(Rc::ptr_eq(&parent, &staging) == reuse);
                    anyhow::ensure!(view.id() != pages.views[0].id());
                    if reuse {
                        use wry::WebViewExtWindows;
                        anyhow::ensure!(view.environment() == pages.views[0].environment());
                    }
                    drop(view);
                }
                // Dispatch through GPUI's input handler, with a WebView2 child
                // attached but without giving this window OS keyboard focus.
                let typed = cx.update_window(handle, |_, w, cx| {
                    w.draw(cx).clear(cx);
                    for key in ["e", "m", "o", ".", "t", "e", "s", "t"] {
                        w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                        w.draw(cx).clear(cx);
                    }
                    field.read(cx).text()
                })?;
                anyhow::ensure!(typed == "demo.test", "address input mismatch: {typed:?}");
                drop(pages);
                Ok::<(), anyhow::Error>(())
            }
            .await;
            tx.send(result).unwrap();
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    rx.try_recv().unwrap().unwrap();
}
