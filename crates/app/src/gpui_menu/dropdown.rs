//! Anchor the shared popup to its control instead of the cursor. This keeps the
//! menu in the same place when it is opened with a keyboard or on the chevron.
use super::*;
use gpui::{Bounds, Div, Stateful};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dropdown {
    Workspace,
    PanelNode,
    Access,
}

impl Dropdown {
    pub(super) fn above(self) -> bool {
        self == Self::Access
    }

    fn anchor(self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        if self.above() {
            let mut p = bounds.top_right();
            p.y -= px(5.);
            p
        } else {
            let mut p = bounds.bottom_left();
            p.y += px(5.);
            p
        }
    }
}

impl DesktopApp {
    pub(crate) fn dropdown_open(&self, kind: Dropdown) -> bool {
        self.workspace
            .menu
            .as_ref()
            .is_some_and(|m| m.trigger == Some(kind))
    }

    pub(crate) fn dropdown_button(
        &self,
        kind: Dropdown,
        button: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Div {
        let measured = Rc::new(Cell::new(None));
        let target = measured.clone();
        div()
            .flex()
            .flex_none()
            .min_w(px(0.))
            .on_children_prepainted(move |children, _, _| {
                measured.set(children.first().copied());
            })
            .child(
                button.on_click(cx.listener(move |app, e: &ClickEvent, _, cx| {
                    let at = target
                        .get()
                        .map(|b| kind.anchor(b))
                        .unwrap_or_else(|| e.position());
                    match kind {
                        Dropdown::PanelNode => app.panel_node_menu(at, cx),
                        Dropdown::Workspace => app.workspace_menu_at(at, cx),
                        Dropdown::Access => app.access_menu_at(at, cx),
                    }
                    if let Some(m) = app.workspace.menu.as_mut() {
                        m.trigger = Some(kind);
                    }
                })),
            )
    }

    fn panel_node_menu(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(session) = self.chat.current_session else {
            return;
        };
        let Some(group) = self.cluster() else {
            return;
        };
        let mut menu = Menu::at(point);
        let l = self.lang();
        let current = self.panel_server();
        for (i, id) in group.node_ids().enumerate() {
            let name = self.node_name(i, id);
            let status = self.panel_status(id);
            let available = self.servers.iter().any(|s| s.id == id);
            menu.add(
                Icon::Server,
                format!("{name} · {status}"),
                Hint::Choice(current == Some(id)),
                available,
                move |app, _, cx| app.select_panel_node(session, id, cx),
            );
        }
        menu.separate();
        menu.add(
            Icon::Cluster,
            l.pick("管理集群连接", "Cluster connections"),
            Hint::None,
            true,
            move |app, w, cx| {
                if app.chat.current_session == Some(session) && app.cluster().is_some() {
                    app.open_cluster(true, w, cx)
                }
            },
        );
        self.show_menu(menu, cx);
    }

    pub(crate) fn access_menu_at(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        use crate::gpui_app::SettingsTab;
        use rust_ops_agent::PermissionMode;
        let mut menu = Menu::at(point);
        let l = self.lang();
        let idle = !self.chat.active_in_current();
        if let Some((session, profile)) = self.chat.current_session.zip(self.bound_database()) {
            let on = matches!(
                self.database_access(),
                Some(crate::data_tools::db_chat::Access::On(_))
            );
            for (enable, icon, label) in [
                (false, Icon::WifiOff, l.pick("仅对话", "Chat only")),
                (
                    true,
                    Icon::Database,
                    l.pick("只读查询", "Read-only queries"),
                ),
            ] {
                let profile = profile.clone();
                menu.add(
                    icon,
                    label,
                    Hint::DescribedChoice {
                        checked: enable == on,
                        text: access::database_description(l, enable),
                    },
                    idle,
                    move |a, _, cx| {
                        a.choose_database_access(session, &profile, enable, cx);
                    },
                );
            }
        } else {
            let Some(target) = self.access_target().filter(|_| !self.offline()) else {
                return self.open_settings(SettingsTab::Access, cx);
            };
            for (mode, icon, label) in [
                (
                    PermissionMode::ReadOnly,
                    Icon::ShieldBan,
                    l.pick("只读", "Read only"),
                ),
                (
                    PermissionMode::Ask,
                    Icon::ShieldAlert,
                    l.pick("按需确认", "Ask"),
                ),
                (
                    PermissionMode::Full,
                    Icon::Unlock,
                    l.pick("完全访问", "Full access"),
                ),
            ] {
                menu.add(
                    icon,
                    label,
                    Hint::DescribedChoice {
                        checked: self.access() == mode,
                        text: access::server_description(l, mode, self.requires_review()),
                    },
                    idle,
                    move |a, _, cx| a.choose_access(target, mode, cx),
                );
            }
        }
        menu.separate();
        menu.add(
            Icon::Tune,
            l.pick("权限设置", "Access settings"),
            Hint::None,
            true,
            |a, _, cx| a.open_settings(SettingsTab::Access, cx),
        );
        self.show_menu(menu, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn dropdowns_follow_control_edges_and_stay_in_the_chat_column() {
        let bounds = Bounds::new(point(px(400.), px(600.)), size(px(86.), px(28.)));
        assert_eq!(
            Dropdown::Workspace.anchor(bounds),
            point(px(400.), px(633.))
        );
        let mut menu = Menu::at(Dropdown::Access.anchor(bounds));
        menu.trigger = Some(Dropdown::Access);
        assert_eq!(menu.position(px(348.), None), point(px(138.), px(595.)));
        assert_eq!(menu.position(px(348.), Some(px(480.))).x, px(124.));
        assert_eq!(menu.position(px(520.), None).x, px(6.));
    }
}
