//! Internal scrolling is independent of file editing, selection and undo history.
use super::*;

#[derive(Default)]
pub(super) struct TextScroll {
    pub(super) first: usize,
    manual: bool,
    remainder: f32,
    pub(super) drag_offset: Option<f32>,
}

/// Painted and hit-tested from the same wrapped line count. Keep a useful
/// handle even when one pixel corresponds to hundreds of lines.
pub(super) struct Thumb {
    pub(super) top: f32,
    pub(super) length: f32,
    travel: f32,
    max: usize,
}

impl Thumb {
    pub(super) fn new(height: f32, total: usize, visible: usize, first: usize) -> Option<Self> {
        let max = total.saturating_sub(visible);
        if max == 0 || height < 2. {
            return None;
        }
        let length = (height * visible as f32 / total as f32)
            .max(28.)
            .min(height * 0.9);
        let travel = height - length;
        Some(Self {
            top: travel * first.min(max) as f32 / max as f32,
            length,
            travel,
            max,
        })
    }

    fn line(&self, top: f32) -> usize {
        ((top / self.travel).clamp(0., 1.) * self.max as f32).round() as usize
    }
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
    pub(super) fn drag_file_scroll(
        &mut self,
        pos: Point<Pixels>,
        start: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.editor.is_none() || (!start && self.scroll.drag_offset.is_none()) {
            return false;
        }
        let (Some(bounds), Some(layout)) = (self.last_bounds, self.last_wrapped.as_ref()) else {
            return false;
        };
        let Some(thumb) = Thumb::new(
            bounds.size.height.into(),
            layout.total_visual_lines,
            layout.visible_lines(),
            self.scroll.first,
        ) else {
            return false;
        };
        let y = f32::from(pos.y - bounds.top());
        if start {
            if pos.x < bounds.right() - px(12.) || pos.x > bounds.right() {
                return false;
            }
            self.is_selecting = false;
            self.scroll.drag_offset =
                Some(if (thumb.top..=thumb.top + thumb.length).contains(&y) {
                    y - thumb.top
                } else {
                    thumb.length / 2.
                });
        }
        self.scroll.manual = true;
        self.scroll.remainder = 0.;
        self.scroll.first = thumb.line(y - self.scroll.drag_offset.unwrap_or_default());
        cx.stop_propagation();
        cx.notify();
        true
    }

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
    fn file_thumb_tracks_wrapped_lines_and_is_absent_when_everything_fits() {
        assert!(Thumb::new(400., 19, 20, 0).is_none());
        assert!(Thumb::new(400., 20, 20, 0).is_none());
        let t = Thumb::new(400., 10000, 20, 4990).unwrap();
        assert_eq!(t.length, 28.);
        assert_eq!(t.line(t.top), 4990);
        assert_eq!(t.line(-1.), 0);
        assert_eq!(t.line(401.), 9980);
        let end = Thumb::new(400., 25, 20, 50).unwrap();
        assert_eq!(end.length + end.top, 400.);
    }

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
