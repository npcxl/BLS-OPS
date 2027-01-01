//! External pages only. Snapshots are bound to the foreground chat and its current page.
mod access;
#[cfg(windows)]
mod creation;
mod evidence;
#[cfg(all(test, windows))]
pub(crate) mod windows_smoke;
use crate::gpui_app::{AuxTab, DesktopApp, SubmitInput};
pub(crate) use access::Access;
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
    if s.is_empty() || s.starts_with(['/', '#', '?']) || s.contains(['\\', '\n', '\r']) {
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
use std::rc::Rc;
#[cfg(windows)]
type StagingWindow = Rc<dyn gpui::PlatformWindow>;
/// GPUI focus only routes events once the top-level HWND receives them.
/// WebView2 owns a separate keyboard focus after a click in the document.
/// Only reclaim it on a pointer press delivered to our own GPUI surface.
#[cfg(windows)]
pub(crate) fn reclaim_keyboard(w: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winsafe::HWND;
    let (Some(active), Some(focused)) = (HWND::GetActiveWindow(), HWND::GetFocus()) else {
        return;
    };
    if active.ptr() == focused.ptr() {
        return;
    }
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return;
    };
    if let RawWindowHandle::Win32(raw) = handle.as_raw() {
        if raw.hwnd.get() == active.ptr() as isize && active.IsChild(&focused) {
            active.SetFocus();
        }
    }
}

/// The visible field includes padding and (on the launcher) a search icon.
/// Focusing the wrapper must leave text hit-testing and selection to TextInput.
pub(crate) fn address_field(input: &Entity<TextInput>, cx: &gpui::App) -> gpui::Div {
    let focus = input.read(cx).focus_handle_clone();
    div()
        .cursor(gpui::CursorStyle::IBeam)
        .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| w.focus(&focus, cx))
}

#[cfg(windows)]
struct PreparedTab {
    view: wry::WebView,
    host: StagingWindow,
}

// The callbacks only wake the active window. Never trust a URL sent by a
// background tab or call GPUI while WebView2 is dispatching a COM event.
#[cfg(windows)]
fn observe_location(
    builder: wry::WebViewBuilder<'static>,
    sender: tokio::sync::watch::Sender<()>,
) -> wry::WebViewBuilder<'static> {
    builder.with_on_page_load_handler(move |_, _| {
        let _ = sender.send(());
    })
}

#[cfg(windows)]
async fn next_location_check(
    changes: &mut tokio::sync::watch::Receiver<()>,
    executor: &gpui::BackgroundExecutor,
) -> bool {
    // WebView2 does not report history.pushState/replaceState as page loads.
    // One low-rate fallback for the visible view, independent of frame rate.
    tokio::select! {
        result = changes.changed() => result.is_ok(),
        _ = executor.timer(std::time::Duration::from_millis(250)) => true,
    }
}

fn navigation_url(raw: &str, current: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.starts_with(['/', '?', '#']) {
        if raw.starts_with("//") || raw.contains(['\\', '\r', '\n']) {
            return None;
        }
        let base = url::Url::parse(current).ok()?;
        let joined = base.join(raw).ok()?;
        if base.origin() != joined.origin() {
            return None;
        }
        http_url(joined.as_str())
    } else {
        http_url(raw)
    }
}

#[cfg(windows)]
fn committed_address(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    http_url(raw)
}

#[cfg(windows)]
pub(crate) struct BrowserHost(pub std::rc::Rc<dyn gpui::Platform>);
#[cfg(windows)]
impl gpui::Global for BrowserHost {}

