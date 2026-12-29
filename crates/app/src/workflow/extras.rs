use super::*;
use crate::gpui_app::{
    FocusComposer, NewChat, OpenPalette, OpenSettings, ShowAuxServer, ShowAuxSystem, ShowAuxTasks,
    ToggleRightPanel, ToggleSidebar,
};
use gpui::{KeystrokeEvent, Window};
const SHORTCUTS: [(&str, &str, &str); 9] = [
    ("新建对话", "New chat", "ctrl-n"),
    ("切换侧边栏", "Toggle sidebar", "ctrl-b"),
    ("切换辅助面板", "Toggle inspector", "ctrl-shift-b"),
    ("设置", "Settings", "ctrl-,"),
    ("命令面板", "Command palette", "ctrl-shift-p"),
    ("聚焦输入框", "Focus composer", "ctrl-l"),
    ("后台任务", "Background tasks", "ctrl-1"),
    ("服务器", "Server details", "ctrl-2"),
    ("诊断", "System info", "ctrl-3"),
];
impl DesktopApp {
    pub(crate) fn work_send_option(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let p = self.palette();
        let l = self.lang();
        let on = self.config.ui.work.ctrl_enter;
        switch(
            &p,
            "send-mode",
            l.pick("Ctrl+Enter 发送", "Send with Ctrl+Enter"),
            l.pick(
                "开启后 Enter 换行，关闭时 Shift+Enter 换行。",
                "Press Enter for newline when on, or Shift+Enter when off.",
            ),
            on,
        )
        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
            a.config.ui.work.ctrl_enter = !on;
            a.persist_config();
            cx.notify();
        }))
    }
    pub(crate) fn work_window_options(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let opt = &self.config.ui.work;
        let mut ui = div().flex().flex_col();
        for (id, label, help, on) in [
            (
                "simple",
                l.pick("简洁模式（默认隐藏右侧面板）", "Compact workspace"),
                l.pick(
                    "隐藏辅助面板，仍可通过快捷键或顶部按钮临时打开。",
                    "Keep the right panel hidden by default; open anytime from the top bar.",
                ),
                opt.compact,
            ),
            (
                "exit",
                l.pick("关闭窗口时直接退出", "Quit when closing window"),
                l.pick(
                    "默认隐藏到托盘，以保留后台任务和通知。",
                    "When off, closing minimizes to tray to keep background tasks running.",
                ),
                opt.exit_on_close,
            ),
        ] {
            ui = ui.child(switch(&p, id, label, help, on).on_click(cx.listener(
                move |a, _: &ClickEvent, _, cx| {
                    let cfg = &mut a.config.ui;
                    if id == "simple" {
                        cfg.work.compact = !on;
                        cfg.right_panel_visible = on;
                        a.workspace.expanded = false;
                        a.refresh_inspector(cx);
                    } else {
                        cfg.work.exit_on_close = !on;
                    }
                    a.persist_config();
                    cx.notify()
                },
            )))
        }
        ui
    }
    pub(crate) fn custom_shortcuts(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(p.text(13.))
            .child(note(
                &p,
                l.pick(
                    "点击按键重新绑定。支持 Ctrl 或 Alt 搭配字母/数字，可加 Shift。Esc 取消。",
                    "Click a key to rebind using Ctrl/Alt + letter or digit (optional Shift). Esc to cancel.",
                ),
            ));
        for (zh, en, key) in SHORTCUTS {
            let name = l.pick(zh, en);
            let current = self.config.ui.work.keys.get(key);
            let binding = self.workspace.work.binding.as_deref() == Some(key);
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(40.))
                    .py(px(4.))
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(div().flex_1().child(name))
                    .when(current.is_some(), |d| {
                        d.child(
                            button(&p, ButtonKind::Ghost)
                                .id(format!("reset-{key}"))
                                .h(px(28.))
                                .px(px(8.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child(l.pick("还原", "Reset"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.workspace.work.binding = None;
                                    a.config.ui.work.keys.remove(key);
                                    a.persist_config();
                                    cx.notify()
                                })),
                        )
                    })
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id(format!("bind-{key}"))
                            .h(px(28.))
                            .px(px(10.))
                            .py(px(0.))
                            .rounded(px(6.))
                            .child(if binding {
                                l.pick("请按组合键…", "Press shortcut…").to_owned()
                            } else {
                                current
                                    .map_or(key, String::as_str)
                                    .replace('-', "+")
                                    .to_uppercase()
                            })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.workspace.work.binding = Some(key.into());
                                cx.notify()
                            })),
                    ),
            );
        }
        body.child(
            div()
                .pt(px(6.))
                .child(note(&p, l.pick("Esc 关闭弹窗", "Esc closes modals"))),
        )
    }
    pub(crate) fn custom_key(
        &mut self,
        event: &KeystrokeEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let m = k.modifiers;
        if m.platform || (!m.control && !m.alt && k.key != "escape") {
            return false;
        }
        let chord = format!(
            "{}{}{}{}",
            if m.control { "ctrl-" } else { "" },
            if m.alt { "alt-" } else { "" },
            if m.shift { "shift-" } else { "" },
            k.key
        );
        let keys = &self.config.ui.work.keys;
        if self.settings_open && self.settings_tab == SettingsTab::Shortcuts {
            if let Some(id) = self.workspace.work.binding.clone() {
                if k.key == "escape" {
                    self.workspace.work.binding = None;
                    cx.notify();
                    return true;
                }
                if k.key.len() != 1 || !k.key.as_bytes()[0].is_ascii_alphanumeric() {
                    return true;
                }
                if SHORTCUTS.iter().any(|(_, _, s)| *s == chord && *s != id)
                    || keys.iter().any(|(i, s)| *s == chord && *i != id)
                    || matches!(
                        chord.as_str(),
                        "ctrl-a"
                            | "ctrl-c"
                            | "ctrl-v"
                            | "ctrl-x"
                            | "ctrl-y"
                            | "ctrl-z"
                            | "ctrl-shift-z"
                            | "ctrl-f"
                            | "ctrl-s"
                            | "ctrl-w"
                            | "ctrl-r"
                            | "ctrl-p"
                            | "ctrl-t"
                            | "ctrl-q"
                            | "ctrl-shift-v"
                            | "ctrl-shift-c"
                    )
                {
                    self.notify_error("快捷键与其他操作冲突。");
                    return true;
                }
                self.config.ui.work.keys.insert(id, chord);
                self.workspace.work.binding = None;
                self.persist_config();
                cx.notify();
                return true;
            }
        }
        let Some((cmd, _)) = keys.iter().find(|(_, v)| **v == chord) else {
            return keys.contains_key(&chord);
        };
        if self.settings_open || self.palette_open {
            return false;
        }
        let action: Box<dyn gpui::Action> = match cmd.as_str() {
            "ctrl-n" => Box::new(NewChat),
            "ctrl-b" => Box::new(ToggleSidebar),
            "ctrl-shift-b" => Box::new(ToggleRightPanel),
            "ctrl-," => Box::new(OpenSettings),
            "ctrl-shift-p" => Box::new(OpenPalette),
            "ctrl-l" => Box::new(FocusComposer),
            "ctrl-1" => Box::new(ShowAuxTasks),
            "ctrl-2" => Box::new(ShowAuxServer),
            "ctrl-3" => Box::new(ShowAuxSystem),
            _ => return false,
        };
        w.dispatch_action(action, cx);
        true
    }
}
