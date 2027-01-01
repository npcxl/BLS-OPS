//! Native GPUI multi-line composer with soft wrapping, auto-grow, internal
//! scrolling, selection, clipboard and IME support.

mod editor;
mod materials;
mod paste;
mod scroll;
pub use materials::{Draft, Material};
pub use paste::PasteAttachment;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    actions, fill, point, px, relative, size, App, Bounds, ClipboardItem, ContentMask, Context,
    CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Render, SharedString, Style,
    UTF16Selection, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::text_input::TextInputEvent;
use crate::theme;
use crate::wrapped_text::{clamp_utf8_range, WrappedSnapshot};

actions!(
    rust_ops_text_area,
    [
        WordLeft,
        WordRight,
        MarkWordLeft,
        MarkWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        UndoTyping,
        RedoTyping,
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        InsertNewline,
        Submit,
        Steer,
        Paste,
        Cut,
        Copy,
        ShowCharacterPalette,
        UndoEdit,
        RedoEdit,
        ReviewEdit,
    ]
);

/// Registers key bindings scoped to the multi-line composer context.
pub fn bind_keys(cx: &mut App) {
    editor::bind_keys(cx);
    let context = Some("MultilineInput");
    cx.bind_keys([
        gpui::KeyBinding::new("ctrl-left", WordLeft, context),
        gpui::KeyBinding::new("ctrl-right", WordRight, context),
        gpui::KeyBinding::new("ctrl-shift-left", MarkWordLeft, context),
        gpui::KeyBinding::new("ctrl-shift-right", MarkWordRight, context),
        gpui::KeyBinding::new("ctrl-backspace", DeleteWordLeft, context),
        gpui::KeyBinding::new("ctrl-delete", DeleteWordRight, context),
        gpui::KeyBinding::new("ctrl-z", UndoTyping, context),
        gpui::KeyBinding::new("ctrl-y", RedoTyping, context),
        gpui::KeyBinding::new("ctrl-shift-z", RedoTyping, context),
        gpui::KeyBinding::new("backspace", Backspace, context),
        gpui::KeyBinding::new("delete", Delete, context),
        gpui::KeyBinding::new("left", Left, context),
        gpui::KeyBinding::new("right", Right, context),
        gpui::KeyBinding::new("up", Up, context),
        gpui::KeyBinding::new("down", Down, context),
        gpui::KeyBinding::new("shift-left", SelectLeft, context),
        gpui::KeyBinding::new("shift-right", SelectRight, context),
        gpui::KeyBinding::new("cmd-a", SelectAll, context),
        gpui::KeyBinding::new("ctrl-a", SelectAll, context),
        gpui::KeyBinding::new("cmd-v", Paste, context),
        gpui::KeyBinding::new("ctrl-v", Paste, context),
        gpui::KeyBinding::new("cmd-c", Copy, context),
        gpui::KeyBinding::new("ctrl-c", Copy, context),
        gpui::KeyBinding::new("cmd-x", Cut, context),
        gpui::KeyBinding::new("ctrl-x", Cut, context),
        gpui::KeyBinding::new("home", Home, context),
        gpui::KeyBinding::new("end", End, context),
        gpui::KeyBinding::new("enter", Submit, context),
        gpui::KeyBinding::new("alt-enter", Steer, context),
        gpui::KeyBinding::new("shift-enter", InsertNewline, context),
        gpui::KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, context),
    ]);
}

/// Editable multi-line text area used by the chat composer.
pub struct TextArea {
    materials: Vec<Material>,
    fold_paste: bool,
    sensitive: bool,
    editor: Option<editor::History>,
    focus_handle: FocusHandle,
    edits: crate::editing::Edits<Draft>,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
    text_color: Hsla,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: Pixels,
    last_bounds: Option<Bounds<Pixels>>,
    last_wrapped: Option<Rc<WrappedSnapshot>>,
    scroll: scroll::TextScroll,
}

impl TextArea {
    /// Creates an empty multi-line input.
    pub fn new(
        placeholder: impl Into<SharedString>,
        text_color: Hsla,
        font_size: Pixels,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            editor: None,
            materials: Vec::new(),
            fold_paste: false,
            sensitive: false,
            focus_handle: cx.focus_handle(),
            edits: Default::default(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            is_selecting: false,
            text_color,
            font_size,
            line_height: px(f32::from(font_size) * 1.5),
            wrap_width: px(520.),
            last_bounds: None,
            last_wrapped: None,
            scroll: Default::default(),
        }
    }

