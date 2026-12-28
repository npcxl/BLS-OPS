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
use rust_ops_ui::theme::{Language, OpsPalette};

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
    External,
    Scope,
    DataDeletion,
    Release,
    /// Version, paths and shortcuts.
    About,
}

/// Root GPUI view for Rust-OPS Extreme Mode.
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
    pub(crate) applied_language: Option<Language>,
    pub(crate) chat_list: ListState,
    pub(crate) render_messages: Rc<RefCell<Vec<RenderMessage>>>,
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
        let palette = OpsPalette::resolve(config.ui.theme, false).with_scale(config.ui.font_scale);
        let fg = palette.fg.into();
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

        let chat_list = ListState::new(0, ListAlignment::Top, px(480.));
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
            applied_language: None,
            chat_list,
            render_messages: Rc::new(RefCell::new(Vec::new())),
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
        OpsPalette::resolve(self.config.ui.theme, self.system_dark)
            .with_scale(self.config.ui.font_scale)
    }

    /// Active interface language.
    pub(crate) fn lang(&self) -> Language {
        self.config.ui.language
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

    fn on_new_chat(&mut self, _: &NewChat, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        self.new_chat(window, cx);
    }

    fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.config.ui.sidebar_visible = !self.config.ui.sidebar_visible;
        self.persist_config();
        cx.notify();
    }

    fn on_toggle_right_panel(
        &mut self,
        _: &ToggleRightPanel,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.workspace.expanded = false;
        self.config.ui.right_panel_visible = !self.config.ui.right_panel_visible;
        self.refresh_inspector(cx);
        self.persist_config();
        cx.notify();
    }

    fn on_open_settings(&mut self, _: &OpenSettings, _window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.close_settings(_window, cx)
        } else {
            self.open_settings(self.settings_tab, cx);
        }
    }

    fn on_open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        self.open_palette(window, cx);
    }

    fn on_focus_composer(
        &mut self,
        _: &FocusComposer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_open && !self.palette_open && self.workspace.picker.is_none() {
            self.return_to_chat(window, cx);
            self.workspace.expanded = false;
            cx.notify();
            self.focus_composer(window, cx);
        }
    }

    fn on_show_aux_tasks(
        &mut self,
        _: &ShowAuxTasks,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.show_inspector(AuxTab::Tasks, cx);
    }

    fn on_show_aux_server(
        &mut self,
        _: &ShowAuxServer,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.show_inspector(AuxTab::Server, cx);
    }

    fn on_show_aux_system(
        &mut self,
        _: &ShowAuxSystem,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.show_inspector(AuxTab::System, cx);
    }

    fn on_close_modal(&mut self, _: &CloseModal, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.menu.take().is_some() {
            cx.notify();
        } else if self.settings_open {
            self.close_settings(window, cx);
        } else if self.workspace.create_after_save {
            self.cancel_server_form(window, cx);
        } else if self.workspace.picker.is_some() {
            self.close_picker(window, cx);
        } else if self.palette_open {
            self.close_palette(window, cx);
        } else if self.file_dialog_open() {
            self.close_file_dialog(true, cx);
        } else if self.aux_tab == AuxTab::Files
            && self.config.ui.right_panel_visible
            && self.workspace.files.renaming.is_some()
            && self.workspace.native.page.is_none()
        {
            self.cancel_file_rename(window, cx);
        } else if self.workspace.native.page.take().is_some() {
            self.focus_composer(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn decision_keys_enabled(&self) -> bool {
        !self.settings_open
            && !self.file_dialog_open()
            && !self.palette_open
            && !self.workspace.create_after_save
            && self.workspace.picker.is_none()
            && self.workspace.menu.is_none()
            && self.workspace.native.page.is_none()
            && self.workspace.loading.is_none()
            && !self.workspace.expanded
    }

    fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_open {
            if self.navigate_picker(event, window, cx) {
                return;
            }
            if event.keystroke.key == "tab"
                && !event.keystroke.modifiers.modified()
                && self.decision_keys_enabled()
                && self
                    .composer
                    .read(cx)
                    .focus_handle_clone()
                    .is_focused(window)
                && (self.pending_approval() || self.pending_question().is_some())
            {
                window.focus_next(cx);
                cx.stop_propagation();
            }
            return;
        }
        self.navigate_palette(event, window, cx);
    }

    fn on_resize_drag(
        &mut self,
        event: &gpui::DragMoveEvent<crate::gpui_views::ResizeDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pointer: f32 = event.event.position.x.into();
        let viewport: f32 = window.viewport_size().width.into();
        let side = *event.drag(cx);
        self.resize_pane(side, side.width_at(pointer, viewport), viewport, cx);
    }

    fn subscribe_inputs(&mut self, cx: &mut Context<Self>) {
        self.subscribe_paste(cx);
        cx.subscribe(
            &self.workspace.input,
            |this, _, event: &TextInputEvent, cx| {
                if this.workspace.picker.is_none() {
                    return;
                }
                if matches!(event, TextInputEvent::Changed) {
                    this.workspace.picker_nav = Default::default();
                }
                if matches!(event, TextInputEvent::Submit) {
                    cx.dispatch_action(&SubmitInput);
                }
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &self.composer,
            |a, _, _: &rust_ops_ui::text_area::Supplement, cx| {
                if a.chat.active_in_current()
                    && !a.settings_open
                    && a.workspace.menu.is_none()
                    && a.workspace.picker.is_none()
                {
                    a.queue_chat_prepared(true, cx);
                }
            },
        )
        .detach();
        cx.subscribe(
            &self.composer,
            |this, input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => cx.dispatch_action(&SubmitInput),
                TextInputEvent::Changed
                    if this.workspace.native.health.has_pending_send()
                        || this.workspace.has_draft == input.read(cx).is_empty()
                        || input.read(cx).materials().len() != this.workspace.material_count =>
                {
                    this.workspace.material_count = input.read(cx).materials().len();
                    this.workspace.has_draft = !input.read(cx).is_empty();
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        cx.subscribe(
            &self.settings_search,
            |_, _, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => cx.dispatch_action(&SubmitInput),
                TextInputEvent::Changed => cx.notify(),
            },
        )
        .detach();
        for input in [
            &self.form_name,
            &self.form_base_url,
            &self.form_model,
            &self.form_api_key,
        ] {
            cx.subscribe(input, |_this, _input, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Submit) {
                    cx.dispatch_action(&SubmitInput);
                }
            })
            .detach();
        }
        cx.subscribe(
            &self.palette_input,
            |this, input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Changed => {
                    this.palette_query = input.read(cx).text();
                    this.search_messages(cx);
                    this.palette_selected = 0;
                    this.palette_scroll = gpui::UniformListScrollHandle::new();
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    cx.dispatch_action(&SubmitInput);
                }
            },
        )
        .detach();
    }

    fn on_submit_input(&mut self, _: &SubmitInput, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            if self
                .settings_search
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
            {
                if let Some(tab) =
                    crate::preferences::first_match(&self.settings_search.read(cx).text())
                {
                    window.focus(&self.settings_focus, cx);
                    self.select_management_tab(tab, cx);
                }
                return;
            }
            if self.settings_tab == SettingsTab::Model
                && [
                    &self.form_name,
                    &self.form_base_url,
                    &self.form_model,
                    &self.form_api_key,
                ]
                .iter()
                .any(|input| input.read(cx).focus_handle_clone().is_focused(window))
            {
                self.save_provider(window, cx)
            }
            return;
        }
        if let Some(mode) = self.workspace.picker {
            self.handle_picker_enter(mode, window, cx);
        } else if self.palette_open {
            self.confirm_palette(window, cx);
        } else if self.workspace.native.page.is_some() {
            // Task editing requires an explicit action in the task form.
        } else if self.aux_tab == AuxTab::Launcher
            && self.config.ui.right_panel_visible
            && self
                .workspace
                .native
                .launch_query
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.submit_launcher(window, cx);
        } else if self.aux_tab == AuxTab::Browser
            && self
                .workspace
                .native
                .browser
                .address
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.browse(window, cx);
        } else if self.server_form_visible
            && !self
                .composer
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.save_server_form(window, cx);
        } else if self.workspace.native.page.is_none()
            && self
                .composer
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.send_message(window, cx);
        }
    }

    /// Persists config and stops the background runtime exactly once.
    pub fn prepare_exit(&mut self, window: &Window) {
        if self.exit_prepared {
            return;
        }
        self.exit_prepared = true;
        log::info!("开始正常退出流程");
        self.config.window = platform::restore_state(window.window_bounds(), &self.config.window);
        self.config_writer.finish(&self.config);
        self.workspace.logs.clear();
        self.runtime.shutdown(DEFAULT_SHUTDOWN_TIMEOUT);
        #[cfg(windows)]
        drop(self.tray.take());
        log::info!("BLS-OPS 已退出");
    }
}

#[path = "root_view.rs"]
mod root_view;
