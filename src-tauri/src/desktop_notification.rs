//! 桌面通知首次推送时创建一个轻量窗口，所有通知排队复用。
//! 待确认操作优先于限时消息，后台运行等常驻提示让出窗口后可恢复。
//! macOS 继续走系统通知。
//!
//! # 材质
//!
//! GlassSurface 需要一张**纹理**才能折射。这里不再用静态截图，而是交给
//! [`crate::notification_capture`]：WGC 持续采集显示器，按每个窗口的物理
//! 矩形裁剪出各自那块桌面，15 FPS 更新。前端用 canvas 当纹理源，
//! `desktop_notification_frame` 以二进制响应拉取。
//!
//! 帧是实时的，所以窗口移动/补位/换屏都不存在"旧图错位"：裁剪目标跟着几何
//! 更新，下一帧就是新位置。没有帧（采集未就绪 / 失败）时卡片保持主题底色。
//!
//! 通知窗口创建时设置了 `WDA_EXCLUDEFROMCAPTURE`：WGC 的帧里不应出现通知
//! 自己。这一点需要在真机上验证（见验收步骤）。
//!
//! # macOS 原生通知
//!
//! macOS 端不创建浮窗池，直接交由 macOS 系统通知中心（`osascript` →
//! `display notification`）投递，完全不触碰 Windows 端的浮窗逻辑。

#![cfg_attr(target_os = "macos", allow(dead_code, unused_imports))]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::desktop_surface;
use crate::notification_capture as capture;

pub const LABEL_PREFIX: &str = "desktop-notification";

/// 同时可见的通知上限，同时也是窗口池的大小。
const MAX_VISIBLE: usize = 1;
/// 排队等待上限：防止后台风暴时无界堆积，超出后丢弃最旧一条。
const MAX_QUEUE: usize = 32;
/// 排队等待超过这个时长就不再显示：前后台切换 / 审批处理完之后补显旧结果
/// 只会让用户以为"又发生了一次"。
const QUEUE_MAX_AGE: Duration = Duration::from_secs(20);
/// 卡片宽度（CSS 像素），与前端卡片的 `w-[360px]` 一致。
const PANEL_WIDTH: f64 = 360.0;
/// 距工作区右边/底边的间距（CSS 像素）。
const SCREEN_MARGIN: f64 = 16.0;
/// 卡片之间的空隙（CSS 像素）：留空即桌面，可以点到下面的窗口。
const CARD_GAP: f64 = 8.0;
/// 前端还没测出内容高度时的占位高度（CSS 像素）。
const ESTIMATED_HEIGHT: f64 = 96.0;
/// 单张卡片高度上限（CSS 像素）。
const MAX_CARD_HEIGHT: f64 = 720.0;
/// 补位动画时长（毫秒）。与前端 200ms 的进出场同量级。
const MOVE_DURATION_MS: f64 = 200.0;
/// 补位动画帧间隔（约 60 fps）。
const MOVE_FRAME_MS: u64 = 16;

/// 系统是否开启了"减少动画"：位置直接更新，不做补位补间。
static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
/// 补位动画代数：连续增删时旧的补间自行退出，新的从窗口当前位置接着算。
static MOVE_EPOCH: AtomicU64 = AtomicU64::new(1);

/// 一次补位：从窗口**当前**几何平滑移到布局目标。
struct MovePlan {
    index: usize,
    label: String,
    from: PresentGeometry,
    to: PresentGeometry,
    /// 生成这次补位时的布局版本：迟到的帧不再写状态。
    version: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPayload {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub meta: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
    /// info / success / warning / danger：只做文字强调，不影响材质。
    #[serde(default)]
    pub tone: Option<String>,
    /// 停留时长（毫秒）；`None` 用前端默认值，`0` 表示常驻。
    #[serde(default)]
    pub duration_ms: Option<u64>,
    /// 常驻通知使用实色底，避免常驻桌面采集与 WebGL 渲染。
    #[serde(default)]
    pub solid: bool,
    #[serde(default)]
    pub dismiss_label: Option<String>,
    /// 点击通知时主窗口要执行的动作，Rust 不解释、原样透传。
    #[serde(default)]
    pub action: Option<serde_json::Value>,
    /// 通知里的操作按钮（审批用）：`key` 由主窗口解释，Rust 只负责转回去。
    #[serde(default)]
    pub buttons: Vec<NotificationButton>,
}

/// 通知上的一个按钮：点下去把 `key` 转给主窗口。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationButton {
    pub key: String,
    pub label: String,
}

/// 一次提交的窗口几何（物理像素）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresentGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

struct Slot {
    label: String,
    notification: Option<NotificationPayload>,
    /// 卡片高度（CSS 像素），由前端测量后上报。
    height: f64,
    /// 前端是否已经测量并上报过本条通知的真实高度。
    ///
    /// 未测量前绝不能被其他槽的 `commit()` 提前按占位高度（96px）显示出来，
    /// 否则卡片会被裁切、队列补位还会触发一段错位动画。
    measured: bool,
    visible: bool,
    geometry: Option<PresentGeometry>,
    /**
     * 布局版本：每次 commit 处理到这个槽就 +1。
     *
     * 原生调用都在锁外执行，回来时布局可能已经被下一次增删改过；只把结果
     * 写回**同一版本**的槽，迟到的移动/隐藏不会覆盖新状态。
     */
    version: u64,
}

