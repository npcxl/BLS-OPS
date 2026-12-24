/// 超能模式的服务器操作 Agent（工具协议、风险分级、多轮循环）。
pub mod agent;
/// 整机配置备份 / 恢复（服务器、分组、凭据元数据、指纹、项目、设置）。
pub mod backup;
/// First/second-layer server capability recognition — the P3 pipeline start.
pub mod capability_probe;
/// P4 Linux 命令智能中心：知识库、检索与安全执行（P4.0–P4.3）。
pub mod command_center;
mod commands;
/// 高性能数据库工作台（MySQL 原生协议、SSH 隧道、查询任务、CSV 导出）。
pub mod database;
/// 本地 SQLite 持久化。`pub` 是为了让 `tests/` 里的真实集成测试能用与
/// 生产完全相同的 schema/迁移，而不是在测试里手抄一份建表 SQL。
pub mod db;
/// P5.0 智能部署中心领域模型（应用/环境/服务/方案图/运行/版本）。
///
/// 只建模与校验，**不执行任何部署**：模型里没有任何自由文本命令字段，
/// 校验层拒绝一切含 shell 元字符的输入（见模块文档）。
pub mod deployment;
/// Fourth-layer deployment adapter registry.
pub mod deployment_adapter;
/// Round 1 of project discovery: enumerate real deployment instances.
pub mod deployment_collector;
/// 桌面级右键菜单：独立透明窗口、屏幕定位与动作路由。
pub mod desktop_menu;
/// 桌面右下角通知：首次使用时建窗，后续排队复用。
mod desktop_notification;
/// 桌面浮窗（菜单 / 通知）共用的原生窗口几何操作。
mod desktop_surface;
/// On-demand directory-size calculation (SFTP `du` / recursive walk).
pub mod dirsize;
/// Container and image management over the live session (P3-1.3).
pub mod docker;
/// 编辑器历史版本（保存前把旧内容留在本机，支持查看与恢复）。
pub mod editor_history;
/// 本地编辑器同步（VS Code/Cursor 等编辑远程文件，保存自动回传服务器）。
pub mod editor_sync;
/// 服务器运行环境探测（Nginx 在宿主机 / Docker / Compose）。纯逻辑 + 只读采集。
pub mod env_probe;
/// 超能模式对话的压缩导出与安全导入（`.blschat`，含 SHA-256 校验与全量 ID 重分配）。
pub mod extreme_chat_archive;
mod extreme_chat_archive_servers;
#[cfg(test)]
mod extreme_chat_archive_tests;
mod git_access;
/// journald log querying (P3-1.2).
pub mod journal;
mod keyring;
#[cfg(target_os = "macos")]
mod mac_shell;
/// MCP 服务管理 + 最小客户端（stdio / HTTP JSON-RPC）。
pub mod mcp;
/// 本机 MCP 运行环境解析（uv / uvx / Node / npx / Docker），检测与启动共用。
pub mod mcp_runtime;
/// Public so the integration tests in `tests/` can drive the real monitoring
/// layer against an in-process SSH server.
pub mod monitor;
/// Nginx site and configuration management (P3-1.4).
pub mod nginx;
/// Windows Graphics Capture：给通知窗口持续提供背后的实时画面。
#[cfg(target_os = "windows")]
mod notification_capture;
/// 非 Windows：同名空实现，通知窗口退回主题底色（无实时画面）。
#[cfg(not(target_os = "windows"))]
#[path = "notification_capture_stub.rs"]
mod notification_capture;
/// 命令层统一错误（stage / message / detail / retryable），前端 `toAppError` 直接消费。
pub mod ops_error;
pub mod output_adapter;
pub mod project_discovery;
/// 项目级部署准备检查（针对单个项目，而非全局可行性图谱）。纯逻辑，无 I/O。
pub mod project_readiness;
/// Shared helpers for running fixed commands on a session.
pub mod remote;
/// The security boundary: every management command is built here (P3-2.4).
pub mod safe;
/// 服务识别目录与宿主路径归属判定（P3 只读判定的单一事实来源：
/// 镜像 / 单元 / 端口 → 服务，路径 → 系统目录还是项目根）。纯判定，零 I/O。
pub mod service_catalog;
/// Public so the integration tests in `tests/` can drive the real SSH layer.
pub mod ssh;
mod state;
/// systemd service management (P3-1.1).
pub mod systemd;
/// 文件传输任务中心（上传 / 下载队列，可取消、可重试）。
pub mod transfer;
/// 远程回收站（删除先移动，可恢复）。
pub mod trash;
/// 系统托盘：点 X 隐藏窗口到托盘（不退出），托盘恢复/退出。
mod tray;
/// 原生窗口材质（Acrylic）与网页主题的同步，以及不可用时的实色回退。
pub mod window_material;
#[cfg(target_os = "windows")]
mod windows_main;
/// 实例业务分类器：应用服务 / 基础设施 / 系统组件 / 待归类 四个互斥集合。
/// 只在后端做判定，React 只展示结果。纯逻辑，零 I/O。
pub mod workload_class;

