//! 桌面级右键菜单。
//!
//! # 为什么必须有独立窗口
//!
//! 主 WebView 的绘制被裁在自己的原生窗口里：`createPortal` 到 `document.body`
//! 也好、把 z-index 提到天上也好，菜单一旦越过窗口边界就会被 WebView 自身裁掉。
//! 所以菜单内容必须画在**另一个透明 WebView 窗口**里，由这个窗口自己贴到屏幕
//! 坐标上。
//!
//! # 结构
//!
//! - 只有一个菜单窗口（label `context-menu`），首次创建后一直复用；菜单内容
//!   通过事件下发，窗口本身不销毁、不重建。
//! - 窗口是主窗口的 **owned window**：不占任务栏、跟随主窗口最小化、永远不
//!   覆盖无关应用（不是全局置顶）。
//! - 尺寸与位置由 [`plan_layout`] 用**物理像素**算：锚点来自来源窗口客户区
//!   坐标 + `inner_position`，菜单尺寸由菜单窗口用 CSS 测量后上报，再乘目标
//!   显示器的 scale factor。所有边界判断都用显示器 `work_area`（不含任务栏）。
//! - 动作不跨进程序列化函数：来源窗口按 `requestId` 保存回调表，菜单窗口只
//!   回传 `actionId`；[`desktop_menu_select`] 校验该 id 属于当前菜单后才转发。

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::desktop_surface::set_geometry;

/// 菜单窗口的 label；主窗口与来源窗口永远不能叫这个名字。
pub const MENU_LABEL: &str = "context-menu";

/// 来源窗口"还能用"的判定：可见且未最小化。
///
/// **不能用 `is_focused()`**：WebView2 把键盘焦点放在自己的子窗口里，含 WebView
/// 的顶层窗口从被激活那一瞬起就会收到 WM_KILLFOCUS，tao 的 `is_focused()`
/// （`is_active && is_focused`）因此几乎恒为 false。拿它做门禁会把每一次右键都
/// 判成"来源窗口已失焦"，菜单一次也不会显示 —— 表现为整个应用的右键全部失效。
fn source_usable(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
}

/// 窗口四周留给阴影与描边的逻辑像素；阴影画不出窗口，所以必须留出这一圈。
const WINDOW_PADDING: f64 = 16.0;
/// 子菜单翻到主菜单左侧时保留的一点重叠，看起来仍像挂在父项上。
const SUBMENU_OVERLAP: f64 = 6.0;
/// 一次菜单最多登记多少个动作（防止构造超大 payload）。
const MAX_ACTIONS: usize = 512;
/// `desktop_menu_show` 等页面开始测量的上限（毫秒）。超过就判定页面没响应。
#[cfg(target_os = "macos")]
const PAGE_RESPONSE_TIMEOUT: u64 = 800;
#[cfg(not(target_os = "macos"))]
const PAGE_RESPONSE_TIMEOUT: u64 = 400;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuAnchor {
    pub x: f64,
    pub y: f64,
}

/// 来源窗口 → 菜单窗口的打开请求。`items` 保持为 JSON：菜单项的渲染结构属于
/// 前端，Rust 只负责登记动作 id 与屏幕几何。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuShowPayload {
    pub request_id: String,
    /// "light" | "dark"
    pub theme: String,
    /// 来源窗口客户区内的 CSS 像素坐标（右键点或工具栏按钮位置）。
    pub anchor: MenuAnchor,
    /// 主面板宽度（CSS 像素），定位时用。
    pub width: f64,
    pub items: serde_json::Value,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuPoint {
    pub x: f64,
    pub y: f64,
}

/// 子菜单相对主面板左上角的矩形（CSS 像素）。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmenuRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuLayout {
    /// 主面板在菜单窗口内的位置（CSS 像素）。
    pub main: MenuPoint,
    pub submenu: Option<MenuPoint>,
    /// 面板可用的最大高度（CSS 像素）；超出时面板内部滚动。
    pub max_height: f64,
    /// "acrylic" | "solid"，菜单窗口据此选择染色层的遮蔽度。
    pub material: String,
}

