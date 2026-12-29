//! One short, non-interactive paint pass for an explicit style choice.
//! Only the current transition can request a frame. Nothing survives its last frame.
use gpui::{canvas, point, prelude::*, px, rgb, Bounds, PathBuilder, Pixels, Point, Rgba, Window};
use rust_ops_ui::theme::{
    InterfaceStyle::{self, *},
    OpsPalette,
};
use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(780);
const WIDTH: f32 = 1440.;
const HEIGHT: f32 = 820.;

pub(crate) struct Transition {
    start: Instant,
    previous: Rgba,
    dark: bool,
    style: InterfaceStyle,
}

impl Transition {
    pub(super) fn start(
        from: OpsPalette,
        style: InterfaceStyle,
        enabled: bool,
        reduce: bool,
    ) -> Option<Self> {
        (enabled && !reduce && style != Default).then(|| Self {
            start: Instant::now(),
            previous: from.accent,
            dark: from.dark,
            style,
        })
    }
    pub(crate) fn frame(&self, dark: bool, reduce: bool) -> Option<Frame> {
        if reduce || dark != self.dark {
            return None;
        }
        self.at(self.start.elapsed())
    }
    fn at(&self, elapsed: Duration) -> Option<Frame> {
        if elapsed >= DURATION {
            return None;
        }
        let t = elapsed.as_secs_f32() / DURATION.as_secs_f32();
        let hues = match (self.style, self.dark) {
            (Spring, false) => [0x378f62, 0x91b83e, 0x5dac80],
            (Spring, true) => [0x93e7ad, 0xc1ed90, 0x77cda2],
            (Summer, false) => [0x148bb8, 0x56b9e2, 0x34cabf],
            (Summer, true) => [0x5bdaf2, 0x8fbaf8, 0x76e9e1],
            (Autumn, false) => [0xba521f, 0xe89336, 0xce653e],
            (Autumn, true) => [0xff9a61, 0xffd07d, 0xe88753],
            (Winter, false) => [0x879ce9, 0x8a7bd5, 0x8bbde6],
            (Winter, true) => [0xb3c8ff, 0xdad1ff, 0x84d7ff],
            (Default, _) => return None,
        };
        Some(Frame {
            style: self.style,
            hues: hues.map(rgb),
            previous: self.previous,
            t,
            u: 0.46 * t + 0.54 * smooth(t),
            fade: (t / 0.18).min(1.) * ((1. - t) / 0.23).min(1.),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    style: InterfaceStyle,
    hues: [Rgba; 3],
    previous: Rgba,
    t: f32,
    u: f32,
    fade: f32,
}

fn smooth(v: f32) -> f32 {
    let x = v.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// Deterministic placement, independent of frame rate and resize events.
fn seed(i: usize) -> f32 {
    let x = (i as f64 * 156.136 + 11.).sin() * 12898.711;
    (x - x.floor()) as f32
}

impl Frame {
    pub(crate) fn overlay(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let view = Viewport::new(bounds);
                if view.scale > 0. {
                    self.paint_wave(&view, window);
                    self.paint_motifs(&view, window);
                }
            },
        )
        .absolute()
        .inset_0()
    }
    fn horizontal(self) -> bool {
        matches!(self.style, Summer | Autumn)
    }
    fn sign(self) -> f32 {
        if matches!(self.style, Spring | Autumn) {
            1.
        } else {
            -1.
        }
    }
    fn extent(self) -> f32 {
        if self.horizontal() {
            WIDTH
        } else {
            HEIGHT
        }
    }
    fn travel(self) -> f32 {
        match self.style {
            Spring => 2140.,
            Summer => 1260.,
            Autumn => 1450.,
            _ => 2340.,
        }
    }
    // Each profile is expressed along the edge perpendicular to its direction of travel.
    fn edge(self, a: f32, layer: f32) -> f32 {
        let u = self.u;
        let v = u * self.travel();
        match self.style {
            Spring => {
                v - 540.
                    + 435. * a / HEIGHT
                    + 53. * (a * 0.006 + u * 4. + layer * 0.34).sin()
                    + 46. * (a * 0.002 - 2.7 * u + layer * 0.57).sin()
            }
            Summer => {
                HEIGHT + 202. - v
                    + 45. * (6.4 * a / WIDTH + u * 4.6 + layer * 0.4).sin()
                    + 22. * (a * 0.008 - 5.3 * u - layer * 0.24).sin()
            }
            Autumn => {
                v - 553.
                    + a * 0.28
                    + 62. * (a * 0.0055 - u * 4.3 + layer * 0.34).sin()
                    + 23. * (a * 0.01 + u * 3.2 - layer * 0.42).sin()
            }
            Winter => {
                WIDTH + 133. - v
                    + 0.71 * a
                    + ((a + 52.) % 164. - 82.).abs() * 0.56
                    + ((a + 3.) % 44. - 22.).abs() * 0.38
            }
            Default => 0.,
        }
    }
    fn xy(self, a: f32, b: f32) -> (f32, f32) {
        if self.horizontal() {
            (a, b)
        } else {
            (b, a)
        }
    }

    fn paint_wave(self, view: &Viewport, w: &mut Window) {
        let count = if self.style == Winter { 205 } else { 80 };
        let pos = |i: usize, delta: f32, layer: f32| {
            let a = i as f32 * self.extent() / count as f32;
            let (x, y) = self.xy(a, self.edge(a, layer) + delta * self.sign());
            view.at(x, y)
        };
        // Carry a trace of the outgoing tint ahead of the edge without taking
        // a screenshot, duplicating live controls or interrupting a running terminal.
        let mut veil = PathBuilder::fill();
        let outside = if self.sign() < 0. {
            -1.
        } else if self.horizontal() {
            HEIGHT + 1.
        } else {
            WIDTH + 1.
        };
        let far = |a| {
            let (x, y) = self.xy(a, outside);
            view.at(x, y)
        };
        veil.move_to(far(0.));
        for i in 0..=count {
            veil.line_to(pos(i, 0., 0.));
        }
        veil.line_to(far(self.extent()));
        veil.close();
        draw(w, veil, self.previous.opacity(0.08 * (1. - self.u)));
        let [main, second, third] = self.hues;
        let mut band = |d1, d2, l1, l2, col: Rgba, alpha| {
            let mut path = PathBuilder::fill();
            path.move_to(pos(0, d1, l1));
            for i in 1..=count {
                path.line_to(pos(i, d1, l1));
            }
            for i in (0..=count).rev() {
                path.line_to(pos(i, d2, l2));
            }
            path.close();
            draw(w, path, col.opacity(alpha * self.fade));
        };
        band(84., -93., 0., 0., main, 0.055);
        band(
            if self.style == Summer { 21. } else { 13. },
            -22.,
            0.,
            0.,
            main,
            0.13,
        );
        band(44., -12., 1.65, 1.2, third, 0.11);
        match self.style {
            Summer => band(32., -59., -1., 1.5, third, 0.13),
            Winter => band(32., -51., 0., 0., second, 0.08),
            _ => {}
        }
        for (delta, layer, alpha, width, ink) in [
            (0., 0., 0.54, 1.4, main),
            (35., 1.2, 0.29, 1., second),
            (-52., -1., 0.23, 0.86, second),
            (4., 0., 0.54, 1.7, rgb(0xddfbff)),
        ] {
            if delta == 4. && self.style != Summer {
                continue;
            }
            let mut path = PathBuilder::stroke(px(width));
            path.move_to(pos(0, delta, layer));
            for i in 1..=count {
                path.line_to(pos(i, delta, layer));
            }
            draw(w, path, ink.opacity(alpha * self.fade));
        }
    }

    fn paint_motifs(self, view: &Viewport, w: &mut Window) {
        let count = match self.style {
            Spring => 12,
            Autumn => 25,
            Winter => 32,
            _ => 33,
        };
        for i in 0..count {
            let (x, y) = match self.style {
                Spring => (
                    ((i % 4) as f32 + 0.22 + seed(i + 33) * 0.43) * 360.,
                    ((i / 4) as f32 + 0.28 + seed(i + 5) * 0.47) * 273.,
                ),
                Autumn | Winter => (
                    ((i % 7) as f32 + 0.17 + seed(i + 12) * 0.63) * 206.,
                    ((i / 7) as f32 + 0.26 + seed(i + 23) * 0.52)
                        * if self.style == Winter { 164. } else { 205. },
                ),
                _ => (
                    seed(i + 275) * (WIDTH - 50.) + 25.,
                    seed(i * 3 + 93) * (HEIGHT - 50.) + 25.,
                ),
            };
            let (a, b) = self.xy(x, y);
            let age = (self.sign() * (self.edge(a, 0.) - b) / self.travel() + 0.075) / 0.48;
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let f = smooth(age / 0.33) * smooth((1. - age) / 0.60) * self.fade;
            if f < 0.01 {
                continue;
            }
            let size = seed(i * 3 + 4);
            let r = seed(i + 39);
            let col = self.hues[i % 3].opacity(f * 0.8);
            match self.style {
                Spring => sprig(
                    w,
                    view.shape(
                        x - 15.,
                        y + 28. - 16. * age,
                        (46. + 36. * size) / 100.,
                        r * 0.83 - 0.7,
                    ),
                    age * 1.7,
                    col,
                ),
                Summer => {
                    let pos = view.shape(x + 36. * age, y + 20. - 63. * age, 1., 0.);
                    circle(w, pos, 3. + size * 8., col, true);
                    circle(
                        w,
                        pos.offset(-1., -2.),
                        1.15,
                        rgb(0xe0fbff).opacity(f),
                        false,
                    );
                }
                Autumn => maple(
                    w,
                    view.shape(
                        x - 84. * age + 23. * (4. * age + r * 3.).sin(),
                        y + 95. * age - 33.,
                        (18. + 29. * size) / 24.,
                        r * TAU + age * 2.9,
                    ),
                    0.68 + 0.33 * (age * 6.2 + r * 4.).cos(),
                    col,
                ),
                Winter => frost(
                    w,
                    view.shape(x, y, (12. + 34. * size) * (1. - 0.16 * age) / 25., r * 0.6),
                    age * 2.5,
                    col,
                ),
                Default => {}
            }
        }
        for i in 0..94 {
            let a = seed(i + 568) * self.extent();
            let (x, y) = self.xy(
                a,
                self.edge(a, 0.) + self.sign() * (seed(i * 7 + 253) * 300. - 205.),
            );
            if x < 0. || y < 0. || x > WIDTH || y > HEIGHT {
                continue;
            }
            let z = seed(i + 30);
            let alpha =
                self.fade * (0.22 + z * 0.53) * (0.5 + 0.5 * (i as f32 + 7. * self.t).sin());
            if alpha < 0.03 {
                continue;
            }
            let col = self.hues[i % 3].opacity(alpha);
            match self.style {
                Winter | Summer if i % 3 == 0 => glint(w, view.shape(x, y, 2. + 7. * z, 0.), col),
                Spring if i % 5 == 0 => leaf(
                    w,
                    view.shape(x, y, (7. + z * 9.) / 24., -1. + 3. * z + self.t),
                    col,
                    1.,
                ),
                _ => circle(w, view.shape(x, y, 1., 0.), 0.75 + z * 2.2, col, false),
            }
        }
    }
}

// The wave tracks the whole window. Motifs keep their aspect ratio.
struct Viewport {
    origin: Point<Pixels>,
    sx: f32,
    sy: f32,
    scale: f32,
}
impl Viewport {
    fn new(b: Bounds<Pixels>) -> Self {
        let sx = f32::from(b.size.width) / WIDTH;
        let sy = f32::from(b.size.height) / HEIGHT;
        Self {
            origin: b.origin,
            sx,
            sy,
            scale: sx.min(sy),
        }
    }
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x * self.sx), px(y * self.sy))
    }
    fn shape(&self, x: f32, y: f32, scale: f32, angle: f32) -> Shape {
        Shape {
            origin: self.at(x, y),
            scale: self.scale * scale,
            angle,
        }
    }
}

