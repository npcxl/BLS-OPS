//! Shared cursor menus. Mouse and keyboard commands run through the same handlers.
mod file_popup;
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
    icons::{Icon, IconInk, MotionIcon},
    text_area,
    text_input::{self, EditMenuRequest},
    theme::shortcut_label,
};
use std::rc::Rc;

type Handler = Rc<dyn Fn(&mut DesktopApp, &mut Window, &mut Context<DesktopApp>)>;
struct Item {
    icon: Icon,
    label: &'static str,
    key: &'static str,
    enabled: bool,
    handler: Handler,
}
pub(crate) struct Menu {
    point: Point<Pixels>,
    items: Vec<Item>,
    selected: Option<usize>,
    notifications: bool,
    message: bool,
}
impl Menu {
    fn at(point: Point<Pixels>) -> Self {
        Self {
            point,
            items: vec![],
            selected: None,
            notifications: false,
            message: false,
        }
    }
    fn add(
        &mut self,
        icon: Icon,
        label: &'static str,
        key: &'static str,
        enabled: bool,
        handler: impl Fn(&mut DesktopApp, &mut Window, &mut Context<DesktopApp>) + 'static,
    ) {
        self.items.push(Item {
            icon,
            label,
            key,
            enabled,
            handler: Rc::new(handler),
        });
    }
    pub(crate) fn shows_notices(&self) -> bool {
        self.notifications
    }

    pub(crate) fn width(&self, lang: rust_ops_ui::theme::Language) -> Pixels {
        px(if self.notifications {
            386.
        } else if self.message {
            if lang == rust_ops_ui::theme::Language::Zh {
                156.
            } else {
                198.
            }
        } else {
            224.
        })
    }

    // WebView2 paints above GPUI. Keep the popup inside the chat column.
    fn position(&self, width: Pixels, browser_left: Option<Pixels>) -> Point<Pixels> {
        let mut point = self.point;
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
                let _ = view.update(cx, |app, cx| app.menu_key(event, window, cx));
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
            let mut edit = |icon, label, key, enabled, action: Box<dyn gpui::Action>| {
                let focus = req.focus.clone();
                menu.add(icon, label, key, enabled, move |_, w, cx| {
                    w.focus(&focus, cx);
                    w.dispatch_action(action.boxed_clone(), cx);
                });
            };
            if req.editor {
                edit(
                    Icon::History,
                    l.pick("撤销", "Undo"),
                    "cmd-z",
                    true,
                    Box::new(text_area::UndoEdit),
                );
                edit(
                    Icon::Refresh,
                    l.pick("重做", "Redo"),
                    "cmd-shift-z",
                    true,
                    Box::new(text_area::RedoEdit),
                );
            }
            macro_rules! action {
                ($name:ident) => {
                    if req.multiline {
                        Box::new(text_area::$name)
                    } else {
                        Box::new(text_input::$name)
                    }
                };
            }
            edit(
                Icon::Compose,
                l.pick("剪切", "Cut"),
                "cmd-x",
                req.can_copy,
                action!(Cut),
            );
            edit(
                Icon::Copy,
                l.pick("复制", "Copy"),
                "cmd-c",
                req.can_copy,
                action!(Copy),
            );
            edit(
                Icon::File,
                l.pick("粘贴", "Paste"),
                "cmd-v",
                true,
                action!(Paste),
            );
            edit(
                Icon::Tasks,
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
            "",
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

    pub(crate) fn compose_menu_at(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let l = self.lang();
        let mut menu = Menu::at(point);
        menu.add(
            Icon::Paperclip,
            l.pick("上传附件…", "Upload files…"),
            "",
            true,
            |a, _, cx| a.choose_attachment(true, cx),
        );
        menu.add(
            Icon::File,
            l.pick("附加文本…", "Attach text…"),
            "",
            true,
            |a, _, cx| a.choose_attachment(false, cx),
        );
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
            menu.add(icon, label, "", true, move |a, w, cx| {
                let value = if prefix == "/发布" {
                    prefix.to_owned()
                } else {
                    format!("{prefix} {}", a.composer.read(cx).text())
                };
                a.schedule_draft(&value, w, cx);
            });
        }
        menu.add(
            Icon::Plug,
            l.pick("管理 MCP 工具", "Manage MCP tools"),
            "",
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
                if selected == seconds { "✓" } else { "" },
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
                    if l == value { "✓" } else { "" },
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
                    if self.config.ui.theme == value {
                        "✓"
                    } else {
                        ""
                    },
                    true,
                    move |a, w, cx| a.execute_command(CommandAction::SetTheme(value), w, cx),
                );
            }
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn access_menu_at(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        use crate::gpui_app::SettingsTab;
        use rust_ops_agent::PermissionMode;
        let bound = self.chat.current_session.zip(self.selected_server);
        if bound.is_none() || self.offline() {
            return self.open_settings(SettingsTab::Access, cx);
        }
        let mut menu = Menu::at(point);
        let l = self.lang();
        for (mode, icon, label) in [
            (
                PermissionMode::ReadOnly,
                Icon::Lock,
                l.pick("只读", "Read only"),
            ),
            (PermissionMode::Ask, Icon::Shield, l.pick("按需确认", "Ask")),
            (
                PermissionMode::Full,
                Icon::Shield,
                l.pick("完全访问", "Full access"),
            ),
        ] {
            menu.add(
                icon,
                label,
                if self.access() == mode { "✓" } else { "" },
                !self.chat.active_in_current(),
                move |a, _, cx| a.choose_access(bound, mode, cx),
            );
        }
        menu.add(
            Icon::Tune,
            l.pick("权限设置", "Access settings"),
            "",
            true,
            |a, _, cx| a.open_settings(SettingsTab::Access, cx),
        );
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
                "",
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
                    if current == value {
                        Icon::Star
                    } else {
                        Icon::History
                    },
                    label,
                    "",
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
                    if self.config.ui.single_turn.contains(&id) == single {
                        Icon::Star
                    } else {
                        Icon::Chat
                    },
                    label,
                    "",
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
        let mut menu = Menu::at(point);
        menu.add(
            Icon::Pin,
            if self.config.ui.pinned.contains(&id) {
                l.pick("取消置顶", "Unpin")
            } else {
                l.pick("置顶对话", "Pin chat")
            },
            "",
            true,
            move |a, _, _| {
                if !a.config.ui.pinned.remove(&id) {
                    a.config.ui.pinned.insert(id);
                }
                a.persist_config();
            },
        );
        menu.add(
            Icon::Compose,
            l.pick("重命名", "Rename"),
            "",
            true,
            move |a, w, cx| a.open_picker(Picker::Rename(id), w, cx),
        );
        menu.add(
            Icon::Copy,
            l.pick("复制标题", "Copy title"),
            "",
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
                "",
                true,
                move |a, w, cx| {
                    if a.servers.iter().any(|s| s.id == target) {
                        a.create_task(Some(target), w, cx);
                    }
                },
            );
        }
        menu.add(
            Icon::Trash,
            l.pick("删除对话…", "Delete chat…"),
            "",
            self.chat.active_for(id).is_none(),
            move |a, w, cx| a.open_picker(Picker::Delete(id), w, cx),
        );
        self.show_menu(menu, cx);
    }

