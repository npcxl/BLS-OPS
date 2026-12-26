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
