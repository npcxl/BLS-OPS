use super::*;
pub(super) struct TextAreaElement {
    pub(super) input: Entity<TextArea>,
}

pub(super) struct PrepaintState {
    snapshot: Rc<WrappedSnapshot>,
    selection: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    scroll_line: usize,
}

impl Element for TextAreaElement {
    type RequestLayoutState = Rc<WrappedSnapshot>;
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let input = self.input.read(cx);
        let display = input.display_text();
        let content_empty = input.content.is_empty();
        let color = if content_empty {
            input.text_color.opacity(0.55)
        } else {
            input.text_color
        };
        let mut snapshot = WrappedSnapshot::shape(
            window,
            display,
            input.font_size,
            input.line_height,
            input.wrap_width,
            color,
            input.marked_range.clone(),
            content_empty,
            input
                .editor
                .as_ref()
                .and_then(|editor| editor.syntax.as_ref()),
        );
        if let Some(height) = input.editor.as_ref().and_then(|editor| editor.viewport) {
            snapshot.fit_height(height);
        }
        let snapshot = Rc::new(snapshot);
        let height = px(f32::from(snapshot.line_height) * snapshot.visible_lines() as f32);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = height.into();
        (window.request_layout(style, [], cx), snapshot)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let snapshot = request_layout.clone();
        let input = self.input.read(cx);
        let content_len = input.content.len();
        let line_height = snapshot.line_height;
        let cursor_offset = input.cursor_offset().min(content_len);
        let cursor_pos = snapshot.position_for_index(cursor_offset);
        let scroll_line = input.scroll.for_layout(&snapshot, &cursor_pos);

        let mut selection = Vec::new();
        if !input.selected_range.is_empty() && !snapshot.content_empty {
            let start = input.selected_range.start.min(content_len);
            let end = input.selected_range.end.min(content_len);
            let start_pos = snapshot.position_for_index(start);
            let end_pos = snapshot.position_for_index(end);
            let start_line = (f32::from(start_pos.y) / f32::from(line_height)).floor() as usize;
            let end_line = (f32::from(end_pos.y) / f32::from(line_height)).floor() as usize;
            for line in start_line..=end_line {
                let x1 = if line == start_line {
                    start_pos.x
                } else {
                    px(0.)
                };
                let x2 = if line == end_line {
                    end_pos.x
                } else {
                    snapshot.wrap_width
                };
                if x2 > x1 {
                    let y = bounds.top() + px(line as f32 * f32::from(line_height))
                        - px(scroll_line as f32 * f32::from(line_height));
                    selection.push(fill(
                        Bounds::new(point(bounds.left() + x1, y), size(x2 - x1, line_height)),
                        input.text_color.opacity(0.26),
                    ));
                }
            }
        }

        let cursor = input.focus_handle.is_focused(window).then(|| {
            let y = bounds.top() + cursor_pos.y - px(scroll_line as f32 * f32::from(line_height));
            fill(
                Bounds::new(
                    point(bounds.left() + cursor_pos.x, y),
                    size(px(1.5), line_height),
                ),
                input.text_color,
            )
        });
        PrepaintState {
            snapshot,
            selection,
            cursor,
            scroll_line,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let snapshot = prepaint.snapshot.clone();
        let scroll_line = prepaint.scroll_line;
        let line_height = snapshot.line_height;
        // Logical line numbers stay outside the text/IME coordinate space.
        let gutter = self
            .input
            .read(cx)
            .editor
            .as_ref()
            .and_then(|e| e.syntax.as_ref())
            .map(|(_, p)| *p);
        if let Some(p) = gutter {
            let first = snapshot
                .visual_starts
                .partition_point(|start| *start < scroll_line);
            for (index, start) in snapshot.visual_starts.iter().enumerate().skip(first) {
                if *start >= scroll_line + snapshot.visible_lines() {
                    break;
                }
                let number = (index + 1).to_string();
                let run = gpui::TextRun {
                    len: number.len(),
                    font: theme::mono_font(),
                    color: p.fg_subtle.into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line =
                    window
                        .text_system()
                        .shape_line(number.into(), p.text(11.), &[run], None);
                let y = bounds.top() + px((*start - scroll_line) as f32 * f32::from(line_height));
                let _ = line.paint(
                    point(bounds.left() - line.width - p.text(10.), y),
                    line_height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
        let mask = ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            for quad in prepaint.selection.drain(..) {
                window.paint_quad(quad);
            }
            let scroll_y = px(scroll_line as f32 * f32::from(line_height));
            for (index, line) in snapshot.lines.iter().enumerate() {
                let line_count = line.wrap_boundaries.len() + 1;
                let visual_start = snapshot.visual_starts.get(index).copied().unwrap_or(0);
                let visual_end = visual_start + line_count;
                if visual_end <= scroll_line {
                    continue;
                }
                let visible = snapshot.visible_lines();
                if visual_start >= scroll_line + visible {
                    break;
                }
                let y = bounds.top() + px(visual_start as f32 * f32::from(line_height)) - scroll_y;
                let _ = line.paint(
                    point(bounds.left(), y),
                    line_height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });
        if let Some(p) = gutter {
            if let Some(thumb) = super::scroll::Thumb::new(
                f32::from(bounds.size.height),
                snapshot.total_visual_lines,
                snapshot.visible_lines(),
                scroll_line,
            ) {
                let dragging = self.input.read(cx).scroll.drag_offset.is_some();
                let rect = Bounds::new(
                    point(bounds.right() - px(9.), bounds.top() + px(thumb.top)),
                    size(px(6.), px(thumb.length)),
                );
                window.paint_quad(
                    fill(rect, p.fg.opacity(if dragging { 0.56 } else { 0.32 }))
                        .corner_radii(px(3.)),
                );
            }
        }
        self.input.update(cx, |input, _cx| {
            input.last_bounds = Some(bounds);
            input.last_wrapped = Some(snapshot);
            input.scroll.first = scroll_line;
        });
    }
}