/// 一次菜单请求的生命周期。
///
/// * `Staged`：请求已接收、内容正在菜单窗口里staging（测量/迭代布局），窗口
///   还没显示。此时任何 layout 都不允许动原生窗口。
/// * `Visible`：几何与内容都已定稿并一次性提交，窗口已经显示。
///
/// 连续右键走的是"同一次请求表里的替换"：新请求把会话整体换掉并直接进入
/// `Staged`，旧菜单继续画在屏幕上，直到新内容量好尺寸，才用一次几何更新
/// 换掉它 —— 中途不隐藏窗口，所以看不到闪烁。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Staged,
    Visible,
}

/// 页面测出来的内容尺寸（CSS 像素）。`layout` 写入，`present` 复用。
#[derive(Debug, Clone, Copy)]
struct Measure {
    width: f64,
    height: f64,
    submenu: Option<SubmenuRect>,
}

struct Session {
    request_id: String,
    /// 最后一次被接受的布局 revision。迟到/乱序的 layout 用它挡掉。
    revision: u64,
    /// 最后一次被接受的测量结果；没量过就不允许显示。
    measure: Option<Measure>,
    source: String,
    payload: MenuShowPayload,
    actions: HashSet<String>,
    /// 打开时那一次原生材质的结果；layout 不再重复应用（每次重设窗口效果会闪）。
    material: String,
    phase: Phase,
    last_geometry: Option<((i32, i32), (u32, u32))>,
}

impl Session {
    /// 接受一个布局 revision。**必须严格递增**：同一个 requestId 下并发的
    /// 两次测量（例如子菜单收起又展开）返回顺序不可控，只校验 requestId
    /// 会让早发出的那次把窗口挪回旧位置。
    fn accept_revision(&mut self, revision: u64) -> bool {
        if revision <= self.revision {
            return false;
        }
        self.revision = revision;
        true
    }

    /// 提交（present）用的版本校验：允许与最后一次 layout 同版本（定稿就是
    /// 那次测量的结果），但不允许倒退 —— 迟到的旧 present 不能把新菜单挪回去。
    fn accept_present_revision(&mut self, revision: u64) -> bool {
        if revision < self.revision {
            return false;
        }
        self.revision = revision;
        true
    }
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static BACKDROP: Mutex<Option<BackdropFrame>> = Mutex::new(None);
static BACKDROP_SEQ: AtomicU64 = AtomicU64::new(1);
static EXCLUDED_FROM_CAPTURE: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct BackdropFrame {
    request_id: String,
    seq: u64,
    width: u32,
    height: u32,
    scale: f32,
    pixels: Arc<Vec<u8>>,
}

#[cfg(target_os = "windows")]
fn exclude_from_capture(window: &WebviewWindow) -> bool {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowDisplayAffinity(hwnd: *mut c_void, affinity: u32) -> i32;
    }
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

#[cfg(target_os = "windows")]
fn capture_backdrop(x: i32, y: i32, width: u32, height: u32) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;

    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: *mut c_void) -> *mut c_void;
        fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateDIBSection(
            hdc: *mut c_void,
            lpbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
        fn BitBlt(
            hdc_dest: *mut c_void,
            x_dest: i32,
            y_dest: i32,
            cx: i32,
            cy: i32,
            hdc_src: *mut c_void,
            x_src: i32,
            y_src: i32,
            rop: u32,
        ) -> i32;
        fn DeleteObject(ho: *mut c_void) -> i32;
    }

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;

    unsafe {
        let screen_dc = GetDC(ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }

        let info = BitmapInfo {
            bmi_header: BitmapInfoHeader {
                bi_size: size_of::<BitmapInfoHeader>() as u32,
                bi_width: width as i32,
                bi_height: -(height as i32),
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };

        let mut bits: *mut c_void = ptr::null_mut();
        let dib = CreateDIBSection(mem_dc, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            if !dib.is_null() {
                DeleteObject(dib);
            }
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }

        let prev = SelectObject(mem_dc, dib);
        let ok = BitBlt(
            mem_dc,
            0,
            0,
            width as i32,
            height as i32,
            screen_dc,
            x,
            y,
            SRCCOPY,
        ) != 0;

        let len = (width as usize) * (height as usize) * 4;
        let result = if ok {
            let mut rgba = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            Some(rgba)
        } else {
            None
        };

        SelectObject(mem_dc, prev);
        DeleteObject(dib);
        DeleteDC(mem_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);
        result
    }
}

#[cfg(not(target_os = "windows"))]
fn capture_backdrop(_x: i32, _y: i32, _width: u32, _height: u32) -> Option<Vec<u8>> {
    None
}

