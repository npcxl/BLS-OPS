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

use rust_ops_common::ids::SessionId;
#[cfg(windows)]
#[derive(Default)]
struct WebPages {
    views: Vec<wry::WebView>,
    active: usize,
    address: String,
}
pub struct Browser {
    pub(crate) address: Entity<TextInput>,
    error: Option<String>,
    bounds: Option<Bounds<Pixels>>,
    visible: bool,
    menu_width: Option<Pixels>,
    #[cfg(windows)]
    pages: WebPages,
    #[cfg(windows)]
    sessions: std::collections::HashMap<SessionId, WebPages>,
    owner: Option<SessionId>,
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
            menu_width: None,
            #[cfg(windows)]
            pages: Default::default(),
            #[cfg(windows)]
            sessions: Default::default(),
            owner: None,
        }
    }
    pub(crate) fn forget(&mut self, id: SessionId, cx: &mut Context<DesktopApp>) {
        #[cfg(windows)]
        self.sessions.remove(&id);
        if self.owner == Some(id) {
            #[cfg(windows)]
            {
                self.pages = Default::default();
            }
            self.address.update(cx, |i, cx| i.reset_text(cx));
            self.error = None;
            self.bounds = None;
        }
    }
    fn switch_session(
        &mut self,
        session: Option<SessionId>,
        w: &mut Window,
        cx: &mut Context<DesktopApp>,
    ) {
        if self.owner == session {
            return;
        }
        #[cfg(windows)]
        {
            if let Some(view) = self.pages.views.get(self.pages.active) {
                let _ = view.set_visible(false);
            }
            self.pages.address = self.address.read(cx).text();
            if let Some(old) = self
                .owner
                .filter(|_| !self.pages.views.is_empty() || !self.pages.address.is_empty())
            {
                self.sessions.insert(old, std::mem::take(&mut self.pages));
            }
            self.pages = session
                .and_then(|id| self.sessions.remove(&id))
                .unwrap_or_default();
            let address = std::mem::take(&mut self.pages.address);
            self.address
                .update(cx, |input, cx| input.set_text(address, w, cx));
        }
        self.owner = session;
        self.visible = false;
        self.error = None;
        self.bounds = None;
    }
    pub(crate) fn narrow_left_margin(&self) -> bool {
        self.bounds.is_some_and(|b| b.origin.x <= px(280.))
    }
    pub(crate) fn visible_bounds(&self) -> Option<Bounds<Pixels>> {
        #[cfg(windows)]
        if self.visible && self.pages.views.get(self.pages.active).is_some() {
            return self
                .bounds
                .map(|bounds| page_bounds(bounds, self.menu_width));
        }
        None
    }
    #[cfg(windows)]
    fn place(&self, bounds: Bounds<Pixels>, scale: f32) {
        if let Some(view) = self.pages.views.get(self.pages.active) {
            let bounds = page_bounds(bounds, self.menu_width);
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
// In a maximized inspector there may be no chat column to hold the menu.
// Reserve only the missing space, always starting from the original canvas.
fn page_bounds(mut canvas: Bounds<Pixels>, menu_width: Option<Pixels>) -> Bounds<Pixels> {
    if let Some(width) = menu_width {
        let inset = (width + px(14.) - canvas.origin.x)
            .max(px(0.))
            .min(canvas.size.width);
        canvas.origin.x += inset;
        canvas.size.width -= inset;
    }
    canvas
}

impl DesktopApp {
    pub(crate) fn sync_browser(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.workspace
            .native
            .browser
            .switch_session(self.chat.current_session, w, cx);
        let visible = self.aux_tab == AuxTab::Browser
            && self.config.ui.right_panel_visible
            && !self.full_page()
            && self.workspace.native.page.is_none()
            && !self.file_dialog_open()
            && !self.banner_covers_browser()
            && !self.palette_open
            && self.workspace.picker.is_none();
        let menu_width = self
            .workspace
            .menu
            .as_ref()
            .map(|menu| menu.width(w, self.palette()));
        let b = &mut self.workspace.native.browser;
        b.menu_width = menu_width;
        if visible != b.visible {
            b.visible = visible;
            #[cfg(windows)]
            if let Some(view) = b.pages.views.get(b.pages.active) {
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
    pub(crate) fn open_web_page(&mut self, raw: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = http_url(raw) else {
            self.notify_error("请使用不含登录凭据的 HTTP 或 HTTPS 地址");
            return;
        };
        self.workspace
            .native
            .browser
            .switch_session(self.chat.current_session, w, cx);
        self.workspace
            .native
            .browser
            .address
            .update(cx, |i, cx| i.set_text(url, w, cx));
        self.show_inspector(AuxTab::Browser, cx);
        self.navigate_browser(true, w, cx);
    }
    pub(crate) fn close_browser_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        #[cfg(windows)]
        {
            let at = self.workspace.native.browser.pages.active;
            self.switch_web_page(at, true, w, cx);
            !self.workspace.native.browser.pages.views.is_empty()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
    #[cfg(windows)]
    fn switch_web_page(
        &mut self,
        index: usize,
        close: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = &mut self.workspace.native.browser;
        if index >= b.pages.views.len() {
            return;
        }
        let _ = b.pages.views[b.pages.active].set_visible(false);
        if close {
            b.pages.views.remove(index);
            b.pages.active = index.min(b.pages.views.len().saturating_sub(1));
        } else {
            b.pages.active = index;
        }
        b.error = None;
        let url = b
            .pages
            .views
            .get(b.pages.active)
            .and_then(|v| v.url().ok())
            .unwrap_or_default();
        b.address.update(cx, |i, cx| i.set_text(url, w, cx));
        cx.notify();
    }
    pub(crate) fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.navigate_browser(false, w, cx)
    }
    fn navigate_browser(&mut self, new_page: bool, w: &mut Window, cx: &mut Context<Self>) {
        let b = &mut self.workspace.native.browser;
        let Some(url) = http_url(&b.address.read(cx).text()) else {
            b.error = Some("请输入不含登录凭据的 HTTP 或 HTTPS 地址".into());
            cx.notify();
            return;
        };
        #[cfg(windows)]
        {
            let result = if let Some(view) = b.pages.views.get(b.pages.active).filter(|_| !new_page)
            {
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
                    .map(|view| {
                        if let Some(old) = b.pages.views.get(b.pages.active) {
                            let _ = old.set_visible(false);
                        }
                        b.pages.active = b.pages.views.len();
                        b.pages.views.push(view);
                    })
            };
            b.error = result.err().map(|e| format!("网页加载失败 · {e}"));
        }
        cx.notify()
    }
    pub(crate) fn browser_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let browser = &self.workspace.native.browser;
        let l = self.lang();
        let weak = cx.weak_entity();
        let mut tabs = div().flex().flex_none().items_center().gap(px(4.));
        #[cfg(windows)]
        if browser.pages.views.len() > 1 {
            let count = browser.pages.views.len();
            let current = browser.pages.active;
            for (label, index) in [
                ("‹", (current + count - 1) % count),
                ("›", (current + 1) % count),
            ] {
                tabs = tabs.child(
                    button(&p, ButtonKind::Ghost)
                        .id(label)
                        .child(label)
                        .aria_label(if label == "‹" {
                            l.pick("上个网页", "Previous page")
                        } else {
                            l.pick("下个网页", "Next page")
                        })
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.switch_web_page(index, false, w, cx)
                        })),
                );
            }
            tabs = tabs.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(format!(
                        "{} {} / {}",
                        l.pick("页面", "Page"),
                        current + 1,
                        count
                    )),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(
                {
                    #[cfg(windows)]
                    {
                        browser.pages.views.len() > 1
                    }
                    #[cfg(not(windows))]
                    {
                        false
                    }
                },
                |d| d.child(tabs),
            )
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
                            .child(l.pick("打开", "Open"))
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.browse(w, cx))),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("end-web")
                            .child(l.pick("关闭页面", "Close page"))
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                a.close_browser_page(w, cx);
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
    fn context_menu_keeps_page_in_place_or_makes_room_when_expanded() {
        let panel = Bounds::new(
            gpui::point(px(998.), px(76.)),
            gpui::size(px(430.), px(660.)),
        );
        assert_eq!(page_bounds(panel, Some(px(224.))), panel);
        let full = Bounds::new(
            gpui::point(px(12.), px(76.)),
            gpui::size(px(1416.), px(660.)),
        );
        let adjusted = page_bounds(full, Some(px(224.)));
        assert_eq!(adjusted.origin.x, px(238.));
        assert_eq!(adjusted.origin.x + adjusted.size.width, px(1428.));
        assert_eq!(page_bounds(full, None), full);
    }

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
