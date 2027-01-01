//! Keyboard, context menu and toolbar use the same PTY-bound actions.
use super::*;
use gpui::{Keystroke, MouseDownEvent, Pixels, Point};
use rust_ops_ui::icons::MotionIcon;
use rust_ops_ui::{theme::Language, widgets::icon_button};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Action {
    Copy,
    CopyScreen,
    Paste,
    SelectAll,
    Find,
    Quote,
    Detach,
    Dock,
    End,
    Restart,
    More,
    Confirm,
    Cancel,
}
use Action::*;

#[derive(Clone, Copy)]
pub(super) struct MenuAt(Point<Pixels>);

pub(super) fn shortcut(k: &Keystroke, selected: bool) -> Option<Action> {
    let m = k.modifiers;
    if m.alt || m.function {
        return None;
    }
    let key = k.key.to_ascii_lowercase();
    if !m.control && !m.platform && m.shift && key == "insert" {
        return Some(Paste);
    }
    if !m.control && !(cfg!(target_os = "macos") && m.platform) {
        return None;
    }
    match key.as_str() {
        "c" if m.shift || m.platform || selected => Some(Copy),
        "insert" => Some(Copy),
        "v" => Some(Paste),
        "a" if m.shift || m.platform => Some(SelectAll),
        "f" if m.shift || m.platform => Some(Find),
        _ => None,
    }
}

impl Action {
    fn item(self, l: Language) -> (Icon, &'static str, &'static str) {
        match self {
            Copy => (Icon::Copy, l.pick("复制选区", "Copy selection"), "Ctrl+C"),
            CopyScreen => (Icon::Copy, l.pick("复制当前屏幕", "Copy screen"), ""),
            Paste => (Icon::Paste, l.pick("粘贴", "Paste"), "Ctrl+V"),
            SelectAll => (
                Icon::SelectAll,
                l.pick("全选", "Select all"),
                "Ctrl+Shift+A",
            ),
            Find => (Icon::Search, l.pick("查找", "Find"), "Ctrl+Shift+F"),
            Quote => (
                Icon::Quote,
                l.pick("引用最近 50 行", "Quote last 50 lines"),
                "",
            ),
            Detach => (
                Icon::AppWindow,
                l.pick("在新窗口打开", "Open in new window"),
                "",
            ),
            Dock => (
                Icon::RightPanel,
                l.pick("移回右侧面板", "Move back to panel"),
                "",
            ),
            Restart => (
                Icon::RotateCw,
                l.pick("重新打开终端", "Restart terminal"),
                "",
            ),
            End => (
                Icon::StopSquare,
                l.pick("结束终端会话", "End terminal session"),
                "",
            ),
            More => (Icon::More, l.pick("更多操作", "More actions"), ""),
            Confirm | Cancel => unreachable!(),
        }
    }
}