/// 用户点中的动作，等来源窗口来取。
///
/// 为什么要有这个"信箱"：`desktop-menu:select` 事件只要丢一次，菜单点了就
/// 没反应（菜单窗口已经把窗口藏了，用户只会看到"闪一下"）。事件照发，但
/// 动作同时放进这里，来源窗口在菜单打开期间轮询取走 —— 送达不再依赖事件。
#[derive(Debug, Clone)]
struct Selection {
    request_id: String,
    action_id: String,
}

static SELECTION: Mutex<Option<Selection>> = Mutex::new(None);

/// 临时调试日志：写 %TEMP%\desktop-menu-trace.log，便于在无人值守时定位链路。
fn trace(message: impl AsRef<str>) {
    use std::io::Write;
    let path = std::env::temp_dir().join("desktop-menu-trace.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{}", message.as_ref());
    }
}

fn lock_selection() -> Result<std::sync::MutexGuard<'static, Option<Selection>>, String> {
    SELECTION
        .lock()
        .map_err(|_| "右键菜单动作表已损坏".to_string())
}

fn normalize_theme(theme: &str) -> String {
    if theme == "dark" {
        "dark".into()
    } else {
        "light".into()
    }
}

fn lock_session() -> Result<std::sync::MutexGuard<'static, Option<Session>>, String> {
    SESSION.lock().map_err(|_| "右键菜单状态已损坏".to_string())
}

/// 隐藏菜单窗口。复用窗口时普通 `hide()` 会走 tao 的可见性缓存，这里显式
/// 走 `ShowWindow(SW_HIDE)`，与 `set_geometry` 的显示路径对称。
fn hide_menu(window: &WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        #[link(name = "user32")]
        extern "system" {
            fn ShowWindow(hwnd: *mut c_void, command: i32) -> i32;
        }
        const SW_HIDE: i32 = 0;
        let hwnd = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
        window
            .run_on_main_thread(move || {
                // A newer show may have installed a session while this hide
                // waited in the UI queue. It must never hide that replacement.
                let Ok(guard) = lock_session() else {
                    return;
                };
                if guard.is_some() {
                    return;
                }
                drop(guard);
                // HWND 属于本应用的复用菜单窗口；仅在其 UI 线程修改可见性。
                unsafe {
                    ShowWindow(hwnd as *mut c_void, SW_HIDE);
                }
            })
            .map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        window.hide().map_err(|error| error.to_string())
    }
}

/// 把事件送到来源窗口。
///
/// **同时走两条路**：`emit_to(label)` 是精确投递，`emit` 是项目里其它事件
/// （SSH 输出、部署日志、docker 变更）一直在用的广播路径 —— 那条路是验证过
/// 能在主窗口拿到事件的。两路都发不会出问题：显示确认只清计时器，动作派发
/// 有 `executed` 与 `requestId` 双重去重，重复投递不会执行两次。
fn emit_to_source(app: &tauri::AppHandle, source: &str, event: &str, payload: serde_json::Value) {
    let _ = app.emit_to(source, event, payload.clone());
    let _ = app.emit(event, payload);
}

fn collect_actions(items: &serde_json::Value, actions: &mut HashSet<String>) -> Result<(), String> {
    fn walk(list: &[serde_json::Value], actions: &mut HashSet<String>) -> Result<(), String> {
        for item in list {
            if let Some(children) = item.get("children").and_then(|value| value.as_array()) {
                walk(children, actions)?;
            }
            if let Some(id) = item.get("actionId").and_then(|value| value.as_str()) {
                if !actions.insert(id.to_string()) {
                    return Err("菜单动作 id 重复".into());
                }
                if actions.len() > MAX_ACTIONS {
                    return Err("菜单动作过多".into());
                }
            }
        }
        Ok(())
    }
    let list = items.as_array().ok_or("菜单项必须是数组")?;
    if list.is_empty() {
        return Err("菜单没有可执行项".into());
    }
    walk(list, actions)
}

