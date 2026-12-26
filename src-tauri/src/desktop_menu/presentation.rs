/// 打开（或就地替换）菜单。
#[tauri::command]
pub async fn desktop_menu_show(
    app: tauri::AppHandle,
    window: WebviewWindow,
    payload: MenuShowPayload,
) -> Result<(), String> {
    // 菜单窗口自己不能当来源：否则菜单里再右键会递归。
    if window.label() == MENU_LABEL {
        return Err("菜单窗口不能打开菜单".into());
    }
    let mut actions = HashSet::new();
    collect_actions(&payload.items, &mut actions)?;

    let theme = normalize_theme(&payload.theme);
    let cold = app.get_webview_window(MENU_LABEL).is_none();
    ensure_window(&app, &theme)?;

    let previous = {
        let mut guard = lock_session()?;
        guard.replace(Session {
            request_id: payload.request_id.clone(),
            revision: 0,
            measure: None,
            source: window.label().to_string(),
            payload: payload.clone(),
            actions,
            material: "solid".into(),
            phase: Phase::Staged,
            last_geometry: None,
        })
    };
    if let Some(previous) = previous {
        emit_to_source(
            &app,
            previous.source.as_str(),
            "desktop-menu:closed",
            serde_json::json!({"requestId": previous.request_id, "reason": "replace"}),
        );
    }

    // 这里**不动原生窗口**。连续右键时窗口正显示着上一条菜单：提前挪过去
    // 会让旧内容先滑到新位置、再被换成新内容（用户看到的就是"跳动"）。
    // 窗口还没显示时，唯一的定位时机是 present —— 那时的几何已经量好。
    app.emit_to(MENU_LABEL, "desktop-menu:show", &payload)
        .map_err(|error| format!("无法通知菜单窗口：{error}"))?;
    eprintln!(
        "[desktop-menu] show {} from {}",
        payload.request_id,
        window.label()
    );

    // **用 IPC 返回值确认页面活着**，不依赖 `desktop-menu:shown` 事件。
    //
    // 之前是"发完事件就返回、等页面回事件"，那条链路一旦丢一次事件，来源
    // 窗口的兜底计时器就会把刚显示的菜单收掉 —— 用户看到的是"闪一下、点了
    // 没反应"。现在这里等页面走到**测量**（present 前的最后一步）：等到了
    // 就说明它活着，立刻返回 Ok；等不到就销毁窗口并报错，调用方直接回退到
    // 页面内菜单。返回值比事件可靠，也没有时序竞争。
    //
    // 注意：这里在 async 命令里，不能跨 await 持有会话锁。
    let request_id = payload.request_id.clone();
    // 首次打开包含 WebView 冷启动，复用时仍按原超时回退。
    let timeout = if cold { 2000 } else { PAGE_RESPONSE_TIMEOUT };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout);
    loop {
        match lock_session()?.as_ref() {
            Some(session) if session.request_id == request_id => {
                if session.measure.is_some() {
                    break;
                }
            }
            // 旧的异步请求已取消或被替换，不能让旧计时器销毁新菜单。
            _ => return Ok(()),
        }
        if std::time::Instant::now() >= deadline {
            eprintln!("[desktop-menu] menu page unresponsive; rebuilding window");
            if let Some(window) = app.get_webview_window(MENU_LABEL) {
                let _ = window.destroy();
            }
            dismiss(&app, Some(&request_id), "menu-dead");
            return Err("菜单窗口未响应".into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Ok(())
}

/// 菜单窗口加载完成后拉取当前请求（事件可能早于页面就绪）。
#[tauri::command]
pub fn desktop_menu_pending(window: WebviewWindow) -> Option<MenuShowPayload> {
    require_menu_window(&window).ok()?;
    lock_session()
        .ok()
        .and_then(|guard| guard.as_ref().map(|session| session.payload.clone()))
}

/// 菜单窗口把自身的运行时错误回报给来源窗口。
///
/// 这个窗口没有用户可见的界面，它的报错只出现在它自己的 DevTools 里 ——
/// 而用户只看得到"右键没反应"。把错误转发出去，来源窗口能弹一条带原因的
/// 提示，问题就不再是黑盒。
#[tauri::command]
pub fn desktop_menu_report(
    app: tauri::AppHandle,
    window: WebviewWindow,
    message: String,
) -> Result<(), String> {
    require_menu_window(&window)?;
    eprintln!("[desktop-menu] page error: {message}");
    let source = lock_session()
        .ok()
        .and_then(|guard| guard.as_ref().map(|session| session.source.clone()));
    if let Some(source) = source {
        emit_to_source(
            &app,
            source.as_str(),
            "desktop-menu:failed",
            serde_json::json!({ "message": message }),
        );
    }
    Ok(())
}

/// 这几个命令只给菜单窗口用：主窗口没有理由读取或改写菜单窗口的会话。
fn require_menu_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == MENU_LABEL {
        Ok(())
    } else {
        Err("该命令只对菜单窗口开放".into())
    }
}

/// 计算一次布局：锚点（来源窗口客户区 CSS 像素）→ 屏幕物理像素，再按锚点
/// 所在显示器的工作区与 DPI 得出窗口矩形、面板偏移与可用高度。
///
/// 只读会话、**不碰原生窗口**：`layout` 用它做显示前迭代，`present` 用同一份
/// 计算做最终提交，两条路径永远一致（页面拿到的偏移就是窗口最终的几何）。
fn resolve_plan(
    app: &tauri::AppHandle,
    request_id: &str,
    width: f64,
    height: f64,
    submenu: Option<SubmenuRect>,
) -> Result<(Plan, String), String> {
    let (source_label, material, anchor) = {
        let guard = lock_session()?;
        let session = guard.as_ref().ok_or("没有打开的菜单")?;
        if session.request_id != request_id {
            return Err("菜单已过期".into());
        }
        (
            session.source.clone(),
            session.material.clone(),
            session.payload.anchor.clone(),
        )
    };

    let source = app
        .get_webview_window(&source_label)
        .ok_or("来源窗口已关闭")?;
    if !source_usable(&source) {
        return Err("来源窗口已不可用".into());
    }

    let source_scale = source.scale_factor().unwrap_or(1.0);
    let inner = source
        .inner_position()
        .map_err(|error| format!("无法读取来源窗口位置：{error}"))?;
    let anchor_x = inner.x as f64 + anchor.x * source_scale;
    let anchor_y = inner.y as f64 + anchor.y * source_scale;

    // tao 在 macOS 上用 `CGDisplayBounds`（逻辑坐标）匹配点，其余平台用物理坐标。
    #[cfg(target_os = "macos")]
    let (probe_x, probe_y) = (anchor_x / source_scale, anchor_y / source_scale);
    #[cfg(not(target_os = "macos"))]
    let (probe_x, probe_y) = (anchor_x, anchor_y);

    let monitor = source
        .monitor_from_point(probe_x, probe_y)
        .ok()
        .flatten()
        .or_else(|| source.current_monitor().ok().flatten())
        .ok_or("无法确定菜单所在的显示器")?;
    let work = monitor.work_area();
    let work_rect = (
        work.position.x as f64,
        work.position.y as f64,
        work.size.width as f64,
        work.size.height as f64,
    );

    // 用**锚点所在显示器**的缩放：菜单窗口接着会被移到那里。用窗口当前的
    // scale 会拿到上一次所在屏幕的 DPI，多显示器不同缩放时尺寸就不对了。
    let plan = plan_layout(
        anchor_x,
        anchor_y,
        work_rect,
        monitor.scale_factor(),
        (width, height),
        submenu.map(|rect| (rect.left, rect.top, rect.width, rect.height)),
    );
    Ok((plan, material))
}

fn to_menu_layout(plan: &Plan, material: String) -> MenuLayout {
    MenuLayout {
        main: plan.main,
        submenu: plan.submenu,
        max_height: plan.max_height,
        material,
    }
}

/// 显示前测量：只算几何，**不动原生窗口**。
///
/// 页面按返回值应用 max-height 再测一次，尺寸稳定后才调用
/// [`desktop_menu_present`]；首次出现时尺寸/位置/翻转已是最终值，
/// 不存在"先显示再翻转"，也不需要靠动画掩盖位移。
#[tauri::command]
pub async fn desktop_menu_layout(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
    revision: u64,
    width: f64,
    height: f64,
    submenu: Option<SubmenuRect>,
) -> Result<MenuLayout, String> {
    require_menu_window(&window)?;
    eprintln!(
        "[desktop-menu] layout {request_id} rev {revision} size {width}x{height} submenu={}",
        submenu.is_some()
    );
    let (plan, material) = resolve_plan(&app, &request_id, width, height, submenu)?;
    {
        let mut guard = lock_session()?;
        let session = guard.as_mut().ok_or("没有打开的菜单")?;
        if session.request_id != request_id {
            return Err("菜单已过期".into());
        }
        if !session.accept_revision(revision) {
            return Err(format!("布局请求已过期（revision {revision}）"));
        }
        session.measure = Some(Measure {
            width,
            height,
            submenu,
        });
    }
    Ok(to_menu_layout(&plan, material))
}

/// 定稿并显示：**一次**原生调用同时提交尺寸、位置与可见性。
///
/// 用最后一次被接受的测量重算几何（位置/DPI/边界只在原生侧算），所以页面
/// 拿到的 `layout` 偏移与窗口最终几何必然一致；窗口第一次出现在屏幕上时
/// 就已经是最终位置，不存在"先显示再翻转"。
#[tauri::command]
pub fn desktop_menu_present(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
    revision: Option<u64>,
) -> Result<(), String> {
    require_menu_window(&window)?;
    // 显示用的是**最后一次被接受的测量**：页面不必把尺寸再传一遍，
    // 也就不存在"present 的尺寸和 layout 的尺寸不一致"这种中间状态。
    let measure = {
        let guard = lock_session()?;
        let session = guard.as_ref().ok_or("没有打开的菜单")?;
        if session.request_id != request_id {
            return Err("菜单已过期".into());
        }
        session.measure.ok_or("菜单还没有测量尺寸")?
    };
    // 原生侧重算几何：位置/DPI/边界一律自己算，页面只提供内容尺寸。
    let (plan, _material) = resolve_plan(
        &app,
        &request_id,
        measure.width,
        measure.height,
        measure.submenu,
    )?;
    let geometry = (plan.window_pos, plan.window_size);
    let (source, needs_show, was_visible) = {
        let mut guard = lock_session()?;
        let session = guard.as_mut().ok_or("没有打开的菜单")?;
        if session.request_id != request_id {
            return Err("菜单已过期".into());
        }
        if let Some(revision) = revision {
            if !session.accept_present_revision(revision) {
                return Err(format!("布局请求已过期（revision {revision}）"));
            }
        }
        // 已经显示、几何也没变：**一次原生调用都不做**。
        // 重复的 SetWindowPos/ShowWindow 会让这个"透明 + 材质"的窗口整块重绘，
        // 连带着主窗口的 Acrylic 一起闪 —— 子菜单只是展开/收起时的高频路径。
        let was_visible = session.phase == Phase::Visible;
        let needs_show = !was_visible || session.last_geometry != Some(geometry);
        session.last_geometry = Some(geometry);
        (session.source.clone(), needs_show, was_visible)
    };
    let need_backdrop = cfg!(target_os = "windows")
        && (!was_visible || EXCLUDED_FROM_CAPTURE.load(Ordering::Relaxed))
        && (needs_show
            || BACKDROP
                .lock()
                .ok()
                .is_none_or(|b| b.as_ref().is_none_or(|f| f.request_id != request_id)));
    if need_backdrop {
        if let Some(pixels) =
            capture_backdrop(geometry.0 .0, geometry.0 .1, geometry.1 .0, geometry.1 .1)
        {
            let seq = BACKDROP_SEQ.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut guard) = BACKDROP.lock() {
                *guard = Some(BackdropFrame {
                    request_id: request_id.clone(),
                    seq,
                    width: geometry.1 .0,
                    height: geometry.1 .1,
                    scale: plan.scale as f32,
                    pixels: Arc::new(pixels),
                });
            }
        }
    }
    if needs_show {
        if let Err(error) = set_geometry(&window, geometry, true) {
            dismiss(&app, Some(&request_id), "layout-error");
            return Err(error);
        }
        let mut guard = lock_session()?;
        if let Some(session) = guard.as_mut() {
            if session.request_id == request_id {
                session.phase = Phase::Visible;
            }
        }
    }
    // 告诉来源窗口"菜单真的出现了"：它据此撤掉兜底计时器，
    // 也把"菜单已经可交互"这件事和 pending 的生命周期对齐。
    emit_to_source(
        &app,
        source.as_str(),
        "desktop-menu:shown",
        serde_json::json!({ "requestId": request_id }),
    );
    eprintln!("[desktop-menu] present {request_id} -> source {source:?} (shown emitted)");
    Ok(())
}

