use super::*;
impl DesktopApp {
    pub(super) fn subscribe_inputs(&mut self, cx: &mut Context<Self>) {
        self.subscribe_paste(cx);
        cx.subscribe(&self.composer, |a, input, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Changed) {
                let q = input.read(cx).completion();
                let active = q.is_some();
                let entering = q == Some("@") && !a.workspace.work.suggesting;
                let work = &mut a.workspace.work;
                if active || work.suggesting {
                    work.suggesting = active;
                    work.cursor = 0;
                    work.dismissed = None;
                    cx.notify();
                }
                if entering {
                    a.load_memories(cx);
                    a.load_connections(cx);
                }
            }
        })
        .detach();
        cx.subscribe(
            &self.workspace.input,
            |this, _, event: &TextInputEvent, cx| {
                if this.workspace.picker.is_none() {
                    return;
                }
                if matches!(event, TextInputEvent::Changed) {
                    this.workspace.picker_nav = Default::default();
                }
                if matches!(event, TextInputEvent::Submit) {
                    cx.dispatch_action(&SubmitInput);
                }
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &self.composer,
            |a, _, _: &rust_ops_ui::text_area::Supplement, cx| {
                if a.chat.active_in_current()
                    && !a.settings_open
                    && a.workspace.menu.is_none()
                    && a.workspace.picker.is_none()
                {
                    a.queue_chat_prepared(true, cx);
                }
            },
        )
        .detach();
        cx.subscribe(
            &self.composer,
            |this, input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => cx.dispatch_action(&SubmitInput),
                TextInputEvent::Changed => {
                    let input = input.read(cx);
                    let long = rust_ops_ai::message_file::over_limit(&input.text());
                    if this.workspace.native.health.has_pending_send()
                        || this.workspace.has_draft == input.is_empty()
                        || input.materials().len() != this.workspace.material_count
                        || this.workspace.long_draft != long
                    {
                        this.workspace.long_draft = long;
                        this.workspace.material_count = input.materials().len();
                        this.workspace.has_draft = !input.is_empty();
                        cx.notify();
                    }
                }
            },
        )
        .detach();
        cx.subscribe(
            &self.settings_search,
            |_, _, event: &TextInputEvent, cx| match event {
                TextInputEvent::Submit => cx.dispatch_action(&SubmitInput),
                TextInputEvent::Changed => cx.notify(),
            },
        )
        .detach();
        cx.subscribe(
            &self.workspace.native.opskey.input,
            |a, _, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Submit)
                    && a.settings_open
                    && a.settings_tab == SettingsTab::OpsKey
                {
                    a.add_opskey(cx);
                }
            },
        )
        .detach();
        for input in [
            &self.form_name,
            &self.form_base_url,
            &self.form_model,
            &self.form_api_key,
        ] {
            cx.subscribe(input, |_this, _input, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Submit) {
                    cx.dispatch_action(&SubmitInput);
                }
            })
            .detach();
        }
        cx.subscribe(
            &self.palette_input,
            |this, input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Changed => {
                    this.palette_query = input.read(cx).text();
                    this.search_messages(cx);
                    this.palette_selected = 0;
                    this.palette_scroll = gpui::UniformListScrollHandle::new();
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    cx.dispatch_action(&SubmitInput);
                }
            },
        )
        .detach();
    }

    pub(super) fn on_submit_input(
        &mut self,
        _: &SubmitInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            if self
                .settings_search
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
            {
                if let Some(tab) =
                    crate::preferences::first_match(&self.settings_search.read(cx).text())
                {
                    window.focus(&self.settings_focus, cx);
                    self.select_management_tab(tab, cx);
                }
                return;
            }
            if self.settings_tab == SettingsTab::Model
                && [
                    &self.form_name,
                    &self.form_base_url,
                    &self.form_model,
                    &self.form_api_key,
                ]
                .iter()
                .any(|input| input.read(cx).focus_handle_clone().is_focused(window))
            {
                self.save_provider(window, cx)
            }
            return;
        }
        if let Some(mode) = self.workspace.picker {
            self.handle_picker_enter(mode, window, cx);
        } else if self.palette_open {
            self.confirm_palette(window, cx);
        } else if self.workspace.native.page.is_some() {
            // Task editing requires an explicit action in the task form.
        } else if self.aux_tab == AuxTab::Launcher
            && self.config.ui.right_panel_visible
            && self
                .workspace
                .native
                .launch_query
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.submit_launcher(window, cx);
        } else if self.aux_tab == AuxTab::Browser
            && self
                .workspace
                .native
                .browser
                .address
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.browse(window, cx);
        } else if self.server_form_visible
            && !self
                .composer
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.save_server_form(window, cx);
        } else if self.workspace.native.page.is_none()
            && self
                .composer
                .read(cx)
                .focus_handle_clone()
                .is_focused(window)
        {
            self.send_message(window, cx);
        }
    }
}
