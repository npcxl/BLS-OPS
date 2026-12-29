//! File-only interactions, isolated from chat shortcuts and history.
use super::*;
use std::collections::VecDeque;

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some("FileEditor");
    cx.bind_keys([
        gpui::KeyBinding::new("ctrl-z", UndoEdit, context),
        gpui::KeyBinding::new("cmd-z", UndoEdit, context),
        gpui::KeyBinding::new("ctrl-y", RedoEdit, context),
        gpui::KeyBinding::new("ctrl-shift-z", RedoEdit, context),
        gpui::KeyBinding::new("cmd-shift-z", RedoEdit, context),
        gpui::KeyBinding::new("ctrl-s", ReviewEdit, context),
        gpui::KeyBinding::new("cmd-s", ReviewEdit, context),
    ]);
}

type Frame = (SharedString, Range<usize>);
#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Frame>,
    redo: Vec<Frame>,
    pub(super) scrolled: bool,
    delta: f32,
    pub(super) syntax: Option<(String, theme::OpsPalette)>,
}

impl History {
    pub(super) fn menu_state(&self) -> crate::text_input::EditHistoryState {
        crate::text_input::EditHistoryState {
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
        }
    }
}

impl TextArea {
    pub fn file_editor(text: String, color: Hsla, size: Pixels, cx: &mut Context<Self>) -> Self {
        let mut field = Self::new("", color, size, cx);
        field.editor = Some(History::default());
        field.content = text.into();
        field
    }

    /// A UTF-8 byte range into this file's exact editor text. Never expose
    /// chat materials, credential fields or a partially composed IME input.
    pub fn file_selection(&self) -> Option<Range<usize>> {
        if self.editor.is_none() || self.marked_range.is_some() || !self.materials.is_empty() {
            return None;
        }
        self.content.get(self.selected_range.clone())?;
        Some(self.selected_range.clone())
    }

    pub fn configure_file(
        &mut self,
        name: &str,
        palette: theme::OpsPalette,
        width: Pixels,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = &mut self.editor else {
            return;
        };
        let lang = name.rsplit('.').next().unwrap_or_default();
        if !matches!(&history.syntax, Some((old,p)) if old == lang && p.dark == palette.dark && p.scale == palette.scale)
        {
            history.syntax = Some((lang.to_owned(), palette));
            cx.notify();
        }
        self.set_wrap_width((width - palette.text(48.)).max(px(40.)), cx);
    }

    pub(super) fn follow_editor_cursor(&mut self) {
        if let Some(history) = &mut self.editor {
            history.scrolled = false;
            history.delta = 0.;
        }
    }

    pub(super) fn checkpoint(&mut self) {
        if self.editor.is_none() && !self.sensitive && self.marked_range.is_none() {
            let frame = self.draft();
            let size = self.edit_bytes();
            self.edits.checkpoint(frame, size);
        }
        self.follow_editor_cursor();
        let Some(history) = &mut self.editor else {
            return;
        };
        // A complete IME composition is a single undo step.
        if self.marked_range.is_some() {
            return;
        }
        history.redo.clear();
        history
            .undo
            .push_back((self.content.clone(), self.selected_range.clone()));
        let mut bytes: usize = history.undo.iter().map(|(s, _)| s.len()).sum();
        while history.undo.len() > 80 || bytes > 4 * 1024 * 1024 {
            if let Some((s, _)) = history.undo.pop_front() {
                bytes -= s.len();
            } else {
                break;
            }
        }
    }

    fn restore_edit(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.editor else {
            return;
        };
        let old = (self.content.clone(), self.selected_range.clone());
        let frame = if undo {
            history.undo.pop_back()
        } else {
            history.redo.pop()
        };
        if let Some((text, range)) = frame {
            if undo {
                history.redo.push(old);
            } else {
                history.undo.push_back(old);
            }
            self.content = text;
            self.selected_range = range;
            self.selection_reversed = false;
            self.marked_range = None;
            self.follow_editor_cursor();
            window.notify_text_input_changed(&self.focus_handle);
            cx.emit(TextInputEvent::Changed);
            cx.notify();
        }
    }

    pub(super) fn undo_edit(&mut self, _: &UndoEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_edit(true, window, cx)
    }
    pub(super) fn redo_edit(&mut self, _: &RedoEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_edit(false, window, cx)
    }
    pub(super) fn review_edit(&mut self, _: &ReviewEdit, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_none() {
            cx.emit(TextInputEvent::Submit);
        }
    }
    pub(super) fn scroll_editor(
        &mut self,
        event: &gpui::ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(history), Some(layout)) = (&mut self.editor, &self.last_wrapped) else {
            return;
        };
        let max = layout
            .total_visual_lines
            .saturating_sub(layout.visible_lines());
        let delta = f32::from(event.delta.pixel_delta(self.line_height).y);
        if max == 0
            || (delta > 0. && self.scroll_line == 0)
            || (delta < 0. && self.scroll_line >= max)
        {
            return;
        }
        history.delta -= delta / f32::from(self.line_height).max(1.);
        let steps = history.delta.trunc();
        history.delta -= steps;
        self.scroll_line = self
            .scroll_line
            .saturating_add_signed(steps as isize)
            .min(max);
        history.scrolled = true;
        cx.stop_propagation();
        cx.notify();
    }
}
