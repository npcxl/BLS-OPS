//! Work's per-user login entry and an idle-sleep request that lives only
//! while there is an in-flight task. Never register portable/test profiles.
use super::DesktopApp;
use crate::{
    gpui_app::run_background,
    gpui_management::{note, switch},
};
use gpui::{div, prelude::*, ActivityGuard, ClickEvent, Context, Div};
use rust_ops_common::paths::AppPaths;
use std::{io, path::Path};
use winreg::{
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
    RegKey,
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "BLS-OPS.Work";
pub(super) const TRAY_FLAG: &str = "--start-in-tray";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Off,
    Window,
    Tray,
}

fn command(exe: &Path, mode: Mode) -> io::Result<Option<String>> {
    if mode == Mode::Off {
        return Ok(None);
    }
    let path = exe
        .to_str()
        .filter(|p| exe.is_absolute() && !p.contains(['"', '\r', '\n']))
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let args = if mode == Mode::Tray {
        " --start-in-tray"
    } else {
        ""
    };
    let value = format!("\"{path}\"{args}");
    if value.encode_utf16().count() >= 260 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(Some(value))
}
fn classify(exe: &Path, value: &str) -> io::Result<Mode> {
    for mode in [Mode::Window, Mode::Tray] {
        if command(exe, mode)?.is_some_and(|expected| expected.eq_ignore_ascii_case(value)) {
            return Ok(mode);
        }
    }
    // Preserve registrations owned by another build, path or user command.
    Err(io::ErrorKind::AlreadyExists.into())
}
fn state(key: &RegKey, exe: &Path) -> io::Result<Mode> {
    match key.get_value::<String, _>(VALUE) {
        Ok(value) => classify(exe, &value),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Mode::Off),
        Err(e) => Err(e),
    }
}
fn registry(change: Option<(Mode, Mode)>) -> io::Result<Mode> {
    let exe = std::env::current_exe()?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let key = if change.is_some() {
        user.create_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE)?
            .0
    } else {
        match user.open_subkey_with_flags(RUN, KEY_QUERY_VALUE) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Mode::Off),
            v => v?,
        }
    };
    let current = state(&key, &exe)?;
    if let Some((expected, next)) = change {
        if expected != current {
            return Ok(current);
        }
        if let Some(value) = command(&exe, next)? {
            key.set_value(VALUE, &value)?
        } else if current != Mode::Off {
            key.delete_value(VALUE)?
        }
        return state(&key, &exe);
    }
    Ok(current)
}
#[derive(Default)]
pub(super) struct Start {
    mode: Option<Mode>,
    busy: bool,
    portable: bool,
    guard: Option<ActivityGuard>,
    requested: bool,
}
impl DesktopApp {
    pub(super) fn load_start(&mut self, cx: &mut Context<Self>) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        tray.start.portable =
            std::env::var_os(AppPaths::DATA_DIR_ENV).is_some_and(|v| !v.is_empty());
        if !tray.start.portable {
            self.change_start(None, cx)
        }
    }
    fn change_start(&mut self, change: Option<(Mode, Mode)>, cx: &mut Context<Self>) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        if tray.start.portable || tray.start.busy {
            return;
        }
        tray.start.busy = true;
        run_background(cx, async move { registry(change) }, move |a, result, cx| {
            let Some(tray) = a.tray.as_mut() else { return };
            tray.start.busy = false;
            tray.start.mode = result.ok();
            if let Some((_, requested)) = change {
                if tray.start.mode != Some(requested) {
                    a.notify_error(a.lang().pick(
                        "启动项已变化或无法写入，请重新检查。",
                        "The startup entry changed or could not be saved. Refresh its status.",
                    ));
                }
            }
            cx.notify()
        });
    }

    pub(crate) fn startup_panel(&self, cx: &mut Context<Self>) -> Div {
        let l = self.lang();
        let p = self.palette();
        let mut panel = div().flex().flex_col();
        if let Some(tray) = &self.tray {
            let start = &tray.start;
            if start.portable {
                panel = panel.child(note(
                    &p,
                    l.pick(
                        "独立数据目录模式不修改 Windows 登录启动项。",
                        "Portable profiles do not change Windows startup.",
                    ),
                ));
            } else if start.busy {
                panel = panel.child(note(&p, l.pick("正在核对启动项…", "Checking startup…")));
            } else if let Some(mode) = start.mode {
                panel = panel.child(
                    switch(
                        &p,
                        "start-on-login",
                        l.pick("登录 Windows 后启动", "Start at sign-in"),
                        l.pick(
                            "只为当前 Windows 用户启用。",
                            "Applies to this Windows account.",
                        ),
                        mode != Mode::Off,
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.change_start(
                            Some((
                                mode,
                                if mode == Mode::Off {
                                    Mode::Window
                                } else {
                                    Mode::Off
                                },
                            )),
                            cx,
                        )
                    })),
                );
                if mode != Mode::Off {
                    panel = panel.child(
                        switch(
                            &p,
                            "start-in-tray",
                            l.pick("登录时静默启动到托盘", "Start in system tray"),
                            l.pick(
                                "手动启动仍会显示主窗口。",
                                "Opening Airlock manually still shows its window.",
                            ),
                            mode == Mode::Tray,
                        )
                        .on_click(cx.listener(
                            move |a, _: &ClickEvent, _, cx| {
                                a.change_start(
                                    Some((
                                        mode,
                                        if mode == Mode::Window {
                                            Mode::Tray
                                        } else {
                                            Mode::Window
                                        },
                                    )),
                                    cx,
                                )
                            },
                        )),
                    );
                }
            } else {
                panel = panel
                    .child(note(
                        &p,
                        l.pick(
                            "启动项不可用或已由其他版本占用。",
                            "Startup unavailable or configured for another copy.",
                        ),
                    ))
                    .child(
                        rust_ops_ui::widgets::button(
                            &p,
                            rust_ops_ui::widgets::ButtonKind::Secondary,
                        )
                        .id("check-startup")
                        .child(l.pick("重新检查", "Check again"))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.change_start(None, cx))),
                    );
            }
        }
        panel.child(
            switch(
                &p,
                "awake-during-task",
                l.pick("任务执行时防止自动休眠", "Prevent idle sleep during tasks"),
                l.pick(
                    "任务结束后自动释放。屏幕仍可关闭，也可手动休眠。",
                    "Released when tasks finish. Display sleep and manual sleep remain available.",
                ),
                self.config.ui.work.awake,
            )
            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                a.config.ui.work.awake = !a.config.ui.work.awake;
                if !a.config.ui.work.awake {
                    a.update_power(false, cx);
                }
                a.persist_config();
                cx.notify();
            })),
        )
    }
    pub(super) fn update_power(&mut self, busy: bool, cx: &mut Context<Self>) {
        let requested = self.config.ui.work.awake && busy && !self.exit_prepared;
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        if tray.start.requested == requested {
            return;
        }
        tray.start.requested = requested;
        if !requested {
            tray.start.guard = None;
            return;
        }
        let request = cx.prevent_idle_sleep("Airlock task in progress");
        cx.spawn(async move |weak, cx| {
            let guard = request.await;
            let _ = weak.update(cx, |a, _| {
                let Some(tray) = a.tray.as_mut().filter(|t| t.start.requested) else {
                    return;
                };
                match guard {
                    Ok(g) => tray.start.guard = Some(g),
                    Err(_) => a.notify_error(a.lang().pick(
                        "Windows 未能阻止自动休眠。",
                        "Windows could not prevent idle sleep.",
                    )),
                }
            });
        })
        .detach();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_quotes_paths_and_rejects_foreign_entries() {
        let exe = Path::new(r"C:\Program Files\BLS-OPS\Work.exe");
        assert_eq!(command(exe, Mode::Off).unwrap(), None);
        for mode in [Mode::Window, Mode::Tray] {
            let entry = command(exe, mode).unwrap().unwrap();
            assert!(entry.starts_with('"'));
            assert_eq!(classify(exe, &entry).unwrap(), mode);
            assert_eq!(entry.ends_with(TRAY_FLAG), mode == Mode::Tray);
            assert!(classify(exe, &format!("{entry} --other")).is_err());
            assert!(classify(Path::new(r"C:\Else\Work.exe"), &entry).is_err());
        }
        assert!(command(Path::new("Work.exe"), Mode::Tray).is_err());
    }
}