struct NotificationManager {
    slots: Vec<Slot>,
    /// 等待空槽的通知 + 入队时刻：排太久的旧结果不再补显。
    queue: VecDeque<(Instant, NotificationPayload)>,
    /// 可见通知的槽序号，**从新到旧**（index 0 = 最新 = 最底部）。
    order: Vec<usize>,
}

impl NotificationManager {
    fn new(labels: Vec<String>) -> Self {
        Self {
            slots: labels
                .into_iter()
                .map(|label| Slot {
                    label,
                    notification: None,
                    height: ESTIMATED_HEIGHT,
                    measured: false,
                    visible: false,
                    geometry: None,
                    version: 0,
                })
                .collect(),
            queue: VecDeque::new(),
            order: Vec::new(),
        }
    }

    fn priority(payload: &NotificationPayload) -> u8 {
        if !payload.buttons.is_empty() || payload.id.starts_with("extreme-approval-") {
            2
        } else if payload.duration_ms == Some(0) {
            0
        } else {
            1
        }
    }

    fn enqueue(&mut self, now: Instant, payload: NotificationPayload) {
        let priority = Self::priority(&payload);
        // 同级先进先出。常驻提醒由来源显式撤销，不能在排队期间静默过期。
        let pos = self
            .queue
            .iter()
            .position(|(_, item)| Self::priority(item) < priority)
            .unwrap_or(self.queue.len());
        self.queue.insert(pos, (now, payload));
        if self.queue.len() > MAX_QUEUE {
            let lowest = Self::priority(&self.queue.back().unwrap().1);
            if let Some(oldest) = self
                .queue
                .iter()
                .position(|(_, item)| Self::priority(item) == lowest)
            {
                self.queue.remove(oldest);
            }
        }
    }

    fn prune(&mut self, now: Instant) {
        self.queue.retain(|(at, item)| {
            item.duration_ms == Some(0) || now.saturating_duration_since(*at) <= QUEUE_MAX_AGE
        });
    }

    fn assign(&mut self, payload: NotificationPayload) -> (String, NotificationPayload) {
        let slot = &mut self.slots[0];
        slot.notification = Some(payload.clone());
        slot.height = ESTIMATED_HEIGHT;
        slot.measured = false;
        slot.visible = false;
        slot.geometry = None;
        slot.version += 1;
        self.order.clear();
        self.order.push(0);
        (slot.label.clone(), payload)
    }

    fn push_payload(
        &mut self,
        mut payload: NotificationPayload,
        now: Instant,
    ) -> Option<(String, NotificationPayload)> {
        self.prune(now);
        self.queue.retain(|(_, queued)| queued.id != payload.id);
        if let Some(current) = &self.slots[0].notification {
            if current.id == payload.id {
                // 同一审批的状态变化保留原材质、窗口位置与测高结果。
                payload.solid = current.solid;
                let slot = &mut self.slots[0];
                slot.notification = Some(payload.clone());
                return Some((slot.label.clone(), payload));
            }
            if Self::priority(&payload) <= Self::priority(current) {
                self.enqueue(now, payload);
                return None;
            }
            // 只恢复常驻提示，已经显示过的限时提示不重复播放。
            if current.duration_ms == Some(0) {
                self.enqueue(now, current.clone());
            }
        }
        Some(self.assign(payload))
    }

    fn dismiss_id(
        &mut self,
        id: &str,
        now: Instant,
    ) -> (Option<String>, Option<(String, NotificationPayload)>) {
        self.queue.retain(|(_, queued)| queued.id != id);
        let slot = &mut self.slots[0];
        if slot.notification.as_ref().map(|p| p.id.as_str()) != Some(id) {
            return (None, None);
        }
        let label = slot.label.clone();
        slot.notification = None;
        slot.measured = false;
        slot.visible = false;
        slot.geometry = None;
        slot.version += 1;
        self.order.clear();
        self.prune(now);
        let next = self
            .queue
            .pop_front()
            .map(|(_, payload)| self.assign(payload));
        (Some(label), next)
    }

    fn clear_prefix(
        &mut self,
        prefix: &str,
    ) -> (Option<String>, Option<(String, NotificationPayload)>) {
        self.queue
            .retain(|(_, payload)| !payload.id.starts_with(prefix));
        let Some(id) = self.slots[0]
            .notification
            .as_ref()
            .filter(|item| item.id.starts_with(prefix))
            .map(|item| item.id.clone())
        else {
            return (None, None);
        };
        self.dismiss_id(&id, Instant::now())
    }
}

static MANAGER: Mutex<Option<NotificationManager>> = Mutex::new(None);
/// 通知窗口是否已经完成原生创建。
static SLOTS_READY: AtomicBool = AtomicBool::new(false);
fn label_for(index: usize) -> String {
    format!("{LABEL_PREFIX}-{index}")
}

/// `desktop-notification-2` → `2`。
fn slot_index_of(window: &WebviewWindow) -> Option<usize> {
    window
        .label()
        .strip_prefix(LABEL_PREFIX)?
        .strip_prefix('-')?
        .parse()
        .ok()
}

/// 让屏幕捕获忽略这个窗口（Windows 10 2004+）。
///
/// WGC 的 monitor 采集会遵守这个标记：帧里不会出现通知自己，裁出来的是它
/// 背后的真实画面。返回是否生效。
#[cfg(target_os = "windows")]
fn exclude_from_capture(window: &WebviewWindow) -> bool {
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowDisplayAffinity(hwnd: *mut c_void, affinity: u32) -> i32;
    }
    /// 窗口不出现在任何屏幕捕获里，但用户仍然看得见。
    const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    unsafe { SetWindowDisplayAffinity(hwnd.0 as *mut c_void, WDA_EXCLUDEFROMCAPTURE) != 0 }
}

