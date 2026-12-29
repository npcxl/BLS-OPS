//! Windows keeps one live GPUI window per Work data directory, including
//! while hidden. Native menu callbacks only enqueue commands for that window.
mod startup;
pub(crate) fn silent_launch() -> bool {
    std::env::args_os().skip(1).any(|v| v == startup::TRAY_FLAG)
}
use crate::gpui_app::DesktopApp;
use anyhow::{Context as _, Result};
use gpui::{Context, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rust_ops_ui::theme::Language;
use sha2::{Digest, Sha256};
use std::path::Path;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use winsafe::{self as win, co, guard::CloseHandleGuard, HEVENT, HWND};

pub(crate) struct Instance(CloseHandleGuard<HEVENT>);
impl Instance {
    // This must run before importing sessions or starting the scheduler.
    pub fn acquire(data: &Path) -> Result<Option<Self>> {
        use std::os::windows::ffi::OsStrExt;
        let canonical = data.canonicalize()?;
        let mut hash = Sha256::new();
        for word in canonical.as_os_str().encode_wide() {
            hash.update(word.to_le_bytes());
        }
        let name = format!(r"Local\BLS-OPS.Work.{:x}", hash.finalize());
        win::SetLastError(co::ERROR::SUCCESS);
        let event = HEVENT::CreateEvent(None, false, false, Some(&name))
            .context("创建 Airlock 窗口事件失败")?;
        if win::GetLastError() == co::ERROR::ALREADY_EXISTS {
            event.SetEvent().context("唤回 Airlock 窗口失败")?;
            return Ok(None);
        }
        Ok(Some(Self(event)))
    }
    fn requested(&self) -> bool {
        matches!(self.0.WaitForSingleObject(Some(0)), Ok(co::WAIT::OBJECT_0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Show,
    Notification(crate::gpui_notifications::Destination),
    About,
    Contact(&'static str),
    Exit,
}

fn click(event: &TrayIconEvent) -> Option<Command> {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => Some(Command::Show),
        _ => None,
    }
}

const ABOUT: &str = "work.tray.about";
const CONTACTS: [(&str, &str); 2] = [
    ("work.tray.mail.163", "18569795073@163.com"),
    ("work.tray.mail.gmail", "baolongshenadd@gmail.com"),
];
const QUIT: &str = "work.tray.quit";
fn menu_command(event: &MenuEvent) -> Option<Command> {
    match event.id.0.as_str() {
        ABOUT => Some(Command::About),
        QUIT => Some(Command::Exit),
        id => CONTACTS
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, email)| Command::Contact(email)),
    }
}

struct IconMenu {
    icon: TrayIcon,
    about: MenuItem,
    contact: Submenu,
    quit: MenuItem,
    language: Language,
}
const TIP: &str = "Airlock";

// The taskbar can be dark while the app is light, and vice versa.
fn taskbar_icon() -> Result<Icon> {
    let dark = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"))
        .unwrap_or(0)
        == 0;
    if dark {
        if let Ok(icon) = Icon::from_resource(2, None) {
            return Ok(icon);
        }
    }
    Ok(Icon::from_resource(1, None)?)
}

impl IconMenu {
    fn create(language: Language, tx: async_channel::Sender<Command>) -> Result<Self> {
        let about = MenuItem::with_id(
            ABOUT,
            language.pick("关于 Airlock", "About Airlock"),
            true,
            None,
        );
        let contact = Submenu::new(language.pick("联系我", "Contact me"), true);
        for (key, address) in CONTACTS {
            contact.append(&MenuItem::with_id(key, address, true, None))?;
        }
        let quit = MenuItem::with_id(
            QUIT,
            language.pick("退出 Airlock", "Quit Airlock"),
            true,
            None,
        );
        let menu = Menu::with_items(&[&about, &contact, &PredefinedMenuItem::separator(), &quit])?;
        let icon = TrayIconBuilder::new()
            .with_icon(taskbar_icon()?)
            .with_tooltip(TIP)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .build()?;
        let id = icon.id().clone();
        let icons = tx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if event.id() == &id {
                if let Some(command) = click(&event) {
                    let _ = icons.try_send(command);
                }
            }
        }));
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(command) = menu_command(&event) {
                let _ = tx.try_send(command);
            }
        }));
        Ok(Self {
            icon,
            about,
            contact,
            quit,
            language,
        })
    }
    fn localize(&mut self, l: Language) {
        if l != self.language {
            self.about.set_text(l.pick("关于 Airlock", "About Airlock"));
            self.contact.set_text(l.pick("联系我", "Contact me"));
            self.quit.set_text(l.pick("退出 Airlock", "Quit Airlock"));
            self.language = l;
        }
    }
}

