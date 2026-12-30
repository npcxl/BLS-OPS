//! A flyout owns its selection and scroll position. Leaf actions still use the
//! original command handlers after both menu surfaces have been dismissed.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Branch {
    Theme,
    Language,
    Spaces,
}

#[derive(Clone)]
pub(super) enum Action {
    Run(Handler),
    Branch(Branch),
}

impl Menu {
    pub(super) fn branch(&mut self, icon: Icon, label: &'static str, branch: Branch) {
        self.items.push(Item {
            icon,
            label: label.into(),
            hint: Hint::Next,
            enabled: true,
            divider_after: false,
            action: Action::Branch(branch),
        })
    }

    pub(super) fn target_mut(&mut self, nested: bool) -> Option<&mut Self> {
        if nested {
            self.child.as_mut().map(|(_, menu)| menu.as_mut())
        } else {
            Some(self)
        }
    }

    fn open_child(&mut self, index: usize, mut child: Menu, keyboard: Option<Point<Pixels>>) {
        self.selected = None;
        self.keyboard_at = None;
        if let Some(position) = keyboard {
            child.keyboard_at = Some(position);
            child.navigate(true);
        }
        self.child = Some((index, Box::new(child)));
    }

    pub(super) fn close_child(&mut self, position: Point<Pixels>) {
        if let Some((index, _)) = self.child.take() {
            self.selected = Some(index);
            self.keyboard_at = Some(position);
            self.scroll.scroll_to_item(index);
        }
    }
}