/// 返回菜单窗口背后的实时桌面截图，供 Windows 独立菜单窗口在前端绘制真实模糊。
/// 二进制格式：`seq(u64 LE) + width(u32 LE) + height(u32 LE) + scale(f32 LE) + RGBA`。
#[tauri::command]
pub fn desktop_menu_backdrop(window: WebviewWindow, request_id: String) -> tauri::ipc::Response {
    let empty = || tauri::ipc::Response::new(vec![0u8; 20]);
    if window.label() != MENU_LABEL {
        return empty();
    }
    let frame = BACKDROP.lock().ok().and_then(|guard| {
        guard
            .as_ref()
            .filter(|f| f.request_id == request_id)
            .cloned()
    });
    let Some(frame) = frame else {
        return empty();
    };
    let mut payload = Vec::with_capacity(20 + frame.pixels.len());
    payload.extend_from_slice(&frame.seq.to_le_bytes());
    payload.extend_from_slice(&frame.width.to_le_bytes());
    payload.extend_from_slice(&frame.height.to_le_bytes());
    payload.extend_from_slice(&frame.scale.to_le_bytes());
    payload.extend_from_slice(&frame.pixels);
    tauri::ipc::Response::new(payload)
}

/// 菜单窗口回传被选中的动作。只认当前 `requestId` 下登记过的 `actionId`。
#[tauri::command]
pub fn desktop_menu_select(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
    action_id: String,
) -> Result<(), String> {
    require_menu_window(&window)?;
    let mut guard = lock_session()?;
    let session = guard.as_ref().ok_or("没有打开的菜单")?;
    if session.request_id != request_id {
        // 旧菜单的迟到事件：既不执行、也不影响新菜单的会话。
        return Err("菜单已过期".into());
    }
    if !session.actions.contains(&action_id) {
        return Err("未登记的动作".into());
    }
    let session = guard.take().ok_or("没有打开的菜单")?;
    drop(guard);

    trace(format!("select {} {}", session.request_id, action_id));
    // 第一路：把选择放进信箱。来源窗口会轮询 `desktop_menu_take_selection`，
    // 这条路不依赖事件，事件丢了动作也不会丢。
    if let Ok(mut slot) = lock_selection() {
        *slot = Some(Selection {
            request_id: session.request_id.clone(),
            action_id: action_id.clone(),
        });
    }

    let _ = app.emit_to(
        MENU_LABEL,
        "desktop-menu:reset",
        serde_json::json!({"requestId": session.request_id}),
    );
    // 第二路：事件通知（快路径）。
    emit_to_source(
        &app,
        session.source.as_str(),
        "desktop-menu:select",
        serde_json::json!({ "requestId": session.request_id, "actionId": action_id }),
    );
    eprintln!(
        "[desktop-menu] select {} {action_id} -> source {:?} (emitted)",
        session.request_id, session.source
    );
    if let Some(window) = app.get_webview_window(MENU_LABEL) {
        let _ = hide_menu(&window);
    }
    emit_to_source(
        &app,
        session.source.as_str(),
        "desktop-menu:closed",
        serde_json::json!({ "requestId": session.request_id, "reason": "select" }),
    );
    Ok(())
}