#[derive(Clone, Copy)]
struct Shape {
    origin: Point<Pixels>,
    scale: f32,
    angle: f32,
}
impl Shape {
    fn at(self, x: f32, y: f32) -> Point<Pixels> {
        let (s, c) = self.angle.sin_cos();
        self.origin
            + point(
                px((c * x - s * y) * self.scale),
                px((s * x + c * y) * self.scale),
            )
    }
    fn offset(self, x: f32, y: f32) -> Self {
        Self {
            origin: self.at(x, y),
            ..self
        }
    }
}
fn draw(w: &mut Window, builder: PathBuilder, color: Rgba) {
    if let Ok(path) = builder.build() {
        w.paint_path(path, color);
    }
}

fn circle(w: &mut Window, s: Shape, r: f32, col: Rgba, ring: bool) {
    let mut path = if ring {
        PathBuilder::stroke(px(1.25))
    } else {
        PathBuilder::fill()
    };
    let k = 0.552285 * r;
    path.move_to(s.at(r, 0.));
    path.cubic_bezier_to(s.at(0., r), s.at(r, k), s.at(k, r));
    path.cubic_bezier_to(s.at(-r, 0.), s.at(-k, r), s.at(-r, k));
    path.cubic_bezier_to(s.at(0., -r), s.at(-r, -k), s.at(-k, -r));
    path.cubic_bezier_to(s.at(r, 0.), s.at(k, -r), s.at(r, -k));
    path.close();
    draw(w, path, col);
}