fn ensure_window(app: &tauri::AppHandle, theme: &str) -> Result<WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(MENU_LABEL) {
        return Ok(window);
    }
    // `async` 命令 + 隐藏构建：创建 WebView 必须回到事件循环，同步命令会和它
    // 抢主线程（表现为整应用卡住）。
    //
    // macOS 差异说明：
    // - `accept_first_mouse(true)` 必需：菜单窗口 `focusable(false)` 永远不是
    //   key window，不开启时 Cocoa 会吞掉第一次点击，表现为菜单项点不动。
    // - macOS 不挂 `.parent(&main)`：tao 在 macOS 上会直接调
    //   `[main addChildWindow:menu ordered:Above]`，导致 `visible(false)` 在启动
    //   预热时被强行显示出来；改用 `always_on_top + visible_on_all_workspaces`
    //   保证它浮在主窗口（含原生全屏空间）之上，失焦/切换应用时由 `dismiss` 隐藏。
    let builder =
        WebviewWindowBuilder::new(app, MENU_LABEL, WebviewUrl::App("desktop-menu.html".into()))
            .title("")
            .initialization_script("window.__BLS_VIEW__='context-menu';")
            .inner_size(260.0, 120.0)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .skip_taskbar(true)
            .focused(false)
            .focusable(false)
            .visible(false)
            .accept_first_mouse(true);

    #[cfg(target_os = "macos")]
    let builder = builder.always_on_top(true).visible_on_all_workspaces(true);
    #[cfg(not(target_os = "macos"))]
    let builder = {
        let main = app.get_webview_window("main").ok_or("主窗口不存在")?;
        builder
            .parent(&main)
            .map_err(|error| format!("无法把菜单窗口挂到主窗口：{error}"))?
    };

    let window = builder
        .build()
        .map_err(|error| format!("无法创建菜单窗口：{error}"))?;

    // Acrylic affects the entire bounding rectangle, including transparent
    // gutters between submenus. Keep this window transparent; panels own tint.
    let _ = crate::window_material::apply(&window, theme, false);
    EXCLUDED_FROM_CAPTURE.store(exclude_from_capture(&window), Ordering::Relaxed);

    // 这里刻意不监听 `Focused(false)` 来收起菜单：WebView2 的子窗口拿到键盘
    // 焦点时，顶层窗口同样会收到 WM_KILLFOCUS，"失焦"和"内部焦点交接"无法区分，
    // 监听它只会在菜单刚显示时把它关掉。菜单不激活，点击别的应用由来源页面
    // 的 DOM blur 收起（见 desktop-menu/bridge.ts）。
    let app_handle = app.clone();
    window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            dismiss(&app_handle, None, "close");
        }
        _ => {}
    });
    eprintln!("[desktop-menu] menu window created");
    Ok(window)
}

/// 关闭菜单并清掉会话。
///
/// `only` 是**必须匹配**的 requestId：迟到的关闭/隐藏请求（例如新菜单已经
/// 打开后才到达的旧 Esc）只能收起它自己那一次菜单，不能把新菜单一起带走。
/// 传 `None` 表示"来源窗口没了/应用退出"，此时按当前会话处理。
pub fn dismiss(app: &tauri::AppHandle, only: Option<&str>, reason: &str) {
    let session = {
        let Ok(mut guard) = lock_session() else {
            return;
        };
        let matches = guard
            .as_ref()
            .is_some_and(|session| only.is_none_or(|request_id| session.request_id == request_id));
        if !matches {
            return;
        }
        guard.take()
    };
    let Some(session) = session else {
        return;
    };
    if let Ok(mut backdrop) = BACKDROP.lock() {
        *backdrop = None;
    }
    // 菜单不取得焦点，来源窗口始终保有键盘；关闭时也不用强制激活任何窗口。
    if let Some(window) = app.get_webview_window(MENU_LABEL) {
        let _ = hide_menu(&window);
    }
    let _ = app.emit_to(
        MENU_LABEL,
        "desktop-menu:reset",
        serde_json::json!({"requestId": session.request_id}),
    );
    emit_to_source(
        app,
        session.source.as_str(),
        "desktop-menu:closed",
        serde_json::json!({ "requestId": session.request_id, "reason": reason }),
    );
}