#[cfg(not(target_os = "windows"))]
fn exclude_from_capture(_window: &WebviewWindow) -> bool {
    false
}

fn create_slot_window(app: &tauri::AppHandle, label: &str) -> Result<WebviewWindow, String> {
    WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App("desktop-notification.html".into()),
    )
    .title("")
    .initialization_script("window.__BLS_VIEW__='desktop-notification';")
    .inner_size(PANEL_WIDTH, ESTIMATED_HEIGHT)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .resizable(false)
    .maximizable(false)
    .minimizable(false)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .always_on_top(true)
    .visible(false)
    .build()
    .map_err(|error| format!("无法创建通知窗口：{error}"))
}

/// 建窗时不持有 MANAGER 锁，页面加载后也可通过 pending 获取当前通知。
fn ensure_slots(app: &tauri::AppHandle) -> Result<(), String> {
    capture::set_app_handle(app.clone());
    let label = label_for(0);
    let window = create_slot_window(app, &label)?;
    let _ = exclude_from_capture(&window);
    let current = {
        let guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
        SLOTS_READY.store(true, Ordering::Release);
        guard
            .as_ref()
            .and_then(|manager| manager.slots[0].notification.clone())
    };
    if let Some(payload) = current {
        let _ = app.emit_to(&label, "desktop-notification:show", &payload);
    }
    Ok(())
}

