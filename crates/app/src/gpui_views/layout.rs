/// A single opaque canvas reaches the bottom and right edges of the window.
/// The left inset belongs to the sidebar. The divider is inside the inspector.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PaneLayout {
    pub sidebar: f32,
    /// Width when open, also used as the reference while collapsing.
    pub sidebar_extent: f32,
    pub inset: f32,
    pub chat: f32,
    pub inspector: f32,
    pub overlay: bool,
}

impl PaneLayout {
    /// Adapt the page margins to the conversation itself. A wide window can
    /// still have a small chat when the inspector is dragged across it.
    pub fn reading(self, viewport: f32) -> crate::gpui_workspace::Reading {
        let mut reading = crate::gpui_workspace::Reading::new(viewport);
        reading.inset = reading
            .inset
            .min((16. + (self.chat - 420.).max(0.) * 0.09).round());
        reading
    }

    pub fn sidebar_reveal(self, animated_width: f32) -> f32 {
        if self.sidebar_extent <= 1. || animated_width <= 1. {
            return 0.;
        }
        (animated_width / self.sidebar_extent).clamp(0., 1.)
    }

    pub fn new(viewport: f32, ui: &crate::config::UiConfig, expanded: bool) -> Self {
        if expanded && ui.right_panel_visible {
            return Self {
                sidebar: 0.,
                sidebar_extent: 0.,
                inset: 0.,
                chat: 0.,
                inspector: viewport,
                overlay: false,
            };
        }
        let gutter = crate::gpui_workspace::GUTTER;
        let open_space = viewport - gutter - 1.; // sidebar divider
        let sidebar_extent = ui
            .sidebar_width
            .clamp(190., 440.)
            .min((open_space - 380.).max(0.));
        let (inset, sidebar, space) = if ui.sidebar_visible {
            (gutter, sidebar_extent, open_space)
        } else {
            (0., 0., viewport)
        };
        let available = (space - sidebar).max(0.);
        // Reserve a readable line and room for the composer controls. Below
        // this point the existing inspector overlay keeps its own close target.
        // Never write a temporary window constraint back to the saved widths.
        let chat_min = (420. * ui.font_scale.clamp(1., 1.25)).round();
        let overlay = ui.right_panel_visible && available < chat_min + 300.;
        let inspector = if ui.right_panel_visible {
            let room = available - if overlay { 80. } else { chat_min };
            ui.right_panel_width
                .round()
                .clamp(300., room.max(300.))
                .min(available)
        } else {
            0.
        };
        let chat = if overlay {
            available
        } else {
            available - inspector
        };
        Self {
            sidebar,
            sidebar_extent,
            inset,
            chat,
            inspector,
            overlay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PaneLayout;
    use crate::config::UiConfig;

    #[test]
    fn sidebar_and_wordmark_follow_the_same_width_in_both_directions() {
        for viewport in [1440., 690.] {
            let mut ui = UiConfig {
                sidebar_visible: true,
                sidebar_width: 440.,
                ..Default::default()
            };
            let open = PaneLayout::new(viewport, &ui, false);
            ui.sidebar_visible = false;
            let closed = PaneLayout::new(viewport, &ui, false);
            assert_eq!(closed.sidebar, 0.);
            assert_eq!(closed.sidebar_extent, open.sidebar);
            for progress in [0., 0.25, 0.75, 0.5, 1.] {
                let width = open.sidebar * progress;
                assert_eq!(open.sidebar_reveal(width), progress);
                assert_eq!(closed.sidebar_reveal(width), progress);
            }
            assert_eq!(open.sidebar_reveal(open.sidebar + 2.), 1.);
            assert_eq!(closed.sidebar_reveal(1.), 0.);
        }
    }

    #[test]
    fn narrow_conversation_uses_its_own_margins() {
        let mut ui = UiConfig {
            right_panel_visible: true,
            ..Default::default()
        };
        let wide = PaneLayout::new(1440., &ui, false);
        assert!(wide.reading(1440.).inset > 32.);
        ui.right_panel_width = 900.;
        let narrow = PaneLayout::new(1440., &ui, false);
        let reading = narrow.reading(1440.);
        assert!(reading.inset < 20.);
        assert_eq!(reading.inner(narrow.chat) + 2. * reading.inset, narrow.chat);
    }

    #[test]
    fn split_preserves_preference_after_resize_and_scales_with_text() {
        for scale in [0.85, 1., 1.15, 1.35] {
            let ui = UiConfig {
                sidebar_visible: true,
                right_panel_visible: true,
                right_panel_width: 454.,
                font_scale: scale,
                ..Default::default()
            };
            for width in [1440., 1280., 1024., 980., 1440.] {
                let layout = PaneLayout::new(width, &ui, false);
                assert!(layout.chat >= (420. * scale.clamp(1., 1.25)).round());
                assert!((300.0..=454.0).contains(&layout.inspector));
                if width == 1440. {
                    assert_eq!(layout.inspector, 454.);
                    assert!(!layout.overlay);
                }
            }
        }
    }
}
