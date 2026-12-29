//! Lifetimes are tied to a single PTY generation. The IME sees only preedit
//! text and bounds at the terminal cursor, never the contents of the grid.
use super::*;
use gpui::{Bounds, Entity, EntityInputHandler, EventEmitter, Pixels, Point, UTF16Selection};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Ime {
    pub(super) marked: String,
    caret: Range<usize>,
}
pub(super) struct Commit(String, gpui::AnyWindowHandle);
impl EventEmitter<Commit> for Ime {}

pub(super) fn new(id: ServerId, generation: u64, cx: &mut Context<DesktopApp>) -> Entity<Ime> {
    let input = cx.new(|_| Ime::default());
    cx.subscribe(&input, move |app, _, Commit(text, source): &Commit, cx| {
        let main = app.aux_tab == crate::gpui_app::AuxTab::Terminal
            && app.config.ui.right_panel_visible
            && !app.settings_open
            && !app.palette_open
            && app.file_target().is_some_and(|(_, owner)| owner == id);
        if let Some(s) = app
            .workspace
            .native
            .terminals
            .live
            .get_mut(&id)
            .filter(|s| {
                s.generation == generation
                    && s.ended.is_none()
                    && !s.opening
                    && s.pending_paste.is_none()
                    && s.menu.is_none()
                    && s.popup.unwrap_or(s.home) == *source
                    && (main || s.popup.is_some())
            })
        {
            s.term.selection = None;
            s.send(text.as_bytes().to_owned());
            cx.notify()
        }
    })
    .detach();
    cx.observe(&input, |_, _, cx| cx.notify()).detach();
    input
}
impl EntityInputHandler for Ime {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text: Vec<_> = self.marked.encode_utf16().collect();
        let part = text.get(range.clone())?;
        *adjusted = Some(range);
        String::from_utf16(part).ok()
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.caret.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        self.caret = 0..0;
        cx.notify()
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unmark_text(w, cx);
        // Commands, control characters and multiline pastes have separate handlers.
        if !text.is_empty() && text.len() <= 65536 && !text.chars().any(char::is_control) {
            cx.emit(Commit(text.to_owned(), w.window_handle()))
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_owned();
        let n = text.encode_utf16().count();
        self.caret = selected
            .filter(|v| v.start <= v.end && v.end <= n)
            .unwrap_or(n..n);
        cx.notify()
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        mut bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        bounds.origin.x +=
            bounds.size.width * (range.start.min(self.marked.encode_utf16().count()) as f32);
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