fn current_monitor(app: &tauri::AppHandle) -> Result<(tauri::Monitor, f64), String> {
    // 通知跟着**用户正在用的那块屏幕**走：主窗口所在显示器，而不是主显示器。
    let monitor = app
        .get_webview_window("main")
        .and_then(|main| main.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .ok_or("无法确定通知所在的显示器")?;
    let scale = monitor.scale_factor();
    Ok((monitor, scale))
}

/// 纯几何：从右下角往上排。最新（order[0]）在最底部；尚未完成前端测高的槽不参与排布。
fn plan_layout(
    order: &[usize],
    slots: &[Slot],
    work: (i32, i32, u32, u32),
    scale: f64,
) -> Vec<(usize, PresentGeometry)> {
    let width = (PANEL_WIDTH * scale).round().max(1.0) as u32;
    let margin = (SCREEN_MARGIN * scale).round() as i32;
    let gap = (CARD_GAP * scale).round() as i32;
    let right = work.0 + work.2 as i32;
    let mut cursor = work.1 + work.3 as i32 - margin;

    let mut plans = Vec::with_capacity(order.len());
    for index in order {
        let slot = &slots[*index];
        if !slot.measured || slot.notification.is_none() {
            continue;
        }
        let height = (slot.height.clamp(1.0, MAX_CARD_HEIGHT) * scale)
            .round()
            .max(1.0) as u32;
        let y = cursor - height as i32;
        let x = right - width as i32 - margin;
        plans.push((
            *index,
            PresentGeometry {
                x,
                y,
                width,
                height,
                scale,
            },
        ));
        cursor = y - gap;
    }
    plans
}

fn rect_of(geometry: &PresentGeometry) -> ((i32, i32), (u32, u32)) {
    ((geometry.x, geometry.y), (geometry.width, geometry.height))
}

/// 一次采集同步：目标矩形 + 会话要跑在哪块屏。
struct CapturePlan {
    targets: Vec<capture::CaptureTarget>,
    monitor_name: String,
    monitor_x: i32,
    monitor_y: i32,
    scale: f64,
}

/// 只读状态：把可见槽的几何翻译成采集目标。
fn build_capture_targets(
    manager: &NotificationManager,
    monitor_x: i32,
    monitor_y: i32,
    scale: f64,
) -> Vec<capture::CaptureTarget> {
    manager
        .order
        .iter()
        .filter_map(|index| manager.slots.get(*index))
        .filter(|slot| slot.visible && slot.notification.is_some())
        .filter_map(|slot| {
            let geometry = slot.geometry?;
            let notification = slot.notification.as_ref()?;
            if notification.solid {
                return None;
            }
            Some(capture::CaptureTarget {
                label: slot.label.clone(),
                notification_id: notification.id.clone(),
                monitor_x,
                monitor_y,
                x: geometry.x,
                y: geometry.y,
                width: geometry.width,
                height: geometry.height,
                out_width: (geometry.width as f64 / scale).round().max(1.0) as u32,
                out_height: (geometry.height as f64 / scale).round().max(1.0) as u32,
            })
        })
        .collect()
}

/// 锁外查显示器 → 锁内收集目标 → 释放。
///
/// `current_monitor` 会跨线程问主窗口，绝不能放在 `MANAGER` 锁里。
fn capture_plan(app: &tauri::AppHandle) -> Option<CapturePlan> {
    let (monitor, scale) = current_monitor(app).ok()?;
    let position = monitor.position();
    let monitor_name = monitor.name().cloned().unwrap_or_default();

    let targets = {
        let guard = MANAGER.lock().ok()?;
        let manager = guard.as_ref()?;
        build_capture_targets(manager, position.x, position.y, scale)
    };

    Some(CapturePlan {
        targets,
        monitor_name,
        monitor_x: position.x,
        monitor_y: position.y,
        scale,
    })
}

fn apply_capture_plan(plan: CapturePlan, kick_if_idle: bool) {
    if plan.targets.is_empty() {
        capture::stop();
        capture::set_targets(Vec::new());
        return;
    }
    capture::set_targets(plan.targets);
    capture::ensure_started(
        &plan.monitor_name,
        plan.monitor_x,
        plan.monitor_y,
        plan.scale,
        kick_if_idle,
    );
}

/// 读当前布局状态刷新采集裁剪目标（补位动画的每一帧都会调）。
fn refresh_capture(app: &tauri::AppHandle, kick_if_idle: bool) {
    if let Some(plan) = capture_plan(app) {
        apply_capture_plan(plan, kick_if_idle);
    }
}

/// 首次显示：锁外提交原生几何，回来后按版本写状态。
struct PendingShow {
    index: usize,
    label: String,
    geometry: PresentGeometry,
    version: u64,
}

/// 提交当前布局并同步采集目标。
///
/// 分三段，**锁只在中段**：
/// 1. 锁外查显示器、算工作区（`current_monitor` 要问主窗口）；
/// 2. 锁内只算布局、递增版本、收集要提交的窗口；
/// 3. 锁外做 `set_geometry`（取 HWND / 投递 UI 线程），再按版本写回状态。
///
/// 已显示且几何没变的窗口**一次原生调用都不做**：重复的 `SetWindowPos`
/// 会让透明窗口整块重绘，WebGL 的 drawing buffer 跟着丢。
fn commit(app: &tauri::AppHandle) -> Result<Vec<MovePlan>, String> {
    let (monitor, scale) = current_monitor(app)?;
    let work = monitor.work_area();

    let (shows, moves) = {
        let mut guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
        let manager = guard.as_mut().ok_or("通知管理器未初始化")?;
        let plans = plan_layout(
            &manager.order,
            &manager.slots,
            (
                work.position.x,
                work.position.y,
                work.size.width,
                work.size.height,
            ),
            scale,
        );

        let mut shows = Vec::new();
        let mut moves = Vec::new();
        for (index, geometry) in plans {
            let slot = &mut manager.slots[index];
            slot.version += 1;
            let version = slot.version;

            if slot.visible && slot.geometry == Some(geometry) {
                continue;
            }
            if slot.visible {
                // 已经显示：从当前位置平滑移到目标，只动受影响的窗口。
                if let Some(from) = slot.geometry {
                    moves.push(MovePlan {
                        index,
                        label: slot.label.clone(),
                        from,
                        to: geometry,
                        version,
                    });
                }
                continue;
            }
            shows.push(PendingShow {
                index,
                label: slot.label.clone(),
                geometry,
                version,
            });
        }
        (shows, moves)
    };

    // 锁外：首次显示。`set_geometry` 会取 HWND 并投递到 UI 线程。
    let mut newly_shown = false;
    for item in shows {
        let applied = app.get_webview_window(&item.label).is_some_and(|window| {
            desktop_surface::set_geometry(&window, rect_of(&item.geometry), true).is_ok()
        });
        if !applied {
            continue;
        }
        newly_shown = true;
        // 只写回同一版本：期间若有新的增删，这次结果作废。
        if let Ok(mut guard) = MANAGER.lock() {
            if let Some(manager) = guard.as_mut() {
                if let Some(slot) = manager.slots.get_mut(item.index) {
                    if slot.version == item.version {
                        slot.visible = true;
                        slot.geometry = Some(item.geometry);
                    }
                }
            }
        }
    }

    refresh_capture(app, newly_shown);
    Ok(moves)
}

fn lerp(from: i32, to: i32, progress: f64) -> i32 {
    (from as f64 + (to - from) as f64 * progress).round() as i32
}

/// 按底边锚定插值几何：卡片原地增高/变矮时底边不跳到半空。
fn interpolate_geometry(from: PresentGeometry, to: PresentGeometry, eased: f64) -> PresentGeometry {
    let from_bottom = from.y + from.height as i32;
    let to_bottom = to.y + to.height as i32;
    PresentGeometry {
        x: lerp(from.x, to.x, eased),
        y: lerp(from_bottom, to_bottom, eased) - to.height as i32,
        width: to.width,
        height: to.height,
        scale: to.scale,
    }
}

/// 补位动画：把窗口逐帧移到目标位置。
///
/// - 只动 `moves` 里的窗口，其它窗口一个原生调用都不做；
/// - 每帧按**当前**几何刷新采集目标，玻璃背景跟着窗口走，不会滑移；
/// - `MOVE_EPOCH` 让连续增删时旧补间自行退出，新补间从窗口当前位置接着算；
/// - "减少动画"时直接落到目标。
fn start_move_animation(app: &tauri::AppHandle, moves: Vec<MovePlan>) {
    if moves.is_empty() {
        return;
    }

    // 先递增代数：无论走补间还是直接落位，旧补间都必须立刻让位。
    let epoch = MOVE_EPOCH.fetch_add(1, Ordering::Relaxed) + 1;

    if REDUCED_MOTION.load(Ordering::Relaxed) {
        for plan in &moves {
            if let Some(window) = app.get_webview_window(&plan.label) {
                let _ = desktop_surface::set_geometry(&window, rect_of(&plan.to), false);
            }
            if let Ok(mut guard) = MANAGER.lock() {
                if let Some(manager) = guard.as_mut() {
                    if let Some(slot) = manager.slots.get_mut(plan.index) {
                        if slot.version == plan.version {
                            slot.geometry = Some(plan.to);
                        }
                    }
                }
            }
        }
        refresh_capture(app, false);
        return;
    }

    let app = app.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        loop {
            if MOVE_EPOCH.load(Ordering::Relaxed) != epoch {
                break;
            }
            let progress = (started.elapsed().as_secs_f64() * 1000.0 / MOVE_DURATION_MS).min(1.0);
            // ease-out cubic：起步快、收尾稳，和前端淡入是同一观感。
            let eased = 1.0 - (1.0 - progress).powi(3);

            for plan in &moves {
                let geometry = interpolate_geometry(plan.from, plan.to, eased);
                if let Some(window) = app.get_webview_window(&plan.label) {
                    let _ = desktop_surface::set_geometry(&window, rect_of(&geometry), false);
                }
                // 采集按这一帧的位置裁背景：否则玻璃会带着旧纹理一起滑。
                // 版本对不上说明布局已经变了，这一帧直接丢弃。
                if let Ok(mut guard) = MANAGER.lock() {
                    if let Some(manager) = guard.as_mut() {
                        if let Some(slot) = manager.slots.get_mut(plan.index) {
                            if slot.notification.is_some() && slot.version == plan.version {
                                slot.geometry = Some(geometry);
                            }
                        }
                    }
                }
            }
            refresh_capture(&app, false);

            if progress >= 1.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(MOVE_FRAME_MS));
        }
    });
}

