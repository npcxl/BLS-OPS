//! Native GPUI single-line text input with selection, clipboard and IME support.
//!
//! Adapted from GPUI's `examples/input.rs` pattern using `EntityInputHandler`
//! so Chinese IME text commits correctly on Windows and macOS.

use std::ops::Range;

use gpui::{
    actions, fill, point, px, relative, size, App, Bounds, ClipboardItem, Context, CursorStyle,
    Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Render, ShapedLine, SharedString,
    Style, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme;

actions!(
    rust_ops_input,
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
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        ShowCharacterPalette,
        Submit,
        Paste,
        Cut,
        Copy,
    ]
);

/// Registers standard single-line text input key bindings in the
/// `TextInput` key context.
pub fn bind_keys(cx: &mut App) {
    let context = Some("TextInput");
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
        gpui::KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, context),
        gpui::KeyBinding::new("enter", Submit, context),
    ]);
}

/// Event emitted by [`TextInput`] when its content or submission changes.
#[derive(Clone, Debug)]
pub enum TextInputEvent {
    /// Enter was pressed without Shift.
    Submit,
    /// Content changed (typing, paste, cut, programmatic set/clear).
    Changed,
}

/// A text control requests the shell's cursor-anchored native menu.
/// Only focus and editing capabilities cross the component boundary.
#[derive(Clone)]
pub struct EditMenuRequest {
    pub position: gpui::Point<Pixels>,
    pub focus: FocusHandle,
    pub multiline: bool,
    /// Masked inputs do not keep an edit history.
    pub history: Option<EditHistoryState>,
    pub can_copy: bool,
    pub has_content: bool,
}
impl gpui::Global for EditMenuRequest {}

#[derive(Clone, Copy)]
pub struct EditHistoryState {
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Single-line editable text field view.
pub struct TextInput {
    focus_handle: FocusHandle,
    edits: crate::editing::Edits<(SharedString, Range<usize>)>,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    masked: bool,
    text_color: Hsla,
    font_size: Pixels,
    line_height: Pixels,
}

impl TextInput {
    /// Creates a new empty input field.
    pub fn new(
        placeholder: impl Into<SharedString>,
        masked: bool,
        text_color: Hsla,
        font_size: Pixels,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            edits: Default::default(),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            masked,
            text_color,
            font_size,
            line_height: px(f32::from(font_size) * 1.5),
        }
    }

    /// Current text content.
    pub fn text(&self) -> String {
        self.content.to_string()
    }

    /// Whether the content is empty.
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    /// Clone of the focus handle for focusing from parent views.
    pub fn focus_handle_clone(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// Replaces the content and resets the cursor.
    pub fn set_text(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edits = Default::default();
        let next: SharedString = text.into();
        let changed = next != self.content;
        self.content = next;
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        if changed {
            cx.emit(TextInputEvent::Changed);
        }
        cx.notify();
    }

    pub fn prefill(&mut self, text: String, cx: &mut Context<Self>) {
        self.reset_text(cx);
        self.content = text.into();
        self.selected_range = self.content.len()..self.content.len();
        cx.notify()
    }
    /// Select a UTF-8 prefix, leaving the file extension outside the selection.
    pub fn select_prefix(&mut self, end: usize, window: &Window, cx: &mut Context<Self>) {
        if self.content.is_char_boundary(end) {
            self.move_to(0, window, cx);
            self.select_to(end, window, cx);
        }
    }

    /// Clears the content.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_text("", window, cx);
    }

    /// Clears the content without a window handle (for background callbacks).
    pub fn reset_text(&mut self, cx: &mut Context<Self>) {
        self.edits = Default::default();
        let changed = !self.content.is_empty();
        self.content = SharedString::default();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        if changed {
            cx.emit(TextInputEvent::Changed);
        }
        cx.notify();
    }

    /// Updates text color when the theme changes.
    pub fn set_color(&mut self, color: Hsla, cx: &mut Context<Self>) {
        self.text_color = color;
        cx.notify();
    }

    /// Updates the placeholder text (for example after a language switch).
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