fn glint(w: &mut Window, s: Shape, col: Rgba) {
    let mut p = PathBuilder::fill();
    p.move_to(s.at(0., -1.));
    p.curve_to(s.at(0.75, 0.), s.at(0.07, -0.09));
    p.curve_to(s.at(0., 1.), s.at(0.07, 0.09));
    p.curve_to(s.at(-0.75, 0.), s.at(-0.07, 0.09));
    p.curve_to(s.at(0., -1.), s.at(-0.07, -0.09));
    p.close();
    draw(w, p, col);
}

fn sprig(w: &mut Window, s: Shape, t: f32, col: Rgba) {
    let pos = |v: f32| (88. * v, -54. * v + 12. * v * v);
    let k = smooth(t * 1.65);
    let (x, y) = pos(k);
    let mut p = PathBuilder::stroke(px(1.5 * s.scale));
    p.move_to(s.origin);
    p.curve_to(s.at(x, y), s.at(44. * k, -27. * k));
    draw(w, p, col);
    for i in 0..5 {
        let u = 0.16 + 0.205 * i as f32;
        let v = smooth((t - 0.36 * u) * 2.6);
        if v < 0.02 {
            continue;
        }
        let (x, y) = pos(u);
        let tilt = if i == 4 {
            0.
        } else if i % 2 == 0 {
            -1.03
        } else {
            0.22
        };
        let tip = Shape {
            origin: s.at(x, y),
            angle: s.angle + tilt * v,
            scale: s.scale * v * (if i == 4 { 31. } else { 25. }) / 24.,
        };
        leaf(w, tip, col, if i % 2 == 0 { 1. } else { -1. });
    }
}