/// 转义 AppleScript 字符串字面量（用于 macOS 原生 `display notification`）。
///
/// 去掉 C0 控制字符（保留换行和制表符），转义 `\` 与 `"`，防止标题或正文中的
/// 引号、反斜杠或命令片段破坏脚本语法或造成注入。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn escape_applescript_string(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// 组装 macOS 原生系统通知的 AppleScript 脚本。
///
/// 后台运行提醒（`extreme-running`）保持静默不响铃，其余任务结果、审批与更新
/// 使用系统默认提示音（自动遵循 macOS 专注模式 / 勿扰模式）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn build_macos_notification_script(payload: &NotificationPayload) -> String {
    let title = {
        let trimmed = payload.title.trim();
        if trimmed.is_empty() {
            "Ops Workbench"
        } else {
            trimmed
        }
    };
    let subtitle_parts: Vec<&str> = [payload.source.as_deref(), payload.meta.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let subtitle = (!subtitle_parts.is_empty()).then(|| subtitle_parts.join(" · "));
    let body = payload.body.as_deref().map(str::trim).unwrap_or("");
    let silent = payload.id == "extreme-running"
        || (payload.tone.as_deref() == Some("info") && payload.duration_ms == Some(0));

    let mut script = format!(
        "display notification \"{}\" with title \"{}\"",
        escape_applescript_string(body),
        escape_applescript_string(title),
    );
    if let Some(sub) = subtitle {
        script.push_str(&format!(
            " subtitle \"{}\"",
            escape_applescript_string(&sub)
        ));
    }
    if !silent {
        script.push_str(" sound name \"default\"");
    }
    script
}

#[cfg(target_os = "macos")]
fn dispatch_macos_native_notification(payload: NotificationPayload) {
    let script = build_macos_notification_script(&payload);
    tauri::async_runtime::spawn_blocking(move || {
        match std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
        {
            Ok(output) if !output.status.success() => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                eprintln!(
                    "[desktop-notification] macOS osascript failed: {}",
                    stderr.trim()
                );
            }
            Err(error) => {
                eprintln!("[desktop-notification] macOS osascript error: {error}");
            }
            _ => {}
        }
    });
}

/// 保证同一时刻只有一个线程在建窗。
static SLOTS_BUILDING: AtomicBool = AtomicBool::new(false);

/// 冷启动与正常显示共用同一有界队列，避免建窗期间丢失撤销与更新。
#[tauri::command]
pub async fn desktop_notification_push(
    app: tauri::AppHandle,
    payload: NotificationPayload,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        dispatch_macos_native_notification(payload);
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (ready, emit) = {
            let mut guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
            let manager = guard.get_or_insert_with(|| {
                NotificationManager::new((0..MAX_VISIBLE).map(label_for).collect())
            });
            let emit = manager.push_payload(payload, Instant::now());
            (SLOTS_READY.load(Ordering::Acquire), emit)
        };
        if !ready {
            if !SLOTS_BUILDING.swap(true, Ordering::AcqRel) {
                tauri::async_runtime::spawn_blocking(move || {
                    if !SLOTS_READY.load(Ordering::Acquire) {
                        if let Err(error) = ensure_slots(&app) {
                            eprintln!("[desktop-notification] {error}");
                        }
                    }
                    SLOTS_BUILDING.store(false, Ordering::Release);
                });
            }
        } else if let Some((label, payload)) = emit {
            app.emit_to(&label, "desktop-notification:show", &payload)
                .map_err(|error| format!("无法通知通知窗口：{error}"))?;
        }
        Ok(())
    }
}

/// 槽窗口拉取自己当前的通知（事件可能早于页面就绪）。
#[tauri::command]
pub fn desktop_notification_pending(window: WebviewWindow) -> Option<NotificationPayload> {
    let index = slot_index_of(&window)?;
    let guard = MANAGER.lock().ok()?;
    let manager = guard.as_ref()?;
    manager.slots.get(index)?.notification.clone()
}

