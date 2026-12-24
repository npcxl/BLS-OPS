//! Windows 主窗口的首次显示与 WebView2 尺寸同步。
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, PhysicalPosition, Rect, Webview, Window, WindowEvent};

const MAIN: &str = "main";
static FIRST_SHOW_PENDING: AtomicBool = AtomicBool::new(true);

pub fn prepare(app: &AppHandle) {
    if let Some(view) = app.get_webview(MAIN) {
        // Tauri 的多 WebView 模式把 main 也当作子视图，自动缩放会跟随
        // WM_SIZE 的最小化尺寸。只接管 main，保留内置浏览器自己的定位。
        if let Err(error) = view.set_auto_resize(false) {
            eprintln!("[main] cannot disable WebView auto resize: {error}");
        }
        fit(&view.window(), &view);
    }

    // 前端加载失败或 IPC 被中断也不能一直隐藏。正常启动由首帧通知立即显示。
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(6)).await;
        if FIRST_SHOW_PENDING.load(Ordering::Acquire) {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(view) = handle.get_webview(MAIN) {
                    reveal(&view);
                }
            });
        }
    });
}

fn fit(window: &Window, view: &Webview) {
    // 直接取当前客户区的物理尺寸，不能重放还原前排队的旧尺寸或再乘一次 DPI。
    if window.is_minimized().unwrap_or(true) {
        return;
    }
    let Ok(size) = window.inner_size() else {
        return;
    };
    if size.width == 0 || size.height == 0 || view.size().ok() == Some(size) {
        return;
    }
    if let Err(error) = view.set_bounds(Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: size.into(),
    }) {
        eprintln!("[main] cannot fit WebView: {error}");
    }
}

fn reveal(view: &Webview) {
    if !FIRST_SHOW_PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    let window = view.window();
    if window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    fit(&window, view);
    if let Err(error) = window.show() {
        FIRST_SHOW_PENDING.store(true, Ordering::Release);
        eprintln!("[main] cannot show window: {error}");
        return;
    }
    let _ = window.set_focus();
}

#[tauri::command]
pub fn windows_main_ready(view: Webview) {
    if view.label() == MAIN && view.window().label() == MAIN {
        reveal(&view);
    }
}

pub fn on_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    match event {
        // 用户可能已通过托盘提前打开并主动收起，不能再由兜底计时器打开。
        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
            FIRST_SHOW_PENDING.store(false, Ordering::Release);
        }
        WindowEvent::Resized(_)
        | WindowEvent::ScaleFactorChanged { .. }
        | WindowEvent::Focused(true) => {
            if let Some(view) = window.app_handle().get_webview(MAIN) {
                fit(window, &view);
            }
        }
        _ => {}
    }
}
