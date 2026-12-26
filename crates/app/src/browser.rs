//! The only WebView in this executable. No local frontend, injected scripts or IPC.
use crate::gpui_app::{AuxTab, DesktopApp, SubmitInput};
use gpui::{
    canvas, div, prelude::*, px, AnyElement, Bounds, ClickEvent, Context, Entity, Pixels, Window,
};
use rust_ops_ui::{
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};

pub(crate) fn http_url(text: &str) -> Option<String> {
    let s = text.trim();
    if s.is_empty() || s.contains(['\\', '\n', '\r']) {
        return None;
    }
    let u = if s.contains("://") {
        url::Url::parse(s)
    } else {
        url::Url::parse(&format!("https://{s}"))
    }
    .ok()?;
    if !matches!(u.scheme(), "http" | "https")
        || !u.has_host()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return None;
    }
    Some(u.to_string())
}

pub struct Browser {
    pub(crate) address: Entity<TextInput>,
    error: Option<String>,
    bounds: Option<Bounds<Pixels>>,
    visible: bool,
    #[cfg(windows)]
    view: Option<wry::WebView>,
}
impl Browser {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        let address = cx.new(|cx| TextInput::new("https://", false, p.fg.into(), p.text(13.), cx));

        cx.subscribe(
            &address,
            |_, _, event: &rust_ops_ui::text_input::TextInputEvent, cx| {
                if matches!(event, rust_ops_ui::text_input::TextInputEvent::Submit) {
                    cx.dispatch_action(&SubmitInput)
                }
            },
        )
        .detach();
        Self {
            address,
            error: None,
            bounds: None,
            visible: false,
            #[cfg(windows)]
            view: None,
        }
    }
    #[cfg(windows)]
    fn place(&self, bounds: Bounds<Pixels>, scale: f32) {
        if let Some(view) = &self.view {
            let unit = |v: Pixels| f32::from(v) * scale;
            let rect = wry::Rect {
                position: wry::dpi::PhysicalPosition::new(
                    unit(bounds.origin.x) as i32,
                    unit(bounds.origin.y) as i32,
                )
                .into(),
                size: wry::dpi::PhysicalSize::new(
                    unit(bounds.size.width) as u32,
                    unit(bounds.size.height) as u32,
                )
                .into(),
            };
            let _ = view.set_bounds(rect);
            let _ = view.set_visible(self.visible);
        }
    }
}
impl DesktopApp {
    pub(crate) fn sync_browser(&mut self, w: &mut Window) {
        let visible = self.aux_tab == AuxTab::Browser
            && self.config.ui.right_panel_visible
            && !self.full_page()
            && self.workspace.native.page.is_none()
            && !self.palette_open
            && self.workspace.picker.is_none()
            && self.workspace.menu.is_none();
        let b = &mut self.workspace.native.browser;
        if visible != b.visible {
            b.visible = visible;
            #[cfg(windows)]
            if let Some(view) = &b.view {
                let _ = view.set_visible(visible && b.bounds.is_some());
            }
        }
        #[cfg(windows)]
        if b.visible {
            if let Some(bounds) = b.bounds {
                b.place(bounds, w.scale_factor())
            }
        }
    }
    pub(crate) fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let b = &mut self.workspace.native.browser;
        let Some(url) = http_url(&b.address.read(cx).text()) else {
            b.error = Some("请输入不含登录凭据的 HTTP 或 HTTPS 地址".into());
            cx.notify();
            return;
        };
        #[cfg(windows)]
        {
            let result = if let Some(view) = &b.view {
                view.load_url(&url)
            } else {
                wry::WebViewBuilder::new()
                    .with_incognito(true)
                    .with_visible(false)
                    .with_url(url)
                    .with_navigation_handler(|s| {
                        s.starts_with("https://") || s.starts_with("http://")
                    })
                    .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                    .with_download_started_handler(|_, _| false)
                    .build_as_child(&*w)
                    .map(|view| b.view = Some(view))
            };
            b.error = result.err().map(|e| format!("网页加载失败 · {e}"));
        }
        cx.notify()
    }
    pub(crate) fn browser_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let browser = &self.workspace.native.browser;
        let weak = cx.weak_entity();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .rounded_md()
                            .bg(p.hover)
                            .p(px(7.))
                            .child(browser.address.clone()),
                    )
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("go-url")
                            .child("打开")
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.browse(w, cx))),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("end-web")
                            .child("关闭")
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                #[cfg(windows)]
                                {
                                    a.workspace.native.browser.view = None;
                                }
                                cx.notify()
                            })),
                    ),
            )
            .when_some(browser.error.clone(), |el, s| {
                el.child(div().text_color(p.danger).child(s))
            })
            .child(
                canvas(
                    move |bounds, w, cx| {
                        let scale = w.scale_factor();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |app, _| {
                                let b = &mut app.workspace.native.browser;
                                b.bounds = Some(bounds);
                                #[cfg(windows)]
                                b.place(bounds, scale);
                            });
                        });
                    },
                    |_, _, _, _| {},
                )
                .flex_1()
                .w_full(),
            )
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn web_only() {
        assert_eq!(http_url("example.org").unwrap(), "https://example.org/");
        for s in [
            "file:///C:/tmp",
            "https://a:b@example.org",
            "javascript:alert(1)",
            "data:text/html,a",
            "",
        ] {
            assert!(http_url(s).is_none(), "{s}")
        }
    }
}
