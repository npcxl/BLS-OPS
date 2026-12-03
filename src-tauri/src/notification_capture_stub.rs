//! 非 Windows 平台的 `notification_capture` 空实现。
//!
//! 玻璃通知的实时画面来自 Windows Graphics Capture（WGC），macOS / Linux 上
//! 没有对应能力。`desktop_notification` 的几何、排队、审批逻辑是跨平台的，
//! 只有"采集一帧桌面纹理"这一步是 Windows 专属。
//!
//! 因此这里保留与 [`crate::notification_capture`] **完全一致的公开符号**：
//! 采集永不启动，`latest_frame` 恒为 `None`，前端拿不到帧时退回主题底色
//! （见 `desktop_notification` 的降级说明）。

use std::sync::Arc;

use tauri::AppHandle;

/// 目标刷新率（与 Windows 实现保持一致，仅用于前端节流）。
pub const TARGET_INTERVAL_MS: u64 = 33;

/// 一帧就绪时发给前端的轻量事件。
pub const FRAME_EVENT: &str = "desktop-notification:frame";

/// 一个槽要裁的区域（全部是物理像素，坐标是虚拟桌面）。
#[derive(Debug, Clone)]
pub struct CaptureTarget {
    pub label: String,
    /// 该槽当前的通知 id：前端按它判断帧是不是属于本条通知。
    pub notification_id: String,
    /// 显示器左上角在虚拟桌面里的坐标。
    pub monitor_x: i32,
    pub monitor_y: i32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// 裁剪后缩到这个尺寸（CSS 像素），前端 canvas 直接用它。
    pub out_width: u32,
    pub out_height: u32,
}

/// 一个槽的最新一帧（RGBA）。非 Windows 上永远不会产生。
#[derive(Debug, Clone)]
pub struct SlotFrame {
    pub seq: u64,
    pub notification_id: String,
    pub geometry: (i32, i32, u32, u32),
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

pub fn set_app_handle(_app: AppHandle) {}

pub fn set_targets(_targets: Vec<CaptureTarget>) {}

pub fn latest_frame(_label: &str) -> Option<SlotFrame> {
    None
}

pub fn clear_frame(_label: &str) {}

pub fn stop() {}

pub fn ensure_started(
    _monitor_name: &str,
    _monitor_x: i32,
    _monitor_y: i32,
    _scale: f64,
    _kick_if_idle: bool,
) {
}

pub fn debug_texture(_step: u32) {}
