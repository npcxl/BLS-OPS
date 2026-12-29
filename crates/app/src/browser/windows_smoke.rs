//! Run separately with a fresh WEBVIEW2_USER_DATA_FOLDER. No external navigation.
use super::*;
use std::time::Instant;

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
        rust_ops_ui::text_input::bind_keys(cx);
        let field = cx.new(|cx| TextInput::new("https://", false, p.fg.into(), p.text(13.), cx));
        let input = field.clone();
        let window = cx.open_window(
            gpui::WindowOptions {
                focus: false,
                show: false,
                ..Default::default()
            },
            move |w, cx| {
                w.focus(&input.read(cx).focus_handle_clone(), cx);
                input
            },
        );
        cx.spawn(async move |cx| {
            let window = window.await.unwrap();
            let handle = window.into();
            let host = BrowserHost(platform);
            let result = async {
                let mut pages = WebPages::default();
                cx.update_window(handle, |_, w, cx| w.draw(cx).clear(cx))?;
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
                let (staging, first) = creation::schedule(move || {
                    initial.prepare(handle, None, WebPages::default().builder())
                })
                .await?;
                anyhow::ensure!(
                    cx.update(|cx| field.read(cx).text()) == "d",
                    "first keystroke was starved until WebView2 initialization finished"
                );
                let first = window.update(cx, |_, w, _| attach(first, w, "about:blank"))??;
                eprintln!("first blank tab {:?}", start.elapsed());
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