/// 取走并清空信箱里的选择（来源窗口轮询）。只返回属于该 requestId 的那一条。
#[tauri::command]
pub fn desktop_menu_take_selection(window: WebviewWindow, request_id: String) -> Option<String> {
    if window.label() == MENU_LABEL {
        return None;
    }
    let mut guard = lock_selection().ok()?;
    let matches = guard
        .as_ref()
        .is_some_and(|selection| selection.request_id == request_id);
    if !matches {
        return None;
    }
    let taken = guard.take().map(|selection| selection.action_id);
    trace(format!("take {request_id} -> {taken:?}"));
    taken
}

/// Esc / 点击窗口内的透明区域时由菜单窗口调用。
///
/// 只收起**它自己那一次**菜单：新菜单已经打开后才到达的迟到 close
/// 不能把新菜单一起带走。
#[tauri::command]
pub fn desktop_menu_close(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
    reason: String,
) -> Result<(), String> {
    require_menu_window(&window)?;
    trace(format!("close {request_id} reason={reason}"));
    dismiss(&app, Some(&request_id), &reason);
    Ok(())
}

#[tauri::command]
pub fn desktop_menu_key(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
    key: String,
) -> Result<(), String> {
    if !matches!(
        key.as_str(),
        "ArrowDown" | "ArrowUp" | "ArrowLeft" | "ArrowRight" | "Home" | "End" | "Enter" | "Escape"
    ) {
        return Err("不支持的菜单按键".into());
    }
    let allowed = lock_session()?.as_ref().is_some_and(|session| {
        session.request_id == request_id && session.source == window.label()
    });
    if !allowed {
        return Ok(());
    }
    app.emit_to(
        MENU_LABEL,
        "desktop-menu:key",
        serde_json::json!({"requestId": request_id, "key": key}),
    )
    .map_err(|error| error.to_string())
}

