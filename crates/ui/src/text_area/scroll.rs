//! Internal scrolling is independent of file editing, selection and undo history.
use super::*;

#[derive(Default)]
pub(super) struct TextScroll {
    pub(super) first: usize,
    manual: bool,
    remainder: f32,
}

impl TextScroll {
    pub(super) fn for_layout(&self, layout: &WrappedSnapshot, cursor: &Point<Pixels>) -> usize {
        if self.manual {
            self.first.min(
                layout
                    .total_visual_lines
                    .saturating_sub(layout.visible_lines()),
            )
        } else {
            layout.scroll_for_cursor(cursor, self.first)
        }
    }

    // Keep fractional touchpad movement. Bubble to the parent if there is
    // nothing to scroll in this direction, including short drafts.
    fn wheel(&mut self, lines: f32, max: usize) -> bool {
        if lines == 0. {
            return false;
        }
        if (lines < 0. && self.first == 0) || (lines > 0. && self.first >= max) {
            self.remainder = 0.;
            return false;
        }
        self.remainder += lines;
        let steps = self.remainder.trunc() as isize;
        if steps != 0 {
            self.first = self.first.saturating_add_signed(steps).min(max);
            self.manual = true;
            self.remainder = if self.first == 0 || self.first == max {
                0.
            } else {
                self.remainder.fract()
            };
        }
        true
    }

    fn follow(&mut self) {
        self.manual = false;
        self.remainder = 0.;
    }
}

impl TextArea {
    pub(super) fn follow_cursor(&mut self) {
        self.scroll.follow();
    }

    pub(super) fn scroll_text(
        &mut self,
        event: &gpui::ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.last_wrapped.as_ref() else {
            return;
        };
        let max = layout
            .total_visual_lines
            .saturating_sub(layout.visible_lines());
        let dy = f32::from(event.delta.pixel_delta(layout.line_height).y);
        let before = self.scroll.first;
        if self
            .scroll
            .wheel(-dy / f32::from(layout.line_height).max(1.), max)
        {
            cx.stop_propagation();
            if before != self.scroll.first {
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_draft_can_scroll_away_from_caret_and_return_to_following() {
        let mut scroll = TextScroll {
            first: 12,
            ..Default::default()
        };
        assert!(scroll.wheel(-3., 12));
        assert_eq!(scroll.first, 9);
        assert!(scroll.manual);
        assert!(scroll.wheel(-35., 12));
        assert_eq!(scroll.first, 0);
        assert!(!scroll.wheel(-1., 12));
        assert!(scroll.wheel(1., 12));
        scroll.follow();
        assert!(!scroll.manual);
        assert_eq!(scroll.first, 1);
    }

    #[test]
    fn trackpad_accumulates_fractional_lines_without_trapping_short_drafts() {
        let mut scroll = TextScroll::default();
        assert!(!scroll.wheel(1., 0));
        assert!(!scroll.wheel(0., 4));
        assert!(scroll.wheel(0.5, 4));
        assert_eq!(scroll.first, 0);
        assert!(scroll.wheel(0.5, 4));
        assert_eq!(scroll.first, 1);
        assert!(scroll.wheel(9.5, 4));
        assert_eq!(scroll.first, 4);
        assert!(!scroll.wheel(1., 4));
        assert!(scroll.wheel(-1., 4));
        assert_eq!(scroll.first, 3);
    }
}