    /// Updates the font size when the UI scale changes.
    pub fn set_font_size(&mut self, size: Pixels, cx: &mut Context<Self>) {
        if self.font_size != size {
            self.font_size = size;
            self.line_height = px(f32::from(size) * 1.5);
            cx.notify();
        }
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

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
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

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        window.request_virtual_keyboard();
        if event.click_count >= 2 {
            let pos = self.index_for_mouse_position(event.position);
            if self.content.is_char_boundary(pos) {
                self.selected_range =
                    crate::editing::selection(&self.content, pos, event.click_count);
                self.selection_reversed = false;
                self.is_selecting = false;
                window.notify_text_input_changed(&self.focus_handle);
                cx.notify();
                return;
            }
        }
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn history_step(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked || self.marked_range.is_some() {
            return;
        }
        if let Some((value, range)) = self.edits.step(
            undo,
            (self.content.clone(), self.selected_range.clone()),
            self.content.len(),
        ) {
            self.content = value;
            self.selected_range = range;
            self.selection_reversed = false;
            window.notify_text_input_changed(&self.focus_handle);
            cx.emit(TextInputEvent::Changed);
            cx.notify()
        }
    }
    fn save_typing(&mut self, changed: bool) {
        if !self.masked && changed && self.marked_range.is_none() {
            self.edits.checkpoint(
                (self.content.clone(), self.selected_range.clone()),
                self.content.len(),
            )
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

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let index = line.closest_index_for_x(position.x - bounds.left());
        if self.masked {
            self.content
                .char_indices()
                .nth(index)
                .map_or(self.content.len(), |(i, _)| i)
        } else {
            index
        }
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
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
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

    fn submit(&mut self, _: &Submit, _window: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = false;
        cx.emit(TextInputEvent::Submit);
    }

    fn display_index(&self, i: usize) -> usize {
        let i = i.min(self.content.len());
        if self.masked {
            self.content[..clamp_utf8_range(&self.content, i..i).start]
                .chars()
                .count()
        } else {
            i
        }
    }
    fn display_text(&self) -> SharedString {
        if self.masked {
            "*".repeat(self.content.chars().count()).into()
        } else {
            self.content.clone()
        }
    }
}

impl EntityInputHandler for TextInput {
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
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = clamp_utf8_range(&self.content, range);
        let next: SharedString =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        let changed = next != self.content;
        self.save_typing(changed);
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
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = clamp_utf8_range(&self.content, range);
        let next: SharedString =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        let changed = next != self.content;
        self.save_typing(changed);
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
        let last_layout = self.last_layout.as_ref()?;
        let display = self.display_text();
        if last_layout.text != display {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        let start = self.display_index(range.start);
        let end = self.display_index(range.end);
        Some(Bounds::from_corners(
            point(bounds.left() + last_layout.x_for_index(start), bounds.top()),
            point(
                bounds.left() + last_layout.x_for_index(end),
                bounds.bottom(),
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
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let display = self.display_text();
        if last_layout.text != display {
            return None;
        }
        let i = last_layout.closest_index_for_x(line_point.x);
        let utf8_index = if self.masked {
            self.content
                .char_indices()
                .nth(i)
                .map_or(self.content.len(), |(byte, _)| byte)
        } else {
            i
        };
        Some(self.offset_to_utf16(utf8_index.min(self.content.len())))
    }
}

fn clamp_utf8_range(text: &str, range: Range<usize>) -> Range<usize> {
    let mut start = range.start.min(text.len());
    let mut end = range.end.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    if end < start {
        end = start;
    }
    start..end
}

mod paint;
use paint::TextElement;

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        use gpui::prelude::*;
        gpui::div()
            .flex()
            .w_full()
            .id("single-line-input")
            .overflow_hidden()
            .role(if self.masked {
                gpui::Role::PasswordInput
            } else {
                gpui::Role::TextInput
            })
            .aria_label(self.placeholder.clone())
            .key_context("TextInput")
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
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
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
                        multiline: false,
                        history: (!this.masked).then(|| this.edits.menu_state()),
                        can_copy: !this.selected_range.is_empty() && !this.masked,
                        has_content: !this.content.is_empty(),
                    });
                }),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .font(theme::ui_font())
            .text_color(self.text_color)
            .text_size(self.font_size)
            .line_height(self.line_height)
            .child(
                gpui::div()
                    .w_full()
                    .min_h(self.line_height)
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl gpui::EventEmitter<TextInputEvent> for TextInput {}
