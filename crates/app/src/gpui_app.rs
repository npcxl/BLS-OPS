//! GPUI application state, action handlers, event loop and root composition.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    actions, div, px, Context, Entity, FollowMode, KeyDownEvent, ListAlignment, ListState, Render,
    Window, WindowAppearance,
};
use rust_ops_common::events::{
    EventReceiver, NoticeLevel, ServerCheckResult, ServerConnectionState,
};
use rust_ops_common::ids::{ProviderId, ServerId, SessionId, TaskId};
use rust_ops_common::paths::AppPaths;
use rust_ops_storage::{AiProviderRecord, ServerRecord, Store};
use rust_ops_ui::text_area::TextArea;
use rust_ops_ui::text_input::{TextInput, TextInputEvent};
use rust_ops_ui::theme::{InterfaceStyle, Language, OpsPalette};

use crate::chat_state::ChatState;

use crate::config::{AppConfig, ConfigStore};
use crate::gpui_chat::RenderMessage;
use crate::gpui_commands::{build_commands, CommandAction, CommandEntry};
use crate::gpui_picker::Picker;
use crate::model::UiModel;
use crate::platform;
use crate::runtime::{AppRuntime, DEFAULT_SHUTDOWN_TIMEOUT};
use crate::selftest;
use crate::server_service::ServerService;

actions!(
    rust_ops,
    [
        NewChat,
        ToggleSidebar,
        ToggleRightPanel,
        OpenSettings,
        OpenPalette,
        CloseModal,
        SubmitInput,
        FocusComposer,
        ShowAuxTasks,
        ShowAuxServer,
        ShowAuxSystem
    ]
);

