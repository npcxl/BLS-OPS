//! Per-layer movement in artwork units, independent of display scale.
use super::Icon;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale: f32,
    pub alpha: f32,
}

const STILL: Pose = Pose {
    x: 0.,
    y: 0.,
    rotation: 0.,
    scale: 1.,
    alpha: 1.,
};

fn slide(x: f32, y: f32) -> Pose {
    Pose { x, y, ..STILL }
}
fn turn(degrees: f32) -> Pose {
    Pose {
        rotation: degrees.to_radians(),
        ..STILL
    }
}
fn grow(amount: f32) -> Pose {
    Pose {
        scale: 1. + amount,
        ..STILL
    }
}
fn dim(amount: f32) -> Pose {
    Pose {
        alpha: 1. - amount,
        ..STILL
    }
}

/// A smooth excursion with zero velocity at both ends.
fn pulse(t: f32) -> f32 {
    (PI * t.clamp(0., 1.)).sin().powi(2)
}

impl Icon {
    pub(super) fn duration_ms(self) -> u64 {
        use Icon::*;
        match self {
            Globe | Journal | Output | Refresh | Terminal | Bell | Settings | History => 620,
            Chat | More | Network | Tasks | Server | Memory | Pulse => 540,
            Close | Next | Down | Up | Plus | Send | ArrowUp => 320,
            _ => 440,
        }
    }

    pub(super) fn pose(self, layer: usize, t: f32) -> Pose {
        use Icon::*;
        if t <= 0. || t >= 1. {
            return STILL;
        }
        let lift = pulse(t);
        let wave = |i: usize| pulse((t - i as f32 * 0.17) / 0.64);
        let ease = t * t * (3. - 2. * t);
        let sway = (TAU * t).sin() * (PI * t).sin();
        match (self, layer) {
            (Home, 0) => slide(0., -1.6 * lift),
            (Home, 1) => slide(0., -0.6 * lift),
            (Memory, 1 | 2) => dim(0.85 * wave(layer - 1)),
            (Settings, 0) => turn(60. * ease),
            (Settings, 1) => grow(0.18 * lift),
            (Shield, 1) => grow(0.24 * lift),
            (Plug, 0) => slide(0., 2. * lift),
            (Plug, 1) => slide(0., -0.7 * lift),
            (Bell, 0) => turn(19. * (TAU * 2. * t).sin() * (1. - t)),
            (Bell, 1) => slide(-2. * sway, 0.),
            (Sun, 0) => grow(0.12 * lift),
            (Sun, _) => turn(90. * ease),
            (Moon, _) => turn(-23. * lift),
            (Languages, 0) => slide(0., -1.4 * sway),
            (Languages, 1) => slide(0., 1.4 * sway),
            (History, 1) => turn(-360. * ease),
            (Search, _) => Pose {
                x: 1.7 * sway,
                y: -1.5 * lift,
                ..grow(0.06 * lift)
            },
            (LeftPanel, 1) => slide(-2.7 * lift, 0.),
            (RightPanel, 1) => slide(2.7 * lift, 0.),
            (Expand, _) => grow(0.17 * lift),
            (Restore, _) => grow(-0.17 * lift),
            (More, i) => slide(0., -3. * wave(i)),
            (Chat, i @ 1..=3) => slide(0., -2. * wave(i - 1)),
            (Tasks, i @ 1..=2) => slide(1.8 * wave(i - 1), 0.),
            (Server, i @ 1..=2) => slide(5. * wave(i - 1), 0.),
            (Diff, 1) => slide(1.5 * wave(0), 0.),
            (Diff, 2) => slide(-1.5 * wave(1), 0.),
            (Disk, 1) => slide(4. * lift, 0.),
            (Network, i @ 1..=3) => dim(0.70 * wave(i - 1)),
            (Pulse, _) => grow(0.12 * pulse(2. * t) + 0.08 * pulse(2. * t - 1.)),
            (File, 1) => slide(0., -1.5 * lift),
            (Folder, 1) => Pose {
                y: 1.3 * lift,
                ..grow(-0.09 * lift)
            },
            (Download, 1) => slide(0., 2.7 * lift),
            (Upload, 1) => slide(0., -2. * lift),
            (Refresh, _) => turn(360. * ease),
            (Globe, 1) => grow(-0.21 * lift),
            (Journal, 1) => slide(1.6 * lift, 0.),
            (Output, 1) => slide(1.5 * lift, 0.),
            (Terminal, 0) => slide(2. * pulse(t * 1.6), 0.),
            (Terminal, 1) => dim(0.94 * (TAU * t).sin().powi(2)),
            (Display, 0) => slide(0., -1.5 * lift),
            (Workflow, 1) => slide(1.6 * lift, 0.),
            (ContextRing, _) => turn(30. * ease),
            (Pencil, _) | (Compose, 1) => slide(-2.4 * lift, 2.4 * lift),
            (Copy, 1) => slide(1.8 * lift, 1.8 * lift),
            (Paperclip, _) => turn(-17. * lift),
            (Plus, _) => turn(90. * ease),
            (Close, _) => turn(-90. * ease),
            (Send, _) => slide(1.8 * lift, -1.8 * lift),
            (Model, _) => Pose {
                y: -lift,
                ..turn(11. * sway)
            },
            (Trash, 1) => Pose {
                y: -1.2 * lift,
                ..turn(-8. * lift)
            },
            (Star | Pin | Sparkles, _) => Pose {
                rotation: 0.22 * sway,
                ..grow(0.11 * lift)
            },
            (Cut | Paste | SelectAll, 1) => grow(0.12 * lift),
            (Unpin, _) => slide(0., -1.5 * lift),
            (Check, _) => grow(0.15 * lift),
            (Undo, _) => slide(-2. * lift, 0.),
            (Redo, _) => slide(2. * lift, 0.),
            (Back, _) => slide(-2. * lift, 0.),
            (Forward, _) => slide(2. * lift, 0.),
            (Lock | FolderOpen | Git | Info, 1) => slide(0., -1.5 * lift),
            (Clock, 1) => turn(22. * lift),
            (Tune, 1) => slide(2. * lift, 0.),
            (Next, _) => slide(2. * lift, 0.),
            (Quote, _) => slide(-1.5 * lift, 0.),
            (SortAscending, 0) | (Up | ArrowUp, _) => slide(0., -2. * lift),
            (SortDescending, 0) => slide(0., 2. * lift),
            (Down | ArrowDown, _) => slide(0., 2. * lift),
            _ => STILL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_move_and_return_to_the_same_mask() {
        for &icon in Icon::ALL {
            let art = icon.art();
            let mut moved = false;
            for (layer, bytes) in art.layers.iter().enumerate() {
                let path = std::str::from_utf8(bytes)
                    .unwrap()
                    .split("<path")
                    .nth(1)
                    .unwrap()
                    .trim_end_matches("</svg>");
                assert!(std::str::from_utf8(art.full).unwrap().contains(path));
                assert_eq!(icon.pose(layer, 0.), STILL);
                assert_eq!(icon.pose(layer, 1.), STILL);
                for step in 1..100 {
                    let pose = icon.pose(layer, step as f32 / 100.);
                    assert!((0.0..=1.).contains(&pose.alpha));
                    assert!((0.75..=1.25).contains(&pose.scale));
                    assert!(pose.rotation.is_finite() && pose.x.abs() <= 5. && pose.y.abs() <= 5.);
                    moved |= pose != STILL;
                }
            }
            assert!(moved, "{icon:?} has no motion");
        }
    }
}