#[cfg(windows)]
impl BrowserHost {
    // WebView2 waits for its controller by dispatching Win32 messages. Both
    // input and frame callbacks may run here, so borrow neither App nor Window.
    // Use one hidden parent for construction only. Creating another GPUI
    // window also allocates a renderer, even when it is never shown.
    fn prepare(
        &self,
        handle: gpui::AnyWindowHandle,
        staging: Option<StagingWindow>,
        builder: wry::WebViewBuilder<'static>,
    ) -> anyhow::Result<(StagingWindow, wry::WebView)> {
        let host = match staging {
            Some(host) => host,
            None => Rc::from(self.0.open_window(
                handle,
                gpui::WindowParams {
                    bounds: Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(32.), px(32.))),
                    kind: gpui::WindowKind::Normal,
                    titlebar: None,
                    is_movable: false,
                    app_owns_titlebar_drag: false,
                    is_resizable: false,
                    is_minimizable: false,
                    focus: false,
                    show: false,
                    icon: None,
                    display_id: None,
                    app_id: None,
                    window_min_size: None,
                },
            )?),
        };
        let view = builder.build_as_child(&host)?;
        Ok((host, view))
    }
}

#[cfg(windows)]
impl WebPages {
    fn changed_location(&self) -> Option<String> {
        let raw = self.views.get(self.active)?.url().ok()?;
        if raw == self.location {
            return None;
        }
        committed_address(&raw).filter(|s| *s != self.location)
    }
    fn update_location(&mut self, field: &str, next: String) -> bool {
        let replace = field == self.location && field != next;
        self.location = next;
        replace
    }
    fn builder(&self) -> wry::WebViewBuilder<'static> {
        use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
        let builder = wry::WebViewBuilder::new()
            .with_incognito(true)
            .with_visible(false)
            .with_focused(false)
            .with_navigation_handler(|s| s.starts_with("https://") || s.starts_with("http://"))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false);
        // Share the environment only with a live page in this conversation.
        // Each tab still gets its own controller, page ID and navigation.
        match self.views.get(self.active) {
            Some(view) => builder.with_environment(view.environment()),
            None => builder,
        }
    }
}
#[cfg(windows)]
fn attach(view: wry::WebView, w: &Window, url: &str) -> anyhow::Result<wry::WebView> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use wry::WebViewExtWindows;
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(w)?.as_raw() else {
        anyhow::bail!("无法获取浏览器所在窗口");
    };
    view.reparent(raw.hwnd.get())?;
    view.load_url(url)?;
    Ok(view)
}