use tauri::{Emitter, Manager};

/// macOS 原生应用菜单栏：WKWebView 依赖系统的 Edit 菜单项才能响应
/// Cmd+C / Cmd+V / Cmd+X / Cmd+A / Cmd+Z 等基础编辑快捷键，同时提供标准的
/// 应用与窗口菜单项（刻意不绑定 Cmd+W 到 CloseWindow，避免抢走工作台关标签快捷键）。
#[cfg(target_os = "macos")]
fn build_macos_menu(app: &tauri::App) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, PredefinedMenuItem, Submenu};

    let app_menu = Submenu::with_items(
        app,
        "Ops Workbench",
        true,
        &[
            &PredefinedMenuItem::about(app, None, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;

    let edit_menu = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;

    let window_menu = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;

    Menu::with_items(app, &[&app_menu, &edit_menu, &window_menu])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // rustls 需要一个进程级 CryptoProvider。reqwest（updater）与 mysql_async
    // 共用同一个 rustls；这里显式安装 ring，避免第一次数据库 TLS 握手时
    // rustls 因“没有默认 provider”而 panic。重复安装返回 Err，忽略即可。
    let _ = rustls::crypto::ring::default_provider().install_default();

    let context = tauri::generate_context!();
    #[cfg(target_os = "windows")]
    let context = {
        let mut context = context;
        // 创建时就隐藏，避免先显示透明的 WebView2 宿主再调整大小。
        if let Some(main) = context
            .config_mut()
            .app
            .windows
            .iter_mut()
            .find(|w| w.label == "main")
        {
            main.visible = false;
        }
        context
    };

    tauri::Builder::default()
        // Native open/save dialogs: the file panel needs "upload" to work from
        // a click, not only from a drag & drop.
        .plugin(tauri_plugin_dialog::init())
        // Opens external links (e.g. the GitHub releases page from the updater
        // panel) in the user's real browser. A bare `<a target="_blank">` is a
        // no-op inside the Tauri WebView, which is why the manual-download link
        // used to do nothing. It only ever *opens URLs* — it never launches an
        // installer, so the "no shell.open" rule of the updater still holds.
        .plugin(tauri_plugin_opener::init())
        // Clipboard via Rust instead of `navigator.clipboard`: the WebView's
        // async clipboard API makes WebView2 raise a native permission prompt
        // ("http://tauri.localhost wants to see text and images copied to the
        // clipboard") on every paste. Reading/writing from the Rust side needs
        // no such permission and never prompts.
        .plugin(tauri_plugin_clipboard_manager::init())
        // P5.1 auto-update. Signature verification is **always on**: the public
        // key ships inside `tauri.conf.json` (plugins.updater.pubkey) and is
        // embedded into the binary by `generate_context!`, so a `.sig` it does
        // not match aborts the install. No frontend switch can bypass it.
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Only used to relaunch the app once an update has been installed.
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Windows 在首次显示前由 initTheme 按用户设置应用材质，避免重复切换。
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    // Keep the larger default within the current display's usable area.
                    if let Some(monitor) = window
                        .current_monitor()
                        .ok()
                        .flatten()
                        .or_else(|| window.primary_monitor().ok().flatten())
                    {
                        let scale = monitor.scale_factor();
                        let work = monitor.work_area();
                        let width =
                            1440.0_f64.min((work.size.width as f64 / scale - 32.0).max(980.0));
                        let height =
                            820.0_f64.min((work.size.height as f64 / scale - 32.0).max(620.0));
                        let target = tauri::LogicalSize::new(width, height);
                        if !cfg!(target_os = "windows")
                            || window.inner_size().ok() != Some(target.to_physical(scale))
                        {
                            let _ = window.set_size(target);
                            let _ = window.center();
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    window_material::apply(&window, "light", true);
                }
            }
            #[cfg(target_os = "windows")]
            windows_main::prepare(app.handle());
            let base_dir = dirs::data_local_dir()
                .or_else(dirs::data_dir)
                .unwrap_or_else(|| {
                    std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
                });
            let db_path = base_dir.join("ops-workbench").join("ops-workbench.sqlite3");
            let app_db = db::AppDb::new(db_path.clone());
            if let Err(e) = app_db.init() {
                eprintln!("[setup] DB init failed: {:#}", e);
                return Err(e.into());
            }
            commands::recover_work_automations(&app_db)?;
            let ops_state = state::AppState::new(app_db);
            app.manage(ops_state.clone());
            commands::start_security_workers(ops_state, app.handle().clone());
            #[cfg(target_os = "macos")]
            {
                let menu = build_macos_menu(app)?;
                app.set_menu(menu)?;
            }
            #[cfg(not(target_os = "macos"))]
            tray::init(app)?;
            #[cfg(target_os = "macos")]
            if !mac_shell::install(app) {
                tray::init(app)?;
            }
            Ok(())
        })
        // 点 X = 隐藏到托盘（SSH 会话保持），**绝不退出**；真正的退出只走
        // 托盘菜单 Quit（tray.rs → app.exit）。这是用户裁决的交互，勿回退。
        .on_window_event(|window, event| {
            #[cfg(target_os = "windows")]
            windows_main::on_event(window, event);
            // 来源窗口关闭 / 销毁 → 收起菜单，避免留下没有主人的浮窗。
            if window.label() != desktop_menu::MENU_LABEL {
                desktop_menu::on_source_event(window.app_handle(), window.label(), event);
            }
            #[cfg(target_os = "macos")]
            let intercept_main = window.label() == "main";
            #[cfg(not(target_os = "macos"))]
            let intercept_main = true;

            if intercept_main {
                match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        // 收起前通知前端：有后台任务在跑时要弹一条桌面提醒。
                        let _ = window.emit("app:collapsed", ());
                        let _ = window.hide();
                    }
                    tauri::WindowEvent::Resized(_) => {
                        if window.is_minimized().unwrap_or(false) {
                            let _ = window.emit("app:collapsed", ());
                        }
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(target_os = "windows")]
            windows_main::windows_main_ready,
            #[cfg(target_os = "macos")]
            mac_shell::mac_ui,
            #[cfg(target_os = "macos")]
            mac_shell::mac_next_link,
            // diagnostics
            commands::app_info,
            commands::latest_release_notes,
            // 窗口材质：light/dark 切换时同步 Acrylic 与原生主题
            window_material::app_window_material,
            // 桌面级右键菜单（独立透明窗口）
            desktop_menu::desktop_menu_show,
            desktop_menu::desktop_menu_pending,
            desktop_menu::desktop_menu_report,
            desktop_menu::desktop_menu_layout,
            desktop_menu::desktop_menu_present,
            desktop_menu::desktop_menu_backdrop,
            desktop_menu::desktop_menu_select,
            desktop_menu::desktop_menu_take_selection,
            desktop_menu::desktop_menu_close,
            desktop_menu::desktop_menu_cancel,
            desktop_menu::desktop_menu_blur,
            desktop_menu::desktop_menu_key,
            // 桌面右下角通知（单窗口 + 队列）
            desktop_notification::desktop_notification_push,
            desktop_notification::desktop_notification_pending,
            desktop_notification::desktop_notification_present,
            desktop_notification::desktop_notification_set_motion,
            desktop_notification::desktop_notification_activate,
            desktop_notification::desktop_notification_decide,
            desktop_notification::desktop_notification_frame,
            desktop_notification::desktop_notification_debug_texture,
            desktop_notification::desktop_notification_dismiss,
            desktop_notification::desktop_notification_clear_extreme,
            // 快捷键独立窗口
            commands::open_shortcuts_window,
            // 配置备份 / 恢复（整机迁移）
            commands::backup_export,
            commands::backup_preview,
            commands::backup_import,
            // 外部链接兜底：opener 插件失败时由 Rust 调系统命令打开
            commands::open_external_url,
            commands::reveal_in_folder,
            commands::reveal_attachment_data,
            // tray menu labels follow the frontend locale
            commands::tray_set_labels,
            // servers
            commands::server_list,
            commands::server_get,
            commands::server_save,
            commands::server_delete,
            commands::server_set_favorite,
            commands::server_move_to_group,
            commands::server_test_connection,
            commands::group_list,
            commands::group_save,
            commands::group_delete,
            // credentials — note: there is deliberately no way to read a secret
            // back into the WebView.
            commands::credential_list,
            commands::git_grant_list,
            commands::git_grant_save,
            commands::git_grant_delete,
            commands::git_grant_test,
            commands::credential_save,
            commands::credential_delete,
            // 私钥文件导入：受限读取（大小 + 私钥格式），只返回内容、不落库。
            commands::credential_read_private_key_file,
            // known hosts
            commands::known_host_list,
            commands::known_host_get,
            commands::known_host_delete,
            commands::known_host_trust,
            // sessions / history / audit
            commands::session_list,
            commands::session_stats,
            commands::history_record,
            commands::history_list,
            commands::audit_log_list,
            // ssh
            commands::ssh_connect,
            commands::ssh_connect_monitor,
            commands::ssh_input,
            commands::ssh_exec,
            commands::ssh_cd,
            commands::ssh_resize,
            // 右栏手动终端：现有连接上的独立 PTY 通道
            commands::ssh_shell_open,
            commands::ssh_shell_input,
            commands::ssh_shell_resize,
            commands::ssh_shell_close,
            commands::ssh_shell_tail,
            commands::ssh_set_encoding,
            commands::ssh_get_encoding,
            commands::ssh_keepalive,
            commands::ssh_status,
            commands::ssh_disconnect,
            // monitoring — read-only Linux metrics, fixed built-in commands
            commands::monitor_system_info,
            commands::monitor_cpu,
            commands::monitor_memory,
            commands::monitor_disks,
            commands::monitor_network,
            commands::monitor_processes,
            commands::monitor_snapshot,
            // sftp — file browsing and management over the live session
            commands::sftp_open,
            commands::sftp_list_dir,
            commands::sftp_realpath,
            commands::sftp_stat,
            commands::sftp_close,
            commands::sftp_upload,
            commands::sftp_write_file,
            commands::sftp_write_bytes,
            commands::sftp_write_chunk,
            commands::sftp_stage_finish,
            commands::sftp_remove,
            commands::sftp_rename,
            commands::sftp_copy,
            commands::sftp_mkdir,
            commands::sftp_touch,
            commands::sftp_read_file,
            commands::sftp_write_file,
            commands::sftp_save_editor_file,
            commands::editor_history_list,
            commands::editor_history_read,
            commands::sftp_read_binary,
            commands::sftp_download_file,
            // 文件传输任务中心
            commands::transfer_upload,
            commands::transfer_download,
            commands::transfer_list,
            commands::transfer_cancel,
            commands::transfer_retry,
            commands::transfer_clear_finished,
            // 回收站：删除默认移动，恢复与永久删除分开
            commands::trash_move,
            commands::trash_list,
            commands::trash_restore,
            commands::trash_purge,
            commands::trash_empty,
            // editor sync — open remote files/folders with a local editor
            // (VS Code / Cursor / …) and push saves back over SFTP
            commands::editor_list_available,
            commands::editor_sync_open,
            commands::editor_sync_close,
            commands::editor_sync_list,
            // vscode remote-ssh — open a remote folder in the user's editor
            commands::vscode_open_remote_folder,
            // directory size (on-demand, background)
            commands::directory_size_start,
            commands::directory_size_cancel,
            commands::directory_size_status,
            commands::directory_size_status_many,
            // services — systemd (P3-1.1)
            commands::service_list,
            commands::service_action,
            commands::service_status,
            // log centre — journald (P3-1.2)
            commands::journal_query,
            commands::journal_disk_usage,
            // command centre (P4.0–P4.3)
            commands::command_search,
            commands::command_execute,
            commands::command_probe_tools,
            commands::command_toggle_favorite,
            commands::command_favorites,
            commands::command_catalog_meta,
            commands::command_param_values,
            commands::command_match_text,
            // docker (P3-1.3)
            commands::docker_snapshot,
            commands::docker_logs,
            commands::docker_inspect_container,
            commands::docker_container_action,
            commands::docker_image_remove,
            commands::docker_prune,
            // server environment probing (read-only, drives terminal suggestions)
            commands::probe_nginx_environment,
            // nginx (P3-1.4)
            commands::nginx_sites,
            commands::nginx_config,
            commands::nginx_save_config,
            commands::nginx_test,
            commands::nginx_reload,
            commands::nginx_set_site_enabled,
            // project discovery (P3 read-only)
            commands::project_scan_start,
            commands::project_scan_cancel,
            commands::project_scan_status,
            commands::project_scan_result,
            commands::capability_profile,
            commands::project_review_set,
            commands::project_review_list,
            commands::project_readiness_check,
            commands::project_inventory_load,
            commands::confirmed_projects_list,
            commands::project_merge_set,
            commands::project_merges_list,
            // legacy project records retained as P5 foundation
            commands::project_list,
            commands::project_get,
            commands::project_save,
            commands::project_delete,
            // deployment IPC is intentionally not exposed in P3; retained as P5 foundation
            //
            // ---- P5.0 智能部署中心（结构化模型 CRUD） ----
            //
            // 全部是"读写自己的 SQLite 模型"：不连 SSH、不跑命令、不产生运行记录。
            // `deployment_run_*` / `deployment_release_*` 只读（执行留给后续阶段）。
            commands::deployment_application_list,
            commands::deployment_application_get,
            commands::deployment_application_save,
            commands::deployment_application_delete,
            commands::deployment_environment_list,
            commands::deployment_environment_get,
            commands::deployment_environment_save,
            commands::deployment_environment_delete,
            commands::deployment_service_unit_list,
            commands::deployment_service_unit_get,
            commands::deployment_service_unit_save,
            commands::deployment_service_unit_delete,
            commands::deployment_service_unit_link_project,
            commands::deployment_service_unit_unlink_project,
            commands::deployment_service_units_for_project,
            commands::deployment_service_relation_list,
            commands::deployment_service_relation_save,
            commands::deployment_service_relation_delete,
            commands::deployment_capacity_get,
            commands::deployment_capacity_save,
            commands::deployment_domain_list,
            commands::deployment_domain_save,
            commands::deployment_domain_delete,
            commands::deployment_config_list,
            commands::deployment_config_save,
            commands::deployment_config_delete,
            commands::deployment_secret_list,
            commands::deployment_secret_save,
            commands::deployment_secret_delete,
            commands::deployment_artifact_list,
            commands::deployment_artifact_save,
            commands::deployment_artifact_delete,
            commands::deployment_plan_list,
            commands::deployment_plan_get,
            commands::deployment_plan_save,
            commands::deployment_plan_delete,
            commands::deployment_run_list,
            commands::deployment_run_get,
            commands::deployment_release_list,
            commands::deployment_release_get,
            commands::deployment_release_save,
            commands::deployment_release_delete,
            commands::deployment_release_active,
            // ---- P5.1 制品导入与多服务识别 ----
            //
            // 分析阶段只读本地文件（+ 服务器目录的只读清单），**不执行任何上传内容**；
            // 上传只在用户点"上传"时发生，且走 `.part` + 哈希校验 + 原子改名。
            commands::deployment_artifact_import_start,
            commands::deployment_artifact_import_status,
            commands::deployment_artifact_import_list,
            commands::deployment_artifact_import_cancel,
            commands::deployment_artifact_import_retry,
            commands::deployment_artifact_import_confirm,
            commands::deployment_artifact_import_delete,
            commands::deployment_artifact_upload,
            // ---- P5.2 部署方案生成（确定性规则引擎 + 知识库；AI 可选）----
            //
            // 只读输入 + 只写本机 SQLite；`confirm` 落成的是一份 **draft** 计划
            // （审批标记原样保留），批准与执行属于后续阶段。
            commands::deployment_proposal_generate,
            commands::deployment_proposal_list,
            commands::deployment_proposal_get,
            commands::deployment_proposal_confirm,
            commands::deployment_proposal_reject,
            commands::deployment_proposal_delete,
            commands::deployment_policy_get,
            commands::deployment_policy_save,
            // ---- P5.5 AI 提供方（密钥只进钥匙串，SQLite 只有引用）----
            commands::ai_provider_list,
            commands::ai_provider_get,
            commands::ai_provider_models,
            commands::ai_free_models,
            commands::ai_provider_save,
            commands::ai_provider_delete,
            commands::ai_provider_set_default,
            commands::ai_provider_test,
            commands::ai_provider_test_draft,
            commands::ai_chat,
            commands::ai_chat_stream,
            commands::ai_chat_agent,
            commands::ai_chat_cancel,
            // 超能 Agent：多轮循环跑在 Rust 侧，前端只收事件与审批
            commands::agent_start,
            commands::agent_snapshot,
            commands::agent_operation_list,
            commands::agent_approve,
            commands::agent_answer_question,
            commands::agent_child_control,
            commands::agent_steer,
            commands::agent_resume,
            commands::agent_cancel,
            commands::agent_abandon,
            commands::agent_rebind_session,
            // MCP 服务管理：配置 / 测试连接 / 能力刷新 / 工具启停
            commands::mcp_server_list,
            commands::mcp_server_save,
            commands::mcp_server_delete,
            commands::extreme_export_report,
            commands::mcp_preview,
            commands::mcp_server_test,
            commands::mcp_server_test_draft,
            commands::mcp_registry_search,
            commands::mcp_runtime_status,
            commands::mcp_tool_set_enabled,
            // 文件变更审阅：列表只给摘要，Diff 正文按需加载
            commands::agent_file_changes,
            commands::agent_file_changes_net,
            commands::agent_file_change_record,
            commands::agent_file_change_detail,
            commands::agent_task_changes_save,
            // 超能服务列表：复查 / 类型化动作准备与执行 / 脱敏服务详情
            commands::extreme_service_reverify,
            commands::extreme_service_action_prepare,
            commands::extreme_service_action_execute,
            commands::extreme_service_detail,
            commands::extreme_task_save,
            commands::extreme_workspace_list,
            commands::extreme_workspace_sync,
            commands::extreme_chat_export,
            commands::extreme_chat_import_preview,
            commands::extreme_chat_import,
            commands::extreme_memory_list,
            commands::extreme_memory_context,
            commands::extreme_memory_save,
            commands::extreme_memory_delete,
            commands::extreme_memory_clear,
            commands::extreme_context_tasks,
            // ---- 极核：实时日志（独立于问答任务的 SSH 长连接） ----
            commands::extreme_log_start,
            commands::extreme_log_stop,
            commands::extreme_panel_widen,
            commands::extreme_panel_resize,
            commands::extreme_pick_workspace_folders,
            commands::extreme_task_list,
            commands::work_automation_list,
            commands::work_automation_save,
            commands::work_automation_change,
            commands::work_automation_run,
            commands::security_snapshot,
            commands::security_probe,
            commands::security_log_access,
            commands::security_apply,
            commands::security_watch,
            commands::security_database_targets,
            commands::security_database_watch,
            commands::security_action,
            commands::security_mail,
            commands::security_mail_preview,
            commands::notification_channels,
            commands::notification_create,
            commands::notification_action,
            commands::security_export_node,
            commands::extreme_task_rename,
            commands::extreme_task_delete,
            // ---- 极核：右栏内置浏览器（独立子 WebView） ----
            commands::extreme_browser_open,
            commands::extreme_browser_bounds,
            commands::extreme_browser_navigate,
            commands::extreme_browser_show,
            commands::extreme_browser_history,
            commands::extreme_browser_history_state,
            commands::extreme_browser_reload,
            commands::extreme_browser_close,
            // ---- P5.5 用户知识库 ----
            commands::deployment_knowledge_list,
            commands::deployment_knowledge_get,
            commands::deployment_knowledge_save,
            commands::deployment_knowledge_versions,
            commands::deployment_knowledge_restore,
            commands::deployment_knowledge_archive,
            commands::deployment_knowledge_usage,
            commands::deployment_knowledge_search_test,
            commands::deployment_knowledge_update_meta,
            commands::deployment_knowledge_import_markdown,
            // ---- P5.6 用户 Memory（主界面以它为主，Knowledge 在高级管理）----
            commands::deployment_memory_list,
            commands::deployment_memory_upsert,
            commands::deployment_memory_set_status,
            commands::deployment_memory_delete,
            commands::deployment_memory_clear,
            commands::deployment_memory_record_result,
            // ---- P5.5 AI 复核（后台任务 + 事件；不阻塞确定性方案）----
            commands::deployment_proposal_ai_review,
            commands::deployment_proposal_ai_review_status,
            commands::deployment_proposal_ai_review_cancel,
            // ---- P5.6 统一部署会话（"确认并开始部署"的唯一入口）----
            commands::deployment_session_create,
            commands::deployment_session_get,
            commands::deployment_session_list,
            commands::deployment_session_events,
            commands::deployment_session_ask,
            commands::deployment_session_answer,
            commands::deployment_session_confirm_and_start,
            // P5.6：AI 分析（组装提示词 → 七道校验 → 确定性计划图；**不部署**）。
            commands::deployment_session_analyze,
            // ---- P5.3 类型化 Workflow Engine ----
            //
            // 预检与运行：所有远程命令都经 `safe::Capability`，所有动作都是
            // 类型化枚举（没有命令字符串），Secret 只从钥匙串读取且不进日志。
            commands::deployment_run_preflight,
            commands::deployment_run_start,
            commands::deployment_run_approve_node,
            commands::deployment_run_resume,
            commands::deployment_run_cancel,
            commands::deployment_run_rollback,
            // ---- P5.4 DNS / SSL 指导（V1：只指引与验证，不调服务商 API）----
            commands::deployment_dns_guidance,
            commands::deployment_ssl_plan,
            // ---- 数据库工作台（MySQL 原生协议）----
            //
            // 密码只在钥匙串；查询结果走 pull 批次；取消走独立控制连接。
            commands::db_profile_list,
            commands::db_profile_get,
            commands::db_profile_save,
            commands::db_profile_delete,
            commands::db_test_connection,
            commands::db_connect,
            commands::db_session_info,
            commands::db_disconnect,
            commands::db_profile_status,
            commands::db_profile_close,
            commands::db_use_database,
            commands::db_metadata_databases,
            commands::db_metadata_tables,
            commands::db_metadata_table,
            commands::db_schema_change_preview,
            commands::db_schema_change_apply,
            commands::db_table_schema_preview,
            commands::db_table_schema_apply,
            commands::db_table_operation_preview,
            commands::db_table_operation_apply,
            commands::db_metadata_invalidate,
            commands::db_table_browse,
            commands::db_read_cell,
            commands::db_chat_connect,
            commands::db_chat_query_kind,
            commands::db_chat_query_start,
            commands::db_chat_redis_expire,
            commands::db_chat_redis_subscribe,
            commands::db_query_start,
            commands::db_query_next,
            commands::db_query_cancel,
            commands::db_query_release,
            commands::db_query_state,
            commands::db_mutate_apply,
            commands::db_pick_export_path,
            commands::db_export_start,
            commands::db_export_status,
            commands::db_export_outcome,
            commands::db_export_cancel,
            commands::db_export_remove,
            commands::db_history_list,
            commands::db_history_record,
            commands::db_history_clear,
            commands::db_open_sql_file,
            commands::db_save_sql_file,
            commands::db_module_info,
            commands::db_engines_catalog,
            commands::db_redis_connect,
            commands::db_redis_scan,
            commands::db_redis_key_info,
            commands::db_redis_read_value,
            commands::db_redis_hash_scan,
            commands::db_redis_set_scan,
            commands::db_redis_list_page,
            commands::db_redis_zset_page,
            commands::db_redis_write_string,
            commands::db_redis_write_hash_field,
            commands::db_redis_write_list,
            commands::db_redis_write_set,
            commands::db_redis_write_zset,
            commands::db_redis_key_delete,
            commands::db_redis_key_create,
            commands::db_redis_key_expire,
            commands::db_redis_key_rename,
            commands::db_redis_publish,
            commands::db_redis_subscribe,
            commands::db_redis_unsubscribe,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            // macOS：窗口隐藏后点 Dock 图标也要能把主窗口唤回来
            // （Windows 走托盘单击恢复，见 tray.rs）。
            #[cfg(target_os = "macos")]
            match event {
                tauri::RunEvent::Reopen { .. } => tray::show_main(app_handle),
                tauri::RunEvent::Opened { urls } => mac_shell::open_links(app_handle, &urls),
                _ => {}
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (app_handle, event);
            }
        });
}
