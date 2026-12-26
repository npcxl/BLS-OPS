//! A bounded, event-driven PTY view. Keeping it alive is independent of the selected chat.
use crate::{
    gpui_app::{AuxTab, DesktopApp},
    server_service::server_session_key,
};
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    term::{cell::Flags, Config, Term},
    vte::ansi::{Color, Processor},
};
use gpui::{
    canvas, div, prelude::*, px, rgb, AnyElement, ClickEvent, ClipboardItem, Context, Div,
    FocusHandle, KeyDownEvent, MouseButton, Rgba, ScrollEvent, Window,
};
use rust_ops_common::ids::ServerId;
use rust_ops_ssh::ShellInput;
use rust_ops_ui::{
    theme::mono_font,
    widgets::{button, ButtonKind},
};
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
    term: Term<Reply>,
    parser: Processor,
    size: Size,
    focus: FocusHandle,
    input: Sender<ShellInput>,
    ended: Option<String>,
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
    fn text(&self) -> String {
        let mut result = String::new();
        for it in self.term.renderable_content().display_iter {
            if it.point.column.0 == 0 && !result.is_empty() {
                result.push('\n');
            }
            if !it.cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                result.push(it.cell.c)
            }
        }
        result
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .to_string()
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
    fn open_shell(&mut self, id: ServerId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let sessions = self.server_service.sessions.clone();
        let (tx, rx) = channel(128);
        let (out, read) = async_channel::bounded(32);
        let size = Size(80, 24);
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let screens = &mut self.workspace.native.terminals;
        screens.generation += 1;
        let generation = screens.generation;
        screens.live.insert(
            id,
            Screen {
                term: Term::new(Config::default(), &size, Reply(tx.downgrade())),
                parser: Processor::new(),
                size,
                focus,
                input: tx,
                ended: None,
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
        let Some(id) = self
            .selected_server
            .filter(|_| self.file_target().is_some())
        else {
            return button(&p, ButtonKind::Secondary)
                .id("pty-server")
                .child("选择并连接服务器")
                .on_click(
                    cx.listener(|a, _: &ClickEvent, _, cx| a.show_inspector(AuxTab::Server, cx)),
                )
                .into_any_element();
        };
        let Some(s) = self.workspace.native.terminals.live.get(&id) else {
            return button(&p, ButtonKind::Primary)
                .id("pty-start")
                .child("打开 SSH 终端")
                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| a.open_shell(id, w, cx)))
                .into_any_element();
        };
        let content = s.term.renderable_content();
        let mut rows = Vec::new();
        let mut row = div().flex().h(px(18.)).flex_none();
        let mut run = String::new();
        let mut colors = (p.fg, p.content);
        let mut width = 0;
        let flush = |row: Div, run: &mut String, c: (Rgba, Rgba), width: &mut usize| {
            let w = std::mem::take(width);
            row.child(
                div()
                    .flex_none()
                    .w(px(w as f32 * 8.))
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
            if width > 0 && (start || colors != (fg, bg)) {
                row = flush(row, &mut run, colors, &mut width)
            }
            if start && cell.point.line.0 + content.display_offset as i32 > 0 {
                rows.push(row);
                row = div().flex().h(px(18.)).flex_none()
            }
            colors = (fg, bg);
            width += 1;
            if !cell.cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                run.push(if cell.cell.flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    cell.cell.c
                })
            }
        }
        rows.push(flush(row, &mut run, colors, &mut width));
        let mut actions = div().flex().items_center().gap(px(4.)).flex_none();
        for (key, title) in [
            ("copy", "复制屏幕"),
            ("paste", "粘贴"),
            ("close", "关闭"),
            ("restart", "重连"),
        ] {
            if (key == "restart") != s.ended.is_some() && key != "copy" && key != "close" {
                continue;
            }
            actions = actions.child(
                button(&p, ButtonKind::Ghost)
                    .id(format!("pty-{key}"))
                    .child(title)
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        let terminals = &mut a.workspace.native.terminals;
                        if let Some(s) = terminals.live.get_mut(&id) {
                            match key {
                                "copy" => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(s.text()))
                                }
                                "paste" => {
                                    if let Some(txt) =
                                        cx.read_from_clipboard().and_then(|c| c.text())
                                    {
                                        if txt.contains(['\r', '\n', '\x1b']) {
                                            s.error = Some("请分行粘贴并确认命令".into())
                                        } else {
                                            s.send(txt.into_bytes());
                                            w.focus(&s.focus, cx)
                                        }
                                    }
                                }
                                "close" => terminals.close(id),
                                _ => a.open_shell(id, w, cx),
                            }
                        }
                        cx.notify()
                    })),
            );
        }
        let entity = cx.weak_entity();
        let fh = s.focus.clone();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .size_full()
            .child(actions)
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
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font(mono_font())
                    .whitespace_nowrap()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&fh, cx))
                    .on_key_down(cx.listener(move |a, e: &KeyDownEvent, _, cx| {
                        let k = &e.keystroke;
                        if let Some(bytes) =
                            encode(&k.key, k.key_char.as_deref(), k.modifiers.control)
                        {
                            if let Some(s) = a.workspace.native.terminals.live.get_mut(&id) {
                                s.send(bytes)
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .on_scroll(cx.listener(move |a, e: &ScrollEvent, _, cx| {
                        if let Some(s) = a.workspace.native.terminals.live.get_mut(&id) {
                            let dy: f32 = e.delta.pixel_delta(px(18.)).y.into();
                            s.term
                                .scroll_display(Scroll::Delta((dy / 18.).round() as i32));
                            cx.stop_propagation();
                            cx.notify()
                        }
                    }))
                    .children(rows)
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let size = Size(
                                    (f32::from(bounds.size.width) / 8.).clamp(10., 500.) as usize,
                                    (f32::from(bounds.size.height) / 18.).clamp(2., 240.) as usize,
                                );
                                cx.defer(move |cx| {
                                    let _ = entity.update(cx, |a, cx| {
                                        if let Some(s) =
                                            a.workspace.native.terminals.live.get_mut(&id)
                                        {
                                            if s.size != size && s.ended.is_none() {
                                                s.resize(size);
                                                cx.notify()
                                            }
                                        }
                                    });
                                });
                            },
                            |_, _, _, _| {},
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