/// 来源窗口明确要求收起菜单（左键点击 / Tab / 滚动）。
///
/// 只认**它自己那一次**请求：新菜单已经打开后才到达的迟到取消不会误伤。
#[tauri::command]
pub fn desktop_menu_cancel(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
    reason: Option<String>,
) -> Result<(), String> {
    let owned = lock_session()?.as_ref().is_some_and(|session| {
        session.request_id == request_id && session.source == window.label()
    });
    let reason = reason.as_deref().unwrap_or("outside");
    eprintln!("[desktop-menu] cancel {request_id} owned={owned} reason={reason}");
    if owned {
        dismiss(&app, Some(&request_id), reason);
    }
    Ok(())
}

/// DOM blur is only a hint: WebView2 child windows can blur the source while
/// the same native app window is still foreground. Never consume its actions
/// or hide the popup until the OS foreground window actually belongs elsewhere.
#[tauri::command]
pub fn desktop_menu_blur(
    app: tauri::AppHandle,
    window: WebviewWindow,
    request_id: String,
) -> Result<bool, String> {
    let owned = lock_session()?.as_ref().is_some_and(|session| {
        session.request_id == request_id && session.source == window.label()
    });
    if !owned {
        return Ok(false);
    }
    #[cfg(target_os = "windows")]
    let external = {
        use std::ffi::c_void;
        #[link(name = "user32")]
        extern "system" {
            fn GetForegroundWindow() -> *mut c_void;
            fn GetAncestor(hwnd: *mut c_void, flags: u32) -> *mut c_void;
        }
        let source = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
        let menu = app
            .get_webview_window(MENU_LABEL)
            .and_then(|menu| menu.hwnd().ok())
            .map(|hwnd| hwnd.0 as usize);
        // A null foreground occurs during activation transitions. It does not
        // establish that the user switched away, so leave this menu intact.
        unsafe {
            let foreground = GetForegroundWindow();
            let root = GetAncestor(foreground, 2) as usize; // GA_ROOT
            !foreground.is_null() && foreground_is_external(source, menu, root)
        }
    };
    #[cfg(not(target_os = "windows"))]
    let external = !window.is_focused().unwrap_or(true)
        && !app
            .get_webview_window(MENU_LABEL)
            .is_some_and(|menu| menu.is_focused().unwrap_or(false));
    eprintln!("[desktop-menu] blur {request_id} external={external}");
    if external {
        dismiss(&app, Some(&request_id), "blur");
    }
    Ok(external)
}