fn leaf(w: &mut Window, s: Shape, col: Rgba, flip: f32) {
    let mut p = PathBuilder::fill();
    p.move_to(s.origin);
    p.curve_to(s.at(25., -10. * flip), s.at(1., -15. * flip));
    p.curve_to(s.origin, s.at(18., 6. * flip));
    p.close();
    draw(w, p, col);
    let mut vein = PathBuilder::stroke(px(0.78 * s.scale));
    vein.move_to(s.origin);
    vein.curve_to(s.at(19., -8. * flip), s.at(6., -4. * flip));
    draw(w, vein, rgb(0xf5fff5).opacity(col.a * 0.68));
}

fn maple(w: &mut Window, s: Shape, flip: f32, col: Rgba) {
    let pt = |x: f32, y: f32| s.at((x - 12.) * flip, y - 12.);
    let mut p = PathBuilder::fill();
    p.move_to(pt(12., 16.));
    for (x, y) in [
        (8., 18.),
        (8.7, 15.2),
        (2., 11.),
        (5.7, 10.5),
        (5., 6.),
        (9., 8.),
        (12., 2.),
        (15., 8.),
        (19., 6.),
        (18.3, 10.5),
        (22., 11.),
        (15.3, 15.2),
        (16., 18.),
    ] {
        p.line_to(pt(x, y));
    }
    p.close();
    draw(w, p, col);
    let mut stem = PathBuilder::stroke(px(s.scale));
    stem.move_to(pt(12., 22.));
    stem.line_to(pt(12., 15.));
    draw(w, stem, col);
    let mut veins = PathBuilder::stroke(px(0.75 * s.scale));
    for (x, y) in [(12., 6.), (6., 12.), (18., 12.)] {
        veins.move_to(pt(12., 15.));
        veins.line_to(pt(x, y));
    }
    draw(w, veins, rgb(0xfff3cf).opacity(col.a * 0.53));
}

