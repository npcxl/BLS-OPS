//! Shared cursor menus. Mouse and keyboard commands run through the same handlers.
mod depth;
mod dropdown;
pub(crate) use dropdown::Dropdown;
mod popup;
mod transcript;
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    gpui_commands::CommandAction,
    gpui_picker::Picker,
};
use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, KeystrokeEvent,
    MouseButton, Pixels, Point, Window,
};
use rust_ops_common::ids::{ServerId, SessionId};
use rust_ops_ui::{
    icons::Icon,
    text_area,
    text_input::{self, EditMenuRequest},
};
use std::rc::Rc;

type Handler = Rc<dyn Fn(&mut DesktopApp, &mut Window, &mut Context<DesktopApp>)>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hint {
    None,
    Shortcut(&'static str),
    Choice(bool),
    Next,
}

struct Item {
    icon: Icon,
    label: &'static str,
    hint: Hint,
    enabled: bool,
    divider_after: bool,
    handler: Handler,
}
pub(crate) struct Menu {
    point: Point<Pixels>,
    items: Vec<Item>,
    selected: Option<usize>,
    scroll: gpui::ScrollHandle,
    keyboard_at: Option<Point<Pixels>>,
    trigger: Option<Dropdown>,
    depth: Option<depth::DepthPicker>,
    notifications: bool,
    message: bool,
    pub(crate) session: Option<SessionId>,
}
impl Menu {
    fn at(point: Point<Pixels>) -> Self {
        Self {
            point,
            items: vec![],
            selected: None,
            scroll: gpui::ScrollHandle::new(),
            keyboard_at: None,
            trigger: None,
            depth: None,
            notifications: false,
            message: false,
            session: None,
        }
    }
    fn add(
        &mut self,
        icon: Icon,
        label: &'static str,
        hint: Hint,
        enabled: bool,
        handler: impl Fn(&mut DesktopApp, &mut Window, &mut Context<DesktopApp>) + 'static,
    ) {
        self.items.push(Item {
            icon,
            label,
            hint,
            divider_after: false,
            enabled,
            handler: Rc::new(handler),
        });
    }
    // Group boundaries are decorations, never focusable commands.
    fn separate(&mut self) {
        if let Some(last) = self.items.last_mut() {
            last.divider_after = true;
        }
    }

    pub(crate) fn shows_notices(&self) -> bool {
        self.notifications
    }

    // WebView2 paints above GPUI. Keep the popup inside the chat column.
    fn position(&self, width: Pixels, browser_left: Option<Pixels>) -> Point<Pixels> {
        let mut point = self.point;
        if self.trigger.is_some_and(Dropdown::align_right) {
            point.x -= width;
        }
        if let Some(left) = browser_left {
            let right = (left - px(8.)).max(width + px(6.));
            point.x = point.x.min(if self.notifications {
                right
            } else {
                right - width
            });
        }
        point
    }

    fn navigate(&mut self, down: bool) {
        let count = self.items.len();
        if count == 0 {
            return;
        }
        let start = self.selected.unwrap_or(if down { count - 1 } else { 0 });
        self.selected = (1..=count)
            .map(|offset| {
                if down {
                    (start + offset) % count
                } else {
                    (start + count - offset) % count
                }
            })
            .find(|i| self.items[*i].enabled);
        if let Some(index) = self.selected {
            self.scroll.scroll_to_item(index);
        }
    }
}
impl DesktopApp {
    fn show_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.workspace.menu = Some(menu);
        cx.notify();
    }
    pub(crate) fn subscribe_edit_menu(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Key bindings (including Submit in the composer) precede key-down
        // capture in GPUI. Consume menu navigation before resolving bindings.
        let id = window.window_handle().window_id();
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() == id {
                let _ = view.update(cx, |app, cx| {
                    if !app.work_key(event, window, cx) {
                        app.menu_key(event, window, cx)
                    }
                });
            }
        })
        .detach();
        cx.observe_window_activation(window, |app, window, cx| {
            if !window.is_window_active() && app.workspace.menu.take().is_some() {
                cx.notify();
            }
        })
        .detach();
        cx.observe_global::<EditMenuRequest>(|this, cx| {
            let req = cx.global::<EditMenuRequest>().clone();
            let mut menu = Menu::at(req.position);
            let l = this.lang();
            let edit =
                |menu: &mut Menu, icon, label, key, enabled, action: Box<dyn gpui::Action>| {
                    let focus = req.focus.clone();
                    menu.add(
                        icon,
                        label,
                        Hint::Shortcut(key),
                        enabled,
                        move |_, w, cx| {
                            w.focus(&focus, cx);
                            w.dispatch_action(action.boxed_clone(), cx);
                        },
                    );
                };
            macro_rules! action {
                ($name:ident) => {
                    if req.multiline {
                        Box::new(text_area::$name)
                    } else {
                        Box::new(text_input::$name)
                    }
                };
            }
            if let Some(history) = req.history {
                edit(
                    &mut menu,
                    Icon::Undo,
                    l.pick("撤销", "Undo"),
                    "cmd-z",
                    history.can_undo,
                    action!(UndoTyping),
                );
                edit(
                    &mut menu,
                    Icon::Redo,
                    l.pick("重做", "Redo"),
                    if cfg!(windows) {
                        "ctrl-y"
                    } else {
                        "cmd-shift-z"
                    },
                    history.can_redo,
                    action!(RedoTyping),
                );
                menu.separate();
            }
            edit(
                &mut menu,
                Icon::Cut,
                l.pick("剪切", "Cut"),
                "cmd-x",
                req.can_copy,
                action!(Cut),
            );
            edit(
                &mut menu,
                Icon::Copy,
                l.pick("复制", "Copy"),
                "cmd-c",
                req.can_copy,
                action!(Copy),
            );
            edit(
                &mut menu,
                Icon::Paste,
                l.pick("粘贴", "Paste"),
                "cmd-v",
                true,
                action!(Paste),
            );
            menu.separate();
            edit(
                &mut menu,
                Icon::SelectAll,
                l.pick("全选", "Select all"),
                "cmd-a",
                req.has_content,
                action!(SelectAll),
            );
            this.show_menu(menu, cx);
        })
        .detach();
    }

    pub(crate) fn open_notice_menu(&mut self, mut point: Point<Pixels>, cx: &mut Context<Self>) {
        point.y = px(crate::gpui_chrome::TITLE_HEIGHT + 4.);
        point.x += px(18.);
        let l = self.lang();
        let mut menu = Menu::at(point);
        menu.notifications = true;
        self.workspace.notices.mark_read();
        menu.add(
            Icon::Settings,
            l.pick("通知设置与历史", "Settings & history"),
            Hint::None,
            true,
            |app, w, cx| {
                app.execute_command(
                    CommandAction::OpenSettings(crate::gpui_app::SettingsTab::Notifications),
                    w,
                    cx,
                )
            },
        );
        self.show_menu(menu, cx);
    }

    pub(crate) fn attachment_menu_at(
        &mut self,
        point: Point<Pixels>,
        id: SessionId,
        key: uuid::Uuid,
        current: crate::attachments::Route,
        cx: &mut Context<Self>,
    ) {
        use crate::attachments::Route;
        if self.chat.current_session != Some(id) {
            return;
        }
        let mut menu = Menu::at(point);
        for (route, icon) in [
            (Route::Chat, Icon::Chat),
            (Route::Server, Icon::Upload),
            (Route::Both, Icon::Paperclip),
        ] {
            menu.add(
                icon,
                route.label(self.lang()),
                Hint::Choice(current == route),
                true,
                move |app, _, cx| app.switch_attachment(id, key, route, cx),
            );
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn compose_menu_at(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let l = self.lang();
        let mut menu = Menu::at(point);
        menu.add(
            Icon::Paperclip,
            l.pick("上传附件到服务器…", "Upload to server…"),
            Hint::None,
            true,
            |a, _, cx| a.choose_attachment(true, cx),
        );
        menu.add(
            Icon::File,
            l.pick("添加到对话…", "Add to chat…"),
            Hint::None,
            true,
            |a, _, cx| a.choose_attachment(false, cx),
        );
        menu.separate();
        for (icon, label, prefix) in [
            (
                Icon::Tasks,
                l.pick("新建自动化任务", "Schedule a check"),
                "/自动化",
            ),
            (
                Icon::Shield,
                l.pick("新建安全值守", "Schedule monitoring"),
                "/值守",
            ),
            (
                Icon::Upload,
                l.pick("定时发布文件", "Schedule file publication"),
                "/发布",
            ),
        ] {
            menu.add(icon, label, Hint::None, true, move |a, w, cx| {
                let value = if prefix == "/发布" {
                    prefix.to_owned()
                } else {
                    format!("{prefix} {}", a.composer.read(cx).text())
                };
                a.schedule_draft(&value, w, cx);
            });
        }
        menu.separate();
        if let Some(session) = self.chat.current_session {
            menu.add(
                Icon::History,
                l.pick("上下文范围", "Context scope"),
                Hint::Next,
                true,
                move |a, _, cx| a.context_menu_at(session, point, false, cx),
            );
        }
        menu.add(
            Icon::Plug,
            l.pick("管理 MCP 工具", "Manage MCP tools"),
            Hint::None,
            true,
            |a, _, cx| a.open_settings(crate::gpui_app::SettingsTab::Connections, cx),
        );
        self.show_menu(menu, cx);
    }
    pub(crate) fn monitor_interval_menu(
        &mut self,
        id: ServerId,
        selected: u64,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut menu = Menu::at(point);
        let l = self.lang();
        for (seconds, label) in [
            (5, l.pick("5 秒", "5 sec")),
            (10, l.pick("10 秒", "10 sec")),
            (30, l.pick("30 秒", "30 sec")),
            (60, l.pick("60 秒", "60 sec")),
        ] {
            menu.add(
                Icon::Clock,
                label,
                Hint::Choice(selected == seconds),
                true,
                move |a, _, cx| a.set_monitor_interval(id, seconds, cx),
            );
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn appearance_menu(
        &mut self,
        language: bool,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        use rust_ops_ui::theme::{Language, ThemeMode};
        let l = self.lang();
        let mut menu = Menu::at(gpui::point(
            point.x - px(14.),
            px(crate::gpui_chrome::TITLE_HEIGHT - 2.),
        ));
        if language {
            for (value, label) in [(Language::Zh, "简体中文"), (Language::En, "English")] {
                menu.add(
                    Icon::Languages,
                    label,
                    Hint::Choice(l == value),
                    true,
                    move |a, w, cx| a.execute_command(CommandAction::SetLanguage(value), w, cx),
                );
            }
        } else {
            for (value, icon, label) in [
                (
                    ThemeMode::System,
                    Icon::Display,
                    l.pick("跟随系统", "System"),
                ),
                (ThemeMode::Light, Icon::Sun, l.pick("浅色", "Light")),
                (ThemeMode::Dark, Icon::Moon, l.pick("深色", "Dark")),
            ] {
                menu.add(
                    icon,
                    label,
                    Hint::Choice(self.config.ui.theme == value),
                    true,
                    move |a, w, cx| a.execute_command(CommandAction::SetTheme(value), w, cx),
                );
            }
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn context_menu_at(
        &mut self,
        id: SessionId,
        point: Point<Pixels>,
        budget: bool,
        cx: &mut Context<Self>,
    ) {
        let l = self.lang();
        let mut menu = Menu::at(point);
        if !budget {
            menu.add(
                Icon::History,
                l.pick("消息数量", "Message limit"),
                Hint::Next,
                true,
                move |a, w, cx| a.context_menu_at(id, w.mouse_position(), true, cx),
            );
        }
        if budget {
            let current = self.config.ui.history_limit.get(&id).copied();
            for (value, label) in [
                (None, l.pick("自动", "Auto")),
                (Some(4), l.pick("最近 4 条", "Last 4 messages")),
                (Some(12), l.pick("最近 12 条", "Last 12 messages")),
                (Some(24), l.pick("最近 24 条", "Last 24 messages")),
            ] {
                menu.add(
                    Icon::History,
                    label,
                    Hint::Choice(current == value),
                    true,
                    move |a, _, _| {
                        a.config.ui.single_turn.remove(&id);
                        if let Some(n) = value {
                            a.config.ui.history_limit.insert(id, n);
                        } else {
                            a.config.ui.history_limit.remove(&id);
                        }
                        a.persist_config();
                    },
                );
            }
        } else {
            for (single, label) in [
                (false, l.pick("当前会话", "Current chat")),
                (true, l.pick("仅本条", "This turn")),
            ] {
                menu.add(
                    Icon::Chat,
                    label,
                    Hint::Choice(self.config.ui.single_turn.contains(&id) == single),
                    true,
                    move |a, _, _| {
                        if single {
                            a.config.ui.single_turn.insert(id);
                        } else {
                            a.config.ui.single_turn.remove(&id);
                        }
                        a.persist_config();
                    },
                );
            }
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn session_menu(
        &mut self,
        id: SessionId,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.chat.sessions.iter().find(|s| s.id == id) else {
            return;
        };
        let l = self.lang();
        let title = crate::display::session_title(l, &session.title);
        let pinned = self.config.ui.pinned.contains(&id);
        let mut menu = Menu::at(point);
        menu.session = Some(id);
        menu.add(
            if pinned { Icon::Unpin } else { Icon::Pin },
            if pinned {
                l.pick("取消置顶", "Unpin")
            } else {
                l.pick("置顶对话", "Pin chat")
            },
            Hint::None,
            true,
            move |a, _, _| {
                if !a.config.ui.pinned.remove(&id) {
                    a.config.ui.pinned.insert(id);
                }
                a.persist_config();
            },
        );
        menu.add(
            Icon::Pencil,
            l.pick("重命名", "Rename"),
            Hint::None,
            true,
            move |a, w, cx| a.open_picker(Picker::Rename(id), w, cx),
        );
        menu.add(
            Icon::Copy,
            l.pick("复制标题", "Copy title"),
            Hint::None,
            true,
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(title.clone())),
        );
        if let Some(target) = self
            .config
            .ui
            .targets
            .get(&id)
            .copied()
            .filter(|v| self.servers.iter().any(|s| s.id == *v))
        {
            menu.add(
                Icon::Plus,
                l.pick("在此服务器新建对话", "New chat here"),
                Hint::None,
                true,
                move |a, w, cx| {
                    if a.servers.iter().any(|s| s.id == target) {
                        a.create_task(Some(target), w, cx);
                    }
                },
            );
        }
        menu.separate();
        menu.add(
            Icon::Trash,
            l.pick("删除对话…", "Delete chat…"),
            Hint::None,
            self.chat.active_for(id).is_none() && !self.scheduling(id),
            move |a, w, cx| a.open_picker(Picker::Delete(id), w, cx),
        );
        self.show_menu(menu, cx);
    }

    pub(crate) fn directory_menu(
        &mut self,
        point: Point<Pixels>,
        target: (SessionId, ServerId),
        generation: u64,
        path: String,
        cx: &mut Context<Self>,
    ) {
        let mut menu = Menu::at(point);
        let l = self.lang();
        let valid = move |a: &Self| {
            a.file_target() == Some(target) && a.workspace.files.generation == generation
        };
        menu.add(
            Icon::Upload,
            l.pick("上传文件…", "Upload file…"),
            Hint::None,
            true,
            move |a, _, cx| {
                if valid(a) {
                    a.pick_upload(cx)
                }
            },
        );
        let reload = path.clone();
        menu.add(
            Icon::Refresh,
            l.pick("刷新", "Refresh"),
            Hint::None,
            true,
            move |a, _, cx| {
                if valid(a) {
                    a.load_remote(Some(reload.clone()), false, cx)
                }
            },
        );
        menu.separate();
        menu.add(
            Icon::Copy,
            l.pick("复制路径", "Copy path"),
            Hint::None,
            true,
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.clone())),
        );
        let filtering =
            self.workspace.files.show_filter || !self.workspace.transfers.query.read(cx).is_empty();
        menu.add(
            Icon::Search,
            if filtering {
                l.pick("关闭筛选", "Close filter")
            } else {
                l.pick("筛选文件", "Filter files")
            },
            Hint::None,
            true,
            move |a, w, cx| {
                if !valid(a) {
                    return;
                }
                a.toggle_directory_filter(w, cx);
            },
        );
        self.show_menu(menu, cx)
    }

    pub(crate) fn file_menu(
        &mut self,
        point: Point<Pixels>,
        target: (SessionId, ServerId),
        generation: u64,
        path: String,
        name: String,
        file: bool,
        cx: &mut Context<Self>,
    ) {
        let l = self.lang();
        let mut menu = Menu::at(point);
        let valid = move |a: &Self| {
            a.file_target() == Some(target) && a.workspace.files.generation == generation
        };
        let open = path.clone();
        menu.add(
            if file { Icon::File } else { Icon::Folder },
            if file {
                l.pick("预览文件", "Preview file")
            } else {
                l.pick("打开目录", "Open folder")
            },
            Hint::None,
            true,
            move |a, _, cx| {
                if valid(a) {
                    a.load_remote(Some(open.clone()), file, cx)
                }
            },
        );
        let copy = path.clone();
        menu.separate();
        menu.add(
            Icon::Copy,
            l.pick("复制路径", "Copy path"),
            Hint::None,
            true,
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())),
        );
        let source = path.clone();
        menu.add(
            Icon::Pencil,
            l.pick("重命名…", "Rename…"),
            Hint::None,
            true,
            move |a, w, cx| {
                if valid(a) {
                    a.begin_file_rename(target, generation, &source, w, cx);
                }
            },
        );
        if file {
            menu.separate();
            let attached = path.clone();
            menu.add(
                Icon::Paperclip,
                l.pick("添加到对话", "Add to chat"),
                Hint::None,
                true,
                move |a, w, cx| {
                    if valid(a) {
                        a.attach_server_file(target, attached.clone(), w, cx);
                    }
                },
            );
            let edit = path.clone();
            menu.add(
                Icon::Compose,
                l.pick("编辑文件", "Edit file"),
                Hint::None,
                true,
                move |a, _, cx| {
                    if valid(a) {
                        a.edit_remote(edit.clone(), cx);
                    }
                },
            );
            menu.add(
                Icon::Download,
                l.pick("下载…", "Download…"),
                Hint::None,
                true,
                move |a, _, cx| {
                    if valid(a) {
                        a.pick_download(target, generation, name.clone(), cx)
                    }
                },
            );
            menu.add(
                Icon::Pulse,
                l.pick("跟踪日志", "Follow log"),
                Hint::None,
                true,
                move |a, _, cx| {
                    if valid(a) {
                        a.follow_file(path.clone(), cx)
                    }
                },
            );
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn hidden_tabs_menu(
        &mut self,
        tabs: &[AuxTab],
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let session = self.chat.current_session;
        let mut menu = Menu::at(point);
        for &tab in tabs {
            let (icon, label) = self.inspector_label(tab);
            menu.add(icon, label, Hint::None, true, move |a, _, cx| {
                if a.chat.current_session == session {
                    a.show_inspector(tab, cx);
                }
            });
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn workspace_menu_at(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let l = self.lang();
        let mut menu = Menu::at(point);
        menu.add(
            Icon::Folder,
            l.pick("切换和管理工作区", "Manage workspaces"),
            Hint::Next,
            true,
            |a, w, cx| a.open_picker(Picker::Spaces, w, cx),
        );
        menu.add(
            Icon::History,
            l.pick("任务历史", "Task history"),
            Hint::None,
            true,
            |a, w, cx| a.execute_command(CommandAction::TaskHistory, w, cx),
        );
        menu.separate();
        for tab in [
            AuxTab::Overview,
            AuxTab::Terminal,
            AuxTab::Files,
            AuxTab::Services,
            AuxTab::Docker,
            AuxTab::Sql,
            AuxTab::Logs,
            AuxTab::Browser,
        ] {
            let (icon, label) = tab.presentation(l);
            menu.add(
                icon,
                label,
                Hint::Choice(self.config.ui.right_panel_visible && self.aux_tab == tab),
                true,
                move |a, w, cx| a.execute_command(CommandAction::ShowAux(tab), w, cx),
            );
        }
        menu.separate();
        let theme_icon = match self.config.ui.theme {
            rust_ops_ui::theme::ThemeMode::System => Icon::Display,
            rust_ops_ui::theme::ThemeMode::Light => Icon::Sun,
            rust_ops_ui::theme::ThemeMode::Dark => Icon::Moon,
        };
        menu.add(
            theme_icon,
            l.pick("外观主题", "Theme"),
            Hint::Next,
            true,
            move |a, _, cx| a.appearance_menu(false, point, cx),
        );
        menu.add(
            Icon::Languages,
            l.pick("界面语言", "Language"),
            Hint::Next,
            true,
            move |a, _, cx| a.appearance_menu(true, point, cx),
        );
        #[cfg(windows)]
        menu.add(
            Icon::Pin,
            l.pick("窗口置顶", "Always on top"),
            Hint::Choice(self.window_pinned),
            true,
            move |a, w, cx| {
                if let Some(pinned) = crate::platform::toggle_window_pin(w) {
                    a.window_pinned = pinned;
                } else {
                    a.notify_error(
                        l.pick("无法调整窗口置顶状态", "Could not change window pinning"),
                    );
                }
                cx.notify();
            },
        );
        menu.add(
            Icon::Restore,
            l.pick("恢复三栏布局", "Restore three columns"),
            Hint::None,
            true,
            |a, w, cx| a.restore_workspace_layout(w, cx),
        );
        menu.add(
            Icon::Settings,
            l.pick("设置", "Settings"),
            Hint::Shortcut("cmd-,"),
            true,
            |a, w, cx| a.execute_command(CommandAction::OpenSettings(a.settings_tab), w, cx),
        );
        self.show_menu(menu, cx);
    }

    fn menu_select(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.workspace.menu.take() else {
            return;
        };
        if let Some(item) = menu.items.get(index).filter(|item| item.enabled) {
            (item.handler)(self, w, cx);
        }
        cx.notify();
    }
    fn menu_key(&mut self, event: &KeystrokeEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.workspace.menu.as_mut() else {
            return;
        };
        if menu.depth.is_some() {
            return self.depth_key(event, w, cx);
        }
        if menu.message
            && matches!(
                event.keystroke.key.as_str(),
                "control" | "ctrl" | "shift" | "alt" | "cmd"
            )
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if menu.message
            && event.keystroke.key == "c"
            && (modifiers.control || modifiers.platform)
            && !modifiers.alt
            && !modifiers.shift
        {
            self.menu_select(0, w, cx);
            cx.stop_propagation();
            return;
        }
        match event.keystroke.key.as_str() {
            key @ ("up" | "down" | "home" | "end") => {
                menu.keyboard_at = Some(w.mouse_position());
                if matches!(key, "home" | "end") {
                    menu.selected = None;
                }
                menu.navigate(matches!(key, "down" | "home"));
            }
            "escape" => self.workspace.menu = None,
            "enter" => {
                if let Some(index) = menu.selected {
                    self.menu_select(index, w, cx);
                }
            }
            _ => {
                self.workspace.menu = None;
                cx.notify();
                return;
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_avoids_browser_for_left_and_right_anchors() {
        let mut menu = Menu::at(gpui::point(px(890.), px(780.)));
        let width = px(224.);
        assert_eq!(menu.position(width, None), menu.point);
        assert_eq!(menu.position(width, Some(px(998.))).x + width, px(990.));
        assert_eq!(menu.position(width, Some(px(1200.))), menu.point);
        assert_eq!(menu.position(width, Some(px(14.))).x, px(6.));
        menu.notifications = true;
        assert_eq!(menu.position(px(386.), Some(px(850.))).x, px(842.));
    }

    #[test]
    fn keyboard_wraps_and_skips_disabled_commands() {
        let mut menu = Menu::at(Point::default());
        menu.navigate(true);
        assert_eq!(menu.selected, None);
        for enabled in [false, true, false, true, false] {
            menu.add(Icon::Copy, "Copy", Hint::None, enabled, |_, _, _| {});
        }
        for (down, expected) in [(true, 1), (true, 3), (true, 1), (false, 3), (false, 1)] {
            menu.navigate(down);
            assert_eq!(menu.selected, Some(expected));
        }
        menu.selected = None;
        menu.navigate(false);
        assert_eq!(menu.selected, Some(3));
        for item in &mut menu.items {
            item.enabled = false;
        }
        menu.navigate(true);
        assert_eq!(menu.selected, None);
    }
}