/// 槽窗口测出卡片高度后上报：重排整列并同步采集目标。
#[tauri::command]
pub async fn desktop_notification_present(
    app: tauri::AppHandle,
    window: WebviewWindow,
    id: String,
    height: f64,
) -> Result<PresentGeometry, String> {
    let index = slot_index_of(&window).ok_or("不是通知窗口")?;

    // 第一段：只更新内存状态。
    {
        let mut guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
        let manager = guard.as_mut().ok_or("通知管理器未初始化")?;
        let slot = manager.slots.get_mut(index).ok_or("槽位不存在")?;
        if slot.notification.as_ref().map(|p| &p.id) != Some(&id) {
            return Err("通知已更新或撤下".into());
        }
        slot.height = height.clamp(1.0, MAX_CARD_HEIGHT);
        slot.measured = true;
    }

    // 第二段：锁外查显示器、提交几何、同步采集。
    let moves = commit(&app)?;
    start_move_animation(&app, moves);

    // 第三段：读回最终几何（轻量）。
    let geometry = {
        let guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
        let manager = guard.as_ref().ok_or("通知管理器未初始化")?;
        manager
            .slots
            .get(index)
            .and_then(|slot| slot.geometry)
            .ok_or_else(|| "布局中没有这个槽".to_string())?
    };
    Ok(geometry)
}

/// 拉取本槽最新一帧。
///
/// 二进制响应：`seq(u64 LE) + width(u32 LE) + height(u32 LE) + RGBA`；
/// 没有新帧/帧不属于当前通知或当前几何时返回 16 字节全 0 的空头 —— 前端
/// 据此跳过重复像素拷贝。
#[tauri::command]
pub fn desktop_notification_frame(
    window: WebviewWindow,
    last_seq: Option<u64>,
) -> tauri::ipc::Response {
    let empty = || tauri::ipc::Response::new(vec![0u8; 16]);
    let label = window.label().to_string();

    let Some(frame) = capture::latest_frame(&label) else {
        return empty();
    };
    if last_seq == Some(frame.seq) {
        return empty();
    }

    // 帧必须属于**当前通知、当前几何**：槽被复用/补位后，旧帧不能画到新位置。
    let valid = {
        let Ok(guard) = MANAGER.lock() else {
            return empty();
        };
        let Some(manager) = guard.as_ref() else {
            return empty();
        };
        let Some(slot) = manager.slots.iter().find(|slot| slot.label == label) else {
            return empty();
        };
        let (Some(notification), Some(geometry)) = (slot.notification.as_ref(), slot.geometry)
        else {
            return empty();
        };
        // 位置不要求严格相等：补位动画期间窗口每帧都在动，采集帧会落后
        // 一两个采样点。只要还是同一条通知、尺寸没变，这一帧就是"附近的
        // 真实画面"，比继续用上一张更像跟着卡片走。
        frame.notification_id == notification.id
            && frame.geometry.2 == geometry.width
            && frame.geometry.3 == geometry.height
    };
    if !valid {
        return empty();
    }

    let mut payload = Vec::with_capacity(16 + frame.pixels.len());
    payload.extend_from_slice(&frame.seq.to_le_bytes());
    payload.extend_from_slice(&frame.width.to_le_bytes());
    payload.extend_from_slice(&frame.height.to_le_bytes());
    payload.extend_from_slice(&frame.pixels);
    tauri::ipc::Response::new(payload)
}

/// 点击一条通知：把它的 `action` 转给主窗口执行（跳转/安装更新等）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NotificationActivation {
    id: String,
    action: Option<serde_json::Value>,
}

#[tauri::command]
pub fn desktop_notification_activate(app: tauri::AppHandle, id: String) -> Result<(), String> {
    let activation = {
        let guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
        let manager = guard.as_ref().ok_or("通知管理器未初始化")?;
        let slot = manager
            .slots
            .iter()
            .find(|slot| {
                slot.notification
                    .as_ref()
                    .is_some_and(|current| current.id == id)
            })
            .ok_or("通知已关闭")?;
        let notification = slot.notification.as_ref().ok_or("通知已关闭")?;
        NotificationActivation {
            id: id.clone(),
            action: notification.action.clone(),
        }
    };

    app.emit_to("main", "desktop-notification:activate", &activation)
        .map_err(|error| format!("无法通知主窗口：{error}"))
}

//// 通知上的按钮被按下：把 `key` 原样转给主窗口，由它执行同一个审批流程。
///
/// 通知窗口是独立 WebView，没有超能模式的状态与 IPC 权限；这里只做**转发**，
/// 真正的 approve 仍由主窗口调用（与点确认条走同一条 `agent_approve`）。
#[tauri::command]
pub fn desktop_notification_decide(
    app: tauri::AppHandle,
    id: String,
    key: String,
) -> Result<(), String> {
    let payload = serde_json::json!({ "id": id, "key": key });
    app.emit_to("main", "desktop-notification:decide", payload)
        .map_err(|error| format!("无法通知主窗口：{error}"))
}

/// 系统"减少动画"开关：位置直接更新，不做补位补间。
#[tauri::command]
pub fn desktop_notification_set_motion(reduced: bool) {
    REDUCED_MOTION.store(reduced, Ordering::Relaxed);
}

/// 验收用：给所有可见槽写一张合成图（不同位置的竖线），不启动采集。
///
/// 连续调用 `step = 0`、`step = 1`，验证"同一位置换图，纹理更新且玻璃不消失"。
#[tauri::command]
pub fn desktop_notification_debug_texture(step: u32) {
    capture::debug_texture(step);
}

/// 关掉一条：清理待初始化队列、等待队列或可见槽位；槽位空出后其余通知补位，队列里的补上来。
#[tauri::command]
pub fn desktop_notification_dismiss(app: tauri::AppHandle, id: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = (app, id);
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        // 第一段：锁内只改内存状态，不碰窗口。
        let (hidden, emit) = {
            let mut guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
            let Some(manager) = guard.as_mut() else {
                return Ok(());
            };
            manager.dismiss_id(&id, Instant::now())
        };

        advance_notification(&app, hidden, emit)
    }
}

