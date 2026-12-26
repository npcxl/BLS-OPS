use super::*;
impl Render for DesktopApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let palette = self.palette();
        let language = self.config.ui.language;
        if self.applied_dark != Some(palette.dark) {
            use gpui_kit::component::{Theme, ThemeMode};
            Theme::change(
                if palette.dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                Some(window),
                cx,
            );
        }
        if self.applied_dark != Some(palette.dark) || self.applied_scale != Some(palette.scale) {
            self.workspace.memory.apply_theme(&palette, cx);
            self.applied_dark = Some(palette.dark);
            self.applied_scale = Some(palette.scale);
            let color = palette.fg.into();
            for input in [
                &self.workspace.input,
                &self.settings_search,
                &self.workspace.native.git.path,
                &self.workspace.native.git.repo,
                &self.workspace.native.browser.address,
                &self.workspace.native.jobs.name,
                &self.workspace.native.jobs.every,
                &self.workspace.native.jobs.delay,
                &self.workspace.native.jobs.src,
                &self.workspace.native.jobs.dst,
                &self.workspace.native.jobs.prompt,
                &self.workspace.mcp.setup.name,
                &self.workspace.mcp.setup.address,
                &self.workspace.mcp.setup.args,
                &self.workspace.service_query,
                &self.workspace.card_query,
                &self.workspace.memory.title,
                &self.workspace.mcp.query,
                &self.workspace.logs.input,
                &self.workspace.transfers.query,
                &self.workspace.transfers.rename,
                &self.form_server_name,
                &self.form_server_group,
                &self.form_server_tags,
                &self.form_server_host,
                &self.form_server_port,
                &self.form_server_username,
                &self.form_server_password,
                &self.form_server_passphrase,
                &self.form_name,
                &self.form_base_url,
                &self.form_model,
                &self.form_api_key,
            ] {
                input.update(cx, |input, cx| {
                    input.set_color(color, cx);
                    input.set_font_size(palette.text(13.), cx);
                });
            }
            if let Some(db) = &self.workspace.native.data.sql.form {
                for field in [&db.host, &db.port, &db.db, &db.user, &db.password] {
                    field.update(cx, |i, cx| {
                        i.set_color(color, cx);
                        i.set_font_size(palette.text(13.), cx);
                    });
                }
            }
            self.composer.update(cx, |input, cx| {
                input.set_color(color, cx);
                input.set_font_size(palette.text(15.), cx);
            });
            self.palette_input.update(cx, |input, cx| {
                input.set_color(color, cx);
                input.set_font_size(palette.text(14.), cx);
            });
        }
        if self.applied_language != Some(language) {
            self.applied_language = Some(language);
            self.settings_search.update(cx, |i, cx| {
                i.set_placeholder(language.pick("搜索设置", "Find settings"), cx)
            });
            self.workspace.mcp.query.update(cx, |i, cx| {
                i.set_placeholder(language.pick("搜索 MCP 市场…", "Search MCP registry…"), cx)
            });
            self.workspace.memory.text.update(cx, |i, cx| {
                i.set_placeholder(
                    language.pick("输入希望保留的内容…", "What would you like to remember?"),
                    cx,
                )
            });
            self.workspace.transfers.query.update(cx, |input, cx| {
                input.set_placeholder(language.pick("筛选当前目录…", "Filter this folder…"), cx)
            });
            self.workspace.transfers.rename.update(cx, |input, cx| {
                input.set_placeholder(language.pick("可选 · 新文件名", "Optional new name"), cx)
            });
            self.workspace.card_query.update(cx, |input, cx| {
                input.set_placeholder(
                    language.pick("筛选名称、类型或状态…", "Filter by name, type or status…"),
                    cx,
                )
            });
            self.workspace.service_query.update(cx, |input, cx| {
                input.set_placeholder(
                    language.pick("搜索服务、状态或标识…", "Search name, status or ID…"),
                    cx,
                )
            });
            self.workspace.logs.input.update(cx, |input, cx| {
                input.set_placeholder(
                    language.pick("筛选日志或来源…", "Filter logs or sources…"),
                    cx,
                )
            });
            self.composer.update(cx, |input, cx| {
                input.set_placeholder(
                    language.pick(
                        "描述要做什么，或把文件拖到这里",
                        "Describe a task or drop files here",
                    ),
                    cx,
                )
            });
            self.palette_input.update(cx, |input, cx| {
                input.set_placeholder(
                    language.pick(
                        "搜索命令、会话或服务器…",
                        "Search commands, chats or servers…",
                    ),
                    cx,
                )
            });
        }

        self.sync_native(window, cx);
        let viewport_width: f32 = window.viewport_size().width.into();
        let (sidebar_width, right_width) =
            crate::gpui_views::panel_widths(viewport_width, &self.config.ui);
        let expanded = self.workspace.expanded && self.config.ui.right_panel_visible;
        let work_width = viewport_width - crate::gpui_workspace::FRAME_WIDTH;
        let center_width = work_width - sidebar_width - right_width;
        let height: f32 = window.viewport_size().height.into();
        let max_card = if self.chat.messages.is_empty() {
            crate::gpui_chat::WELCOME_WIDTH
        } else {
            crate::gpui_chat::CHAT_MAX_WIDTH
        };
        let card_width = (center_width
            - if self.chat.messages.is_empty() {
                48.
            } else {
                62.
            })
        .clamp(200.0, max_card);
        let wrap_width = (card_width - 28.0).max(120.0);
        self.composer
            .update(cx, |input, cx| input.set_wrap_width(px(wrap_width), cx));

        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(palette.app)
            .text_color(palette.fg)
            .font(rust_ops_ui::theme::ui_font())
            .text_size(palette.text(13.))
            .on_action(cx.listener(Self::on_new_chat))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_right_panel))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_focus_composer))
            .on_action(cx.listener(Self::on_show_aux_tasks))
            .on_action(cx.listener(Self::on_show_aux_server))
            .on_action(cx.listener(Self::on_show_aux_system))
            .on_action(cx.listener(Self::on_close_modal))
            .on_action(cx.listener(Self::on_submit_input))
            .on_key_down(cx.listener(Self::on_root_key_down))
            .on_drag_move::<crate::gpui_views::ResizeDrag>(cx.listener(Self::on_resize_drag));

        let surface = || {
            div()
                .min_w(px(0.))
                .flex_1()
                .h_full()
                .flex()
                .bg(palette.content)
                .rounded(px(12.))
                .border_1()
                .border_color(palette.hairline)
                .overflow_hidden()
        };
        let work = div()
            .flex_1()
            .min_w(px(0.))
            .m(px(crate::gpui_workspace::GUTTER))
            .rounded(px(12.))
            .overflow_hidden()
            .bg(palette.app)
            .flex()
            .map(|el| {
                if self.workspace.picker == Some(Picker::NewTask) {
                    el.child(self.render_task_page(cx))
                } else if self.workspace.native.page.is_some() {
                    el.child(self.render_sidebar(sidebar_width, cx))
                        .child(surface().child(self.render_operations(cx)))
                } else {
                    el.when(!expanded, |el| {
                        el.child(self.render_sidebar(sidebar_width, cx))
                            .child(surface().child(self.render_center(center_width, height, cx)))
                    })
                    .child(
                        self.render_right_panel(
                            if expanded { work_width } else { right_width },
                            cx,
                        ),
                    )
                }
            });
        let body = div().flex().flex_1().min_h(px(0.)).w_full().child(work);
        let root = root
            .child(gpui_kit::base::TextSelectionLayer)
            .child(self.render_topbar(
                if self.workspace.picker == Some(Picker::NewTask) {
                    240.
                } else if expanded {
                    0.
                } else {
                    sidebar_width
                },
                window,
                cx,
            ));
        let mut body = body.relative();
        if let Some(mode) = self.workspace.picker.filter(|m| *m != Picker::NewTask) {
            body = body.child(self.render_picker(mode, cx));
        }
        if self.palette_open {
            body = body.child(self.render_palette(cx));
        }
        let mut root = root.child(body);
        if self.settings_open {
            if self.settings_pending_focus {
                // A model picker or the command palette can disappear while opening settings.
                let closing_picker = self.workspace.picker.is_none()
                    && self
                        .workspace
                        .input
                        .read(cx)
                        .focus_handle_clone()
                        .is_focused(window);
                let closing_palette = self
                    .palette_input
                    .read(cx)
                    .focus_handle_clone()
                    .is_focused(window);
                self.settings_restore = if closing_picker || closing_palette {
                    None
                } else {
                    window.focused(cx)
                };
                window.focus(&self.settings_focus, cx);
                self.settings_pending_focus = false;
            }
            root = root.child(self.render_settings(viewport_width, height, cx));
        }
        root.when_some(self.notice_banner(cx), |el, notice| el.child(notice))
            .when_some(self.render_menu(cx), |el, menu| el.child(menu))
    }
}
