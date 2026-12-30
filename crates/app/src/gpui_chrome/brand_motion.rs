//! Title bar lettering. Keep the entire app-menu hit target stable while the
//! dot of the i becomes the pivot of the A. No animation timer when idle.
mod shapes;
use gpui::{
    div, prelude::*, px, size, svg, App, Context, Div, Rgba, Stateful, Transformation, Window,
};
use rust_ops_ui::{
    icons::{app_wordmark, Icon},
    theme::OpsPalette,
    widgets::icon_button,
};
use std::time::{Duration, Instant};

const UNIT: f32 = 0.22; // 346 × 100 Airlock wordmark
const HOLD: Duration = Duration::from_millis(1150);

struct Motion {
    intro: bool,
    hovered: bool,
    from: f32,
    started: Instant,
}

impl Motion {
    fn new(now: Instant) -> Self {
        Self {
            intro: true,
            hovered: false,
            from: 0.,
            started: now,
        }
    }

    fn sample(&self, now: Instant) -> (f32, bool) {
        let seconds = now.saturating_duration_since(self.started).as_secs_f32();
        if self.intro || self.hovered {
            let t = (self.from - seconds / 0.24).max(0.);
            (t, t > 0.)
        } else {
            let t = (self.from + seconds / 0.36).min(1.);
            (t, t < 1.)
        }
    }

    fn retarget(&mut self, intro: bool, hovered: bool, now: Instant) {
        self.from = self.sample(now).0;
        self.intro = intro;
        self.hovered = hovered;
        self.started = now;
    }
}

pub(super) fn menu(
    p: &OpsPalette,
    compact: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let button = icon_button(p).id("app-menu").px(px(1.)).flex_none();
    if !compact || cx.reduce_motion() {
        return button
            .child(app_wordmark(p, 22.))
            .child(Icon::Down.symbol(10., p.fg_muted));
    }
    let state = window.use_state(cx, |_, cx: &mut Context<Motion>| {
        let delay = cx.background_executor().timer(HOLD);
        cx.spawn(async move |owner, cx| {
            delay.await;
            let _ = owner.update(cx, |motion, cx| {
                motion.retarget(false, motion.hovered, Instant::now());
                cx.notify();
            });
        })
        .detach();
        Motion::new(Instant::now())
    });
    let (t, active) = state.read(cx).sample(Instant::now());
    if active {
        window.request_animation_frame();
    }
    button
        .on_hover(move |hover, _, cx| {
            state.update(cx, |motion, cx| {
                motion.retarget(motion.intro, *hover, Instant::now());
                cx.notify();
            });
        })
        .child(draw(p, t))
}

fn ease(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// Rasterise at a fixed size. Only sprite transforms change, never the atlas key.
fn layer(
    data: &'static [u8],
    width: f32,
    x: f32,
    y: f32,
    color: Rgba,
    pose: Transformation,
) -> gpui::Svg {
    svg()
        .absolute()
        .data(data)
        .text_color(color)
        .size(px(width * UNIT))
        .left(px((x - width / 2.) * UNIT))
        .top(px((y - width / 2.) * UNIT))
        .with_transformation(pose)
}

fn draw(p: &OpsPalette, t: f32) -> Div {
    let mut row = div()
        .relative()
        .flex_none()
        .w(px(346. * UNIT + 15.))
        .h(px(100. * UNIT));
    for (i, (data, x, side)) in shapes::LETTERS.into_iter().enumerate() {
        let start = 0.31 * (1. - i as f32 / 5.);
        let fold = ease(t, start, start + 0.22);
        if fold >= 1. {
            continue;
        }
        let stem = i == 0;
        let x = if stem { x } else { x - 10. * fold };
        let pose = Transformation::alpha(1. - ease(fold, 0.4, 1.))
            .with_scaling(size(1. - 0.67 * fold, 1. - 0.98 * fold));
        row = row.child(layer(
            data,
            side,
            x,
            if stem { 17. } else { 58. },
            p.accent,
            pose,
        ));
    }
    // The A is a single stationary sprite, with no animated transform.
    row = row.child(layer(
        shapes::MARK,
        100.,
        50.,
        50.,
        p.accent,
        Transformation::default(),
    ));
    let travel = ease(t, 0.40, 1.);
    let arc = 13. * travel * (1. - travel);
    let radius = (1. - 0.84 * ease(travel, 0.16, 0.60)) * (1. - ease(travel, 0.80, 1.));
    if radius > 0. {
        row = row.child(layer(
            shapes::DOT,
            16.,
            91. - 49.2 * travel,
            17. + 22.1 * travel - arc,
            p.accent,
            Transformation::default().with_scaling(size(radius, radius)),
        ));
    }
    row.child(
        div()
            .absolute()
            .left(px((346. - 265. * ease(t, 0.10, 0.66)) * UNIT + 5.))
            .top(px(6.))
            .size(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::Down.symbol(10., p.fg_muted)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_then_closes_and_stops_requesting_frames() {
        let start = Instant::now();
        let mut state = Motion::new(start);
        assert_eq!(state.sample(start + HOLD), (0., false));
        state.retarget(false, false, start + HOLD);
        assert_eq!(
            state.sample(start + HOLD + Duration::from_secs(1)),
            (1., false)
        );
    }

    #[test]
    fn hover_reverses_in_place_even_during_intro() {
        let start = Instant::now();
        let mut state = Motion::new(start);
        state.retarget(true, true, start);
        state.retarget(false, true, start + HOLD);
        let now = start + HOLD + Duration::from_secs(1);
        assert_eq!(state.sample(now), (0., false));
        state.retarget(false, false, now);
        let mid = now + Duration::from_millis(330);
        let progress = state.sample(mid);
        assert!(progress.1 && progress.0 > 0.);
        state.retarget(false, true, mid);
        assert_eq!(state.sample(mid), progress);
        assert_eq!(state.sample(mid + Duration::from_secs(1)), (0., false));
    }
}
