//! 极核右栏的内置浏览器。
//!
//! 网页由**独立的子 WebView** 渲染（不是 iframe）：站点兼容性与普通浏览器一致，
//! 也能正常工作在禁止 iframe 的站点上。前端只负责工具栏与占位区域，位置和尺寸
//! 每次布局变化都通过 `extreme_browser_bounds` 同步过来。
//!
//! # 安全边界
//!
//! * 只接受 `http` / `https`，拒绝带账号密码的 URL；
//! * 子 WebView 不写入任何 Tauri command 的 capability，且初始化脚本删掉
//!   `__TAURI_INTERNALS__` / `__TAURI__` —— 外部页面拿不到应用 IPC；
//! * 只允许子 WebView 打开 http(s)，其它协议一律拦下。

use serde::Serialize;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use tauri::{
    webview::PageLoadEvent, AppHandle, Emitter, LogicalPosition, LogicalSize, Manager,
    WebviewBuilder, WebviewUrl,
};

use crate::ops_error::{OpsError, OpsResult};

/// 子 WebView label 前缀：切对话重建时递增编号，避免 `close()` 尚未完全卸载旧视图时同 label 冲突。
const LABEL_PREFIX: &str = "extreme-browser";
const NAV_EVENT: &str = "extreme-browser-navigated";
const LOAD_EVENT: &str = "extreme-browser-load";
mod native_history;
use native_history::BrowserHistoryState;

static NEXT_LABEL_ID: AtomicU64 = AtomicU64::new(1);

/// 最近一次由主窗口发起导航时的归属（workspaceId + 请求版本 + 当前子视图 label）。
/// 页面自己点链接不会改它，所以事件仍归当前对话；切对话时由 open 覆盖。
static SESSION: Mutex<BrowserSession> = Mutex::new(BrowserSession {
    workspace_id: String::new(),
    token: String::new(),
    label: String::new(),
});

