//! Platform helpers and GPUI window options for Rust-OPS.

use gpui::{
    point, px, size, App, Bounds, Pixels, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions,
};

use crate::config::{WindowState, MAX_HEIGHT, MAX_WIDTH, MIN_HEIGHT, MIN_WIDTH};

/// Native window title.
pub const WINDOW_TITLE: &str = "BLS-OPS · Windows";
/// Application identifier used for taskbar grouping and window hints.
pub const APP_ID: &str = "com.npcxl.blsops.native.windows";

/// Short human-readable platform description for diagnostics and the status bar.
pub fn platform_summary() -> String {
    if cfg!(target_os = "windows") {
        format!("Windows ({})", std::env::consts::ARCH)
    } else if cfg!(target_os = "macos") {
        format!("macOS ({})", std::env::consts::ARCH)
    } else {
        format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
    }
}

/// Applies platform-specific process setup before the window is created.
pub fn configure_platform() {
    #[cfg(target_os = "windows")]
    {
        // GPUI renders through DirectX 11 on Windows and enables per-monitor
        // DPI awareness for the process.
    }
    #[cfg(target_os = "macos")]
    {
        // GPUI renders through Metal on macOS and drives the native NSApplication
        // lifecycle including Retina scaling.
    }
}

fn titlebar_options() -> TitlebarOptions {
    TitlebarOptions {
        title: Some(SharedString::from(WINDOW_TITLE)),
        appears_transparent: cfg!(any(target_os = "windows", target_os = "macos")),
        traffic_light_position: cfg!(target_os = "macos").then(|| point(px(14.), px(13.))),
    }
}

/// Builds GPUI window options from persisted geometry.
pub fn window_options(state: &WindowState, cx: &mut App) -> WindowOptions {
    let state = state.clone().sanitize();
    let window_size = size(px(state.width), px(state.height));
    let bounds = match state.position {
        Some([x, y]) => Bounds::new(point(px(x), px(y)), window_size),
        None => Bounds::centered(None, window_size, cx),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(titlebar_options()),
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        focus: true,
        show: true,
        is_resizable: true,
        is_minimizable: true,
        app_id: Some(APP_ID.to_owned()),
        ..Default::default()
    }
}

/// Converts live GPUI bounds into persisted window state, keeping the
/// previous geometry when the bounds are invalid.
pub fn state_from_bounds(bounds: Bounds<Pixels>, previous: &WindowState) -> WindowState {
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();
    let x: f32 = bounds.origin.x.into();
    let y: f32 = bounds.origin.y.into();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return previous.clone();
    }
    WindowState {
        width: width.clamp(MIN_WIDTH, MAX_WIDTH),
        height: height.clamp(MIN_HEIGHT, MAX_HEIGHT),
        position: if x.is_finite() && y.is_finite() {
            Some([
                x.clamp(-100_000.0, 100_000.0),
                y.clamp(-100_000.0, 100_000.0),
            ])
        } else {
            previous.position
        },
        maximized: previous.maximized,
    }
    .sanitize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrated_titlebar_keeps_the_window_name_and_native_mac_controls() {
        let chrome = titlebar_options();
        assert_eq!(chrome.title.as_deref(), Some(WINDOW_TITLE));
        assert_eq!(
            chrome.appears_transparent,
            cfg!(any(target_os = "windows", target_os = "macos"))
        );
        assert_eq!(
            chrome.traffic_light_position.is_some(),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn bounds_convert_to_sanitized_state() {
        let previous = WindowState::default();
        let bounds = Bounds::new(point(px(100.0), px(80.0)), size(px(1400.0), px(900.0)));
        let state = state_from_bounds(bounds, &previous);
        assert_eq!(state.width, 1400.0);
        assert_eq!(state.height, 900.0);
        assert_eq!(state.position, Some([100.0, 80.0]));

        let invalid = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(0.0)));
        assert_eq!(state_from_bounds(invalid, &previous), previous);
    }
}
