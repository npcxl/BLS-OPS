use super::*;
impl DesktopApp {
    pub(super) fn on_new_chat(&mut self, _: &NewChat, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        self.new_chat(window, cx);
    }

    pub(super) fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.config.ui.sidebar_visible = !self.config.ui.sidebar_visible;
        self.persist_config();
        cx.notify();
    }

    pub(super) fn on_toggle_right_panel(
        &mut self,
        _: &ToggleRightPanel,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.workspace.expanded = false;
        self.config.ui.right_panel_visible = !self.config.ui.right_panel_visible;
        self.refresh_inspector(cx);
        self.persist_config();
        cx.notify();
    }

    pub(super) fn on_open_settings(
        &mut self,
        _: &OpenSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            self.close_settings(_window, cx)
        } else {
            self.open_settings(self.settings_tab, cx);
        }
    }

    pub(super) fn on_open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.open_palette(window, cx);
    }

    pub(super) fn on_focus_composer(
        &mut self,
        _: &FocusComposer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_open && !self.palette_open && self.workspace.picker.is_none() {
            self.return_to_chat(window, cx);
            self.workspace.expanded = false;
            cx.notify();
            self.focus_composer(window, cx);
        }
    }

    pub(super) fn on_show_aux_tasks(
        &mut self,
        _: &ShowAuxTasks,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.show_inspector(AuxTab::Tasks, cx);
    }

    pub(super) fn on_show_aux_server(
        &mut self,
        _: &ShowAuxServer,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.show_inspector(AuxTab::Server, cx);
    }

    pub(super) fn on_show_aux_system(
        &mut self,
        _: &ShowAuxSystem,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.return_to_chat(_window, cx);
        self.show_inspector(AuxTab::System, cx);
    }

    pub(super) fn on_close_modal(
        &mut self,
        _: &CloseModal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.menu.take().is_some() {
            cx.notify();
        } else if self.settings_open {
            self.close_settings(window, cx);
        } else if self.workspace.create_after_save {
            self.cancel_server_form(window, cx);
        } else if self.workspace.picker.is_some() {
            self.close_picker(window, cx);
        } else if self.palette_open {
            self.close_palette(window, cx);
        } else if self.file_dialog_open() {
            self.close_file_dialog(true, cx);
        } else if self.aux_tab == AuxTab::Files
            && self.config.ui.right_panel_visible
            && self.workspace.files.renaming.is_some()
            && self.workspace.native.page.is_none()
        {
            self.cancel_file_rename(window, cx);
        } else if self.workspace.native.page.take().is_some() {
            self.focus_composer(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn decision_keys_enabled(&self) -> bool {
        !self.settings_open
            && !self.file_dialog_open()
            && !self.palette_open
            && !self.workspace.create_after_save
            && self.workspace.picker.is_none()
            && self.workspace.menu.is_none()
            && self.workspace.native.page.is_none()
            && self.workspace.loading.is_none()
            && !self.workspace.expanded
    }

    pub(super) fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_open {
            if self.navigate_picker(event, window, cx) {
                return;
            }
            if event.keystroke.key == "tab"
                && !event.keystroke.modifiers.modified()
                && self.decision_keys_enabled()
                && self
                    .composer
                    .read(cx)
                    .focus_handle_clone()
                    .is_focused(window)
                && (self.pending_approval() || self.pending_question().is_some())
            {
                window.focus_next(cx);
                cx.stop_propagation();
            }
            return;
        }
        self.navigate_palette(event, window, cx);
    }

    pub(super) fn on_resize_drag(
        &mut self,
        event: &gpui::DragMoveEvent<crate::gpui_views::ResizeDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pointer: f32 = event.event.position.x.into();
        let viewport: f32 = window.viewport_size().width.into();
        let side = *event.drag(cx);
        self.resize_pane(side, side.width_at(pointer, viewport), viewport, cx);
    }
}