    /// Current text content.
    pub fn text(&self) -> String {
        materials::serialize(&self.content, &self.materials)
    }

    /// Whether the content is empty.
    pub fn is_empty(&self) -> bool {
        self.content.is_empty() && self.materials.is_empty()
    }

    /// Clone of the focus handle for parent views.
    pub fn focus_handle_clone(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// Replaces the content and moves the caret to the end.
    pub fn set_text(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edits = Default::default();
        let next: SharedString = text.into();
        let changed = next != self.content || !self.materials.is_empty();
        self.materials.clear();
        if changed && self.editor.is_some() {
            self.checkpoint();
        }
        self.content = next;
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll = Default::default();
        window.notify_text_input_changed(&self.focus_handle);
        if changed {
            cx.emit(TextInputEvent::Changed);
        }
        cx.notify();
    }

    /// Clears the content.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_text("", window, cx);
    }

    /// Restore a conversation's in-memory draft after an asynchronous session switch.
    pub fn restore_draft(&mut self, text: String, cx: &mut Context<Self>) {
        self.materials.clear();
        self.content = text.into();
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll = Default::default();
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }

    /// Clears the content without a window handle (for background callbacks).
    pub fn reset_text(&mut self, cx: &mut Context<Self>) {
        self.edits = Default::default();
        let changed = !self.is_empty();
        self.materials.clear();
        self.content = SharedString::default();
        self.selected_range = 0..0;
        self.scroll = Default::default();
        self.selection_reversed = false;
        self.marked_range = None;
        if changed {
            cx.emit(TextInputEvent::Changed);
        }
        cx.notify();
    }

    /// Updates text color after a theme change.
    pub fn set_color(&mut self, color: Hsla, cx: &mut Context<Self>) {
        if self.text_color != color {
            self.text_color = color;
            cx.notify();
        }
    }