struct BrowserSession {
    workspace_id: String,
    token: String,
    label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserNavigated {
    url: String,
    session: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserLoad {
    session: String,
    loading: bool,
}

fn next_label() -> String {
    let id = NEXT_LABEL_ID.fetch_add(1, Ordering::Relaxed);
    format!("{LABEL_PREFIX}-{id}")
}

fn current_label() -> Option<String> {
    let current = SESSION.lock().ok()?;
    (!current.label.is_empty()).then(|| current.label.clone())
}

fn active_webview(app: &AppHandle) -> Option<tauri::Webview> {
    let label = current_label()?;
    app.get_webview(&label)
}

fn set_session(workspace_id: &str, token: &str, label: &str) {
    if let Ok(mut current) = SESSION.lock() {
        workspace_id.clone_into(&mut current.workspace_id);
        token.clone_into(&mut current.token);
        label.clone_into(&mut current.label);
    }
}

fn session_for(workspace_id: &str) -> Option<String> {
    let current = SESSION.lock().ok()?;
    (current.workspace_id == workspace_id).then(|| current.token.clone())
}

fn is_current_session(token: &str) -> bool {
    SESSION.lock().is_ok_and(|current| current.token == token)
}

fn bad_url(reason: &str) -> OpsError {
    OpsError::from_stage("input", reason.to_string())
}

fn parse_web_url(raw: &str) -> OpsResult<tauri::Url> {
    let url: tauri::Url = raw.trim().parse().map_err(|_| bad_url("不是合法的网址"))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(bad_url("只支持 http / https 网址"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad_url("网址里不能带账号密码"));
    }
    Ok(url)
}

fn clamp_size(width: f64, height: f64) -> LogicalSize<f64> {
    LogicalSize::new(width.max(80.0), height.max(80.0))
}

/// 校验并修正原生子视图边界：
/// - 明显越界或太小一律拒绝，防止铺满窗口；
/// - 允许高分屏缩放（125%/150%/175%）或缩放过渡帧产生的 ≤ 4px 舍入误差并收敛回客户区内。
fn fit_bounds(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    inner: LogicalSize<f64>,
) -> OpsResult<(LogicalPosition<f64>, LogicalSize<f64>)> {
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width < 80.0
        || height < 80.0
    {
        return Err(bad_url("网页区域太小或坐标无效"));
    }
    let tolerance = 4.0;
    if x < -tolerance
        || y < -tolerance
        || x + width > inner.width + tolerance
        || y + height > inner.height + tolerance
    {
        return Err(bad_url("网页区域超出窗口客户区"));
    }
    let clamped_x = x.clamp(0.0, (inner.width - 80.0).max(0.0));
    let clamped_y = y.clamp(0.0, (inner.height - 80.0).max(0.0));
    let max_width = (inner.width - clamped_x).max(0.0);
    let max_height = (inner.height - clamped_y).max(0.0);
    let clamped_width = width.min(max_width);
    let clamped_height = height.min(max_height);
    if clamped_width < 80.0 || clamped_height < 80.0 {
        return Err(bad_url("网页区域太小或坐标无效"));
    }
    Ok((
        LogicalPosition::new(clamped_x, clamped_y),
        clamp_size(clamped_width, clamped_height),
    ))
}

/// 原生子视图必须落在主窗口客户区内：越界/太小一律拒绝，前端保持隐藏。
#[cfg(test)]
fn validate_bounds(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    inner: LogicalSize<f64>,
) -> OpsResult<()> {
    fit_bounds(x, y, width, height, inner).map(|_| ())
}

fn window_inner_logical(window: &tauri::Window) -> OpsResult<LogicalSize<f64>> {
    let scale = window
        .scale_factor()
        .map_err(|error| OpsError::from_stage("io", error.to_string()))?;
    let size = window
        .inner_size()
        .map_err(|error| OpsError::from_stage("io", error.to_string()))?;
    Ok(LogicalSize::new(
        size.width as f64 / scale,
        size.height as f64 / scale,
    ))
}

/// 打开（或复用）浏览器子 WebView，并落到指定位置。
#[tauri::command]
pub async fn extreme_browser_open(
    app: AppHandle,
    url: String,
    workspace_id: String,
    session: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> OpsResult<bool> {
    let parsed = parse_web_url(&url)?;
    let window = app
        .get_window("main")
        .ok_or_else(|| OpsError::from_stage("io", "主窗口不存在"))?;
    let (pos, size) = fit_bounds(x, y, width, height, window_inner_logical(&window)?)?;
    if let Some(webview) = active_webview(&app) {
        if session_for(&workspace_id).is_some() {
            let label = webview.label().to_string();
            set_session(&workspace_id, &session, &label);
            webview
                .hide()
                .and_then(|_| webview.set_position(pos))
                .and_then(|_| webview.set_size(size))
                .map_err(|error| OpsError::from_stage("io", error))?;
            if webview.url().is_ok_and(|current| current == parsed) {
                return Ok(false);
            }
            webview
                .navigate(parsed)
                .map_err(|error| OpsError::from_stage("io", error))?;
            return Ok(true);
        }
        // 切换对话必须销毁旧视图避免残留历史栈；忽略已销毁的旧视图错误。
        let _ = webview.hide();
        let _ = webview.close();
    }

    let label = next_label();
    set_session(&workspace_id, &session, &label);
    let emitter = app.clone();
    let navigation_workspace = workspace_id.clone();
    let builder = WebviewBuilder::new(label.as_str(), WebviewUrl::External(parsed))
        // 外部页面不需要、也不应该拿到应用的 IPC。
        .initialization_script("delete window.__TAURI_INTERNALS__; delete window.__TAURI__;")
        .on_navigation(move |url| {
            let allowed = matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none();
            if let Some(session) = session_for(&navigation_workspace).filter(|_| allowed) {
                let _ = emitter.emit(
                    NAV_EVENT,
                    BrowserNavigated {
                        url: url.as_str().to_string(),
                        session,
                    },
                );
            }
            allowed
        })
        .on_page_load(move |webview, payload| {
            let Some(session) = session_for(&workspace_id) else {
                return;
            };
            let loading = matches!(payload.event(), PageLoadEvent::Started);
            let _ = webview
                .app_handle()
                .emit(LOAD_EVENT, BrowserLoad { session, loading });
        });
    let webview = window
        .add_child(builder, pos, size)
        .map_err(|error| OpsError::from_stage("io", error.to_string()))?;
    /*
     * 创建后先隐藏，再把 bounds 落一次；真正 show 由前端在 bounds 成功后调用。
     * 有的平台初始 bounds 晚一帧生效，先显示就会整块铺满窗口。
     */
    let _ = webview.hide();
    let _ = webview.set_position(pos);
    let _ = webview.set_size(size);
    Ok(true)
}

/// 同步子 WebView 的位置与尺寸（拖宽、展开、窗口缩放都走它）。
#[tauri::command]
pub fn extreme_browser_bounds(
    app: AppHandle,
    session: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> OpsResult<()> {
    if !is_current_session(&session) {
        return Ok(());
    }
    let Some(webview) = active_webview(&app) else {
        return Ok(());
    };
    let window = app
        .get_window("main")
        .ok_or_else(|| OpsError::from_stage("io", "主窗口不存在"))?;
    let (pos, size) = fit_bounds(x, y, width, height, window_inner_logical(&window)?)?;
    webview
        .set_position(pos)
        .and_then(|_| webview.set_size(size))
        .map_err(|error| OpsError::from_stage("io", error.to_string()))
}

/// 导航到新地址。
#[tauri::command]
pub fn extreme_browser_navigate(app: AppHandle, url: String, session: String) -> OpsResult<()> {
    let parsed = parse_web_url(&url)?;
    let webview =
        active_webview(&app).ok_or_else(|| OpsError::from_stage("io", "浏览器还没打开"))?;
    if !is_current_session(&session) {
        return Err(bad_url("浏览器会话已切换"));
    }
    webview
        .navigate(parsed)
        .map_err(|error| OpsError::from_stage("io", error.to_string()))
}

/// 显示 / 隐藏（切标签、开 Modal、切对话都只隐藏，不销毁页面）。
#[tauri::command]
pub fn extreme_browser_show(app: AppHandle, shown: bool, session: String) -> OpsResult<()> {
    if !is_current_session(&session) {
        return Ok(());
    }
    let Some(webview) = active_webview(&app) else {
        return Ok(());
    };
    if shown {
        webview
            .show()
            .map_err(|error| OpsError::from_stage("io", error.to_string()))
    } else {
        webview
            .hide()
            .map_err(|error| OpsError::from_stage("io", error.to_string()))
    }
}

/// 后退 / 前进：历史栈交给页面自己维护。
#[tauri::command]
pub fn extreme_browser_history(app: AppHandle, delta: i32, session: String) -> OpsResult<()> {
    if !is_current_session(&session) {
        return Ok(());
    }
    let Some(webview) = active_webview(&app) else {
        return Ok(());
    };
    let script = if delta < 0 {
        "window.history.back()"
    } else {
        "window.history.forward()"
    };
    webview
        .eval(script)
        .map_err(|error| OpsError::from_stage("io", error.to_string()))
}

#[tauri::command]
pub async fn extreme_browser_history_state(
    app: AppHandle,
    session: String,
) -> OpsResult<BrowserHistoryState> {
    if !is_current_session(&session) {
        return Ok(BrowserHistoryState::default());
    }
    let Some(webview) = active_webview(&app) else {
        return Ok(BrowserHistoryState::default());
    };
    let (send, receive) = tokio::sync::oneshot::channel();
    webview
        .with_webview(move |platform| {
            let result = if is_current_session(&session) {
                native_history::read(platform)
            } else {
                Ok(BrowserHistoryState::default())
            };
            let _ = send.send(result);
        })
        .map_err(|error| OpsError::from_stage("io", error))?;
    receive
        .await
        .map_err(|error| OpsError::from_stage("io", error))?
}

#[tauri::command]
pub fn extreme_browser_reload(app: AppHandle, session: String) -> OpsResult<()> {
    if !is_current_session(&session) {
        return Ok(());
    }
    let Some(webview) = active_webview(&app) else {
        return Ok(());
    };
    webview
        .reload()
        .map_err(|error| OpsError::from_stage("io", error.to_string()))
}

/// 关掉子 WebView（退出超能 / 应用关闭时）。
#[tauri::command]
pub fn extreme_browser_close(app: AppHandle) -> OpsResult<()> {
    if let Some(webview) = active_webview(&app) {
        webview
            .close()
            .map_err(|error| OpsError::from_stage("io", error.to_string()))?;
    }
    set_session("", "", "");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{fit_bounds, validate_bounds};
    use tauri::LogicalSize;

    /// 输入已是逻辑像素：100% / 125% / 150% 都在调用前除过 scale，
    /// 这里只验证“必须落在客户区内、不能太小”。
    #[test]
    fn bounds_must_fit_inside_the_client_area() {
        let inner = LogicalSize::new(1200.0, 800.0);
        assert!(validate_bounds(0.0, 0.0, 400.0, 600.0, inner).is_ok());
        assert!(validate_bounds(900.0, 100.0, 400.0, 700.0, inner).is_err());
        assert!(validate_bounds(0.0, 0.0, 40.0, 600.0, inner).is_err());
        assert!(validate_bounds(f64::NAN, 0.0, 400.0, 600.0, inner).is_err());
    }

    #[test]
    fn bounds_clamps_small_dpi_rounding_drift_into_client_area() {
        let inner = LogicalSize::new(1200.0, 800.0);
        let (pos, size) = fit_bounds(800.0, 100.0, 402.5, 702.0, inner).unwrap();
        assert_eq!(pos.x, 800.0);
        assert_eq!(pos.y, 100.0);
        assert_eq!(size.width, 400.0);
        assert_eq!(size.height, 700.0);
    }
}
