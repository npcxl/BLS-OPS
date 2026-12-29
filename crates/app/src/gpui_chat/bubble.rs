//! The row is laid out at its final size before the outgoing bubble takes off.
use gpui::{canvas, point, prelude::*, px, Bounds, Div, PathBuilder, Pixels};
use rust_ops_common::ids::MessageId;
use rust_ops_ui::theme::OpsPalette;
use std::{cell::OnceCell, time::Instant};

const END_MS: f32 = 560.;
pub(super) const MAX_FRACTION: f32 = 0.82;
pub(super) const PADDING_X: f32 = 15.;
pub(super) const PADDING_Y: f32 = 9.;

pub(crate) struct Entrance {
    id: MessageId,
    accepted: Instant,
    first_frame: OnceCell<Instant>,
}

impl Entrance {
    pub(crate) fn new(id: MessageId) -> Self {
        Self {
            id,
            accepted: Instant::now(),
            first_frame: OnceCell::new(),
        }
    }

    pub(super) fn frame(&self, id: MessageId, reduced: bool, long: bool) -> Option<Frame> {
        self.sample(id, reduced, long, Instant::now())
    }

    fn sample(&self, id: MessageId, reduced: bool, long: bool, now: Instant) -> Option<Frame> {
        if id != self.id || reduced {
            return None;
        }
        // A slow first layout must not eat the push. Never replay a virtualized
        // historical row that was offscreen when submitted.
        if self.first_frame.get().is_none()
            && now.saturating_duration_since(self.accepted).as_millis() > 450
        {
            return None;
        }
        let start = *self.first_frame.get_or_init(|| now);
        let ms = now.saturating_duration_since(start).as_secs_f32() * 1000.;
        (ms < END_MS).then(|| Frame::at(ms, long))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    y: f32,
    squash: f32,
    lean: f32,
    gather: f32,
    alpha: f32,
    pub(super) ink: f32,
}

fn ease(t: f32, a: f32, b: f32) -> f32 {
    let u = ((t - a) / (b - a)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

impl Frame {
    fn at(ms: f32, long: bool) -> Self {
        // Settle into a crouch, release with upwards velocity, then let
        // gravity pull the bubble back. The impact excites a damped spring.
        let lift = if ms < 92. {
            23. + 3. * ease(ms, 34., 92.)
        } else if ms < 302. {
            32. * ((ms - 238.) / 146.).powi(2) - 6.
        } else {
            let dt = ms - 302.;
            3.1 * (-dt / 78.).exp() * (dt / 20.).sin() * (1. - ease(ms, 458., END_MS))
        };
        let strain = |t: f32| {
            0.95 * ease(t, 30., 92.) - 1.95 * ease(t, 92., 156.)
                + ease(t, 156., 240.)
                + 0.85 * ease(t, 249., 327.)
                - 1.23 * ease(t, 327., 398.)
                + 0.5 * ease(t, 398., 471.)
                - 0.12 * ease(t, 471., END_MS)
        };
        let weight = if long { 0.62 } else { 1. };
        Self {
            y: lift * weight,
            squash: strain(ms) * weight,
            // The trailing edge catches up later than the leading edge.
            lean: (strain(ms - 22.) - strain(ms)) * weight * (1. - ease(ms, 480., END_MS)),
            gather: 1. - ease(ms, 34., 100.),
            alpha: ease(ms, 34., 88.),
            ink: ease(ms, 69., 136.),
        }
    }

    pub(super) fn decorate(self, element: Div, p: &OpsPalette) -> Div {
        let (fill, border) = (p.surface2, p.hairline);
        element
            .relative()
            .top(px(self.y))
            .opacity(self.alpha)
            // The animated rim is painted on the canvas, not a layout border.
            .px(px(PADDING_X + 1.))
            .py(px(PADDING_Y + 1.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        if self.alpha <= 0. {
                            return;
                        }
                        if let Ok(surface) = self.outline(bounds, PathBuilder::fill()).build() {
                            window.paint_path(surface, fill);
                        }
                        if let Ok(rim) = self.outline(bounds, PathBuilder::stroke(px(1.))).build() {
                            window.paint_path(rim, border);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    fn outline(self, b: Bounds<Pixels>, mut path: PathBuilder) -> PathBuilder {
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let stretch = self.squash * w.mul_add(0.03, 1.).min(6.);
        let inset = self.gather * (w * 0.15).min(42.);
        let compress = self.squash * (h * 0.105).min(6.);
        let wave = self.lean * 3.2;
        let left = 0.5 - stretch + inset;
        let right = w - 0.5 + stretch * 0.5 - inset * 0.25;
        let top = 0.5 + compress;
        let bottom = h - 0.5 - compress;
        let radius = (14.5 + 2. * self.squash)
            .min((right - left) * 0.43)
            .min((bottom - top) * 0.43)
            .max(0.);
        let tail = (4.5 + 7. * self.squash.abs() + 3. * self.lean.abs()).min(radius);
        let pt = |x, y| point(b.origin.x + px(x), b.origin.y + px(y));
        let mid = (left + right) * 0.5;
        let center = (top + bottom) * 0.5;
        let arc = 0.552285 * radius;
        path.move_to(pt(left + radius, top + wave));
        path.curve_to(
            pt(right - radius, top - wave),
            pt(mid, top - 2. * self.squash),
        );
        path.cubic_bezier_to(
            pt(right, top + radius - wave),
            pt(right - radius + arc, top - wave),
            pt(right, top + radius - arc - wave),
        );
        path.curve_to(pt(right, bottom - tail), pt(right + wave, center));
        path.cubic_bezier_to(
            pt(right - tail, bottom),
            pt(right, bottom - tail * 0.448),
            pt(right - tail * 0.448, bottom),
        );
        path.curve_to(
            pt(left + radius, bottom + wave),
            pt(mid, bottom + 2. * self.squash + wave),
        );
        path.cubic_bezier_to(
            pt(left, bottom - radius + wave),
            pt(left + radius - arc, bottom + wave),
            pt(left, bottom - radius + arc + wave),
        );
        path.curve_to(pt(left, top + radius + wave), pt(left - wave, center));
        path.cubic_bezier_to(
            pt(left + radius, top + wave),
            pt(left, top + radius - arc + wave),
            pt(left + radius - arc, top + wave),
        );
        path.close();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_a_fresh_accepted_row_plays_once() {
        let id = MessageId::new();
        let entrance = Entrance::new(id);
        let now = entrance.accepted + Duration::from_millis(80);
        assert!(entrance
            .sample(MessageId::new(), false, false, now)
            .is_none());
        assert!(entrance.sample(id, true, false, now).is_none());
        assert_eq!(entrance.sample(id, false, false, now).unwrap().alpha, 0.);
        assert!(entrance
            .sample(id, false, false, now + Duration::from_millis(561))
            .is_none());
        let hidden = Entrance::new(id);
        assert!(hidden
            .sample(id, false, false, hidden.accepted + Duration::from_secs(1))
            .is_none());
    }

    #[test]
    fn row_reserves_space_then_lifts_and_settles() {
        let at = |ms| Frame::at(ms, false);
        assert_eq!(at(32.).alpha, 0.);
        assert!(at(92.).squash > 0. && at(92.).y > 20.);
        assert!(at(156.).squash < 0. && at(156.).y < at(92.).y);
        assert!(at(238.).y < 0. && at(327.).y > 0. && at(398.).y < 0.);
        assert!(at(327.).squash > 0. && at(398.).squash < 0.);
        let rest = at(END_MS);
        assert_eq!((rest.alpha, rest.ink, rest.y), (1., 1., 0.));
        assert!(rest.squash.abs() + rest.lean.abs() < 0.0001);
    }

    #[test]
    fn bubble_paths_build_at_small_and_wrapped_sizes() {
        for (w, h) in [(40., 40.), (280., 44.), (700., 168.)] {
            let bounds = Bounds::new(point(px(40.), px(80.)), gpui::size(px(w), px(h)));
            for ms in (0..=560).step_by(8) {
                let frame = Frame::at(ms as f32, h > 100.);
                assert!(frame.outline(bounds, PathBuilder::fill()).build().is_ok());
                assert!(frame
                    .outline(bounds, PathBuilder::stroke(px(1.)))
                    .build()
                    .is_ok());
            }
        }
    }
}
