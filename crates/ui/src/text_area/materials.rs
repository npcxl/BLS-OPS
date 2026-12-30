//! A folded block keeps a byte anchor in the editable text. The summary is display-only.
use super::*;

#[derive(Clone, Debug)]
pub struct Material {
    pub quote: bool,
    pub source: String,
    pub expanded: bool,
    offset: usize,
}

#[derive(Clone, Default)]
pub struct Draft {
    visible: SharedString,
    materials: Vec<Material>,
    caret: Range<usize>,
    reversed: bool,
    scroll: usize,
}
impl From<String> for Draft {
    fn from(text: String) -> Self {
        Self {
            caret: text.len()..text.len(),
            visible: text.into(),
            ..Default::default()
        }
    }
}
impl Draft {
    pub fn is_empty(&self) -> bool {
        self.visible.is_empty() && self.materials.is_empty()
    }
    pub fn text(&self) -> String {
        serialize(&self.visible, &self.materials)
    }
}
fn fold(text: &str) -> bool {
    text.trim().chars().nth(200).is_some()
}
pub(super) fn serialize(text: &str, blocks: &[Material]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut start = 0;
    for block in blocks {
        result.push_str(&text[start..block.offset]);
        if !result.is_empty() && !result.ends_with('\n') {
            result.push('\n');
        }
        result.push_str(&block.source);
        if block.offset < text.len() && !result.ends_with('\n') {
            result.push('\n');
        }
        start = block.offset;
    }
    result.push_str(&text[start..]);
    result
}

pub(super) fn shift(blocks: &mut [Material], edit: &Range<usize>, inserted: usize) {
    for block in blocks {
        if block.offset > edit.start {
            block.offset = if block.offset >= edit.end {
                block.offset - edit.len() + inserted
            } else {
                edit.start
            };
        }
    }
}
impl TextArea {
    pub fn with_materials(mut self) -> Self {
        self.fold_paste = true;
        self
    }
    pub fn materials(&self) -> &[Material] {
        &self.materials
    }
    pub fn draft(&self) -> Draft {
        Draft {
            visible: self.content.clone(),
            materials: self.materials.clone(),
            caret: self.selected_range.clone(),
            reversed: self.selection_reversed,
            scroll: self.scroll.first,
        }
    }
    pub fn load_draft(&mut self, draft: Draft, cx: &mut Context<Self>) {
        self.edits = Default::default();
        self.apply_draft(draft, cx)
    }
    pub(super) fn edit_bytes(&self) -> usize {
        self.content.len()
            + self
                .materials
                .iter()
                .map(|item| item.source.len())
                .sum::<usize>()
    }
    pub(super) fn apply_draft(&mut self, draft: Draft, cx: &mut Context<Self>) {
        self.content = draft.visible;
        self.materials = draft.materials;
        self.selected_range = draft.caret;
        self.selection_reversed = draft.reversed;
        self.follow_cursor();
        self.scroll.first = draft.scroll;
        self.marked_range = None;
        self.last_wrapped = None;
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }
    /// Append a suggested answer after all folded materials, leaving their offsets intact.
    pub fn append_line(&mut self, line: &str, w: &mut Window, cx: &mut Context<Self>) {
        let mut text = self.content.to_string();
        if !text.is_empty()
            && !text.ends_with('\n')
            && self.materials.last().is_none_or(|m| m.offset != text.len())
        {
            text.push('\n');
        }
        text.push_str(line);
        self.checkpoint();
        self.content = text.into();
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        w.notify_text_input_changed(&self.focus_handle);
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }
    pub fn add_quote(&mut self, text: &str, cx: &mut Context<Self>) {
        if !text.trim().is_empty() {
            self.insert_block(self.content.len(), text.to_owned(), true, cx);
        }
    }
    fn insert_block(&mut self, offset: usize, source: String, quote: bool, cx: &mut Context<Self>) {
        let at = self.materials.partition_point(|v| v.offset <= offset);
        self.materials.insert(
            at,
            Material {
                offset,
                source,
                quote,
                expanded: false,
            },
        );
        cx.emit(TextInputEvent::Changed);
        cx.notify();
    }
    pub(super) fn fold_clipboard(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.fold_paste || self.marked_range.is_some() || !fold(text) {
            return false;
        }
        if self.selected_range.is_empty() {
            self.checkpoint();
        }
        self.replace_text_in_range(None, "", w, cx);
        self.insert_block(self.selected_range.start, text.to_owned(), false, cx);
        true
    }
    pub fn change_material(&mut self, i: usize, remove: bool, cx: &mut Context<Self>) {
        if remove && i < self.materials.len() {
            self.checkpoint()
        }
        if let Some(item) = self.materials.get_mut(i) {
            if remove {
                self.materials.remove(i);
            } else {
                item.expanded = !item.expanded;
            }
            cx.emit(TextInputEvent::Changed);
            cx.notify();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collapse_uses_trimmed_unicode_code_points() {
        let s = "中🦀".repeat(100);
        assert!(!fold(&format!("  {s}\r\n")));
        assert!(fold(&format!(" {s}字  ")));
    }
    #[test]
    fn edits_keep_order_and_original_lines() {
        let mut items = vec![
            Material {
                offset: 3,
                source: "第一\r\n第二".into(),
                quote: true,
                expanded: false,
            },
            Material {
                offset: 3,
                source: "🦀".into(),
                quote: false,
                expanded: true,
            },
        ];
        shift(&mut items, &(0..3), 4);
        assert_eq!(serialize("💬末", &items), "💬\n第一\r\n第二\n🦀\n末");
        shift(&mut items, &(0..7), 0);
        assert_eq!(serialize("", &items), "第一\r\n第二\n🦀");
    }
}