fn advance_notification(
    app: &tauri::AppHandle,
    hidden: Option<String>,
    emit: Option<(String, NotificationPayload)>,
) -> Result<(), String> {
    let Some(label) = hidden else { return Ok(()) };
    if !SLOTS_READY.load(Ordering::Acquire) {
        return Ok(());
    }
    // 第二段：锁外隐藏窗口并通知页面重置。
    if let Some(window) = app.get_webview_window(&label) {
        let _ = desktop_surface::hide(&window);
    }
    let _ = app.emit_to(&label, "desktop-notification:reset", ());

    // 第三段：先提交新布局（同步更新采集 TARGETS，使该槽不再被采集），再清旧帧并补位。
    let moves = commit(app)?;
    capture::clear_frame(&label);
    start_move_animation(app, moves);

    if let Some((next_label, payload)) = emit {
        app.emit_to(&next_label, "desktop-notification:show", &payload)
            .map_err(|error| format!("无法通知通知窗口：{error}"))?;
    }
    Ok(())
}

/**
 * 主窗口回到前台：撤下所有超能通知，并清掉仍在等待显示的队列。
 *
 * 只按 id 前缀清理（`extreme-`：任务结果、审批、后台运行提醒），不碰应用
 * 其他模块的通知。**队列也要清**：`dismiss` 只处理已占槽的那条，槽位一空
 * 队列里的旧结果就会补上来 —— 用户会看到"关了一条又冒出一条"。
 */