    /// Updates the placeholder text after a language switch.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let next: SharedString = placeholder.into();
        if self.placeholder != next {
            self.placeholder = next;
            cx.notify();
        }
    }

    /// Updates font size after a UI scale change.
    pub fn set_font_size(&mut self, size: Pixels, cx: &mut Context<Self>) {
        if self.font_size != size {
            self.font_size = size;
            self.line_height = px(f32::from(size) * 1.5);
            cx.notify();
        }
    }

    /// Sets the width available for soft wrapping.
    pub fn set_wrap_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        if self.wrap_width != width {
            self.wrap_width = width;
            cx.notify();
        }
    }

    fn display_text(&self) -> SharedString {
        if self.content.is_empty() {
            self.placeholder.clone()
        } else {
            self.content.clone()
        }
    }

    pub fn without_history(mut self) -> Self {
        self.sensitive = true;
        self
    }
    fn history_step(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            if undo {
                self.undo_edit(&UndoEdit, window, cx);
            } else {
                self.redo_edit(&RedoEdit, window, cx);
            }
            return;
        }
        if self.sensitive || self.marked_range.is_some() {
            return;
        }
        let frame = self.draft();
        let size = self.edit_bytes();
        if let Some(old) = self.edits.step(undo, frame, size) {
            self.apply_draft(old, cx);
            window.notify_text_input_changed(&self.focus_handle);
        }
    }
    fn word_action(
        &mut self,
        right: bool,
        mark: bool,
        remove: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.marked_range.is_some() {
            return;
        }
        let at = crate::editing::word(&self.content, self.cursor_offset(), right);
        if remove {
            if self.selected_range.is_empty() {
                self.select_to(at, w, cx)
            }
            self.replace_text_in_range(None, "", w, cx);
        } else if mark {
            self.select_to(at, w, cx)
        } else {
            self.move_to(at, w, cx)
        }
    }
    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.follow_cursor();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.follow_cursor();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx);
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn vertical(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.last_wrapped.clone() else {
            return;
        };
        let cursor = self.cursor_offset();
        let position = snapshot.position_for_index(cursor);
        let line_height = f32::from(snapshot.line_height);
        let max_y = (snapshot.total_visual_lines.saturating_sub(1) as f32) * line_height;
        let target_y = (f32::from(position.y) + line_height * delta as f32).clamp(0.0, max_y);
        let index = snapshot.index_for_point(point(position.x, px(target_y)));
        let index = clamp_utf8_range(&self.content, index..index).end;
        self.move_to(index, window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.follow_cursor();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset().min(self.content.len());
        let start = self.content[..cursor]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        self.move_to(start, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset().min(self.content.len());
        let end = self.content[cursor..]
            .find('\n')
            .map(|index| cursor + index)
            .unwrap_or(self.content.len());
        self.move_to(end, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn insert_newline(&mut self, _: &InsertNewline, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, "\n", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        if self.fold_paste && self.marked_range.is_none() {
            if let Some(attachment) = PasteAttachment::from_clipboard(&item) {
                cx.emit(attachment);
                return;
            }
        }
        if let Some(text) = item.text() {
            if !self.fold_clipboard(&text, window, cx) {
                self.replace_text_in_range(None, &text, window, cx);
            }
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_some() {
            return;
        }
        if self.editor.is_some() {
            self.replace_text_in_range(None, "\n", window, cx);
            return;
        }
        self.is_selecting = false;
        cx.emit(TextInputEvent::Submit);
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scroll.drag_offset = None;
        if self.drag_file_scroll(event.position, true, cx) {
            return;
        }
        self.is_selecting = true;
        window.request_virtual_keyboard();
        if event.click_count >= 2 {
            let pos = self.index_for_mouse_position(event.position);
            if self.content.is_char_boundary(pos) {
                self.selected_range =
                    crate::editing::selection(&self.content, pos, event.click_count);
                self.selection_reversed = false;
                self.follow_cursor();
                self.is_selecting = false;
                window.notify_text_input_changed(&self.focus_handle);
                cx.notify();
                return;
            }
        }
        let index = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(index, window, cx);
        } else {
            self.move_to(index, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
        self.scroll.drag_offset = None;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag_file_scroll(event.position, false, cx) {
            return;
        }
        if self.is_selecting {
            let index = self.index_for_mouse_position(event.position);
            self.select_to(index, window, cx);
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds.as_ref() else {
            return 0;
        };
        let Some(snapshot) = self.last_wrapped.as_ref() else {
            return 0;
        };
        if self.content.is_empty() {
            return 0;
        }
        let local = position - bounds.origin;
        let y = local.y + px(self.scroll.first as f32 * f32::from(snapshot.line_height));
        let index = snapshot.index_for_point(point(local.x, y));
        clamp_utf8_range(&self.content, index..index).end
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = clamp_utf8_range(&self.content, range);
        let next: SharedString =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        let changed = next != self.content;
        if changed {
            self.checkpoint();
        }
        materials::shift(&mut self.materials, &range, new_text.len());
        self.content = next;
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        if changed {
            cx.emit(TextInputEvent::Changed);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = clamp_utf8_range(&self.content, range);
        let next: SharedString =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        let changed = next != self.content;
        if changed {
            self.checkpoint();
        }
        materials::shift(&mut self.materials, &range, new_text.len());
        self.content = next;
        self.marked_range = if new_text.is_empty() {
            None
        } else {
            Some(range.start..range.start + new_text.len())
        };
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        if changed {
            cx.emit(TextInputEvent::Changed);
        }
        cx.notify();
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        self.follow_cursor();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let snapshot = self.last_wrapped.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let scroll = px(self.scroll.first as f32 * f32::from(snapshot.line_height));
        let start = snapshot.position_for_index(range.start.min(snapshot.text.len()));
        let end = snapshot.position_for_index(range.end.min(snapshot.text.len()));
        Some(Bounds::from_corners(
            point(bounds.left() + start.x, bounds.top() + start.y - scroll),
            point(
                bounds.left() + end.x.max(start.x + px(2.)),
                bounds.top() + end.y.max(start.y) - scroll + snapshot.line_height,
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let local = bounds.localize(&position)?;
        let snapshot = self.last_wrapped.as_ref()?;
        let y = local.y + px(self.scroll.first as f32 * f32::from(snapshot.line_height));
        let index = snapshot.index_for_point(point(local.x, y));
        Some(self.offset_to_utf16(index.min(self.content.len())))
    }
}

mod paint;
use paint::TextAreaElement;
impl Render for TextArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        use gpui::prelude::*;
        gpui::div()
            .w_full()
            .id("multiline-input")
            .role(gpui::Role::MultilineTextInput)
            .aria_label(self.placeholder.clone())
            .key_context(if self.editor.is_some() {
                "MultilineInput FileEditor"
            } else {
                "MultilineInput"
            })
            .when(self.editor.is_some(), |el| {
                el.on_action(cx.listener(Self::undo_edit))
                    .on_action(cx.listener(Self::redo_edit))
                    .on_action(cx.listener(Self::review_edit))
            })
            .on_scroll(cx.listener(Self::scroll_text))
            .when_some(
                self.editor.as_ref().and_then(|e| e.syntax.as_ref()),
                |el, (_, p)| el.pl(p.text(48.)),
            )
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(
                cx.listener(|a, _: &WordLeft, w, cx| a.word_action(false, false, false, w, cx)),
            )
            .on_action(
                cx.listener(|a, _: &WordRight, w, cx| a.word_action(true, false, false, w, cx)),
            )
            .on_action(
                cx.listener(|a, _: &MarkWordLeft, w, cx| a.word_action(false, true, false, w, cx)),
            )
            .on_action(
                cx.listener(|a, _: &MarkWordRight, w, cx| a.word_action(true, true, false, w, cx)),
            )
            .on_action(
                cx.listener(|a, _: &DeleteWordLeft, w, cx| {
                    a.word_action(false, false, true, w, cx)
                }),
            )
            .on_action(
                cx.listener(|a, _: &DeleteWordRight, w, cx| {
                    a.word_action(true, false, true, w, cx)
                }),
            )
            .on_action(cx.listener(|a, _: &UndoTyping, w, cx| a.history_step(true, w, cx)))
            .on_action(cx.listener(|a, _: &RedoTyping, w, cx| a.history_step(false, w, cx)))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::insert_newline))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(|a, _: &Steer, w, cx| {
                if a.marked_range.is_some() {
                    return;
                }
                if a.fold_paste {
                    cx.emit(Supplement);
                } else {
                    a.replace_text_in_range(None, "\n", w, cx);
                }
            }))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    w.focus(&this.focus_handle, cx);
                    cx.set_global(crate::text_input::EditMenuRequest {
                        position: event.position,
                        focus: this.focus_handle.clone(),
                        multiline: true,
                        history: this
                            .editor
                            .as_ref()
                            .map(editor::History::menu_state)
                            .or_else(|| (!this.sensitive).then(|| this.edits.menu_state())),
                        can_copy: !this.selected_range.is_empty(),
                        has_content: !this.content.is_empty(),
                    });
                }),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .font(if self.editor.is_some() {
                theme::mono_font()
            } else {
                theme::ui_font()
            })
            .text_color(self.text_color)
            .text_size(self.font_size)
            .line_height(self.line_height)
            .child(TextAreaElement { input: cx.entity() })
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui::EventEmitter<TextInputEvent> for TextArea {}

/// Explicitly request delivery to the active task.
pub struct Supplement;
impl gpui::EventEmitter<Supplement> for TextArea {}

impl TextArea {
    /// Only offer completions at the end of a draft, never while an IME owns the selection.
    pub fn composing(&self) -> bool {
        self.marked_range.is_some()
    }
    pub fn completion(&self) -> Option<&str> {
        if self.marked_range.is_some()
            || !self.selected_range.is_empty()
            || self.selected_range.end != self.content.len()
        {
            return None;
        }
        let content = self.content.as_ref();
        let mut start = content.len().saturating_sub(100);
        while !content.is_char_boundary(start) {
            start += 1
        }
        let tail = &content[start..];
        if content.len() <= 100
            && content.starts_with('/')
            && !content.contains(char::is_whitespace)
        {
            return Some(content);
        }
        let start = tail.rfind('@')?;
        let suffix = &tail[start..];
        let prefix = &content[..content.len() - suffix.len()];
        if prefix
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            || suffix.contains(char::is_whitespace)
        {
            return None;
        }
        Some(suffix)
    }
    pub fn complete(
        &mut self,
        query: &str,
        insert: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.completion() != Some(query) {
            return;
        }
        let range = self.content.len() - query.len()..self.content.len();
        self.replace_text_in_range(Some(self.range_to_utf16(&range)), insert, window, cx);
    }
}