/// Runs a blocking future on GPUI's background executor and applies the result
/// on the foreground UI thread.
pub(crate) fn run_background<T, F, D>(cx: &mut Context<DesktopApp>, future: F, done: D)
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
    D: FnOnce(&mut DesktopApp, T, &mut Context<DesktopApp>) + 'static,
{
    let task = cx.background_spawn(future);
    cx.spawn(async move |this, cx| {
        let result = task.await;
        let _ = this.update(cx, |app, cx| {
            done(app, result, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Right auxiliary panel tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuxTab {
    Overview,
    Launcher,
    /// Background tasks and notices.
    Tasks,
    /// Selected server details.
    Server,
    /// Runtime diagnostics and shortcuts.
    System,
    Files,
    Logs,
    Output,
    Changes,
    Attachments,
    Access,
    Terminal,
    Monitor,
    Sql,
    Browser,
    Services,
    Docker,
}

/// Settings page tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    /// Theme, language and font scale.
    Appearance,
    /// Model provider form and list.
    Model,
    /// Agent permissions.
    Access,
    Memory,
    MemoryOptions,
    Market,
    Connections,
    Conversation,
    Execution,
    Notifications,
    Recovery,
    Shortcuts,
    Git,
    OpsKey,
    TerminalFiles,
    Workflow,
    Skills,
    Network,
    Rules,
    External,
    Scope,
    DataDeletion,
    Release,
    /// Version, paths and shortcuts.
    About,
}

/// Root GPUI view for Airlock Extreme Mode.
pub struct DesktopApp {
    pub(crate) workspace: crate::gpui_workspace::WorkspaceUi,
    pub(crate) paths: AppPaths,
    pub(crate) config_writer: crate::config_writer::ConfigWriter,
    pub(crate) config: AppConfig,
    pub(crate) runtime: AppRuntime,
    pub(crate) store: Store,
    pub(crate) model: UiModel,
    pub(crate) chat: ChatState,
    pub(crate) servers: Vec<ServerRecord>,
    pub(crate) providers: Vec<AiProviderRecord>,
    pub(crate) server_service: ServerService,
    pub(crate) server_states: HashMap<ServerId, ServerConnectionState>,
    pub(crate) server_checks: HashMap<ServerId, ServerCheckResult>,
    pub(crate) editing_server: Option<ServerId>,
    pub(crate) pending_delete_server: Option<ServerId>,
    pub(crate) server_form_visible: bool,
    pub(crate) server_busy: bool,
    pub(crate) server_error: Option<String>,
    pub(crate) server_notice: Option<String>,
    pub(crate) form_server_name: Entity<TextInput>,
    pub(crate) form_server_host: Entity<TextInput>,
    pub(crate) form_server_port: Entity<TextInput>,
    pub(crate) form_server_username: Entity<TextInput>,
    pub(crate) form_server_group: Entity<TextInput>,
    pub(crate) form_server_tags: Entity<TextInput>,
    pub(crate) form_server_password: Entity<TextInput>,
    pub(crate) form_server_passphrase: Entity<TextInput>,
    pub(crate) form_server_key: Entity<TextArea>,
    pub(crate) default_provider: Option<AiProviderRecord>,
    pub(crate) composer: Entity<TextArea>,
    pub(crate) form_name: Entity<TextInput>,
    pub(crate) form_base_url: Entity<TextInput>,
    pub(crate) form_model: Entity<TextInput>,
    pub(crate) form_api_key: Entity<TextInput>,
    pub(crate) palette_input: Entity<TextInput>,
    pub(crate) deletion: crate::data_deletion::Deletion,
    pub(crate) settings_open: bool,
    pub(crate) file_focus: gpui::FocusHandle,
    pub(crate) file_restore: Option<gpui::FocusHandle>,
    pub(crate) settings_focus: gpui::FocusHandle,
    pub(crate) settings_search: Entity<TextInput>,
    settings_restore: Option<gpui::FocusHandle>,
    settings_pending_focus: bool,
    pub(crate) settings_tab: SettingsTab,
    pub(crate) editing_provider: Option<ProviderId>,
    pub(crate) pending_delete_provider: Option<ProviderId>,
    pub(crate) provider_error: Option<String>,
    pub(crate) provider_notice: Option<String>,
    pub(crate) palette_open: bool,
    pub(crate) palette_transition: Option<(std::time::Instant, f32)>,
    pub(crate) palette_query: String,
    pub(crate) message_search: crate::gpui_palette::MessageSearch,
    pub(crate) palette_selected: usize,
    pub(crate) palette_scroll: gpui::UniformListScrollHandle,
    palette_restore: Option<gpui::FocusHandle>,
    pub(crate) aux_tab: AuxTab,
    pub(crate) selected_server: Option<ServerId>,
    pub(crate) system_dark: bool,
    pub(crate) applied_dark: Option<bool>,
    pub(crate) applied_scale: Option<f32>,
    pub(crate) applied_style: Option<InterfaceStyle>,
    pub(crate) interface_transition: Option<crate::gpui_settings::motion::Transition>,
    pub(crate) applied_language: Option<Language>,
    pub(crate) chat_list: ListState,
    pub(crate) render_messages: Rc<RefCell<Vec<RenderMessage>>>,
    pub(crate) chat_rows: Rc<RefCell<crate::gpui_chat::virtual_rows::ChatRowIndex>>,
    pub(crate) snapshot_session: Option<SessionId>,
    pub(crate) following: bool,
    #[cfg(windows)]
    pub(crate) window_pinned: bool,
    #[cfg(windows)]
    pub(crate) tray: Option<crate::windows_tray::Tray>,
    pub(crate) exit_prepared: bool,
}

impl DesktopApp {
    /// Builds the application view and starts forwarding backend events.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cx: &mut Context<Self>,
        paths: AppPaths,
        config_store: ConfigStore,
        config: AppConfig,
        runtime: AppRuntime,
        store: Store,
        receiver: EventReceiver,
        model: UiModel,
        chat: ChatState,
        servers: Vec<ServerRecord>,
        providers: Vec<AiProviderRecord>,
        default_provider: Option<AiProviderRecord>,
        server_service: ServerService,
    ) -> Self {
        let palette = config
            .ui
            .interface_style
            .palette(config.ui.theme, false)
            .with_scale(config.ui.font_scale);
        let fg = palette.fg.into();
        let _ = rust_ops_common::network::configure(&config.ui.work.proxy, &config.ui.work.bypass);
        let lang = config.ui.language;
        let composer = cx.new(|cx| {
            TextArea::new(
                lang.pick(
                    "描述要做什么，或把文件拖到这里",
                    "Describe a task or drop files here",
                ),
                fg,
                palette.text(14.),
                cx,
            )
            .with_materials()
        });
        let form_name = cx.new(|cx| {
            TextInput::new(
                lang.pick("例如：OpenAI、本地 Ollama", "e.g. OpenAI, local Ollama"),
                false,
                fg,
                palette.text(13.),
                cx,
            )
        });
        let form_base_url = cx.new(|cx| {
            TextInput::new(
                "https://api.openai.com/v1",
                false,
                fg,
                palette.text(13.),
                cx,
            )
        });
        let form_model = cx.new(|cx| {
            TextInput::new(
                "gpt-4o-mini / deepseek-chat / …",
                false,
                fg,
                palette.text(13.),
                cx,
            )
        });
        let form_api_key = cx.new(|cx| TextInput::new("sk-...", true, fg, palette.text(13.), cx));
        let palette_input = cx.new(|cx| {
            TextInput::new(
                lang.pick(
                    "搜索命令、消息或服务器…",
                    "Search commands, messages or servers…",
                ),
                false,
                fg,
                palette.text(14.),
                cx,
            )
        });
        let server_input = |cx: &mut Context<DesktopApp>, placeholder: &str, password: bool| {
            cx.new(|cx| TextInput::new(placeholder, password, fg, palette.text(13.), cx))
        };
        let form_server_name =
            server_input(cx, lang.pick("例如：生产 Web", "e.g. Prod Web"), false);
        let form_server_host = server_input(cx, "10.0.0.10 / example.com", false);
        let form_server_port = server_input(cx, "22", false);
        let form_server_username = server_input(cx, "root", false);
        let form_server_group =
            server_input(cx, lang.pick("分组（可选）", "Group (optional)"), false);
        let form_server_tags = server_input(
            cx,
            lang.pick("标签，逗号分隔", "Tags, comma separated"),
            false,
        );
        let form_server_password = server_input(cx, lang.pick("密码", "Password"), true);
        let form_server_passphrase =
            server_input(cx, lang.pick("私钥口令（可选）", "Key passphrase"), true);
        let form_server_key = cx.new(|cx| {
            TextArea::new(
                lang.pick(
                    "粘贴私钥（可选，OpenSSH/PEM）",
                    "Paste private key (optional)",
                ),
                fg,
                palette.text(12.),
                cx,
            )
            .without_history()
        });
        let selected_server = chat
            .current_session
            .and_then(|id| config.ui.targets.get(&id).copied())
            .filter(|id| servers.iter().any(|s| s.id == *id));
        let aux_tab = if selected_server.is_none()
            && chat
                .current_session
                .is_some_and(|id| config.ui.database_targets.contains_key(&id))
        {
            AuxTab::Sql
        } else {
            AuxTab::Files
        };
        let workspace = crate::gpui_workspace::WorkspaceUi::new(&palette, cx);

        let chat_list = ListState::new(0, ListAlignment::Top, px(220.));
        chat_list.set_follow_mode(FollowMode::Tail);

        let mut app = Self {
            workspace,
            paths,
            config_writer: crate::config_writer::ConfigWriter::new(config_store),
            config,
            runtime,
            store,
            model,
            chat,
            servers,
            providers,
            default_provider,
            server_service,
            server_states: HashMap::new(),
            server_checks: HashMap::new(),
            editing_server: None,
            pending_delete_server: None,
            server_form_visible: false,
            server_busy: false,
            server_error: None,
            server_notice: None,
            form_server_name,
            form_server_host,
            form_server_port,
            form_server_username,
            form_server_group,
            form_server_tags,
            form_server_password,
            form_server_passphrase,
            form_server_key,
            composer,
            form_name,
            form_base_url,
            form_model,
            form_api_key,
            palette_input,
            deletion: Default::default(),
            settings_open: false,
            file_focus: cx.focus_handle(),
            file_restore: None,
            settings_focus: cx.focus_handle(),
            settings_search: cx
                .new(|cx| TextInput::new("", false, palette.fg.into(), palette.text(12.5), cx)),
            settings_restore: None,
            settings_pending_focus: false,
            settings_tab: SettingsTab::Appearance,
            editing_provider: None,
            pending_delete_provider: None,
            provider_error: None,
            provider_notice: None,
            palette_open: false,
            palette_transition: None,
            palette_query: String::new(),
            message_search: Default::default(),
            palette_selected: 0,
            palette_scroll: gpui::UniformListScrollHandle::new(),
            palette_restore: None,
            aux_tab,
            selected_server,
            system_dark: false,
            applied_dark: None,
            applied_scale: None,
            applied_style: None,
            interface_transition: None,
            applied_language: None,
            chat_list,
            render_messages: Rc::new(RefCell::new(Vec::new())),
            chat_rows: Rc::new(RefCell::new(Default::default())),
            snapshot_session: None,
            following: true,
            #[cfg(windows)]
            window_pinned: false,
            #[cfg(windows)]
            tray: None,
            exit_prepared: false,
        };
        let weak = cx.weak_entity();
        app.chat_list.set_scroll_handler(move |event, _window, cx| {
            let _ = weak.update(cx, |app, cx| {
                let following = event.is_following_tail;
                if app.following != following {
                    app.following = following;
                    cx.notify();
                }
            });
        });
        app.reset_chat_snapshot();
        app.subscribe_inputs(cx);
        app.load_connections(cx);
        app.start_event_loop(cx, receiver);
        app
    }

    /// Current OPS palette resolved from preference, system appearance and scale.
    pub(crate) fn palette(&self) -> OpsPalette {
        let ui = &self.config.ui;
        ui.interface_style
            .palette(ui.theme, self.system_dark)
            .with_scale(self.config.ui.font_scale)
    }

    /// Active interface language.
    pub(crate) fn lang(&self) -> Language {
        self.config.ui.language
    }

    /// Whether subtle interface micro-animations are enabled.
    pub(crate) fn motion_enabled(&self, cx: &gpui::App) -> bool {
        self.config.ui.interface_motion && !cx.reduce_motion()
    }

    /// Persists the UI configuration, logging failures.
    pub(crate) fn persist_config(&self) {
        self.config_writer.queue(&self.config);
    }

    pub(crate) fn notify_error(&self, message: impl Into<String>) {
        self.runtime.events().notify(NoticeLevel::Error, message);
    }

    pub(crate) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.composer.read(cx).focus_handle_clone();
        window.focus(&handle, cx);
    }

    fn focus_palette_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.palette_input.read(cx).focus_handle_clone();
        window.focus(&handle, cx);
    }

    pub(crate) fn open_settings(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        if self.workspace.picker != Some(Picker::NewTask) {
            self.workspace.picker = None;
        }
        self.workspace.menu = None;
        self.set_search_open(false, cx);
        if !self.settings_open {
            self.settings_pending_focus = true;
        }
        self.settings_open = true;
        self.select_management_tab(tab, cx);
        self.pending_delete_provider = None;
        self.provider_error = None;
        self.provider_notice = None;
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.deletion.busy {
            return;
        }
        self.deletion = Default::default();
        self.workspace.native.opskey.reset(cx);
        self.workspace.work.binding = None;
        self.settings_open = false;
        self.settings_search
            .update(cx, |input, cx| input.clear(window, cx));
        self.workspace.memory.removing = None;
        self.pending_delete_provider = None;
        self.provider_error = None;
        self.provider_notice = None;
        self.persist_config();
        self.settings_pending_focus = false;
        if let Some(handle) = self.settings_restore.take() {
            window.focus(&handle, cx)
        } else {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_open {
            self.focus_palette_input(window, cx);
            return;
        }
        self.palette_restore = if self.workspace.picker.is_none() && !self.settings_open {
            window.focused(cx)
        } else {
            None
        };
        self.leave_page(window, cx);
        self.workspace.picker = None;
        self.palette_scroll = gpui::UniformListScrollHandle::new();
        self.set_search_open(true, cx);
        self.palette_query.clear();
        self.palette_selected = 0;
        self.palette_input.update(cx, |input, cx| {
            input.clear(window, cx);
        });
        self.focus_palette_input(window, cx);
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_search_open(false, cx);
        self.palette_query.clear();
        self.palette_selected = 0;
        self.palette_input.update(cx, |input, cx| {
            input.clear(window, cx);
        });
        if let Some(focus) = self.palette_restore.take() {
            window.focus(&focus, cx);
        } else {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn palette_commands(&self) -> Vec<CommandEntry> {
        build_commands(
            self.config.ui.language,
            self.config.ui.theme,
            &self.chat.sessions,
            &self.servers,
            self.chat.active_in_current(),
        )
    }

    pub(crate) fn execute_command(
        &mut self,
        action: CommandAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            action,
            CommandAction::ShowAux(_)
                | CommandAction::ToggleRightPanel
                | CommandAction::FocusComposer
                | CommandAction::RunEnvironmentCheck
                | CommandAction::OpenServer(_)
        ) {
            self.return_to_chat(window, cx);
        }
        match action {
            CommandAction::NewChat => self.new_chat(window, cx),
            CommandAction::TaskHistory => self.open_picker(Picker::History, window, cx),
            CommandAction::PickServer => self.open_picker(Picker::Servers, window, cx),
            CommandAction::SelectSession(id) => self.select_session(id, window, cx),
            CommandAction::SelectMessage(id, message) => {
                self.open_message_hit(id, message, window, cx)
            }
            CommandAction::OpenJobs(page) => {
                if self.workspace.native.page != Some(page) {
                    self.workspace.native.jobs.editing = None;
                    self.workspace.native.page = Some(page);
                }
                cx.notify();
            }
            CommandAction::ToggleSidebar => {
                self.config.ui.sidebar_visible = !self.config.ui.sidebar_visible;
                self.persist_config();
            }
            CommandAction::ToggleRightPanel => {
                self.workspace.expanded = false;
                self.config.ui.right_panel_visible = !self.config.ui.right_panel_visible;
                self.refresh_inspector(cx);
                self.persist_config();
            }
            CommandAction::ShowAux(tab) => self.show_inspector(tab, cx),
            CommandAction::OpenSettings(tab) => self.open_settings(tab, cx),
            CommandAction::OpenPalette => {
                self.open_palette(window, cx);
                return;
            }
            CommandAction::SetTheme(theme) => {
                self.config.ui.theme = theme;
                self.persist_config();
            }
            CommandAction::SetLanguage(language) => {
                self.config.ui.language = language;
                self.persist_config();
            }
            CommandAction::RunEnvironmentCheck => self.run_self_check(cx),
            CommandAction::CancelReply => self.stop_reply(cx),
            CommandAction::CancelAllTasks => {
                self.cancel_all_tasks(cx);
            }
            CommandAction::OpenServer(id) => {
                self.server_form_visible = false;
                self.bind_target(Some(id), cx);
                self.show_inspector(AuxTab::Server, cx);
            }
            CommandAction::FocusComposer => {
                self.workspace.expanded = false;
                self.focus_composer(window, cx)
            }
        }
        cx.notify();
    }

    pub(crate) fn stop_reply(&mut self, cx: &mut Context<Self>) {
        if let Some(task_id) = self.chat.active_task_id() {
            self.cancel_task(task_id, cx);
        }
        cx.notify();
    }

    pub(crate) fn cancel_task(&mut self, id: TaskId, cx: &mut Context<Self>) {
        self.pause_chat_queue(Some(id));
        let _ = self.runtime.scheduler().cancel(id);
        cx.notify();
    }

    pub(crate) fn cancel_all_tasks(&mut self, cx: &mut Context<Self>) {
        self.pause_chat_queue(None);
        self.runtime.scheduler().cancel_all();
        cx.notify();
    }

    pub(crate) fn run_self_check(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        let result = selftest::spawn_environment_check(self.runtime.scheduler(), paths, None);
        if let Err(error) = result {
            self.notify_error(format!(
                "{}: {error}",
                self.lang()
                    .pick("无法启动环境自检", "Failed to start environment check")
            ));
        }
        self.show_inspector(AuxTab::Tasks, cx);
    }

    /// Jumps the message list to the newest message and re-enables tail follow.
    pub(crate) fn follow_output(&mut self) {
        self.chat_list.set_follow_mode(FollowMode::Tail);
        self.chat_list.scroll_to_end();
        self.following = true;
    }

    /// Persists config and stops the background runtime exactly once.
    pub fn prepare_exit(&mut self, window: &Window) {
        if self.exit_prepared {
            return;
        }
        self.exit_prepared = true;
        log::info!("开始正常退出流程");
        self.config.window = platform::restore_state(window.window_bounds(), &self.config.window);
        self.flush_usage();
        self.config_writer.finish(&self.config);
        self.workspace.logs.clear();
        self.runtime.shutdown(DEFAULT_SHUTDOWN_TIMEOUT);
        #[cfg(windows)]
        drop(self.tray.take());
        log::info!("Airlock 已退出");
    }
}

#[path = "root_view.rs"]
mod root_view;

mod actions;
mod inputs;
