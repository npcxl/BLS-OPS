use serde::Serialize;
use tauri::webview::PlatformWebview;

use crate::ops_error::OpsResult;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserHistoryState {
    can_go_back: bool,
    can_go_forward: bool,
}

#[cfg(windows)]
pub fn read(platform: PlatformWebview) -> OpsResult<BrowserHistoryState> {
    use crate::ops_error::OpsError;

    // with_webview runs this on the owner thread for the WebView2 controller.
    unsafe {
        let webview = platform
            .controller()
            .CoreWebView2()
            .map_err(|error| OpsError::from_stage("io", error))?;
        let mut back = Default::default();
        let mut forward = Default::default();
        webview
            .CanGoBack(&mut back)
            .and_then(|_| webview.CanGoForward(&mut forward))
            .map_err(|error| OpsError::from_stage("io", error))?;
        Ok(BrowserHistoryState {
            can_go_back: back.as_bool(),
            can_go_forward: forward.as_bool(),
        })
    }
}

#[cfg(target_os = "macos")]
pub fn read(platform: PlatformWebview) -> OpsResult<BrowserHistoryState> {
    use objc2::{
        msg_send,
        runtime::{AnyObject, Bool},
    };

    // Tauri exposes the WKWebView pointer here. The callback runs on the UI thread.
    let webview = platform.inner().cast::<AnyObject>();
    unsafe {
        let back: Bool = msg_send![webview, canGoBack];
        let forward: Bool = msg_send![webview, canGoForward];
        Ok(BrowserHistoryState {
            can_go_back: back.as_bool(),
            can_go_forward: forward.as_bool(),
        })
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn read(_platform: PlatformWebview) -> OpsResult<BrowserHistoryState> {
    Ok(BrowserHistoryState {
        can_go_back: true,
        can_go_forward: true,
    })
}
