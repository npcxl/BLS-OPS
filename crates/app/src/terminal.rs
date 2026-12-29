//! A bounded, event-driven PTY view. Keeping it alive is independent of the selected chat.
mod history;
mod ime;
use crate::{gpui_app::DesktopApp, server_service::server_session_key};
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    term::{cell::Flags, Config, Term, TermMode},
    vte::ansi::{Color, Processor},
};
use gpui::{
    canvas, div, prelude::*, px, rgb, AnyElement, ClickEvent, ClipboardItem, Context, Div,
    FocusHandle, KeyDownEvent, MouseButton, Rgba, ScrollEvent, Window,
};
use rust_ops_common::ids::ServerId;
use rust_ops_ssh::ShellInput;
use rust_ops_ui::widgets::{button, ButtonKind};
use std::{collections::HashMap, time::Duration};
use tokio::sync::mpsc::{channel, Sender};

#[derive(Clone, Copy, PartialEq, Debug)]
struct Size(usize, usize);
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}
struct Reply(tokio::sync::mpsc::WeakSender<ShellInput>);
impl EventListener for Reply {
    fn send_event(&self, e: Event) {
        if let Event::PtyWrite(text) = e {
            if let Some(tx) = self.0.upgrade() {
                let _ = tx.try_send(ShellInput::Data(text.into_bytes()));
            }
        }
    }
}

struct Screen {
    origin: gpui::Point<gpui::Pixels>,
    search: gpui::Entity<rust_ops_ui::text_input::TextInput>,
    finding: bool,
    search_empty: bool,
    ime: gpui::Entity<ime::Ime>,
    dragging: bool,
    term: Term<Reply>,
    parser: Processor,
    size: Size,
    focus: FocusHandle,
    input: Sender<ShellInput>,
    ended: Option<String>,
    received: bool,
    generation: u64,
    error: Option<String>,
}
impl Screen {
    fn send(&mut self, data: Vec<u8>) {
        self.term.scroll_display(Scroll::Bottom);
        self.error = self
            .input
            .try_send(ShellInput::Data(data))
            .err()
            .map(|_| "终端繁忙或已断开，请检查输入".into());
    }
    fn resize(&mut self, next: Size) {
        if next == self.size || self.ended.is_some() {
            return;
        }
        if self
            .input
            .try_send(ShellInput::Size(next.0 as u32, next.1 as u32))
            .is_ok()
        {
            self.size = next;
            self.term.resize(next)
        }
    }
}
#[derive(Default)]
pub(crate) struct Terminals {
    live: HashMap<ServerId, Screen>,
    generation: u64,
}
impl Terminals {
    pub fn close(&mut self, id: ServerId) {
        self.live.remove(&id);
    }
}

fn encode(key: &str, literal: Option<&str>, ctrl: bool) -> Option<Vec<u8>> {
    if ctrl && key.len() == 1 {
        let c = key.as_bytes()[0].to_ascii_uppercase();
        if (64..=95).contains(&c) {
            return Some(vec![c - 64]);
        }
    }
    let value = match key {
        "f1" => "\x1bOP",
        "f2" => "\x1bOQ",
        "f3" => "\x1bOR",
        "f4" => "\x1bOS",
        "f5" => "\x1b[15~",
        "f6" => "\x1b[17~",
        "f7" => "\x1b[18~",
        "f8" => "\x1b[19~",
        "f9" => "\x1b[20~",
        "f10" => "\x1b[21~",
        "f11" => "\x1b[23~",
        "f12" => "\x1b[24~",
        "insert" => "\x1b[2~",
        "enter" => "\r",
        "escape" => "\x1b",
        "backspace" => "\x7f",
        "tab" => "\t",
        "space" => " ",
        "up" => "\x1b[A",
        "down" => "\x1b[B",
        "right" => "\x1b[C",
        "left" => "\x1b[D",
        "home" => "\x1b[H",
        "end" => "\x1b[F",
        "delete" => "\x1b[3~",
        "pageup" => "\x1b[5~",
        "pagedown" => "\x1b[6~",
        _ => literal.or_else(|| (key.chars().count() == 1).then_some(key))?,
    };
    Some(value.as_bytes().to_owned())
}

