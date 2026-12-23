//! AppKit only runs on the main queue. One controller lives for the main window's lifetime.
use std::{
    ffi::{c_char, c_void, CStr, CString},
    sync::OnceLock,
};
use tauri::{Emitter, Manager, WebviewWindow};

static MAIN: OnceLock<tauri::AppHandle> = OnceLock::new();
extern "C" {
    fn ops_install(window: *mut c_void, callback: extern "C" fn(*const c_char)) -> bool;
    fn ops_update(payload: *const c_char) -> bool;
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
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.emit("ops-mac-action", message);
    }
}

pub fn install(app: &tauri::App) -> bool {
    let Some(main) = app.get_webview_window("main") else {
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

#[tauri::command]
pub async fn mac_ui(window: WebviewWindow, payload: serde_json::Value) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("main window only".into());
    }
    let request = CString::new(payload.to_string()).map_err(|e| e.to_string())?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .run_on_main_thread(move || {
            // No native code retains the pointer beyond this synchronous call.
            let _ = tx.send(unsafe { ops_update(request.as_ptr()) });
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())
}
