/// A single opaque canvas reaches the bottom and right edges of the window.
/// The left inset belongs to the sidebar. The divider is inside the inspector.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PaneLayout {
    pub sidebar: f32,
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
        reading.inset = reading.inset.min((self.chat * 0.04).round().max(16.));
        reading
    }

    pub fn new(viewport: f32, ui: &crate::config::UiConfig, expanded: bool) -> Self {
        if expanded && ui.right_panel_visible {
            return Self {
                sidebar: 0.,
                inset: 0.,
                chat: 0.,
                inspector: viewport,
                overlay: false,
            };
        }
        let inset = if ui.sidebar_visible {
            crate::gpui_workspace::GUTTER
        } else {
            0.
        };
        let left_border = if ui.sidebar_visible { 1. } else { 0. };
        let space = viewport - inset - left_border;
        let sidebar = if ui.sidebar_visible {
            ui.sidebar_width
                .clamp(190., 440.)
                .min((space - 380.).max(0.))
        } else {
            0.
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
    fn narrow_conversation_uses_its_own_margins() {
        let mut ui = UiConfig {
            right_panel_visible: true,
            ..Default::default()
        };
        let wide = PaneLayout::new(1440., &ui, false);
        assert_eq!(wide.reading(1440.).inset, 32.);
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