fn prepare(text: String) -> Result<String, ()> {
    if text.len() > 65536
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err(());
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.trim_end_matches('\n');
    if bracketed && text.contains(['\n', '\t']) {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

impl DesktopApp {
    pub(super) fn shell_escape(
        &mut self,
        id: ServerId,
        generation: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = self.shell_at(id, generation, w) else {
            return false;
        };
        if s.menu.take().is_none() && s.pending_paste.take().is_none() {
            if s.finding {
                s.finding = false;
            } else if s.term.renderable_content().selection.is_some() {
                s.term.selection = None;
            } else if s.focus.is_focused(w) && s.ended.is_none() && s.ime.read(cx).marked.is_empty()
            {
                s.send(vec![0x1b]);
            } else {
                return false;
            }
        }
        w.focus(&s.focus, cx);
        cx.stop_propagation();
        cx.notify();
        true
    }

    pub(super) fn shell_menu_at(
        &mut self,
        id: ServerId,
        generation: u64,
        point: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.shell_at(id, generation, w) else {
            return;
        };
        if s.pending_paste.is_some() {
            return;
        }
        s.dragging = false;
        s.menu = Some(MenuAt(point));
        w.focus(&s.focus, cx);
        cx.notify();
    }

    pub(super) fn shell_action(
        &mut self,
        id: ServerId,
        generation: u64,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = self.lang();
        let opts = self.config.ui.terminal_options.clone();
        let Some(s) = self.shell_at(id, generation, w) else {
            return;
        };
        if s.pending_paste.is_some() && !matches!(action, Confirm | Cancel) {
            return;
        }
        s.menu = None;
        w.focus(&s.focus, cx);
        cx.notify();
        match action {
            More => self.shell_menu_at(id, generation, w.mouse_position(), w, cx),
            Copy | CopyScreen => {
                let text = if action == CopyScreen {
                    s.visible_text()
                } else {
                    s.text()
                };
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            SelectAll => s.select_all(),
            Cancel => s.pending_paste = None,
            Paste | Confirm if s.ended.is_none() => {
                let bracketed = s.term.mode().contains(TermMode::BRACKETED_PASTE);
                let text = if action == Confirm {
                    let Some(value) = s.pending_paste.take() else {
                        return;
                    };
                    value
                } else {
                    let Some(raw) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                        s.error = Some(
                            l.pick("剪贴板中没有文本", "No text on the clipboard")
                                .into(),
                        );
                        return;
                    };
                    let Ok(text) = prepare(raw) else {
                        s.error = Some(
                            l.pick(
                                "无法粘贴控制字符或超过 64 KiB 的文本",
                                "Cannot paste control characters or more than 64 KiB",
                            )
                            .into(),
                        );
                        return;
                    };
                    let body = text.trim_end_matches('\n');
                    if body.is_empty() {
                        return;
                    }
                    if opts.warn(body, bracketed) {
                        s.pending_paste = Some(text);
                        return;
                    }
                    text
                };
                s.term.selection = None;
                s.send(paste_bytes(&text, bracketed));
            }
            Find => {
                s.finding = !s.finding;
                if s.finding {
                    w.focus(&s.search.read(cx).focus_handle_clone(), cx);
                }
            }
            Quote if s.popup.is_none() => {
                if let Some(text) = self.terminal_reference() {
                    self.quote_draft(&text, w, cx)
                } else {
                    self.notify_error(l.pick("还没有可引用的终端输出", "No terminal output yet"))
                }
            }
            Detach if s.popup.is_none() => self.pop_shell(id, generation, w, cx),
            Dock if s.popup.is_some() => w.remove_window(),
            End => {
                let detached = s.popup.is_some();
                self.workspace.native.terminals.close(id);
                if detached {
                    w.remove_window()
                } else {
                    self.focus_composer(w, cx);
                }
            }
            Restart if s.ended.is_some() && s.popup.is_none() => self.open_shell(id, w, cx),
            _ => {}
        }
    }

    pub(super) fn shell_toolbar(&self, id: ServerId, s: &Screen, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let generation = s.generation;
        let selected = s.term.renderable_content().selection.is_some();
        let detached = s.popup.is_some();
        let name = self
            .servers
            .iter()
            .find(|v| v.id == id)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "SSH".into());
        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .flex_none()
            .pb(px(6.))
            .mb(px(6.))
            .border_b_1()
            .border_color(p.hairline)
            .child(Icon::Terminal.tinted(15., p.fg_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .ml(px(3.))
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(name),
            );
        for action in [
            if selected { Copy } else { CopyScreen },
            Paste,
            Find,
            if detached { Dock } else { Detach },
            Restart,
            More,
        ] {
            if (action == Restart && (detached || s.ended.is_none()))
                || (action == Paste && s.ended.is_some())
            {
                continue;
            }
            let (icon, label, hint) = action.item(l);
            let hint = if hint.is_empty() {
                label.to_owned()
            } else {
                format!("{label}   {hint}")
            };
            bar = bar.child(
                icon_button(&p)
                    .id(format!("pty-{action:?}"))
                    .aria_label(label)
                    .tooltip(crate::gpui_chrome::hint(&p, &hint))
                    .size(px(27.))
                    .p(px(0.))
                    .justify_center()
                    .rounded(px(6.))
                    .flex_none()
                    .when(action == Find && s.finding, |d| d.bg(p.active))
                    .motion_icon(icon, 14., p.icon())
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.shell_action(id, generation, action, w, cx)
                    })),
            );
        }
        bar
    }

    pub(super) fn shell_menu(
        &self,
        id: ServerId,
        s: &Screen,
        at: MenuAt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let l = self.lang();
        let generation = s.generation;
        let detached = s.popup.is_some();
        let selected = s.term.renderable_content().selection.is_some();
        let mut menu = div()
            .id("pty-menu")
            .occlude()
            .w(px(246. * p.scale))
            .p(px(5.))
            .rounded(px(11.))
            .shadow_lg()
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .on_mouse_down_out(cx.listener(move |a, _: &MouseDownEvent, w, cx| {
                if let Some(s) = a.shell_at(id, generation, w) {
                    s.menu = None;
                    cx.notify();
                }
            }));
        for action in [
            Copy,
            Paste,
            SelectAll,
            CopyScreen,
            Find,
            Quote,
            if detached { Dock } else { Detach },
            End,
        ] {
            if action == Quote && detached {
                continue;
            }
            let (icon, label, hint) = action.item(l);
            let enabled = match action {
                Copy => selected,
                Paste => s.ended.is_none(),
                _ => true,
            };
            if matches!(action, Find | Detach | Dock) {
                menu = menu.child(div().my(px(4.)).h(px(1.)).bg(p.hairline));
            }
            let fg = if !enabled {
                p.fg_subtle
            } else if action == End {
                p.danger
            } else {
                p.fg
            };
            menu = menu.child(
                div()
                    .id(format!("pty-menu-{action:?}"))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .h(p.text(30.))
                    .px(px(9.))
                    .gap(px(9.))
                    .text_size(p.text(13.))
                    .text_color(fg)
                    .child(icon.tinted(15., fg))
                    .child(div().flex_1().child(label))
                    .child(
                        div()
                            .text_color(p.fg_muted)
                            .text_size(p.text(11.))
                            .child(hint),
                    )
                    .when(!enabled, |d| d.opacity(0.55))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(p.hover))
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                cx.stop_propagation();
                                a.shell_action(id, generation, action, w, cx);
                            }))
                    }),
            );
        }
        gpui::deferred(
            gpui::anchored()
                .attach(
                    gpui::Bounds::new(at.0, gpui::Size::default()),
                    gpui::Anchor::BottomRight,
                )
                .anchor(gpui::Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.))
                .child(menu),
        )
    }

    pub(super) fn paste_review(&self, id: ServerId, s: &Screen, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let generation = s.generation;
        let lines = s
            .pending_paste
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('\n')
            .lines()
            .count();
        let title = if l == Language::Zh {
            format!("粘贴 {lines} 行到终端？")
        } else {
            format!("Paste {lines} lines into terminal?")
        };
        div()
            .absolute()
            .bottom(px(4.))
            .left(px(4.))
            .right(px(4.))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(7.))
            .rounded(px(10.))
            .shadow_md()
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .p(px(12.))
            .text_size(p.text(13.))
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(l.pick(
                        "换行可能执行命令，末尾换行会移除。",
                        "Line breaks can run commands. Trailing newlines will be removed.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("pty-cancel")
                            .child(l.pick("取消", "Cancel"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                a.shell_action(id, generation, Cancel, w, cx)
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("pty-confirm")
                            .child(l.pick("确认粘贴", "Paste"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                a.shell_action(id, generation, Confirm, w, cx)
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_c_needs_a_selection_and_copy_does_not_replace_interrupt() {
        let key = |s| Keystroke::parse(s).unwrap();
        assert_eq!(shortcut(&key("ctrl-c"), false), None);
        assert_eq!(encode("c", None, true), Some(vec![3]));
        assert_eq!(shortcut(&key("ctrl-c"), true), Some(Copy));
        assert_eq!(shortcut(&key("ctrl-shift-c"), false), Some(Copy));
        assert_eq!(shortcut(&key("ctrl-insert"), true), Some(Copy));
        assert_eq!(shortcut(&key("ctrl-a"), false), None);
        assert_eq!(shortcut(&key("ctrl-shift-a"), false), Some(SelectAll));
        assert_eq!(shortcut(&key("ctrl-shift-f"), false), Some(Find));
        for key_name in ["ctrl-v", "ctrl-shift-v", "shift-insert"] {
            assert_eq!(shortcut(&key(key_name), false), Some(Paste));
        }
    }
    #[test]
    fn paste_rejects_controls_and_strips_final_enter_in_both_modes() {
        for invalid in ["\x1b[201~", "\x00", "\u{85}"] {
            assert!(prepare(invalid.into()).is_err());
        }
        assert!(prepare("x".repeat(65537)).is_err());
        assert!(prepare("x".repeat(65536)).is_ok());
        let text = prepare("一\r\n二\r三\n\n".into()).unwrap();
        assert_eq!(text, "一\n二\n三\n\n");
        assert_eq!(
            paste_bytes(&text, true),
            "\x1b[200~一\n二\n三\x1b[201~".as_bytes()
        );
        assert_eq!(paste_bytes(&text, false), "一\r二\r三".as_bytes());
        assert_eq!(paste_bytes("one\n", false), b"one");
    }
}