fn frost(w: &mut Window, s: Shape, t: f32, col: Rgba) {
    let length = 12. * smooth(t * 1.3);
    let mut p = PathBuilder::stroke(px(s.scale.max(0.7)));
    for i in 0..6 {
        let arm = Shape {
            angle: s.angle + i as f32 * TAU / 6.,
            ..s
        };
        p.move_to(s.origin);
        p.line_to(arm.at(length, 0.));
        for a in [4.5, 8.] {
            let b = 3. * ((length - a) / 4.).clamp(0., 1.);
            if b > 0. {
                p.move_to(arm.at(a + b, b));
                p.line_to(arm.at(a, 0.));
                p.line_to(arm.at(a + b, -b));
            }
        }
    }
    draw(w, p, col);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_reduced_motion_do_not_animate() {
        let p = OpsPalette::light();
        assert!(Transition::start(p, Default, true, false).is_none());
        assert!(Transition::start(p, Summer, false, false).is_none());
        assert!(Transition::start(p, Spring, true, true).is_none());
        let motion = Transition::start(p, Winter, true, false).unwrap();
        assert!(motion.frame(true, false).is_none());
        assert!(motion.frame(false, true).is_none());
        assert!(motion.at(DURATION).is_none());
        assert!(motion.at(Duration::from_secs(4)).is_none());
    }

    #[test]
    fn all_four_fronts_cross_the_workspace_in_both_brightness_modes() {
        for p in [OpsPalette::light(), OpsPalette::dark()] {
            for style in [Spring, Summer, Autumn, Winter] {
                let motion = Transition::start(p, style, true, false).unwrap();
                let start = motion.at(Duration::ZERO).unwrap();
                let end = motion.at(DURATION - Duration::from_millis(1)).unwrap();
                assert_eq!(start.fade, 0.);
                assert!(end.fade < 0.01);
                let far = if start.horizontal() { HEIGHT } else { WIDTH };
                for i in 0..=20 {
                    let a = start.extent() * i as f32 / 20.;
                    let (first, last) = (start.edge(a, 0.), end.edge(a, 0.));
                    if start.sign() > 0. {
                        assert!(first < 0. && last > far, "{style:?} {a} {first} {last}");
                    } else {
                        assert!(first > far && last < 0., "{style:?} {a} {first} {last}");
                    }
                }
            }
        }
    }
}