// Match the GPUI HWND exactly, even when another process has focus or
// a WebView is active. The title is not a unique window identifier.
fn native_window(window: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let mut found = None;
    win::EnumThreadWindows(win::GetCurrentThreadId(), |hwnd| {
        if hwnd.ptr() as isize == raw.hwnd.get() {
            found = Some(hwnd);
        }
        true
    })
    .ok()?;
    found
}

fn restore(window: &mut Window) {
    if let Some(hwnd) = native_window(window) {
        let cmd = if hwnd.IsIconic() {
            co::SW::RESTORE
        } else {
            co::SW::SHOW
        };
        if let Err(err) = hwnd.ShowWindowAsync(cmd) {
            log::warn!("恢复 Airlock 窗口失败 {err}");
        }
    }
    window.activate_window();
    window.refresh();
}

pub(crate) struct Tray {
    start: startup::Start,
    instance: Instance,
    menu: Option<IconMenu>,
    tx: async_channel::Sender<Command>,
}

impl Tray {
    pub(crate) fn notification_callback(
        &self,
    ) -> impl Fn(crate::gpui_notifications::Destination) + 'static {
        let tx = self.tx.clone();
        move |target| {
            let _ = tx.try_send(Command::Notification(target));
        }
    }
}
impl DesktopApp {
    pub(crate) fn attach_tray(
        &mut self,
        instance: Instance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (tx, rx) = async_channel::unbounded();
        let menu = IconMenu::create(self.lang(), tx.clone())
            .map_err(|err| log::warn!("托盘初始化失败 {err}"))
            .ok();
        let ready = menu
            .as_ref()
            .is_some_and(|menu| menu.icon.set_tooltip(Some(TIP)).is_ok());
        self.tray = Some(Tray {
            instance,
            menu,
            tx,
            start: Default::default(),
        });
        cx.observe_window_appearance(window, |app, _, _| {
            if let Some(menu) = app.tray.as_ref().and_then(|tray| tray.menu.as_ref()) {
                if let Ok(icon) = taskbar_icon() {
                    let _ = menu.icon.set_icon(Some(icon));
                }
            }
        })
        .detach();
        self.load_start(cx);
        if silent_launch() {
            if ready && native_window(window).is_some() {
                self.set_work_hidden(true, cx);
            } else {
                restore(window)
            }
        }
        let weak = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                while let Ok(command) = rx.recv().await {
                    if cx
                        .update(|window, cx| {
                            let _ = weak.update(cx, |app, cx| {
                                if app.exit_prepared {
                                    return;
                                }
                                match command {
                                    Command::Notification(target) => {
                                        restore(window);
                                        app.set_work_hidden(false, cx);
                                        app.open_notice_target(target, window, cx);
                                    }
                                    Command::Show | Command::About => {
                                        restore(window);
                                        app.set_work_hidden(false, cx);
                                        if command == Command::About {
                                            app.open_settings(
                                                crate::gpui_app::SettingsTab::About,
                                                cx,
                                            );
                                        }
                                    }
                                    Command::Contact(address) => {
                                        cx.open_url(&format!("mailto:{address}"))
                                    }
                                    Command::Exit => {
                                        if app.workspace.editors.has_drafts(None, None) {
                                            restore(window);
                                            app.set_work_hidden(false, cx);
                                        }
                                        if app.can_close_window(window, cx) {
                                            window.remove_window();
                                        }
                                    }
                                }
                            });
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
    }
    // Reuse the existing Work heartbeat. No new polling thread or scheduler.
    pub(crate) fn poll_tray(&mut self, scheduled: bool, cx: &mut Context<Self>) {
        self.poll_desktop_notices(cx);
        self.update_power(
            scheduled || self.chat.any_active() || self.model.active_count() > 0,
            cx,
        );
        let lang = self.lang();
        if let Some(tray) = &mut self.tray {
            if tray.instance.requested() {
                let _ = tray.tx.try_send(Command::Show);
            }
            if let Some(menu) = &mut tray.menu {
                menu.localize(lang);
            }
        }
    }

    pub(crate) fn close_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.config.ui.work.exit_on_close {
            return self.can_close_window(window, cx);
        }
        // Shell registration can fail while Explorer is restarting. Verify the
        // icon before hiding, otherwise the user could lose the only exit path.
        let ready = self
            .tray
            .as_ref()
            .and_then(|tray| tray.menu.as_ref())
            .is_some_and(|menu| menu.icon.set_tooltip(Some(TIP)).is_ok());
        if ready && native_window(window).is_some_and(|h| h.ShowWindowAsync(co::SW::HIDE).is_ok()) {
            self.set_work_hidden(true, cx);
            self.config.window =
                crate::platform::restore_state(window.window_bounds(), &self.config.window);
            self.persist_config();
            log::info!("Work 主窗口已隐藏到系统托盘");
            return false;
        }
        let l = self.lang();
        let choice = window.prompt(
            gpui::PromptLevel::Warning,
            l.pick("系统托盘暂不可用", "The system tray is unavailable"),
            Some(l.pick(
                "可以最小化窗口保持后台运行，或退出应用。",
                "Minimize to keep working in the background or quit.",
            )),
            &[
                gpui::PromptButton::Cancel(l.pick("最小化", "Minimize").into()),
                gpui::PromptButton::Other(l.pick("退出 Airlock", "Quit Airlock").into()),
            ],
            cx,
        );
        let weak = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let quit = matches!(choice.await, Ok(1));
                let _ = cx.update(|window, cx| {
                    if quit {
                        let _ = weak.update(cx, |app, cx| {
                            if app.can_close_window(window, cx) {
                                window.remove_window();
                            }
                        });
                    } else {
                        window.minimize_window();
                    }
                });
            })
            .detach();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_quit_menu_event_exits() {
        let action = |name: &str| menu_command(&MenuEvent { id: name.into() });
        assert_eq!(action(ABOUT), Some(Command::About));
        for (key, email) in CONTACTS {
            assert_eq!(action(key), Some(Command::Contact(email)));
        }
        assert_eq!(action("work.tray.mail.other"), None);
        assert_eq!(action(QUIT), Some(Command::Exit));
        assert_eq!(action("unrelated"), None);
        let press = |button, button_state| {
            click(&TrayIconEvent::Click {
                button,
                button_state,
                id: Default::default(),
                position: Default::default(),
                rect: tray_icon::Rect {
                    size: Default::default(),
                    position: Default::default(),
                },
            })
        };
        assert_eq!(
            press(MouseButton::Left, MouseButtonState::Up),
            Some(Command::Show)
        );
        assert_eq!(press(MouseButton::Left, MouseButtonState::Down), None);
        assert_eq!(press(MouseButton::Right, MouseButtonState::Up), None);
    }
    #[test]
    fn launch_signals_only_an_existing_instance_of_the_same_profile() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = Instance::acquire(a.path()).unwrap().unwrap();
        let other = Instance::acquire(b.path()).unwrap().unwrap();
        assert!(!first.requested());
        assert!(Instance::acquire(&a.path().join(".")).unwrap().is_none());
        assert!(first.requested());
        assert!(!first.requested());
        assert!(!other.requested());
        drop(first);
        assert!(Instance::acquire(a.path()).unwrap().is_some());
    }
}