fn foreground_is_external(source: usize, menu: Option<usize>, foreground: usize) -> bool {
    foreground != 0 && foreground != source && menu != Some(foreground)
}

#[cfg(test)]
mod tests {
    use super::plan_layout;

    #[test]
    fn blur_requires_an_external_native_foreground() {
        assert!(!super::foreground_is_external(10, Some(20), 10));
        assert!(!super::foreground_is_external(10, Some(20), 20));
        assert!(!super::foreground_is_external(10, Some(20), 0));
        assert!(super::foreground_is_external(10, Some(20), 30));
    }

    const WORK: (f64, f64, f64, f64) = (0.0, 0.0, 1920.0, 1040.0);

    #[test]
    fn menu_opens_at_anchor_when_it_fits() {
        let plan = plan_layout(100.0, 100.0, WORK, 1.0, (220.0, 180.0), None);
        assert_eq!(plan.main.x, 16.0);
        assert_eq!(plan.main.y, 16.0);
        assert_eq!(plan.window_size, (252, 212));
    }

    #[test]
    fn menu_flips_left_and_up_near_bottom_right() {
        let plan = plan_layout(1910.0, 1030.0, WORK, 1.0, (220.0, 180.0), None);
        assert_eq!(plan.main.x, 16.0);
        assert_eq!(plan.main.y, 16.0);
        assert_eq!(plan.window_size, (252, 212));
    }

