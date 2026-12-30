//! The right pane has a per-chat view target. This must never narrow the agent
//! scope, change the permission selector, or update the single-server binding.
use super::*;
use crate::gpui_app::AuxTab;
use crate::gpui_menu::Dropdown;
use gpui::{div, prelude::*, px, AnyElement};
use rust_ops_ui::{icons::Icon, widgets::icon_button};

impl Group {
    pub(crate) fn node_ids(&self) -> impl Iterator<Item = ServerId> + '_ {
        self.members.iter().map(|item| item.0)
    }

    fn panel_member(&self, selected: Option<ServerId>) -> Option<ServerId> {
        // Never jump to another machine on disconnect, deletion or reconnect.
        match selected {
            Some(id) => self.contains(id).then_some(id),
            None => self.node_ids().next(),
        }
    }
}

impl DesktopApp {
    pub(crate) fn panel_server(&self) -> Option<ServerId> {
        let Some(group) = self.cluster() else {
            return self.selected_server;
        };
        group.panel_member(self.workspace.panels.node(self.chat.current_session?))
    }

    pub(crate) fn panel_identity_changed(&self, id: ServerId) -> bool {
        self.cluster().is_some_and(|group| {
            !group.contains(id)
                || matches!(
                    self.server_states.get(&id),
                    Some(Connection::Connected { .. })
                ) && self
                    .access_identity(id)
                    .is_none_or(|key| !group.members.contains(&(id, key)))
        })
    }
    pub(crate) fn panel_status(&self, id: ServerId) -> &'static str {
        let l = self.lang();
        if !self.servers.iter().any(|s| s.id == id) {
            return l.pick("已移除", "Removed");
        }
        if self.panel_identity_changed(id) {
            return l.pick("身份已变更", "Identity changed");
        }
        crate::gpui_server_view::connection_status(self.server_states.get(&id), l, &self.palette())
            .0
    }
    pub(crate) fn panel_connecting(&self) -> bool {
        if self.cluster().is_none() {
            return self.connecting();
        }
        self.panel_server()
            .is_some_and(|id| matches!(self.server_states.get(&id), Some(Connection::Connecting)))
    }
    pub(crate) fn select_panel_node(
        &mut self,
        session: SessionId,
        id: ServerId,
        cx: &mut Context<Self>,
    ) {
        if self.chat.current_session != Some(session)
            || !self.cluster().is_some_and(|g| g.contains(id))
            || !self.servers.iter().any(|s| s.id == id)
        {
            return;
        }
        if self.panel_server() != Some(id) {
            if self.workspace.files.upload.is_some() || self.workspace.files.renaming.is_some() {
                self.notify_error(self.lang().pick(
                    "请先完成或取消上传、重命名，再切换服务器。",
                    "Finish or cancel the upload or rename before switching servers.",
                ));
                return;
            }
            self.workspace.files.clear();
            self.workspace.logs.forget(session);
            self.workspace.logs.clear_filter(cx);
            self.reset_service_filters(cx);
            self.workspace.panels.set_node(session, id);
            self.pending_delete_server = None;
            self.server_error = None;
            self.server_notice = None;
        }
        let tab = if self.node_tab() {
            self.aux_tab
        } else {
            AuxTab::Terminal
        };
        self.show_inspector(tab, cx);
    }
    fn node_tab(&self) -> bool {
        Self::server_tab(self.aux_tab)
    }
    pub(crate) fn server_tab(tab: AuxTab) -> bool {
        matches!(
            tab,
            AuxTab::Terminal
                | AuxTab::Files
                | AuxTab::Server
                | AuxTab::Monitor
                | AuxTab::Services
                | AuxTab::Docker
                | AuxTab::Logs
                | AuxTab::Changes
        )
    }

    pub(crate) fn panel_node_control(
        &self,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<(AnyElement, f32)> {
        let group = self.cluster()?;
        if !self.node_tab() {
            return None;
        }
        let id = self.panel_server()?;
        let index = group.node_ids().position(|s| s == id)?;
        let p = self.palette();
        let status = self.panel_status(id);
        let name = self.node_name(index, id);
        let mut color = crate::gpui_server_view::connection_status(
            self.server_states.get(&id),
            self.lang(),
            &p,
        )
        .1;
        if self.panel_identity_changed(id) {
            color = p.warning;
        }
        let short_name = self
            .servers
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.trim())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("s{}", index + 1));
        let w = if width < 360. { 88. } else { 116. };
        let hint = format!(
            "{name} · {status}\n{}",
            self.lang().pick(
                "切换右侧工具的服务器，不改变对话范围",
                "Switch panel server without changing the chat scope"
            )
        );
        let button = icon_button(&p)
            .id("panel-node")
            .w(px(w))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .bg(p.surface2)
            .border_1()
            .border_color(p.hairline)
            .gap(px(6.))
            .items_center()
            .child(div().flex_none().size(px(6.)).rounded_full().bg(color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .text_size(p.text(12.))
                    .child(short_name),
            )
            .child(Icon::Down.tinted(12., p.fg_muted))
            .aria_label(hint.clone())
            .tooltip(crate::gpui_chrome::hint(&p, &hint));
        Some((
            self.dropdown_button(Dropdown::PanelNode, button, cx)
                .into_any_element(),
            w + 2.,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspector_tabs::OpenPanels;

    #[test]
    fn node_switch_is_scoped_to_one_panel_not_chat_access_or_membership() {
        let (a, b) = (ServerId::new(), ServerId::new());
        let (s, t) = (SessionId::new(), SessionId::new());
        let mut group = Group::new(vec![(a, "A".into()), (b, "B".into())]).unwrap();
        group.set_access(PermissionMode::Full);
        let mut panels = OpenPanels::default();
        panels.show(s, AuxTab::Terminal);
        assert_eq!(group.panel_member(panels.node(s)), Some(a));
        panels.set_node(s, b);
        panels.show(s, AuxTab::Files);
        assert_eq!(group.panel_member(panels.node(s)), Some(b));
        assert_eq!(group.panel_member(panels.node(t)), Some(a));
        assert_eq!(group.panel_member(Some(ServerId::new())), None);
        assert_eq!(group.node_ids().collect::<Vec<_>>(), [a, b]);
        assert_eq!(group.access(), PermissionMode::Full);
        panels.clear(s);
        assert_eq!(panels.node(s), None);
    }
}
