//! Native GPUI entry point and application composition root for Airlock.

mod alerts;
mod approval;
mod attachments;
mod brands;
mod browser;
mod catalog;
mod chat_notes;
pub mod chat_state;
pub mod chat_task;
mod checkpoint;
mod cluster;
pub mod config;
mod config_writer;
mod conversation_actions;
mod conversation_model;
mod data_deletion;
mod data_tools;
pub mod display;
mod file_changes;
mod file_icons;
pub mod gpui_app;
pub mod gpui_chat;
mod gpui_chrome;
pub mod gpui_commands;
mod gpui_editor;
mod gpui_events;
mod gpui_inspector;
mod gpui_logs;
mod gpui_management;
mod gpui_mcp;
mod gpui_memory;
mod gpui_menu;
mod gpui_notifications;
mod gpui_pages;
pub mod gpui_palette;
pub mod gpui_panels;
mod gpui_picker;
pub mod gpui_providers;
pub mod gpui_server_view;
pub mod gpui_servers;
pub mod gpui_sessions;
pub mod gpui_settings;
mod gpui_transfers;
pub mod gpui_views;
mod gpui_workspace;
mod inspector_tabs;
mod job_store;
mod legacy;
mod live_logs;
mod local_commands;
pub mod mcp;
mod mcp_market;
mod mcp_ui;
pub mod model;
mod monitor;
mod native;
mod navigation;
mod operations;
mod opskey;
pub mod platform;
mod preferences;
mod publication;
mod reconnect;
mod recovery;
mod resources;
pub mod runtime;
pub mod scheduler;
pub mod selftest;
pub mod server_service;
mod spaces;
mod terminal;
mod terminal_options;
#[cfg(windows)]
mod windows_tray;
mod work_git;
mod work_update;
mod workflow;

use anyhow::Context;
use gpui::prelude::*;
use gpui::{App, KeyBinding};

use rust_ops_common::events::EventBus;
use rust_ops_common::logging::{self, LoggingConfig, DEFAULT_LOG_FILE};
use rust_ops_common::paths::AppPaths;
use rust_ops_storage::Store;

use crate::chat_state::ChatState;
use crate::config::{ConfigStore, UI_STATE_FILE};
use crate::gpui_app::{
    CloseModal, DesktopApp, FocusComposer, NewChat, OpenPalette, OpenSettings, ShowAuxServer,
    ShowAuxSystem, ShowAuxTasks, ToggleRightPanel, ToggleSidebar,
};