    #[test]
    fn submenu_beyond_right_edge_flips_left_of_main() {
        let plan = plan_layout(
            1500.0,
            100.0,
            WORK,
            1.0,
            (220.0, 200.0),
            Some((214.0, 0.0, 200.0, 160.0)),
        );
        // 主菜单在 x=1500，子菜单翻到主菜单左侧并整体进入工作区。
        assert!(plan.submenu.unwrap().x < plan.main.x);
        assert_eq!(plan.window_pos, (1290, 84));
        assert_eq!(plan.window_size, (446, 232));
    }

    #[test]
    fn tall_menu_is_clamped_and_reports_scrollable_height() {
        let plan = plan_layout(20.0, 20.0, WORK, 1.0, (220.0, 4000.0), None);
        assert_eq!(plan.window_size, (252, 1040));
        assert!((plan.max_height - 1008.0).abs() < 0.001);
    }

    #[test]
    fn negative_monitor_origin_is_respected() {
        let work = (-1920.0, -200.0, 1920.0, 1040.0);
        let plan = plan_layout(-100.0, -50.0, work, 1.0, (220.0, 180.0), None);
        assert_eq!(plan.window_pos, (-336, -66));
        assert_eq!(plan.main.x, 16.0);
        assert_eq!(plan.main.y, 16.0);
    }

    #[test]
    fn hidpi_scales_panel_and_window() {
        let plan = plan_layout(100.0, 100.0, WORK, 1.5, (220.0, 180.0), None);
        assert_eq!(plan.window_size, (378, 318));
        assert_eq!(plan.main.x, 16.0);
        assert_eq!(plan.main.y, 16.0);
    }

    /// 面板在**屏幕**上的原点（物理像素）——子菜单展开/收起时必须保持不变。
    fn main_screen_origin(plan: &super::Plan, scale: f64) -> (f64, f64) {
        (
            plan.window_pos.0 as f64 + plan.main.x * scale,
            plan.window_pos.1 as f64 + plan.main.y * scale,
        )
    }

    /// 子菜单向右展开：窗口变大，主面板屏幕位置不动。
    #[test]
    fn opening_a_submenu_keeps_the_main_panel_in_place() {
        let collapsed = plan_layout(600.0, 300.0, WORK, 1.0, (220.0, 200.0), None);
        let expanded = plan_layout(
            600.0,
            300.0,
            WORK,
            1.0,
            (220.0, 200.0),
            Some((214.0, 40.0, 200.0, 160.0)),
        );
        assert_eq!(
            main_screen_origin(&collapsed, 1.0),
            main_screen_origin(&expanded, 1.0)
        );
        // 窗口向右变宽，主面板在窗口内的偏移保持 16px 边距。
        assert!(expanded.window_size.0 > collapsed.window_size.0);
        assert_eq!(expanded.main.x, collapsed.main.x);
    }