/// 来源窗口关闭 / 销毁时收起菜单，避免留下一个没有主人的浮窗。
pub fn on_source_event(app: &tauri::AppHandle, label: &str, event: &tauri::WindowEvent) {
    let owns_menu = lock_session()
        .ok()
        .and_then(|guard| guard.as_ref().map(|session| session.source == label))
        .unwrap_or(false);
    if !owns_menu {
        return;
    }
    // 不在这里处理 `Focused`：来源窗口的 WebView 子窗口拿到焦点时同样会触发它，
    // 用它收菜单等于每次右键都把菜单立刻关掉（见 `source_usable` 的说明）。
    if matches!(event, tauri::WindowEvent::Resized(_)) {
        if app
            .get_webview_window(label)
            .is_some_and(|window| window.is_minimized().unwrap_or(false))
        {
            dismiss(app, None, "source");
        }
    }
    if matches!(
        event,
        tauri::WindowEvent::Destroyed | tauri::WindowEvent::CloseRequested { .. }
    ) {
        dismiss(app, None, "source");
    }
}

struct Plan {
    window_pos: (i32, i32),
    window_size: (u32, u32),
    main: MenuPoint,
    submenu: Option<MenuPoint>,
    max_height: f64,
    scale: f64,
}

/// 纯几何：锚点 + 工作区 + 缩放 + 面板尺寸 → 窗口矩形与面板在窗口内的位置。
///
/// 全部使用物理像素计算；返回值里的面板坐标再除以 `scale` 变回 CSS 像素。
/// 抽成纯函数是为了能在没有窗口的测试里覆盖翻转与 clamp。
fn plan_layout(
    anchor_x: f64,
    anchor_y: f64,
    work: (f64, f64, f64, f64),
    scale: f64,
    main_size: (f64, f64),
    submenu: Option<(f64, f64, f64, f64)>,
) -> Plan {
    let (work_x, work_y, work_w, work_h) = work;
    let pad = WINDOW_PADDING * scale;
    let work_right = work_x + work_w;
    let work_bottom = work_y + work_h;

    let main_w = (main_size.0 * scale).max(1.0);
    let usable_h = (work_h - pad * 2.0).max(1.0);
    let main_h = (main_size.1 * scale).min(usable_h).max(1.0);
    let max_height = usable_h / scale;

    // 默认在锚点右下；右侧/下方放不下就翻到左侧/上方。
    let mut main_x = anchor_x;
    let mut main_y = anchor_y;
    if main_x + main_w + pad > work_right {
        main_x = anchor_x - main_w;
    }
    if main_y + main_h + pad > work_bottom {
        main_y = anchor_y - main_h;
    }
    main_x = main_x
        .max(work_x + pad)
        .min((work_right - main_w - pad).max(work_x + pad));
    main_y = main_y
        .max(work_y + pad)
        .min((work_bottom - main_h - pad).max(work_y + pad));

    let mut min_x = main_x;
    let mut min_y = main_y;
    let mut max_x = main_x + main_w;
    let mut max_y = main_y + main_h;

    let submenu_point = submenu.map(|(left, top, width, height)| {
        let sub_w = (width * scale).max(1.0);
        let sub_h = (height * scale).max(1.0);
        let mut sub_x = main_x + left * scale;
        if sub_x + sub_w + pad > work_right {
            sub_x = main_x - sub_w + SUBMENU_OVERLAP * scale;
        }
        let mut sub_y = main_y + top * scale;
        if sub_y + sub_h + pad > work_bottom {
            sub_y = main_y + main_h - sub_h;
        }
        sub_x = sub_x
            .max(work_x + pad)
            .min((work_right - sub_w - pad).max(work_x + pad));
        sub_y = sub_y
            .max(work_y + pad)
            .min((work_bottom - sub_h - pad).max(work_y + pad));
        min_x = min_x.min(sub_x);
        min_y = min_y.min(sub_y);
        max_x = max_x.max(sub_x + sub_w);
        max_y = max_y.max(sub_y + sub_h);
        (sub_x, sub_y)
    });

    let win_x = (min_x - pad).floor() as i32;
    let win_y = (min_y - pad).floor() as i32;
    let win_w = ((max_x + pad) - (min_x - pad)).ceil().max(1.0) as u32;
    let win_h = ((max_y + pad) - (min_y - pad)).ceil().max(1.0) as u32;

    Plan {
        window_pos: (win_x, win_y),
        window_size: (win_w, win_h),
        main: MenuPoint {
            x: (main_x - win_x as f64) / scale,
            y: (main_y - win_y as f64) / scale,
        },
        submenu: submenu_point.map(|(x, y)| MenuPoint {
            x: (x - win_x as f64) / scale,
            y: (y - win_y as f64) / scale,
        }),
        max_height,
        scale,
    }
}

include!("desktop_menu/presentation.rs");