/// Starts logging, storage, the Tokio runtime and the native GPUI window.
pub fn run() -> anyhow::Result<()> {
    // reqwest/rustls need a process-level crypto provider.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let paths = AppPaths::discover().map_err(anyhow::Error::new)?;
    paths
        .ensure_dirs()
        .with_context(|| format!("无法创建应用数据目录: {}", paths.data_dir().display()))?;
    #[cfg(windows)]
    let Some(instance) = windows_tray::Instance::acquire(paths.data_dir())?
    else {
        return Ok(());
    };
    logging::init_logging(&paths.log_dir(), LoggingConfig::from_env())
        .map_err(|error| anyhow::anyhow!("初始化日志失败: {error}"))?;

    log::info!(
        "Airlock {} 启动 (GPUI) | 平台: {} | 数据目录: {} | 日志文件: {}",
        env!("CARGO_PKG_VERSION"),
        platform::platform_summary(),
        paths.data_dir().display(),
        paths.log_dir().join(DEFAULT_LOG_FILE).display()
    );

    platform::configure_platform();

    let store = Store::new(paths.db_file());
    store.init().context("初始化本地数据库失败")?;
    let workspace = store.default_workspace().context("初始化默认工作区失败")?;
    let config_store = ConfigStore::new(paths.config_file(UI_STATE_FILE));
    let mut config = config_store.load();
    let imported = legacy::on_start(&store, workspace.id, &config_store, &mut config);
    match recovery::prepare(&store, !config.ui.disable_recovery_memory) {
        Ok(n) if n > 0 => log::info!("已从近期操作记录提取 {n} 条纠错方法"),
        Err(_) => log::warn!("操作纠错记忆初始化失败"),
        _ => {}
    }
    // Legacy imports always stay in the original workspace. Restore the user's last selection separately.
    let workspace = config
        .ui
        .last_chat
        .and_then(|id| store.workspace_for_session(id).ok().flatten())
        .unwrap_or(workspace);
    let mut chat = ChatState::load(&store, workspace.id);
    chat.workspace_name = workspace.name.clone();
    let servers = store.list_servers().unwrap_or_else(|error| {
        log::warn!("读取服务器列表失败: {error}");
        Vec::new()
    });
    let providers = store.list_providers().unwrap_or_else(|error| {
        log::warn!("读取模型提供商失败: {error}");
        Vec::new()
    });
    let default_provider = store.default_provider().unwrap_or_else(|error| {
        log::warn!("读取默认模型失败: {error}");
        None
    });
    log::info!(
        "本地数据已就绪：{} 个会话，{} 台服务器，{} 个模型提供商",
        chat.sessions.len(),
        servers.len(),
        providers.len()
    );

    if let Some(id) = config
        .ui
        .last_chat
        .filter(|id| Some(*id) != chat.current_session && chat.sessions.iter().any(|s| s.id == *id))
    {
        chat.select_session(&store, id);
    }

    let events = EventBus::new();
    // Subscribe before any task can start so no event is missed.
    let receiver = events.subscribe();
    match imported {
        Ok(Some(report)) => {
            log::info!("{}", report.summary());
        }
        Err(_) => {
            log::warn!("旧版数据读取失败，将在下次启动时重试");
            events.notify(
                rust_ops_common::events::NoticeLevel::Warning,
                "导入未完成，请关闭旧版后重启 Airlock 重试",
            );
        }
        Ok(None) => {}
    }
    let runtime = runtime::AppRuntime::new(events.clone()).context("无法创建 Tokio 运行时")?;
    log::info!(
        "Tokio 后台运行时已启动，工作线程 {} 个",
        runtime.worker_threads()
    );
    let server_service = server_service::ServerService::new(store.clone(), events.clone());

    let model = model::UiModel::new();

    let platform = gpui_platform::current_platform(false);
    gpui::Application::with_platform(platform.clone()).run(move |cx: &mut App| {
        #[cfg(windows)]
        cx.set_global(browser::BrowserHost(platform));
        // WindowOptions::app_id does not set the Windows taskbar identity.
        // Set it at process scope before any window or notification is created.
        #[cfg(windows)]
        cx.set_app_identity(platform::APP_ID, "Airlock");
        #[cfg(windows)]
        rust_ops_ui::theme::init_windows_fonts(cx);
        gpui_kit::init(cx);
        rust_ops_ui::text_input::bind_keys(cx);
        rust_ops_ui::text_area::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-n", NewChat, None),
            KeyBinding::new("ctrl-n", NewChat, None),
            KeyBinding::new("cmd-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-b", ToggleSidebar, None),
            KeyBinding::new("cmd-shift-b", ToggleRightPanel, None),
            KeyBinding::new("ctrl-shift-b", ToggleRightPanel, None),
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("ctrl-,", OpenSettings, None),
            KeyBinding::new("cmd-shift-p", OpenPalette, None),
            KeyBinding::new("ctrl-shift-p", OpenPalette, None),
            KeyBinding::new("cmd-l", FocusComposer, None),
            KeyBinding::new("ctrl-l", FocusComposer, None),
            KeyBinding::new("cmd-1", ShowAuxTasks, None),
            KeyBinding::new("ctrl-1", ShowAuxTasks, None),
            KeyBinding::new("cmd-2", ShowAuxServer, None),
            KeyBinding::new("ctrl-2", ShowAuxServer, None),
            KeyBinding::new("cmd-3", ShowAuxSystem, None),
            KeyBinding::new("ctrl-3", ShowAuxSystem, None),
            KeyBinding::new("escape", CloseModal, None),
        ]);
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        #[cfg(windows)]
        let silent = windows_tray::silent_launch();
        #[cfg(not(windows))]
        let silent = false;
        let mut options = platform::window_options(&config.window, cx);
        if silent {
            options.show = false;
            options.focus = false;
        }
        let model_snapshot = runtime.scheduler().snapshot();
        let mut model = model;
        model.apply_snapshot(model_snapshot);

        cx.open_window(options, move |window, cx| {
            let app = cx.new(|cx| {
                DesktopApp::new(
                    cx,
                    paths,
                    config_store,
                    config,
                    runtime,
                    store,
                    receiver,
                    model,
                    chat,
                    servers,
                    providers,
                    default_provider,
                    server_service,
                )
            });
            let weak = app.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                weak.update(cx, |app, cx| {
                    #[cfg(windows)]
                    {
                        app.close_to_tray(window, cx)
                    }
                    #[cfg(not(windows))]
                    {
                        app.can_close_window(window, cx)
                    }
                })
                .unwrap_or(true)
            });
            app.update(cx, |app, cx| {
                #[cfg(windows)]
                app.attach_tray(instance, window, cx);
                #[cfg(windows)]
                app.start_update_checks(window, cx);
                app.subscribe_edit_menu(window, cx);
                app.watch_notification_visibility(window, cx);
                let handle = app.composer.read(cx).focus_handle_clone();
                window.focus(&handle, cx);
            });
            app
        })
        .detach_and_log_err(cx);
        if !silent {
            cx.activate(true);
        }
    });

    Ok(())
}
