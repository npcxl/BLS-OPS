//! Single row of opened panels and tools. A tab is a view, never an SSH session.
use crate::gpui_app::{AuxTab, DesktopApp};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context};
use rust_ops_common::ids::SessionId;
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    widgets::icon_button,
};
use std::collections::HashMap;

#[derive(Default)]
struct Tabs {
    // Keep buttons stationary while still returning to the most recent panel on close.
    order: Vec<AuxTab>,
    recent: Vec<AuxTab>,
}

#[derive(Default)]
pub(crate) struct OpenPanels(HashMap<SessionId, Tabs>);

impl OpenPanels {
    pub fn show(&mut self, id: SessionId, tab: AuxTab) {
        let tabs = self.0.entry(id).or_default();
        if !tabs.order.contains(&tab) {
            tabs.order.push(tab);
        }
        tabs.recent.retain(|v| *v != tab);
        tabs.recent.push(tab);
    }

    pub fn clear(&mut self, id: SessionId) {
        self.0.remove(&id);
    }

    pub fn last(&self, id: SessionId) -> Option<AuxTab> {
        self.0.get(&id)?.recent.last().copied()
    }

    fn close(&mut self, id: SessionId, tab: AuxTab) -> Option<AuxTab> {
        let tabs = self.0.get_mut(&id)?;
        tabs.order.retain(|v| *v != tab);
        tabs.recent.retain(|v| *v != tab);
        tabs.recent.last().copied()
    }

    fn visible(&self, id: Option<SessionId>, active: AuxTab, capacity: usize) -> Vec<AuxTab> {
        let Some(tabs) = id.and_then(|id| self.0.get(&id)) else {
            return vec![active];
        };
        let mut chosen = vec![active];
        chosen.extend(
            tabs.recent
                .iter()
                .rev()
                .copied()
                .filter(|v| *v != active)
                .take(capacity.saturating_sub(1)),
        );
        chosen.sort_by_key(|t| tabs.order.iter().position(|v| v == t).unwrap_or(usize::MAX));
        chosen
    }
}

impl DesktopApp {
    pub(crate) fn workspace_tabs(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let session = self.chat.current_session;
        let space = (width - 98.).max(0.);
        let capacity = (space / (115. * p.scale)).clamp(1., 3.) as usize;
        let visible = self
            .workspace
            .panels
            .visible(session, self.aux_tab, capacity);
        let tab_width = (space / visible.len() as f32).min(130. * p.scale);
        let shortcuts = ((space - tab_width * visible.len() as f32) / 28.).max(0.) as usize;
        let mut bar = div()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .gap(px(2.));
        for &tab in &visible {
            let selected = tab == self.aux_tab;
            let (icon, label) = tab.presentation(l);
            let (icon, label) = if tab == AuxTab::Services && self.selected_service().is_some() {
                (Icon::Server, l.pick("服务详情", "Service details"))
            } else {
                (icon, label)
            };
            bar = bar.child(
                div()
                    .id(format!("panel-tab-{tab:?}"))
                    .min_w(px(0.))
                    .max_w(px(tab_width))
                    .flex()
                    .items_center()
                    .h(px(36.))
                    .relative()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .gap(px(5.))
                    .pl(px(8.))
                    .pr(px(if selected { 3. } else { 8. }))
                    .text_size(p.text(13.))
                    .text_color(if selected { p.fg } else { p.fg_muted })
                    .when(selected, |b| {
                        b.child(
                            div()
                                .absolute()
                                .left(px(8.))
                                .right(px(8.))
                                .bottom(px(-4.))
                                .h(px(3.))
                                .rounded_full()
                                .bg(p.accent),
                        )
                    })
                    .hover(move |b| b.bg(p.hover))
                    .tooltip(crate::gpui_chrome::hint(&p, label))
                    .motion_icon(icon, 14., p.nav_icon(selected))
                    .child(div().min_w(px(0.)).truncate().child(label))
                    .when(selected, |b| {
                        b.child(
                            icon_button(&p)
                                .id("close-active-tab")
                                .flex_none()
                                .px(px(4.))
                                .aria_label(l.pick("关闭当前标签", "Close current tab"))
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    l.pick("关闭当前标签", "Close current tab"),
                                ))
                                .motion_icon(Icon::Close, 11., p.icon())
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    if session != a.chat.current_session || tab != a.aux_tab {
                                        return;
                                    }
                                    if let Some(id) = session {
                                        if tab == AuxTab::Services {
                                            a.reset_service_filters(cx);
                                        }
                                        if tab == AuxTab::Logs {
                                            a.workspace.logs.forget(id);
                                        }
                                        if let Some(next) = a.workspace.panels.close(id, tab) {
                                            a.show_inspector(next, cx);
                                            return;
                                        }
                                    }
                                    a.workspace.expanded = false;
                                    a.config.ui.right_panel_visible = false;
                                    a.persist_config();
                                    cx.notify();
                                })),
                        )
                    })
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, _, cx| a.show_inspector(tab, cx)),
                    ),
            );
        }
        bar = bar
            .child(
                icon_button(&p)
                    .id("pane-menu")
                    .flex_none()
                    .px(px(5.))
                    .motion_icon(Icon::Plus, 15., p.icon())
                    .aria_label(l.pick("打开工具", "Open tool"))
                    .tooltip(crate::gpui_chrome::hint(
                        &p,
                        l.pick("打开工具", "Open tool"),
                    ))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.workspace_menu_at(w.mouse_position(), cx)
                    })),
            )
            .child(div().flex_1());
        for tab in [
            AuxTab::Files,
            AuxTab::Terminal,
            AuxTab::Monitor,
            AuxTab::Services,
        ]
        .into_iter()
        .filter(|t| !visible.contains(t))
        .take(shortcuts.min(3))
        {
            let (icon, label) = tab.presentation(l);
            let (icon, label) = if tab == AuxTab::Services && self.selected_service().is_some() {
                (Icon::Server, l.pick("服务详情", "Service details"))
            } else {
                (icon, label)
            };
            bar = bar.child(
                icon_button(&p)
                    .id(format!("shortcut-{tab:?}"))
                    .flex_none()
                    .px(px(5.))
                    .tooltip(crate::gpui_chrome::hint(&p, label))
                    .aria_label(label)
                    .motion_icon(icon, 14., p.icon())
                    .on_click(
                        cx.listener(move |a, _: &ClickEvent, _, cx| a.show_inspector(tab, cx)),
                    ),
            );
        }
        bar.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AuxTab::*;
    #[test]
    fn opened_panels_follow_the_chat_and_keep_the_active_view_at_narrow_widths() {
        let mut panels = OpenPanels::default();
        let (a, b) = (SessionId::new(), SessionId::new());
        for tab in [Files, Terminal, Monitor, Files] {
            panels.show(a, tab);
        }
        panels.show(b, Sql);
        assert_eq!(panels.visible(Some(a), Files, 1), [Files]);
        assert_eq!(
            panels.visible(Some(a), Files, 3),
            [Files, Terminal, Monitor]
        );
        assert_eq!(panels.visible(Some(a), Files, 2), [Files, Monitor]);
        assert_eq!(panels.close(a, Files), Some(Monitor));
        assert_eq!(panels.last(b), Some(Sql));
        panels.clear(a);
        assert_eq!(panels.last(a), None);
        assert_eq!(panels.close(b, Sql), None);
    }
}
