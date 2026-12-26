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
    let display = cx
        .displays()
        .into_iter()
        .find(|d| d.bounds().contains(&bounds.center()))
        .or_else(|| cx.primary_display());
    let bounds = display
        .as_ref()
        .map_or(bounds, |d| fit_window(bounds, d.visible_bounds()));
    WindowOptions {
        window_bounds: Some(if state.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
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

// Restore on the saved monitor, or return to the primary display if it was
// removed. Keep room for the native resize frame outside GPUI's client area.
fn fit_window(mut bounds: Bounds<Pixels>, work: Bounds<Pixels>) -> Bounds<Pixels> {
    if work.size.width <= px(0.) || work.size.height <= px(0.) {
        return bounds;
    }
    let axis = |start: Pixels, span: Pixels, position: Pixels, length: Pixels, min: f32| {
        let edge = px(8.).min(((span - px(min)) * 0.5).max(px(0.)));
        let room = span - edge - edge;
        let length = length.min(room);
        (
            (position - start - edge).clamp(px(0.), room - length) + start + edge,
            length,
        )
    };
    (bounds.origin.x, bounds.size.width) = axis(
        work.left(),
        work.size.width,
        bounds.left(),
        bounds.size.width,
        MIN_WIDTH,
    );
    (bounds.origin.y, bounds.size.height) = axis(
        work.top(),
        work.size.height,
        bounds.top(),
        bounds.size.height,
        MIN_HEIGHT,
    );
    bounds
}

// window.bounds() combines the current outer origin with the client size.
// Only window_bounds() gives the inverse of GPUI's Windows placement logic.
pub(crate) fn restore_state(placement: WindowBounds, previous: &WindowState) -> WindowState {
    let (bounds, maximized) = match placement {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Fullscreen(b) => (b, previous.maximized),
    };
    let mut state = state_from_bounds(bounds, previous);
    state.maximized = maximized;
    state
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
    fn restore_inside_work_area_without_drift_or_loss_of_negative_monitor_coordinates() {
        let work = Bounds::new(point(px(-1920.), px(0.)), size(px(1920.), px(1040.)));
        let last = Bounds::new(point(px(-1720.), px(-12.)), size(px(1536.), px(1080.)));
        let fit = fit_window(last, work);
        assert_eq!(fit.left(), last.left());
        assert!(fit.top() >= work.top() && fit.bottom() <= work.bottom());
        assert_eq!(fit_window(fit, work), fit);
        let maximized = restore_state(WindowBounds::Maximized(fit), &WindowState::default());
        assert!(maximized.maximized);
        let normal = restore_state(WindowBounds::Windowed(fit), &maximized);
        assert!(!normal.maximized);
        assert_eq!(normal.position, maximized.position);
    }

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
