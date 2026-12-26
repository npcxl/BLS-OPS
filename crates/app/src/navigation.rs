//! Back and forward only select existing chats. The usual selection path keeps
//! composer drafts and pending operations isolated and does not reconnect.
use crate::gpui_app::DesktopApp;
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_common::ids::SessionId;
use rust_ops_ui::{icons::Icon, widgets::icon_button};

#[derive(Default)]
pub(crate) struct Trail {
    back: Vec<SessionId>,
    next: Vec<SessionId>,
    moving: bool,
}
impl Trail {
    pub(crate) fn record(&mut self, old: SessionId) {
        if self.moving {
            return;
        }
        if self.back.last() != Some(&old) {
            self.back.push(old);
        }
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.next.clear();
    }
    fn peek(&self, forward: bool, valid: impl Fn(SessionId) -> bool) -> Option<SessionId> {
        let stack = if forward { &self.next } else { &self.back };
        stack.iter().rev().copied().find(|&id| valid(id))
    }
    fn advance(&mut self, forward: bool, from: SessionId, to: SessionId) {
        let (source, dest) = if forward {
            (&mut self.next, &mut self.back)
        } else {
            (&mut self.back, &mut self.next)
        };
        if let Some(i) = source.iter().rposition(|id| *id == to) {
            source.truncate(i);
            dest.push(from)
        }
    }
}

impl DesktopApp {
    pub(crate) fn history_arrow(&self, forward: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let current = self.chat.current_session;
        let target = self.workspace.trail.peek(forward, |id| {
            Some(id) != current && self.chat.sessions.iter().any(|s| s.id == id)
        });
        let (key, label, icon) = if forward {
            ("chat-forward", l.pick("前进", "Forward"), Icon::Forward)
        } else {
            ("chat-back", l.pick("后退", "Back"), Icon::Back)
        };
        let Some(to) = target else {
            return div()
                .size(px(30.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon.tinted(16., p.fg.opacity(0.23)))
                .into_any_element();
        };
        icon_button(&p)
            .id(key)
            .size(px(30.))
            .justify_center()
            .tooltip(crate::gpui_chrome::hint(&p, label))
            .child(icon.tinted(16., p.fg_muted))
            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                if let Some(from) = a
                    .chat
                    .current_session
                    .filter(|_| a.chat.current_session == current)
                {
                    a.workspace.trail.moving = true;
                    a.select_session(to, w, cx);
                    a.workspace.trail.moving = false;
                    if a.chat.current_session == Some(to) {
                        a.workspace.trail.advance(forward, from, to);
                    }
                }
            }))
            .into_any_element()
    }
}

#[test]
fn history_skips_removed_chats_and_a_new_selection_forks_the_path() {
    let [a, b, c] = [SessionId::new(), SessionId::new(), SessionId::new()];
    let mut t = Trail::default();
    t.record(a);
    t.record(b);
    assert_eq!(t.peek(false, |id| id != b), Some(a));
    t.advance(false, c, a);
    assert_eq!(t.peek(true, |_| true), Some(c));
    t.record(a);
    assert_eq!(t.peek(true, |_| true), None);
}