#[tauri::command]
pub fn desktop_notification_clear_extreme(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        const PREFIX: &str = "extreme-";

        let (hidden, emit) = {
            let mut guard = MANAGER.lock().map_err(|_| "通知状态已损坏".to_string())?;
            let Some(manager) = guard.as_mut() else {
                return Ok(());
            };
            manager.clear_prefix(PREFIX)
        };
        advance_notification(&app, hidden, emit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, title: &str) -> NotificationPayload {
        NotificationPayload {
            id: id.to_string(),
            title: title.to_string(),
            body: None,
            source: None,
            meta: None,
            time: None,
            tone: None,
            duration_ms: None,
            action: None,
            buttons: Vec::new(),
            solid: false,
            dismiss_label: None,
        }
    }

    fn make_manager() -> NotificationManager {
        NotificationManager::new((0..MAX_VISIBLE).map(label_for).collect())
    }

    #[test]
    fn approval_interrupts_sticky_notice_and_survives_queue_delay() {
        let mut manager = make_manager();
        let now = Instant::now();
        for id in [
            "extreme-running",
            "extreme-approval-1",
            "extreme-approval-2",
        ] {
            let mut item = sample(id, "test");
            item.duration_ms = Some(0);
            manager.push_payload(item, now);
        }
        assert_eq!(manager.slots.len(), 1);
        assert_eq!(
            manager.slots[0].notification.as_ref().unwrap().id,
            "extreme-approval-1"
        );
        let later = now + Duration::from_secs(40);
        assert_eq!(
            manager
                .dismiss_id("extreme-approval-1", later)
                .1
                .unwrap()
                .1
                .id,
            "extreme-approval-2"
        );
        assert_eq!(
            manager
                .dismiss_id("extreme-approval-2", later)
                .1
                .unwrap()
                .1
                .id,
            "extreme-running"
        );
    }

    #[test]
    fn queue_promotes_fifo_and_skips_expired() {
        let mut manager = make_manager();
        let t0 = Instant::now();
        for i in 0..MAX_VISIBLE {
            assert!(manager
                .push_payload(sample(&format!("n-{i}"), "ok"), t0)
                .is_some());
        }
        // 后续通知进入等待队列。
        assert!(manager.push_payload(sample("q-old", "old"), t0).is_none());
        let t_fresh = t0 + Duration::from_secs(15);
        assert!(manager
            .push_payload(sample("q-fresh", "fresh"), t_fresh)
            .is_none());

        // 25s 后关闭 n-0：q-old 已超过 20s 被丢弃，q-fresh（10s）正常补位。
        let t_dismiss = t0 + Duration::from_secs(25);
        let (hidden, promoted) = manager.dismiss_id("n-0", t_dismiss);
        assert_eq!(hidden.as_deref(), Some("desktop-notification-0"));
        let (label, next) = promoted.expect("fresh queued notification should promote");
        assert_eq!(label, "desktop-notification-0");
        assert_eq!(next.id, "q-fresh");
        assert!(!manager.slots[0].measured);
        assert!(!manager.slots[0].visible);
    }

    #[test]
    fn dismiss_removes_queued_notification_before_it_can_promote() {
        let mut manager = make_manager();
        let now = Instant::now();
        for i in 0..MAX_VISIBLE {
            manager.push_payload(sample(&format!("v-{i}"), "visible"), now);
        }
        manager.push_payload(sample("queued-cancel", "cancel"), now);
        manager.push_payload(sample("queued-keep", "keep"), now);

        // 取消仍在队列里的条目：不隐藏任何可见窗口，也不应再在后续补位中复活。
        let (hidden, promoted) = manager.dismiss_id("queued-cancel", now);
        assert!(hidden.is_none());
        assert!(promoted.is_none());

        let (_, promoted) = manager.dismiss_id("v-0", now);
        assert_eq!(promoted.map(|(_, p)| p.id).as_deref(), Some("queued-keep"));
    }

    #[test]
    fn same_id_in_place_update_preserves_measured_and_geometry() {
        let mut manager = make_manager();
        let now = Instant::now();
        manager.push_payload(sample("approval-1", "pending"), now);
        manager.slots[0].height = 140.0;
        manager.slots[0].measured = true;
        manager.slots[0].visible = true;
        let geom = PresentGeometry {
            x: 1000,
            y: 800,
            width: 360,
            height: 140,
            scale: 1.0,
        };
        manager.slots[0].geometry = Some(geom);

        let emit = manager.push_payload(sample("approval-1", "allowed"), now);
        assert_eq!(
            emit.as_ref()
                .map(|(label, p)| (label.as_str(), p.title.as_str())),
            Some(("desktop-notification-0", "allowed"))
        );
        assert!(manager.slots[0].measured);
        assert!(manager.slots[0].visible);
        assert_eq!(manager.slots[0].geometry, Some(geom));
    }

    #[test]
    fn sticky_notification_never_starts_monitor_capture_even_after_resolution() {
        let mut manager = make_manager();
        let now = Instant::now();
        let mut item = sample("approval", "pending");
        item.solid = true;
        manager.push_payload(item, now);
        manager.slots[0].visible = true;
        manager.slots[0].geometry = Some(PresentGeometry {
            x: 0,
            y: 0,
            width: 360,
            height: 100,
            scale: 1.0,
        });
        assert!(build_capture_targets(&manager, 0, 0, 1.0).is_empty());
        let (_, resolved) = manager
            .push_payload(sample("approval", "resolved"), now)
            .unwrap();
        assert!(resolved.solid);
        assert!(build_capture_targets(&manager, 0, 0, 1.0).is_empty());
    }

    #[test]
    fn plan_layout_skips_unmeasured_slots() {
        let mut manager = make_manager();
        let now = Instant::now();
        manager.push_payload(sample("a", "A"), now);
        assert!(plan_layout(&manager.order, &manager.slots, (0, 0, 1920, 1080), 1.0).is_empty());
        manager.slots[0].height = 120.0;
        manager.slots[0].measured = true;
        // 排队的通知不能改变当前通知的布局。
        manager.push_payload(sample("b", "B"), now);

        let plans = plan_layout(&manager.order, &manager.slots, (0, 0, 1920, 1080), 1.0);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].0, 0);
        assert_eq!(plans[0].1.height, 120);
    }

    #[test]
    fn clear_prefix_clears_slots_and_queue_only_for_matching_prefix() {
        let mut manager = make_manager();
        let now = Instant::now();
        manager.push_payload(sample("extreme-1", "E1"), now);
        manager.push_payload(sample("updater-1", "U1"), now);
        manager.push_payload(sample("extreme-2", "E2"), now);
        manager.push_payload(sample("extreme-queued", "EQ"), now);
        manager.push_payload(sample("other-queued", "OQ"), now);

        let (hidden, promoted) = manager.clear_prefix("extreme-");
        assert_eq!(hidden.as_deref(), Some("desktop-notification-0"));
        assert_eq!(promoted.unwrap().1.id, "updater-1");
        assert_eq!(manager.order.len(), 1);
        assert_eq!(
            manager.slots[manager.order[0]]
                .notification
                .as_ref()
                .map(|p| p.id.as_str()),
            Some("updater-1")
        );
        assert_eq!(manager.queue.len(), 1);
        assert_eq!(manager.queue[0].1.id, "other-queued");
    }

    #[test]
    fn bottom_anchored_interpolation_does_not_jump_on_in_place_shrink() {
        let from = PresentGeometry {
            x: 1544,
            y: 860,
            width: 360,
            height: 140,
            scale: 1.0,
        };
        let to = PresentGeometry {
            x: 1544,
            y: 920,
            width: 360,
            height: 80,
            scale: 1.0,
        };
        // 底边都在 y=1000，卡片原地变矮时首帧也应直接贴齐 y=920，不往上跳 60px。
        let start = interpolate_geometry(from, to, 0.0);
        assert_eq!(start.y, 920);
        assert_eq!(start.height, 80);
    }

    #[test]
    fn macos_applescript_escapes_quotes_backslashes_and_controls() {
        assert_eq!(
            escape_applescript_string("echo \"hi\" \\ test\r\nline2\u{0000}\t!"),
            "echo \\\"hi\\\" \\\\ test\\nline2\\t!"
        );
    }

    #[test]
    fn macos_notification_script_includes_subtitle_and_sound_rules() {
        let mut payload = sample("extreme-task-1", "部署完成");
        payload.source = Some("超能模式".to_string());
        payload.meta = Some("aliyun".to_string());
        payload.body = Some("服务 \"nginx\" 已重载".to_string());
        let script = build_macos_notification_script(&payload);
        assert_eq!(
            script,
            "display notification \"服务 \\\"nginx\\\" 已重载\" with title \"部署完成\" subtitle \"超能模式 · aliyun\" sound name \"default\""
        );

        // 后台运行常驻提醒静默不响铃
        let mut quiet = sample("extreme-running", "还有任务在后台运行");
        quiet.tone = Some("info".to_string());
        quiet.duration_ms = Some(0);
        quiet.body = Some("1 个任务尚未完成".to_string());
        let quiet_script = build_macos_notification_script(&quiet);
        assert_eq!(
            quiet_script,
            "display notification \"1 个任务尚未完成\" with title \"还有任务在后台运行\""
        );
    }
}