    /// 子菜单被迫翻到左侧：窗口原点左移，主面板偏移同步右移，
    /// 屏幕位置仍然不动 —— 用户看不到主菜单"被推开"。
    #[test]
    fn submenu_flipping_left_does_not_shift_the_main_panel() {
        let collapsed = plan_layout(1800.0, 300.0, WORK, 1.0, (220.0, 200.0), None);
        let expanded = plan_layout(
            1800.0,
            300.0,
            WORK,
            1.0,
            (220.0, 200.0),
            Some((214.0, 40.0, 260.0, 160.0)),
        );
        assert_eq!(
            main_screen_origin(&collapsed, 1.0),
            main_screen_origin(&expanded, 1.0)
        );
        assert!(expanded.window_pos.0 < collapsed.window_pos.0);
        assert!(expanded.main.x > collapsed.main.x);
    }

    /// 高 DPI 下同一条约束同样成立（窗口尺寸与偏移都按 scale 放大）。
    #[test]
    fn submenu_keeps_the_main_panel_place_at_hidpi() {
        let collapsed = plan_layout(600.0, 300.0, WORK, 1.5, (220.0, 200.0), None);
        let expanded = plan_layout(
            600.0,
            300.0,
            WORK,
            1.5,
            (220.0, 200.0),
            Some((214.0, 40.0, 200.0, 160.0)),
        );
        assert_eq!(
            main_screen_origin(&collapsed, 1.5),
            main_screen_origin(&expanded, 1.5)
        );
    }

    /// 底部：窗口整体留在工作区内，且 max_height 是"内容可用高度"，
    /// 页面据此在**显示前**截断，不会出现"先显示再压扁"。
    #[test]
    fn bottom_anchor_never_leaves_the_work_area() {
        let plan = plan_layout(800.0, 1035.0, WORK, 1.0, (220.0, 400.0), None);
        let bottom = plan.window_pos.1 as f64 + plan.window_size.1 as f64;
        assert!(bottom <= WORK.3, "窗口底边 {bottom} 超出工作区");
        assert!(plan.window_pos.1 >= 0);
        assert!(plan.max_height > 0.0);
        // 面板高度已经被压到可用高度以内：present 时不需要二次改高。
        assert!(plan.window_size.1 as f64 <= WORK.3);
    }

    // ── 显示状态机 ─────────────────────────────────────────────────────────
    //
    // `Session` 依赖窗口与会话表，这里只覆盖纯逻辑：revision 的接受规则。

    fn session_with_revision(revision: u64) -> super::Session {
        super::Session {
            request_id: "req".into(),
            revision,
            measure: None,
            source: "main".into(),
            payload: super::MenuShowPayload {
                request_id: "req".into(),
                theme: "light".into(),
                anchor: super::MenuAnchor { x: 0.0, y: 0.0 },
                width: 220.0,
                items: serde_json::json!([]),
            },
            actions: Default::default(),
            material: "solid".into(),
            phase: super::Phase::Staged,
            last_geometry: None,
        }
    }

    #[test]
    fn layout_revisions_must_increase() {
        let mut session = session_with_revision(0);
        assert!(session.accept_revision(1));
        assert!(session.accept_revision(2));
        // 迟到的旧测量不能把窗口挪回旧位置。
        assert!(!session.accept_revision(2));
        assert!(!session.accept_revision(1));
        assert_eq!(session.revision, 2);
    }

    #[test]
    fn present_accepts_the_final_revision_but_never_goes_backwards() {
        let mut session = session_with_revision(3);
        // 定稿用的就是最后一次测量的 revision：相等允许。
        assert!(session.accept_present_revision(3));
        // 更旧的 present 迟到（例如两次测量都没返回就显示完了）直接拒绝。
        assert!(!session.accept_present_revision(2));
        assert_eq!(session.revision, 3);
    }

    #[test]
    fn a_replaced_menu_starts_from_revision_zero() {
        // 新请求的 revision 从头开始；旧请求的 revision 不会把它卡住。
        let mut session = session_with_revision(0);
        assert!(session.accept_revision(1));
        assert_eq!(session.phase, super::Phase::Staged);
    }
}
