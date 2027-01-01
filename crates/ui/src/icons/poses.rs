//! Subtle, restrained per-layer hover motion in 24x24 artwork units.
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
            Refresh | History | Settings | Bell => 480,
            Close | Next | Down | Up | Plus | Send | ArrowUp | ArrowDown => 280,
            _ => 360,
        }
    }

    pub(super) fn pose(self, layer: usize, t: f32) -> Pose {
        use Icon::*;
        if t <= 0. || t >= 1. {
            return STILL;
        }
        let lift = pulse(t);
        let wave = |i: usize| pulse((t - i as f32 * 0.16) / 0.68);
        let ease = t * t * (3. - 2. * t);
        let sway = (TAU * t).sin() * (PI * t).sin();
        match (self, layer) {
            (Home, 0) => slide(0., -1.1 * lift),
            (Memory, 1) => dim(0.55 * lift),
            (Settings, 0) => turn(16. * lift),
            (Settings, 1) => grow(0.1 * lift),
            (Shield, 1) => grow(0.14 * lift),
            (Plug, 0) => slide(0., 1.4 * lift),
            (Bell, 0) => turn(12. * (TAU * 1.5 * t).sin() * (1. - t)),
            (Bell, 1) => slide(-1.2 * sway, 0.),
            (Sun, 0) => grow(0.08 * lift),
            (Sun, _) => turn(45. * ease),
            (Moon, _) => turn(-14. * lift),
            (Languages, 0) => slide(0., -0.9 * sway),
            (Languages, 1) => slide(0., 0.9 * sway),
            (History, _) => turn(-360. * ease),
            (Search, _) => grow(0.08 * lift),
            (LeftPanel, 1) => slide(-1.8 * lift, 0.),
            (RightPanel, 1) => slide(1.8 * lift, 0.),
            (Expand, _) => grow(0.1 * lift),
            (Restore, _) => grow(-0.1 * lift),
            (More, i) => slide(0., -1.8 * wave(i)),
            (Chat, _) => slide(0., -1.1 * lift),
            (Tasks, 1) => slide(1.2 * lift, 0.),
            (Server, i @ 1..=2) => dim(0.65 * wave(i - 1)),
            (Diff, 1) => grow(0.08 * lift),
            (Disk, 1) => dim(0.6 * lift),
            (Network, 1) => grow(0.08 * lift),
            (Pulse, _) => grow(0.1 * lift),
            (File, 1) => slide(0., -1. * lift),
            (Folder | FolderOpen, _) => slide(0., -1.1 * lift),
            (Download, 1) => slide(0., 1.8 * lift),
            (Upload, 1) => slide(0., -1.8 * lift),
            (Refresh, _) => turn(180. * ease),
            (Globe, 1) => grow(-0.12 * lift),
            (Journal, 1) => slide(1.1 * lift, 0.),
            (Output, 1) => slide(1.1 * lift, 0.),
            (Terminal, 0) => slide(1.3 * lift, 0.),
            (Terminal, 1) => dim(0.65 * lift),
            (Display, 0) => slide(0., -1. * lift),
            (Workflow, 1) => slide(1.2 * lift, 0.),
            (ContextRing, _) => turn(30. * ease),
            (Pencil, _) | (Compose, 1) => slide(-1.4 * lift, 1.4 * lift),
            (Copy, 1) => slide(1.2 * lift, 1.2 * lift),
            (Paperclip, _) => turn(-10. * lift),
            (Plus, _) => turn(90. * ease),
            (Close, _) => turn(-90. * ease),
            (Send, _) => slide(1.4 * lift, -1.4 * lift),
            (Model | Container, _) => slide(0., -1.1 * lift),
            (Trash, 1) => slide(0., -1.2 * lift),
            (Star | Pin | Sparkles, _) => grow(0.1 * lift),
            (Cut, 1) => grow(0.08 * lift),
            (Paste, 1) => slide(1.4 * lift, 0.),
            (SelectAll, _) => grow(0.08 * lift),
            (Unpin, _) => slide(0., -1.1 * lift),
            (Check, _) => grow(0.12 * lift),
            (Undo | Back, _) => slide(-1.4 * lift, 0.),
            (Redo | Forward | Next, _) => slide(1.4 * lift, 0.),
            (Lock | Info | Database, 1) => slide(0., -1.1 * lift),
            (GitBranch | Cpu, 1) => grow(0.12 * lift),
            (Cluster, i) => slide(0., -1.2 * wave(i)),
            (Clock | CalendarClock, 1) => turn(18. * lift),
            (Tune, 1) => slide(1.4 * lift, 0.),
            (Quote, _) => slide(-1.1 * lift, 0.),
            (SortAscending, 0) | (Up | ArrowUp, _) => slide(0., -1.5 * lift),
            (SortDescending, 0) | (Down | ArrowDown, _) => slide(0., 1.5 * lift),
            (Play | ExternalLink, _) => slide(1. * lift, 0.),
            (RotateCw | Loader, _) => turn(30. * lift),
            (CheckCircle | ShieldAlert | ShieldBan | HelpCircle | AlertTriangle | PlugZap, 1..) => {
                grow(0.09 * lift)
            }
            (Modules | Waypoints | Subagents, i) => slide(0., -wave(i % 3)),
            (Ram | Gpu, 1..=3) => dim(0.35 * wave(layer - 1)),
            (TrendingUp | Deploy | ArrowUpCircle, _) => slide(0., -lift),
            (Download | ArrowDownToLine, _) => slide(0., lift),
            (Rollback, _) => slide(-lift, 0.),
            _ => grow(0.045 * lift),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inner_svg(bytes: &[u8]) -> &str {
        let text = std::str::from_utf8(bytes).unwrap();
        let start = text.find('>').unwrap() + 1;
        text[start..].strip_suffix("</svg>").unwrap()
    }

    #[test]
    fn atelier_masks_are_visible_at_toolbar_size() {
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        for &icon in Icon::ALL {
            let svg = renderer
                .parse_svg(icon.art().full)
                .unwrap_or_else(|e| panic!("{icon:?}: {e}"));
            let image = renderer.render_parsed(&svg, 0.5_f32).unwrap();
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .chunks_exact(4)
                    .any(|px| px[3] != 0),
                "empty icon {icon:?}"
            );
        }
    }

    #[test]
    fn layers_move_and_return_to_the_same_mask() {
        for &icon in Icon::ALL {
            let art = icon.art();
            let full = inner_svg(art.full);
            let mut moved = false;
            for (layer, bytes) in art.layers.iter().enumerate() {
                let fragment = inner_svg(bytes);
                assert!(!fragment.is_empty(), "{icon:?} layer {layer} is empty");
                assert!(
                    full.contains(fragment.trim()),
                    "{icon:?} layer {layer} not in full"
                );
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