fn ink(color: Color, default: Rgba) -> Rgba {
    let base = [
        0x252733, 0xd54e53, 0x54945c, 0xd4a040, 0x4679cc, 0xab66bb, 0x279d9b, 0xb3b9c4, 0x737b89,
        0xff676c, 0x73c991, 0xf2c357, 0x77a7fd, 0xd18ce4, 0x55ccca, 0xe7edf4,
    ];
    let n = match color {
        Color::Spec(c) => return rgb(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32),
        Color::Named(c) if (c as usize) < 16 => c as u32,
        Color::Indexed(n) => n as u32,
        _ => return default,
    };
    match n {
        0..=15 => rgb(base[n as usize]),
        16..=231 => {
            let n = n - 16;
            let v = |i: u32| if i == 0 { 0 } else { 55 + i * 40 };
            rgb(v(n / 36) << 16 | v(n / 6 % 6) << 8 | v(n % 6))
        }
        _ => rgb((8 + (n - 232) * 10) * 0x10101),
    }
}

impl DesktopApp {
    fn paste_shell(
        &mut self,
        id: ServerId,
        generation: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            return;
        };
        if text.len() > 65536
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        {
            self.notify_error("终端拒绝粘贴控制字符或超过 64 KiB 的文本");
            return;
        }
        let Some(s) = self
            .workspace
            .native
            .terminals
            .live
            .get_mut(&id)
            .filter(|s| s.generation == generation && s.ended.is_none())
        else {
            return;
        };
        if !text.contains(['\r', '\n']) {
            s.send(text.into_bytes());
            w.focus(&s.focus, cx);
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let bracketed = s.term.mode().contains(TermMode::BRACKETED_PASTE);
        if !self.config.ui.terminal_options.warn(&text, bracketed) {
            let paste = format!("\x1b[200~{}\x1b[201~", text.trim_end_matches('\n'));
            s.send(paste.into_bytes());
            w.focus(&s.focus, cx);
            return;
        }
        let l = self.lang();
        let buttons = [
            gpui::PromptButton::Cancel(l.pick("取消", "Cancel").into()),
            gpui::PromptButton::Other(l.pick("粘贴", "Paste").into()),
        ];
        let choice = w.prompt(
            gpui::PromptLevel::Warning,
            l.pick(
                "多行文本可能立即执行命令，确认粘贴？",
                "Pasting multiple lines may execute commands. Continue?",
            ),
            Some(&format!(
                "{} {}",
                text.lines().count(),
                l.pick(
                    "行，末尾换行将移除。",
                    "lines. Trailing line breaks will be removed."
                )
            )),
            &buttons,
            cx,
        );
        let weak = cx.weak_entity();
        w.spawn(cx, async move |cx| {
            if !matches!(choice.await, Ok(1)) {
                return;
            }
            let _ = cx.update(|w, cx| {
                let _ = weak.update(cx, |a, cx| {
                    if !a.file_target().is_some_and(|(_, current)| current == id) {
                        return;
                    }
                    if let Some(s) = a
                        .workspace
                        .native
                        .terminals
                        .live
                        .get_mut(&id)
                        .filter(|s| s.generation == generation && s.ended.is_none())
                    {
                        let text = text.trim_end_matches('\n');
                        let paste = if s.term.mode().contains(TermMode::BRACKETED_PASTE) {
                            format!("\x1b[200~{text}\x1b[201~")
                        } else {
                            text.replace('\n', "\r")
                        };
                        s.send(paste.into_bytes());
                        w.focus(&s.focus, cx);
                        cx.notify()
                    }
                });
            });
        })
        .detach();
    }
    fn open_shell(&mut self, id: ServerId, w: &mut Window, cx: &mut Context<Self>) {
        if !self.file_target().is_some_and(|(_, current)| current == id) {
            return;
        }
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let sessions = self.server_service.sessions.clone();
        let (tx, rx) = channel(128);
        let (out, read) = async_channel::bounded(32);
        let size = Size(80, 24);
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        self.workspace.native.terminals.generation += 1;
        let generation = self.workspace.native.terminals.generation;
        let search = self.search_field(id, generation, cx);
        let ime = ime::new(id, generation, cx);
        let config = Config {
            scrolling_history: self.config.ui.terminal_options.lines(),
            ..Config::default()
        };
        self.workspace.native.terminals.live.insert(
            id,
            Screen {
                origin: gpui::point(px(0.), px(0.)),
                search,
                ime,
                finding: false,
                search_empty: false,
                dragging: false,
                term: Term::new(config, &size, Reply(tx.downgrade())),
                parser: Processor::new(),
                size,
                focus,
                input: tx,
                ended: None,
                received: false,
                error: None,
                generation,
            },
        );
        let task = rt.spawn(async move {
            sessions
                .shell(&server_session_key(id), rx, out, 80, 24)
                .await
        });
        cx.spawn(async move |weak, cx| {
            while let Ok(mut batch) = read.recv().await {
                while batch.len() < 256 * 1024 {
                    if let Ok(bytes) = read.try_recv() {
                        batch.extend(bytes)
                    } else {
                        break;
                    }
                }
                if weak
                    .update(cx, |a, cx| {
                        let Some(s) = a
                            .workspace
                            .native
                            .terminals
                            .live
                            .get_mut(&id)
                            .filter(|s| s.generation == generation)
                        else {
                            return false;
                        };
                        s.received |= !batch.is_empty();
                        s.parser.advance(&mut s.term, &batch);
                        if a.selected_server == Some(id) {
                            cx.notify()
                        }
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            let msg = match task.await {
                Ok(Ok(())) => "会话已结束".into(),
                Ok(Err(e)) => e.to_string(),
                Err(e) => e.to_string(),
            };
            let _ = weak.update(cx, |a, cx| {
                if let Some(s) = a
                    .workspace
                    .native
                    .terminals
                    .live
                    .get_mut(&id)
                    .filter(|s| s.generation == generation)
                {
                    s.ended = Some(msg);
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
    pub(crate) fn terminal_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let Some((_, id)) = self.file_target() else {
            return self.inspector_offline(cx).min_h_full().into_any_element();
        };
        let Some(s) = self.workspace.native.terminals.live.get(&id) else {
            let name = self
                .servers
                .iter()
                .find(|v| v.id == id)
                .map(|v| v.name.clone())
                .unwrap_or_default();
            return div()
                .w_full()
                .min_h_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap(px(10.))
                .child(rust_ops_ui::icons::Icon::Terminal.symbol(28., p.fg_muted))
                .child(div().max_w_full().truncate().child(name))
                .child(
                    button(&p, ButtonKind::Primary)
                        .id("pty-start")
                        .child(l.pick("打开 SSH 终端", "Open SSH terminal"))
                        .on_click(
                            cx.listener(move |a, _: &ClickEvent, w, cx| a.open_shell(id, w, cx)),
                        ),
                )
                .into_any_element();
        };
        let opts = &self.config.ui.terminal_options;
        let font = opts.font();
        let size = p.text(opts.size());
        let system = cx.text_system();
        let cell_width = system
            .em_advance(system.resolve_font(&font), size)
            .map(f32::from)
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or_else(|| f32::from(size) * 0.6);
        let row_height = f32::from(p.text(opts.size() + 5.));
        let content = s.term.renderable_content();
        let mut rows = Vec::new();
        let mut row = div().flex().h(px(row_height)).flex_none();
        let mut run = String::new();
        let mut colors = (p.fg, p.content);
        let mut width = 0;
        let flush = |row: Div, run: &mut String, c: (Rgba, Rgba), width: &mut usize| {
            let w = std::mem::take(width);
            row.child(
                div()
                    .flex_none()
                    .w(px(w as f32 * cell_width))
                    .text_color(c.0)
                    .bg(c.1)
                    .child(std::mem::take(run)),
            )
        };
        for cell in content.display_iter {
            let start = cell.point.column.0 == 0;
            let mut fg = ink(cell.cell.fg, p.fg);
            let mut bg = ink(cell.cell.bg, p.content);
            if cell.cell.flags.contains(Flags::INVERSE)
                || (cell.point == content.cursor.point
                    && content.display_offset == 0
                    && s.ended.is_none())
            {
                std::mem::swap(&mut fg, &mut bg)
            }
            if content.selection.is_some_and(|r| r.contains(cell.point)) {
                bg = p.accent;
                fg = p.on_accent;
            }
            if width > 0 && (start || colors != (fg, bg)) {
                row = flush(row, &mut run, colors, &mut width)
            }
            if start && cell.point.line.0 + content.display_offset as i32 > 0 {
                rows.push(row);
                row = div().flex().h(px(row_height)).flex_none()
            }
            colors = (fg, bg);
            width += 1;
            if !cell.cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                run.push(if cell.cell.flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    cell.cell.c
                });
                if !cell.cell.flags.contains(Flags::HIDDEN) {
                    if let Some(extra) = cell.cell.zerowidth() {
                        run.extend(extra);
                    }
                }
            }
        }
        rows.push(flush(row, &mut run, colors, &mut width));
        let generation = s.generation;
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .flex_none();
        for (key, title) in [
            (
                "copy",
                if content.selection.is_some() {
                    l.pick("复制选区", "Copy selection")
                } else {
                    l.pick("复制屏幕", "Copy screen")
                },
            ),
            ("paste", l.pick("粘贴", "Paste")),
            ("find", l.pick("查找", "Find")),
            ("quote", l.pick("引用最近 50 行", "Quote last 50 lines")),
            ("close", l.pick("关闭", "Close")),
            ("restart", l.pick("重连", "Reconnect")),
        ] {
            if (key == "restart" && s.ended.is_none()) || (key == "paste" && s.ended.is_some()) {
                continue;
            }
            actions = actions.child(
                button(&p, ButtonKind::Ghost)
                    .id(format!("pty-{key}"))
                    .child(title)
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        if !a.file_target().is_some_and(|(_, current)| current == id) {
                            return;
                        }
                        let terminals = &mut a.workspace.native.terminals;
                        if let Some(s) = terminals
                            .live
                            .get_mut(&id)
                            .filter(|s| s.generation == generation)
                        {
                            match key {
                                "copy" => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(s.text()))
                                }
                                "paste" => a.paste_shell(id, generation, w, cx),
                                "find" => {
                                    s.finding = !s.finding;
                                    if s.finding {
                                        w.focus(&s.search.read(cx).focus_handle_clone(), cx)
                                    } else {
                                        w.focus(&s.focus, cx)
                                    }
                                }
                                "quote" => {
                                    if let Some(text) = a.terminal_reference() {
                                        a.quote_draft(&text, w, cx)
                                    } else {
                                        a.notify_error(a.lang().pick(
                                            "还没有可引用的终端输出",
                                            "No terminal output yet",
                                        ))
                                    }
                                }
                                "close" => {
                                    terminals.close(id);
                                    a.focus_composer(w, cx);
                                }
                                _ => a.open_shell(id, w, cx),
                            }
                        }
                        cx.notify()
                    })),
            );
        }
        let entity = cx.weak_entity();
        let fh = s.focus.clone();
        let ime_focus = fh.clone();
        let ime = s.ime.clone();
        let marked = ime.read(cx).marked.clone();
        let caret = gpui::point(
            px(content.cursor.point.column.0 as f32 * cell_width),
            px(
                (content.cursor.point.line.0 + content.display_offset as i32)
                    .clamp(0, s.size.1 as i32 - 1) as f32
                    * row_height,
            ),
        );
        let active = s.ended.is_none();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .size_full()
            .child(actions)
            .when(s.finding, |panel| panel.child(self.search_bar(id, s, cx)))
            .when(!s.received && s.ended.is_none() && s.error.is_none(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(p.fg_muted)
                        .text_size(p.text(12.))
                        .child(crate::gpui_chat::activity(&p, cx.reduce_motion()))
                        .child(l.pick("等待终端输出…", "Waiting for terminal output…")),
                )
            })
            .when_some(s.ended.clone().or_else(|| s.error.clone()), |el, t| {
                el.child(div().text_color(p.warning).child(t))
            })
            .child(
                div()
                    .id("shell-screen")
                    .relative()
                    .track_focus(&s.focus)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .bg(p.content)
                    .overflow_hidden()
                    .text_size(size)
                    .line_height(px(row_height))
                    .font(font)
                    .whitespace_nowrap()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |a, e: &gpui::MouseDownEvent, w, cx| {
                            w.focus(&fh, cx);
                            if let Some(s) = a
                                .workspace
                                .native
                                .terminals
                                .live
                                .get_mut(&id)
                                .filter(|s| s.generation == generation)
                            {
                                s.start_select(e.position, cell_width, row_height, e.click_count);
                                cx.notify()
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |a, e: &gpui::MouseMoveEvent, _, cx| {
                        let Some(s) = a
                            .workspace
                            .native
                            .terminals
                            .live
                            .get_mut(&id)
                            .filter(|s| s.generation == generation && s.dragging)
                        else {
                            return;
                        };
                        if e.pressed_button != Some(MouseButton::Left) {
                            s.dragging = false;
                            return;
                        }
                        s.drag_to(e.position, cell_width, row_height);
                        cx.notify()
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |a, _: &gpui::MouseUpEvent, _, cx| {
                            a.finish_selection(id, generation, cx)
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(move |a, _: &gpui::MouseUpEvent, _, cx| {
                            a.finish_selection(id, generation, cx)
                        }),
                    )
                    .on_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                        let k = &e.keystroke;
                        let Some(s) = a
                            .workspace
                            .native
                            .terminals
                            .live
                            .get_mut(&id)
                            .filter(|s| s.generation == generation)
                        else {
                            return;
                        };
                        if k.modifiers.control
                            && k.modifiers.shift
                            && k.key.eq_ignore_ascii_case("f")
                        {
                            s.finding = true;
                            w.focus(&s.search.read(cx).focus_handle_clone(), cx);
                        } else if k.modifiers.control
                            && k.modifiers.shift
                            && k.key.eq_ignore_ascii_case("c")
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(s.text()));
                        } else if k.modifiers.control
                            && k.modifiers.shift
                            && k.key.eq_ignore_ascii_case("v")
                        {
                            if !e.is_held {
                                a.paste_shell(id, generation, w, cx)
                            }
                        } else if s.ended.is_some() || !s.ime.read(cx).marked.is_empty() {
                            return;
                        } else if !k.modifiers.control
                            && !k.modifiers.alt
                            && (k.key.chars().count() == 1
                                || k.key == "space"
                                || k.key_char.as_ref().is_some_and(|v| {
                                    !v.is_empty() && !v.chars().any(char::is_control)
                                }))
                        {
                            // WM_CHAR and IME commits are delivered via Window::handle_input.
                            return;
                        } else if let Some(mut bytes) =
                            encode(&k.key, k.key_char.as_deref(), k.modifiers.control)
                        {
                            if k.key == "tab" && k.modifiers.shift {
                                bytes = b"\x1b[Z".to_vec()
                            }
                            if s.term.mode().contains(TermMode::APP_CURSOR)
                                && matches!(
                                    k.key.as_str(),
                                    "up" | "left" | "right" | "down" | "home" | "end"
                                )
                            {
                                bytes[1] = b'O';
                            }
                            if k.modifiers.alt && !k.modifiers.control && k.key.chars().count() == 1
                            {
                                bytes.insert(0, 27)
                            }
                            s.term.selection = None;
                            s.send(bytes)
                        } else {
                            return;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_scroll(cx.listener(move |a, e: &ScrollEvent, _, cx| {
                        if let Some(s) = a
                            .workspace
                            .native
                            .terminals
                            .live
                            .get_mut(&id)
                            .filter(|s| s.generation == generation)
                        {
                            let dy: f32 = e.delta.pixel_delta(px(row_height)).y.into();
                            s.term
                                .scroll_display(Scroll::Delta((dy / row_height).round() as i32));
                            cx.stop_propagation();
                            cx.notify()
                        }
                    }))
                    .children(rows)
                    .when(!marked.is_empty() && active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(caret.x)
                                .top(caret.y)
                                .bg(p.content)
                                .border_b_1()
                                .border_color(p.accent)
                                .child(marked),
                        )
                    })
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let size = Size(
                                    (f32::from(bounds.size.width) / cell_width).clamp(10., 500.)
                                        as usize,
                                    (f32::from(bounds.size.height) / row_height).clamp(2., 240.)
                                        as usize,
                                );
                                cx.defer(move |cx| {
                                    let _ = entity.update(cx, |a, cx| {
                                        if let Some(s) =
                                            a.workspace.native.terminals.live.get_mut(&id)
                                        {
                                            if s.generation != generation {
                                                return;
                                            }
                                            s.origin = bounds.origin;
                                            if s.size != size && s.ended.is_none() {
                                                s.term.selection = None;
                                                s.resize(size);
                                                cx.notify()
                                            }
                                        }
                                    });
                                });
                            },
                            move |bounds, _, w, cx| {
                                if active {
                                    let anchor = gpui::Bounds::new(
                                        bounds.origin + caret,
                                        gpui::size(px(cell_width), px(row_height)),
                                    );
                                    w.handle_input(
                                        &ime_focus,
                                        gpui::ElementInputHandler::new(anchor, ime),
                                        cx,
                                    );
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    ),
            )
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_and_ansi() {
        assert_eq!(encode("c", None, true), Some(vec![3]));
        assert_eq!(encode("up", None, false).unwrap(), b"\x1b[A");
        let (tx, _) = channel(1);
        let mut t = Term::new(Config::default(), &Size(80, 24), Reply(tx.downgrade()));
        let mut parser: Processor = Processor::new();
        parser.advance(&mut t, b"old\r\x1b[2Knew");
        assert_eq!(
            t.renderable_content().display_iter.next().unwrap().cell.c,
            'n'
        );
    }
}