impl DesktopApp {
    pub(super) fn menu_select(
        &mut self,
        index: usize,
        nested: bool,
        keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.workspace.menu.as_mut() else {
            return;
        };
        let Some(item) = root
            .target_mut(nested)
            .and_then(|m| m.items.get(index))
            .filter(|i| i.enabled)
        else {
            return;
        };
        match item.action.clone() {
            Action::Run(handler) => {
                self.workspace.menu = None;
                handler(self, w, cx);
            }
            Action::Branch(kind) => {
                if root.child.as_ref().is_some_and(|(i, _)| *i == index) {
                    if keyboard {
                        root.child = None;
                    }
                } else {
                    let child = self.branch_menu(kind, cx);
                    if let Some(root) = self.workspace.menu.as_mut() {
                        root.open_child(index, child, keyboard.then(|| w.mouse_position()));
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn menu_hover(&mut self, index: usize, nested: bool, cx: &mut Context<Self>) {
        if nested {
            return;
        }
        let action = {
            let Some(root) = self.workspace.menu.as_ref() else {
                return;
            };
            if root.keyboard_at.is_some() {
                return;
            }
            let Some(item) = root.items.get(index).filter(|i| i.enabled) else {
                return;
            };
            match &item.action {
                Action::Branch(kind) => {
                    if root.child.as_ref().is_some_and(|(i, _)| *i == index) {
                        return;
                    }
                    Some(*kind)
                }
                Action::Run(_) => {
                    if root.child.is_none() {
                        return;
                    }
                    None
                }
            }
        };
        match action {
            Some(kind) => {
                let child = self.branch_menu(kind, cx);
                if let Some(root) = self.workspace.menu.as_mut() {
                    root.open_child(index, child, None);
                }
            }
            None => {
                if let Some(root) = self.workspace.menu.as_mut() {
                    root.child = None;
                }
            }
        }
        cx.notify();
    }

    fn branch_menu(&self, kind: Branch, cx: &mut Context<Self>) -> Menu {
        match kind {
            Branch::Spaces => self.spaces_menu(cx),
            Branch::Theme | Branch::Language => {
                self.appearance_menu(matches!(kind, Branch::Language))
            }
        }
    }

    fn spaces_menu(&self, cx: &mut Context<Self>) -> Menu {
        let l = self.lang();
        let mut menu = Menu::at(Point::default());
        menu.add(
            Icon::Settings,
            l.pick("新建或管理工作区…", "Create or manage workspaces…"),
            Hint::None,
            true,
            |app, w, cx| app.open_picker(Picker::Spaces, w, cx),
        );
        // Dropping the flyout cancels the callback. Loading a list never
        // switches workspace, opens a picker or resets its editable draft.
        let store = self.store.clone();
        let rows = cx.background_spawn(async move { store.workspaces() });
        menu.load = Some(cx.spawn(async move |weak, cx| {
            let rows = rows.await;
            let _ = weak.update(cx, |app, cx| {
                let rows = match rows {
                    Ok(rows) => rows,
                    Err(e) => return app.notify_error(e.to_string()),
                };
                let Some((_, child)) = app.workspace.menu.as_mut().and_then(|m| m.child.as_mut())
                else {
                    return;
                };
                if !rows.is_empty() {
                    child.separate();
                }
                for row in rows {
                    let id = row.id;
                    child.add(
                        Icon::Folder,
                        crate::display::workspace_name(l, &row.name),
                        Hint::Choice(app.chat.workspace_id == Some(id)),
                        true,
                        move |app, w, cx| app.switch_space_from_menu(id, w, cx),
                    );
                }
                cx.notify();
            });
        }));
        menu
    }

    fn appearance_menu(&self, language: bool) -> Menu {
        use rust_ops_ui::theme::{Language, ThemeMode};
        let l = self.lang();
        let mut menu = Menu::at(Point::default());
        if language {
            for (value, label) in [(Language::Zh, "简体中文"), (Language::En, "English")] {
                menu.add(
                    Icon::Languages,
                    label,
                    Hint::Choice(l == value),
                    true,
                    move |a, w, cx| a.execute_command(CommandAction::SetLanguage(value), w, cx),
                );
            }
        } else {
            for (value, icon, label) in [
                (
                    ThemeMode::System,
                    Icon::Display,
                    l.pick("跟随系统", "System"),
                ),
                (ThemeMode::Light, Icon::Sun, l.pick("浅色", "Light")),
                (ThemeMode::Dark, Icon::Moon, l.pick("深色", "Dark")),
            ] {
                menu.add(
                    icon,
                    label,
                    Hint::Choice(self.config.ui.theme == value),
                    true,
                    move |a, w, cx| a.execute_command(CommandAction::SetTheme(value), w, cx),
                );
            }
        }
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Menu {
        let mut m = Menu::at(Point::default());
        for label in ["System", "Light", "Dark"] {
            m.add(
                Icon::Display,
                label,
                Hint::Choice(false),
                true,
                |_, _, _| panic!("navigation must not apply a choice"),
            );
        }
        m
    }

    #[test]
    fn child_navigation_leaves_the_parent_and_returns_to_the_opening_row() {
        let at = gpui::point(px(20.), px(120.));
        let mut parent = Menu::at(at);
        parent.branch(Icon::Display, "Theme", Branch::Theme);
        parent.branch(Icon::Languages, "Language", Branch::Language);
        parent.open_child(0, choices(), Some(at));
        let child = parent.target_mut(true).unwrap();
        assert_eq!(child.selected, Some(0));
        child.navigate(false);
        assert_eq!(child.selected, Some(2));
        parent.close_child(at);
        assert!(parent.child.is_none());
        assert_eq!(parent.selected, Some(0));
        parent.navigate(true);
        assert_eq!(parent.selected, Some(1));
        assert_eq!(parent.point, at);
    }

    #[test]
    fn switching_branches_replaces_only_the_flyout() {
        let mut parent = Menu::at(Point::default());
        parent.trigger = Some(Dropdown::Workspace);
        parent.branch(Icon::Display, "Theme", Branch::Theme);
        parent.branch(Icon::Languages, "Language", Branch::Language);
        parent.open_child(0, choices(), None);
        parent.target_mut(true).unwrap().navigate(true);
        parent.open_child(1, choices(), None);
        assert_eq!(parent.items.len(), 2);
        assert!(parent.trigger == Some(Dropdown::Workspace));
        assert_eq!(parent.child.as_ref().unwrap().0, 1);
        assert_eq!(parent.target_mut(true).unwrap().selected, None);
    }
}