    pub(crate) fn quote_draft(&self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |input, cx| input.add_quote(text, cx));
        self.focus_composer(w, cx);
    }

    pub(crate) fn message_menu(
        &mut self,
        selection: String,
        whole: Rc<str>,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut menu = Menu::at(point);
        let l = self.lang();
        menu.message = true;
        let partial = !selection.is_empty() && !whole.is_empty() && selection != whole.as_ref();
        let text = if selection.is_empty() {
            whole.to_string()
        } else {
            selection
        };
        let copy = text.clone();
        menu.add(
            Icon::Copy,
            l.pick("复制", "Copy"),
            "",
            !copy.is_empty(),
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())),
        );
        let link = if !text.chars().any(char::is_whitespace)
            && (text.starts_with("http://")
                || text.starts_with("https://")
                || text.starts_with("www."))
        {
            crate::browser::http_url(&text)
        } else {
            None
        };
        menu.add(
            Icon::Chat,
            l.pick("添加到对话", "Add to chat"),
            "",
            !text.is_empty(),
            move |a, w, cx| {
                a.quote_draft(&text, w, cx);
            },
        );
        if partial {
            menu.add(
                Icon::Copy,
                l.pick("复制整条消息", "Copy full message"),
                "",
                true,
                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(whole.to_string())),
            );
        }
        if let Some(url) = link {
            menu.add(
                Icon::Globe,
                l.pick("在右侧打开", "Open in browser pane"),
                "",
                true,
                move |a, w, cx| a.open_web_page(&url, w, cx),
            );
        }
        self.show_menu(menu, cx);
    }

    pub(crate) fn directory_menu(
        &mut self,
        window: &mut Window,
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
            "",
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
            "",
            true,
            move |a, _, cx| {
                if valid(a) {
                    a.load_remote(Some(reload.clone()), false, cx)
                }
            },
        );
        menu.add(
            Icon::Copy,
            l.pick("复制路径", "Copy path"),
            "",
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
            "",
            true,
            move |a, w, cx| {
                if !valid(a) {
                    return;
                }
                a.workspace.files.show_filter = !filtering;
                if filtering {
                    a.workspace
                        .transfers
                        .query
                        .update(cx, |i, cx| i.reset_text(cx));
                } else {
                    w.focus(
                        &a.workspace.transfers.query.read(cx).focus_handle_clone(),
                        cx,
                    );
                }
            },
        );
        self.show_file_popup(menu, window, cx)
    }

    pub(crate) fn file_menu(
        &mut self,
        window: &mut Window,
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
            "",
            true,
            move |a, _, cx| {
                if valid(a) {
                    a.load_remote(Some(open.clone()), file, cx)
                }
            },
        );
        let copy = path.clone();
        menu.add(
            Icon::Copy,
            l.pick("复制路径", "Copy path"),
            "",
            true,
            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copy.clone())),
        );
        let source = path.clone();
        menu.add(
            Icon::Compose,
            l.pick("重命名…", "Rename…"),
            "",
            true,
            move |a, w, cx| {
                if valid(a) {
                    a.begin_file_rename(target, generation, &source, w, cx);
                }
            },
        );
        if file {
            let attached = path.clone();
            menu.add(
                Icon::Paperclip,
                l.pick("添加到对话", "Add to chat"),
                "",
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
                "",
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
                "",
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
                "",
                true,
                move |a, _, cx| {
                    if valid(a) {
                        a.follow_file(path.clone(), cx)
                    }
                },
            );
        }
        self.show_file_popup(menu, window, cx);
    }

    pub(crate) fn workspace_menu_at(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let l = self.lang();
        let mut menu = Menu::at(point);
        for tab in AuxTab::ALL {
            let (icon, label) = tab.presentation(l);
            menu.add(icon, label, "", true, move |a, w, cx| {
                a.execute_command(CommandAction::ShowAux(tab), w, cx)
            });
        }
        menu.add(
            Icon::Restore,
            l.pick("恢复三栏布局", "Restore three columns"),
            "",
            true,
            |a, w, cx| a.restore_workspace_layout(w, cx),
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
            "up" => menu.navigate(false),
            "down" => menu.navigate(true),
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

    pub(crate) fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette();
        let menu = self.workspace.menu.as_ref()?;
        let width = menu.width(self.lang());
        let browser_left = self
            .workspace
            .native
            .browser
            .visible_bounds()
            .map(|b| b.origin.x);
        let popup = div()
            .occlude()
            .w(width)
            .p(px(5.))
            .rounded(px(11.))
            .border_1()
            .border_color(p.line)
            .shadow_lg()
            .bg(p.surface1)
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(menu.notifications, |popup| {
                popup.child(self.recent_notices(cx))
            })
            .children(menu.items.iter().enumerate().map(|(index, item)| {
                let color = if matches!(item.icon, Icon::Trash) {
                    p.danger
                } else {
                    p.fg
                };
                div()
                    .id(("context-item", index))
                    .role(gpui::Role::MenuItem)
                    .aria_label(item.label)
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .rounded(px(6.))
                    .h(px(32.))
                    .px(px(9.))
                    .text_color(color)
                    .when(menu.selected == Some(index), |row| row.bg(p.accent_soft))
                    .when(!item.enabled, |row| row.opacity(0.42))
                    .when(item.enabled, |row| {
                        row.cursor_pointer()
                            .hover(move |s| s.bg(p.accent_soft))
                            .active(move |s| s.bg(p.fg.opacity(0.13)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.menu_select(index, w, cx)
                            }))
                    })
                    .map(|row| {
                        if item.enabled {
                            let ink = if matches!(item.icon, Icon::Trash) {
                                IconInk::solid(p.danger)
                            } else {
                                p.nav_icon(menu.selected == Some(index))
                            };
                            row.motion_icon(item.icon, 15., ink)
                        } else {
                            row.child(item.icon.tinted(15., p.fg_muted))
                        }
                    })
                    .child(div().flex_1().min_w(px(0.)).truncate().child(item.label))
                    .when(!item.key.is_empty(), |b| {
                        b.child(
                            div()
                                .text_size(p.text(11.))
                                .text_color(p.fg_subtle)
                                .child(shortcut_label(item.key)),
                        )
                    })
            }));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("dismiss-context")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|a, _, _, cx| {
                                a.workspace.menu = None;
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|a, _, _, cx| {
                                a.workspace.menu = None;
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    gpui::anchored()
                        .anchor(if menu.notifications {
                            gpui::Anchor::TopRight
                        } else {
                            gpui::Anchor::TopLeft
                        })
                        .position(menu.position(width, browser_left))
                        .snap_to_window_with_margin(px(6.))
                        .child(popup),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_avoids_browser_for_left_and_right_anchors() {
        let mut menu = Menu::at(gpui::point(px(890.), px(780.)));
        let lang = rust_ops_ui::theme::Language::Zh;
        let width = menu.width(lang);
        assert_eq!(menu.position(width, None), menu.point);
        assert_eq!(menu.position(width, Some(px(998.))).x + width, px(990.));
        assert_eq!(menu.position(width, Some(px(1200.))), menu.point);
        assert_eq!(menu.position(width, Some(px(14.))).x, px(6.));
        menu.notifications = true;
        assert_eq!(menu.position(menu.width(lang), Some(px(850.))).x, px(842.));
    }

    #[test]
    fn keyboard_wraps_and_skips_disabled_commands() {
        let mut menu = Menu::at(Point::default());
        menu.navigate(true);
        assert_eq!(menu.selected, None);
        for enabled in [false, true, false, true, false] {
            menu.add(Icon::Copy, "Copy", "", enabled, |_, _, _| {});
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
