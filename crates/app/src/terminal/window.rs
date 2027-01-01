//! A second view of the same shell. Only one window owns input and PTY sizing.
use super::*;
use gpui::{point, size, Bounds, FontWeight, TitlebarOptions, WindowBounds, WindowOptions};
use rust_ops_ui::icons::Icon;

struct TerminalWindow {
    owner: gpui::WeakEntity<DesktopApp>,
    id: ServerId,
    generation: u64,
}

impl TerminalWindow {
    fn screen<'a>(&self, app: &'a DesktopApp, w: &Window) -> Option<&'a Screen> {
        app.workspace
            .native
            .terminals
            .live
            .get(&self.id)
            .filter(|s| s.generation == self.generation && s.popup == Some(w.window_handle()))
    }
}

impl Render for TerminalWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self
            .owner
            .update(cx, |app, cx| {
                let s = self.screen(app, w)?;
                let p = app.palette();
                let l = app.lang();
                let native_buttons = cfg!(target_os = "macos") && !w.is_fullscreen();
                let caption_buttons = cfg!(target_os = "windows") && !w.is_fullscreen();
                let server = app.servers.iter().find(|v| v.id == self.id);
                let host = server
                    .map(|v| format!("{} · {}@{}", v.name, v.username, v.host))
                    .unwrap_or_else(|| "SSH".to_owned());
                let (_, status_color) = crate::gpui_server_view::connection_status(
                    app.server_states.get(&self.id),
                    l,
                    &p,
                );
                let titlebar = div()
                    .h(px(36.))
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .bg(p.app)
                    .border_b_1()
                    .border_color(p.hairline)
                    .pl(px(if native_buttons { 78. } else { 12. }))
                    .pr(px(if caption_buttons { 0. } else { 12. }))
                    .child(
                        crate::gpui_chrome::drag_region()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(Icon::Terminal.tinted(14., p.fg_muted))
                            .child(
                                div()
                                    .size(px(6.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(status_color),
                            )
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(p.text(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg)
                                    .child(host),
                            ),
                    )
                    .when(caption_buttons, |bar| {
                        bar.child(crate::gpui_chrome::window_caption_controls(
                            &p,
                            l,
                            w.is_maximized(),
                            false,
                        ))
                    });
                Some(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .font(rust_ops_ui::theme::ui_font())
                        .bg(p.content)
                        .text_color(p.fg)
                        .text_size(p.text(13.))
                        .child(titlebar)
                        .child(
                            div()
                                .flex_1()
                                .min_h(px(0.))
                                .w_full()
                                .flex()
                                .flex_col()
                                .p(px(6.))
                                .child(app.draw_shell(self.id, s, cx)),
                        ),
                )
            })
            .ok()
            .flatten();
        if let Some(panel) = panel {
            panel
        } else {
            w.remove_window();
            div()
        }
    }
}

impl DesktopApp {
    pub(super) fn pop_shell(
        &mut self,
        id: ServerId,
        generation: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.shell_at(id, generation, w) else {
            return;
        };
        if s.popup.is_some() || s.pending_paste.is_some() {
            return;
        }
        s.opening = true;
        s.dragging = false;
        s.menu = None;
        let owner = cx.weak_entity();
        let name = self
            .servers
            .iter()
            .find(|v| v.id == id)
            .map(|v| v.name.as_str())
            .unwrap_or("SSH");
        let title = format!(
            "{} · {name} — Airlock",
            self.lang().pick("终端", "Terminal")
        );
        let display = w.display(cx);
        let display_id = display.as_ref().map(|d| d.id());
        let mut bounds = Bounds::centered(display_id, size(px(920.), px(600.)), cx);
        if let Some(display) = display {
            let work = display.visible_bounds();
            bounds.size.width = bounds.size.width.min(work.size.width);
            bounds.size.height = bounds.size.height.min(work.size.height);
            bounds.origin = gpui::point(
                work.center().x - bounds.size.width * 0.5,
                work.center().y - bounds.size.height * 0.5,
            );
        }
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: cfg!(any(target_os = "windows", target_os = "macos")),
                traffic_light_position: cfg!(target_os = "macos").then(|| point(px(14.), px(11.))),
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(350.), px(290.))),
            display_id,
            ..Default::default()
        };
        let task = cx.open_window(options, move |w, cx| {
            let handle = w.window_handle();
            let live = owner
                .update(cx, |app, cx| {
                    let Some(s) = app
                        .workspace
                        .native
                        .terminals
                        .live
                        .get_mut(&id)
                        .filter(|s| s.generation == generation && s.opening)
                    else {
                        return false;
                    };
                    s.opening = false;
                    s.popup = Some(handle);
                    w.focus(&s.focus, cx);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !live {
                w.remove_window();
            }
            cx.new(|cx: &mut Context<TerminalWindow>| {
                if let Some(app) = owner.upgrade() {
                    cx.observe_in(&app, w, |view, owner, w, cx| {
                        if view.screen(owner.read(cx), w).is_none() {
                            w.remove_window();
                        } else {
                            cx.notify();
                        }
                    })
                    .detach();
                    cx.observe_release_in(&app, w, |_, _, w, _| w.remove_window())
                        .detach();
                }
                cx.on_release(move |view, cx| {
                    let _ = view.owner.update(cx, |app, cx| {
                        if let Some(s) = app
                            .workspace
                            .native
                            .terminals
                            .live
                            .get_mut(&id)
                            .filter(|s| s.generation == generation && s.popup == Some(handle))
                        {
                            s.popup = None;
                            s.menu = None;
                            s.pending_paste = None;
                            s.dragging = false;
                            cx.notify();
                        }
                    });
                })
                .detach();
                TerminalWindow {
                    owner,
                    id,
                    generation,
                }
            })
        });
        cx.spawn(async move |this, cx| {
            if task.await.is_err() {
                let _ = this.update(cx, |app, cx| {
                    let message = app
                        .lang()
                        .pick("无法打开独立终端窗口", "Could not open terminal window");
                    if let Some(s) = app
                        .workspace
                        .native
                        .terminals
                        .live
                        .get_mut(&id)
                        .filter(|s| s.generation == generation && s.opening)
                    {
                        s.opening = false;
                        s.error = Some(message.into());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn popped_placeholder(
        &self,
        id: ServerId,
        s: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let generation = s.generation;
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(Icon::AppWindow.tinted(25., p.fg_muted))
            .child(if s.opening {
                l.pick("正在打开终端…", "Opening terminal…")
            } else {
                l.pick("终端已在独立窗口打开", "Terminal is in a separate window")
            })
            .when_some(s.popup, |d, handle| {
                d.child(
                    div()
                        .flex()
                        .gap(px(7.))
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id("pty-bring-back")
                                .child(l.pick("移回面板", "Dock here"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    if let Some(s) =
                                        a.workspace.native.terminals.live.get(&id).filter(|s| {
                                            s.generation == generation && s.popup == Some(handle)
                                        })
                                    {
                                        let _ = handle
                                            .update(cx, |_, window, _| window.remove_window());
                                        w.focus(&s.focus, cx);
                                    }
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Primary)
                                .id("pty-show-popup")
                                .child(l.pick("显示窗口", "Show window"))
                                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                    let _ = handle.update(cx, |_, w, _| w.activate_window());
                                })),
                        ),
                )
            })
            .into_any_element()
    }
}