#[cfg(windows)]
#[derive(Default)]
struct WebPages {
    views: Vec<wry::WebView>,
    active: usize,
    address: String,
    location: String,
}
// Cache only a successfully applied placement of the active child. WebView2
// forwards visibility and size setters to HWND even on identical requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}
impl PageRect {
    fn from_bounds(bounds: Bounds<Pixels>, scale: f32) -> Option<Self> {
        let unit = |v: Pixels| (f32::from(v) * scale).round();
        let width = unit(bounds.size.width) as u32;
        let height = unit(bounds.size.height) as u32;
        (width > 0 && height > 0).then_some(Self {
            x: unit(bounds.origin.x) as i32,
            y: unit(bounds.origin.y) as i32,
            width,
            height,
        })
    }
}
#[derive(Default)]
struct Placement {
    rect: Option<PageRect>,
    shown: bool,
}
impl Placement {
    fn apply<E>(
        &mut self,
        target: Option<PageRect>,
        resize: impl FnOnce(PageRect) -> Result<(), E>,
        show: impl FnOnce(bool) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(next) = target.filter(|r| Some(*r) != self.rect) {
            resize(next)?;
            self.rect = Some(next);
        }
        if self.shown != target.is_some() {
            show(target.is_some())?;
            self.shown = target.is_some();
        }
        Ok(())
    }
}
pub struct Browser {
    #[cfg(windows)]
    snapshot_turn: Option<rust_ops_common::ids::MessageId>,
    pending: Option<String>,
    #[cfg(windows)]
    preparing: Option<Rc<()>>,
    #[cfg(windows)]
    ready: Option<PreparedTab>,
    #[cfg(windows)]
    location_signal: tokio::sync::watch::Sender<()>,
    #[cfg(windows)]
    location_watch: Option<gpui::Task<()>>,
    #[cfg(windows)]
    creation: Rc<tokio::sync::Mutex<()>>,
    placement: Placement,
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
    #[cfg(windows)]
    staging: Option<StagingWindow>,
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
            #[cfg(windows)]
            snapshot_turn: None,
            pending: None,
            #[cfg(windows)]
            preparing: None,
            #[cfg(windows)]
            ready: None,
            #[cfg(windows)]
            location_signal: tokio::sync::watch::channel(()).0,
            #[cfg(windows)]
            location_watch: None,
            #[cfg(windows)]
            creation: Default::default(),
            #[cfg(windows)]
            staging: None,
            placement: Default::default(),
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
                self.snapshot_turn = None;
                self.preparing = None;
                self.ready = None;
                self.pages = Default::default();
                self.placement = Placement::default();
            }
            self.pending = None;
            self.address.update(cx, |i, cx| i.reset_text(cx));
            self.error = None;
            self.bounds = None;
        }
        #[cfg(windows)]
        self.release_idle_host();
    }
    #[cfg(windows)]
    fn release_idle_host(&mut self) {
        if self.pages.views.is_empty() && self.sessions.values().all(|pages| pages.views.is_empty())
        {
            self.staging = None;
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
            self.snapshot_turn = None;
            self.preparing = None;
            self.ready = None;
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
            self.release_idle_host();
            let address = std::mem::take(&mut self.pages.address);
            self.address
                .update(cx, |input, cx| input.set_text(address, w, cx));
            self.sync_location(w, cx);
        }
        self.placement = Placement::default();
        self.pending = None;
        self.owner = session;
        self.visible = false;
        self.error = None;
        self.bounds = None;
    }
    #[cfg(windows)]
    fn watch_location(&mut self, w: &mut Window, cx: &mut Context<DesktopApp>) {
        if !self.visible || self.pages.views.is_empty() || self.pending.is_some() {
            self.location_watch = None;
            return;
        }
        if self.location_watch.is_some() {
            return;
        }
        let weak = cx.weak_entity();
        let mut changes = self.location_signal.subscribe();
        self.location_watch = Some(w.spawn(cx, async move |cx| loop {
            if cx
                .update(|w, cx| {
                    let _ = weak.update(cx, |app, cx| {
                        let b = &mut app.workspace.native.browser;
                        if b.visible && b.owner == app.chat.current_session && b.pending.is_none() {
                            b.sync_location(w, cx);
                        }
                    });
                })
                .is_err()
                || !next_location_check(&mut changes, cx.background_executor()).await
            {
                break;
            }
        }));
    }
    #[cfg(windows)]
    fn sync_location(&mut self, w: &mut Window, cx: &mut Context<DesktopApp>) {
        let Some(next) = self.pages.changed_location() else {
            return;
        };
        let field = self.address.read(cx).text();
        self.snapshot_turn = None;
        if self.pages.update_location(&field, next) {
            let location = self.pages.location.clone();
            self.address.update(cx, |i, cx| i.set_text(location, w, cx));
        }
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
    fn place(&mut self, scale: f32) {
        let Some(view) = self.pages.views.get(self.pages.active) else {
            return;
        };
        let target = self
            .visible_bounds()
            .and_then(|b| PageRect::from_bounds(b, scale));
        if let Err(e) = self.placement.apply(
            target,
            |rect| {
                view.set_bounds(wry::Rect {
                    position: wry::dpi::PhysicalPosition::new(rect.x, rect.y).into(),
                    size: wry::dpi::PhysicalSize::new(rect.width, rect.height).into(),
                })
            },
            |visible| view.set_visible(visible),
        ) {
            self.error = Some(format!("网页显示失败 · {e}"));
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
            .filter(|_| visible)
            .map(|menu| menu.width(w, self.palette()));
        let b = &mut self.workspace.native.browser;
        b.menu_width = menu_width;
        #[cfg(windows)]
        let entering_blank = visible
            && !b.visible
            && b.pages.views.is_empty()
            && b.pending.is_none()
            && b.ready.is_none();
        b.visible = visible;
        #[cfg(windows)]
        {
            b.place(w.scale_factor());
            b.watch_location(w, cx);
            if (self.aux_tab != AuxTab::Browser || !self.config.ui.right_panel_visible)
                && b.pending.is_none()
            {
                b.ready = None;
                b.preparing = None;
            } else if entering_blank {
                self.prepare_browser_tab(w, cx);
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
        b.pending = None;
        b.ready = None;
        b.preparing = None;
        b.snapshot_turn = None;
        cx.notify();
        if index >= b.pages.views.len() {
            return;
        }
        let _ = b.pages.views[b.pages.active].set_visible(false);
        b.placement = Placement::default();
        if close {
            b.pages.views.remove(index);
            b.release_idle_host();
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
            .and_then(|s| committed_address(&s))
            .unwrap_or_default();
        b.pages.location.clone_from(&url);
        b.address.update(cx, |i, cx| i.set_text(url, w, cx));
        cx.notify();
    }
    pub(crate) fn browse(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.config.ui.right_panel_visible && self.aux_tab == AuxTab::Browser {
            self.navigate_browser(false, w, cx)
        }
    }
    fn navigate_browser(&mut self, new_page: bool, w: &mut Window, cx: &mut Context<Self>) {
        let b = &mut self.workspace.native.browser;
        #[cfg(windows)]
        {
            b.snapshot_turn = None;
        }
        let field = b.address.read(cx).text();
        // Only relative navigation needs a synchronous read from the active controller.
        // Use the actual page even if the address field currently contains a draft.
        #[cfg(windows)]
        let base = if field.trim_start().starts_with(['/', '?', '#']) {
            b.pages
                .views
                .get(b.pages.active)
                .and_then(|v| v.url().ok())
                .and_then(|s| committed_address(&s))
        } else {
            None
        };
        #[cfg(not(windows))]
        let base: Option<String> = None;
        let Some(url) = navigation_url(&field, base.as_deref().unwrap_or_default()) else {
            b.pending = None;
            b.error = Some("请输入不含登录凭据的 HTTP 或 HTTPS 地址".into());
            cx.notify();
            return;
        };
        #[cfg(windows)]
        {
            if b.pending.as_deref() == Some(url.as_str()) {
                return;
            }
            if url != field {
                b.address.update(cx, |i, cx| i.set_text(url.clone(), w, cx));
            }
            b.pages.location.clone_from(&url);
            if let Some(view) = b.pages.views.get(b.pages.active).filter(|_| !new_page) {
                b.pending = None;
                b.error = view
                    .load_url(&url)
                    .err()
                    .map(|e| format!("网页加载失败 · {e}"));
            } else {
                b.pending = Some(url);
                b.error = None;
                self.prepare_browser_tab(w, cx);
            }
        }
        cx.notify()
    }

    #[cfg(windows)]
    fn prepare_browser_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let b = &mut self.workspace.native.browser;
        if let Some(prepared) = b.ready.take() {
            self.attach_browser_tab(prepared, w, cx);
            return;
        }
        if b.preparing.is_some() {
            return;
        }
        let Some(platform) = cx.try_global::<BrowserHost>() else {
            if b.pending.take().is_some() {
                b.error = Some("浏览器暂不可用，请重新打开。".into());
                cx.notify();
            }
            return;
        };
        let host = BrowserHost(platform.0.clone());
        let handle = w.window_handle();
        let ticket = Rc::new(());
        let creation = b.creation.clone();
        let signal = b.location_signal.clone();
        b.preparing = Some(ticket.clone());
        let weak = cx.weak_entity();
        w.spawn(cx, async move |cx| {
            // A quick submit during warm-up shares the controller being created.
            // The most recent explicit address wins; closing or changing sessions invalidates it.
            let _guard = creation.lock().await;
            let current =
                |b: &Browser| b.preparing.as_ref().is_some_and(|t| Rc::ptr_eq(t, &ticket));
            let Ok(Some((staging, builder))) = cx.update(|_, cx| {
                let app = weak.upgrade()?;
                let b = &app.read(cx).workspace.native.browser;
                current(b).then(|| (b.staging.clone(), b.pages.builder()))
            }) else {
                return;
            };
            let builder = observe_location(builder, signal);
            let result = creation::schedule(move || host.prepare(handle, staging, builder)).await;
            let _ = cx.update(|w, cx| {
                let _ = weak.update(cx, |app, cx| {
                    let b = &mut app.workspace.native.browser;
                    if !current(b) {
                        return;
                    }
                    b.preparing = None;
                    match result {
                        Ok((host, view)) => {
                            let prepared = PreparedTab { view, host };
                            if b.pending.is_some() {
                                app.attach_browser_tab(prepared, w, cx);
                            } else {
                                b.ready = Some(prepared);
                            }
                        }
                        Err(error) if b.pending.take().is_some() => {
                            b.error = Some(format!("网页加载失败 · {error}"));
                            cx.notify();
                        }
                        Err(_) => {} // An unused warm-up can retry on explicit submit.
                    }
                });
            });
        })
        .detach();
    }

    #[cfg(windows)]
    fn attach_browser_tab(
        &mut self,
        prepared: PreparedTab,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = &mut self.workspace.native.browser;
        let Some(url) = b.pending.take() else {
            return;
        };
        let PreparedTab { view, host } = prepared;
        match attach(view, w, &url) {
            Ok(view) => {
                b.staging = Some(host);
                if let Some(old) = b.pages.views.get(b.pages.active) {
                    let _ = old.set_visible(false);
                }
                b.placement = Placement::default();
                b.pages.active = b.pages.views.len();
                b.pages.views.push(view);
            }
            Err(e) => b.error = Some(format!("网页加载失败 · {e}")),
        }
        cx.notify();
    }

    pub(crate) fn browser_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let browser = &self.workspace.native.browser;
        let l = self.lang();
        let weak = cx.weak_entity();
        let previous = browser.bounds;
        let owner = browser.owner;
        #[cfg(windows)]
        let has_page = !browser.pages.views.is_empty();
        #[cfg(not(windows))]
        let has_page = false;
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
                        address_field(&browser.address, cx)
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(28.))
                            .rounded(px(6.))
                            .bg(p.hover)
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .child(browser.address.clone()),
                    )
                    .when(has_page, |row| {
                        row.child(
                            rust_ops_ui::widgets::icon_button(&p)
                                .id("web-quote")
                                .size(px(28.))
                                .px(px(0.))
                                .justify_center()
                                .rounded(px(6.))
                                .aria_label(l.pick("引用网页摘要", "Quote page excerpt"))
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    l.pick(
                                        "引用网页摘要和错误到草稿",
                                        "Quote page excerpt and errors in draft",
                                    ),
                                ))
                                .child(rust_ops_ui::icons::Icon::Quote.tinted(14., p.fg_muted))
                                .on_click(
                                    cx.listener(|a, _: &ClickEvent, w, cx| a.quote_browser(w, cx)),
                                ),
                        )
                        .child(
                            rust_ops_ui::widgets::icon_button(&p)
                                .id("refresh-web")
                                .size(px(28.))
                                .px(px(0.))
                                .justify_center()
                                .rounded(px(6.))
                                .aria_label(l.pick("刷新网页", "Reload page"))
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    l.pick("刷新网页", "Reload page"),
                                ))
                                .child(rust_ops_ui::icons::Icon::Refresh.tinted(14., p.fg_muted))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    #[cfg(windows)]
                                    {
                                        let b = &mut a.workspace.native.browser;
                                        b.snapshot_turn = None;
                                        if let Some(view) = b.pages.views.get(b.pages.active) {
                                            b.error = view
                                                .reload()
                                                .err()
                                                .map(|e| format!("刷新失败 · {e}"));
                                            cx.notify();
                                        }
                                    }
                                })),
                        )
                    })
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("go-url")
                            .h(px(28.))
                            .w(p.text(44.) + px(8.))
                            .flex_none()
                            .justify_center()
                            .px(px(0.))
                            .py(px(0.))
                            .rounded(px(6.))
                            .map(|button| {
                                if browser.pending.is_some() {
                                    button
                                        .aria_label(l.pick("正在打开网页", "Opening page"))
                                        .child(crate::gpui_chat::activity(
                                            &p,
                                            !self.motion_enabled(cx),
                                        ))
                                } else {
                                    button.child(l.pick("打开", "Open"))
                                }
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.browse(w, cx))),
                    )
                    .when(has_page, |row| {
                        row.child(
                            rust_ops_ui::widgets::icon_button(&p)
                                .id("end-web")
                                .size(px(28.))
                                .px(px(0.))
                                .justify_center()
                                .rounded(px(6.))
                                .aria_label(l.pick("关闭页面", "Close page"))
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    l.pick("关闭页面", "Close page"),
                                ))
                                .child(rust_ops_ui::icons::Icon::Close.tinted(14., p.fg_muted))
                                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                    a.close_browser_page(w, cx);
                                })),
                        )
                    }),
            )
            .when_some(browser.error.clone(), |el, s| {
                el.child(div().text_color(p.danger).child(s))
            })
            .child(
                canvas(
                    move |bounds, w, cx| {
                        if previous == Some(bounds) {
                            return;
                        }
                        let scale = w.scale_factor();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |app, _| {
                                let b = &mut app.workspace.native.browser;
                                if b.owner != owner {
                                    return;
                                }
                                b.bounds = Some(bounds);
                                #[cfg(windows)]
                                b.place(scale);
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
    fn address_paths_stay_on_the_current_origin() {
        let base = "https://example.org:8443/old?a=1";
        assert_eq!(
            navigation_url("/docs?q=2#install", base).as_deref(),
            Some("https://example.org:8443/docs?q=2#install")
        );
        assert_eq!(navigation_url("#faq", base).unwrap(), format!("{base}#faq"));
        assert_eq!(
            navigation_url("?page=2", base).as_deref(),
            Some("https://example.org:8443/old?page=2")
        );
        assert!(navigation_url("//other.example", base).is_none());
        assert!(navigation_url("/etc/nginx", "").is_none());
        assert!(http_url("/etc/nginx").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn redirects_preserve_unsent_edits_and_exclude_non_web_sources() {
        let mut pages = super::WebPages::default();
        assert!(pages.update_location("", "https://example.org/".into()));
        assert!(pages.update_location("https://example.org/", "https://example.org/docs".into()));
        assert!(!pages.update_location("draft.example", "https://example.org/docs/".into()));
        for s in [
            "about:blank",
            "edge://settings",
            "file:///etc",
            "https://user:pwd@example.org",
        ] {
            assert!(super::committed_address(s).is_none());
        }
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

#[test]
fn browser_layout_only_crosses_the_native_boundary_on_change() {
    let mut p = Placement::default();
    let rect = PageRect {
        x: 10,
        y: 50,
        width: 500,
        height: 800,
    };
    let mut sizes = Vec::new();
    let mut visible = Vec::new();
    for target in [
        Some(rect),
        Some(rect),
        Some(PageRect { width: 420, ..rect }),
        None,
        None,
        Some(rect),
    ] {
        p.apply(
            target,
            |r| {
                sizes.push(r.width);
                Ok::<_, ()>(())
            },
            |v| {
                visible.push(v);
                Ok(())
            },
        )
        .unwrap();
    }
    assert_eq!(sizes, [500, 420, 500]);
    assert_eq!(visible, [true, false, true]);
    let mut other = Placement::default();
    assert!(other
        .apply(
            Some(rect),
            |_| Err(()),
            |_| panic!("cannot show without bounds")
        )
        .is_err());
    assert!(other.rect.is_none() && !other.shown);
    assert!(PageRect::from_bounds(Bounds::default(), 1.5).is_none());
}
