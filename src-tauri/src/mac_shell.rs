//! AppKit only runs on the main queue. One controller lives for the main window's lifetime.
use std::{
    ffi::{c_char, c_void, CStr, CString},
    sync::OnceLock,
};
use tauri::{Emitter, EventTarget, Manager, Webview};

static MAIN: OnceLock<tauri::AppHandle> = OnceLock::new();
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn ops_install(window: *mut c_void, callback: extern "C" fn(*const c_char)) -> bool;
    fn ops_web_sheet(web: *mut c_void, payload: *const c_char) -> bool;
    fn ops_update(payload: *const c_char) -> bool;
}

// BrowserPane adds a child to the main window. Tauri can no longer extract
// WebviewWindow then, and checking only the parent would also admit the child.
fn is_main(view: &Webview) -> bool {
    view.label() == "main" && view.window_ref().label() == "main"
}

fn send_action(app: &tauri::AppHandle, message: &str) {
    let _ = app.emit_to(EventTarget::webview("main"), "ops-mac-action", message);
}

extern "C" fn event(raw: *const c_char) {
    if raw.is_null() {
        return;
    }
    // The NSString behind this UTF8String stays alive for this callback.
    let Ok(message) = unsafe { CStr::from_ptr(raw) }.to_str() else {
        return;
    };
    let Some(app) = MAIN.get() else { return };
    if message == "quit" {
        app.exit(0);
        return;
    }
    if message == "show" {
        crate::tray::show_main(app);
        return;
    }
    send_action(app, message);
}

pub fn install(app: &tauri::App) -> bool {
    let Some(main) = app.get_window("main") else {
        return false;
    };
    let Ok(handle) = main.ns_window() else {
        return false;
    };
    if MAIN.set(app.handle().clone()).is_err() {
        return false;
    }
    // Tauri setup runs on the main thread and owns this NSWindow.
    unsafe { ops_install(handle, event) }
}

// Use the verified caller's WebView, not the first WKWebView in the
// NSWindow (which may be a remote browser or preview).
pub(crate) async fn web_sheet(view: Webview, payload: serde_json::Value) -> Result<bool, String> {
    let request = CString::new(payload.to_string()).map_err(|e| e.to_string())?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    view.with_webview(move |platform| {
        let _ = tx.send(unsafe { ops_web_sheet(platform.inner(), request.as_ptr()) });
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn mac_ui(view: Webview, payload: serde_json::Value) -> Result<bool, String> {
    if !is_main(&view) {
        return Err("main window only".into());
    }
    if payload["kind"] == "webSheet" {
        return web_sheet(view, payload).await;
    }
    let request = CString::new(payload.to_string()).map_err(|e| e.to_string())?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    view.run_on_main_thread(move || {
        // No native code retains the pointer beyond this synchronous call.
        let _ = tx.send(unsafe { ops_update(request.as_ptr()) });
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())
}

// Launch Services may deliver a URL before React registers its listener.
// Keep a small, transient queue and only allow the main webview to drain it.
static LINKS: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

pub fn open_links(app: &tauri::AppHandle, urls: &[tauri::Url]) {
    let Some(url) = urls.iter().find(|url| {
        url.scheme() == "blsops"
            && matches!(url.host_str(), Some("server" | "db"))
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path().len() > 1
            && !url.path()[1..].contains('/')
            && url.as_str().len() <= 1024
    }) else {
        return;
    };
    if let Ok(mut queue) = LINKS.lock() {
        if !queue.is_empty() {
            return;
        }
        queue.push_back(url.to_string());
    }
    crate::tray::show_main(app);
    send_action(app, "links");
}

#[tauri::command]
pub fn mac_next_link(view: Webview) -> Option<String> {
    if !is_main(&view) {
        return None;
    }
    LINKS.lock().ok()?.pop_front()
}
