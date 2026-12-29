//! Shared Unicode navigation and bounded history. No masked fields participate.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(crate) fn word(text: &str, caret: usize, right: bool) -> usize {
    if right {
        text[caret..]
            .split_word_bound_indices()
            .skip(1)
            .find(|(_, s)| !s.trim().is_empty())
            .map_or(text.len(), |(i, _)| i + caret)
    } else {
        text[..caret]
            .split_word_bound_indices()
            .rev()
            .find(|(_, s)| !s.trim().is_empty())
            .map_or(0, |(i, _)| i)
    }
}
pub(crate) fn selection(text: &str, at: usize, clicks: usize) -> Range<usize> {
    if clicks >= 3 {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        start..end
    } else {
        text.split_word_bound_indices()
            .find(|(i, w)| i + w.len() > at)
            .map_or(at..at, |(i, s)| i..i + s.len())
    }
}
pub(crate) struct Edits<T> {
    past: std::collections::VecDeque<(T, usize)>,
    future: Vec<(T, usize)>,
}
impl<T> Default for Edits<T> {
    fn default() -> Self {
        Self {
            past: Default::default(),
            future: Vec::new(),
        }
    }
}
impl<T> Edits<T> {
    pub(crate) fn menu_state(&self) -> crate::text_input::EditHistoryState {
        crate::text_input::EditHistoryState {
            can_undo: !self.past.is_empty(),
            can_redo: !self.future.is_empty(),
        }
    }
    pub(crate) fn checkpoint(&mut self, value: T, size: usize) {
        self.future.clear();
        self.past.push_back((value, size));
        let mut total = self.past.iter().map(|(_, n)| n).sum::<usize>();
        while self.past.len() > 64 || total > 2 * 1024 * 1024 {
            if let Some((_, n)) = self.past.pop_front() {
                total -= n
            } else {
                break;
            }
        }
    }
    pub(crate) fn step(&mut self, undo: bool, value: T, size: usize) -> Option<T> {
        if undo {
            let (old, _) = self.past.pop_back()?;
            self.future.push((value, size));
            Some(old)
        } else {
            let (next, _) = self.future.pop()?;
            self.past.push_back((value, size));
            Some(next)
        }
    }
}
#[test]
fn word_moves_keep_unicode_boundaries() {
    let s = "hello world 中文🙂";
    assert_eq!(word(s, 0, true), 6);
    assert_eq!(word(s, 6, false), 0);
    assert_eq!(&s[selection(s, 7, 2)], "world");
    assert_eq!(&s[selection(s, 7, 3)], s);
    assert!(s.is_char_boundary(word(s, s.len(), false)));
}
#[test]
fn redo_is_discarded_when_typing() {
    let mut h = Edits::default();
    h.checkpoint("a", 1);
    assert_eq!(h.step(true, "b", 1), Some("a"));
    assert_eq!(h.step(false, "a", 1), Some("b"));
    h.step(true, "b", 1);
    h.checkpoint("a", 1);
    assert!(h.step(false, "c", 1).is_none());
}
