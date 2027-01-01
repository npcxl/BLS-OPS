use super::*;
impl Render for DesktopApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        rust_ops_ui::motion::set_interface_motion(self.config.ui.interface_motion, cx);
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
        if self.applied_dark != Some(palette.dark)
            || self.applied_scale != Some(palette.scale)
            || self.applied_style != Some(self.config.ui.interface_style)
        {
            if self.applied_style.is_some() {
                cx.refresh_windows();
            }
            self.applied_style = Some(self.config.ui.interface_style);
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
                &self.workspace.native.launch_query,
                &self.workspace.native.jobs.name,
                &self.workspace.native.jobs.every,
                &self.workspace.native.jobs.delay,
                &self.workspace.native.jobs.src,
                &self.workspace.native.jobs.dst,
                &self.workspace.native.jobs.prompt,
                &self.workspace.mcp.setup.name,
                &self.workspace.mcp.setup.address,
                &self.workspace.mcp.setup.args,
                &self.workspace.mcp.setup.secrets,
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
            if let Some(input) = &self.workspace.native.data.containers.search {
                input.update(cx, |i, cx| {
                    i.set_color(color, cx);
                    i.set_font_size(palette.text(13.), cx);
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
                input.set_font_size(palette.text(14.), cx);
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
                    language.pick("搜索服务名或摘要…", "Search name or summary…"),
                    cx,
                )
            });
            self.workspace.service_query.update(cx, |input, cx| {
                input.set_placeholder(
                    language.pick("搜索服务、状态、路径或端口…", "Name, status, path or port…"),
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
                        "搜索命令、消息或服务器…",
                        "Search commands, messages or servers…",
                    ),
                    cx,
                )
            });
        }

        self.sync_native(window, cx);
        let motion = self.motion_enabled(cx);
        let elapsed = self.workspace.started_at.elapsed();
        let splash_hold = std::time::Duration::from_millis(if motion { 220 } else { 240 });
        let splash_fade = std::time::Duration::from_millis(180);
        if elapsed < splash_hold {
            window.request_animation_frame();
            let t = if motion {
                rust_ops_ui::motion::ease_out_cubic((elapsed.as_secs_f32() / 0.16).clamp(0., 1.))
            } else {
                1.0
            };
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(palette.app)
                .child(
                    div()
                        .w_full()
                        .h(px(40.))
                        .window_control_area(gpui::WindowControlArea::Drag),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .pb(px(40.))
                        .child(
                            div()
                                .relative()
                                .top(px(6. * (1. - t)))
                                .opacity(0.25 + 0.75 * t)
                                .child(rust_ops_ui::icons::app_mark(&palette, 56.)),
                        ),
                )
                .into_any_element();
        }
        let splash_curtain = if motion && elapsed < splash_hold + splash_fade {
            window.request_animation_frame();
            let p =
                ((elapsed - splash_hold).as_secs_f32() / splash_fade.as_secs_f32()).clamp(0., 1.);
            let alpha = 1.0 - rust_ops_ui::motion::ease_out_cubic(p);
            Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .bg(palette.app)
                    .opacity(alpha)
                    .child(div().w_full().h(px(40.)))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .pb(px(40.))
                            .child(rust_ops_ui::icons::app_mark(&palette, 56.)),
                    ),
            )
        } else {
            None
        };
        let viewport_width: f32 = window.viewport_size().width.into();
        let new_task = self.workspace.picker == Some(Picker::NewTask);
        let managing = self.workspace.native.page.is_some();
        let expanded =
            !managing && !new_task && self.workspace.expanded && self.config.ui.right_panel_visible;
        let panes = crate::gpui_views::PaneLayout::new(viewport_width, &self.config.ui, expanded);
        let dragging_split = cx.has_active_drag();
        let animate_panes = self.motion_enabled(cx) && !dragging_split && !new_task && !expanded;
        let sidebar_width = panes.sidebar;
        let anim_sidebar = gpui_kit::base::motion::spring(
            "pane-sidebar-width",
            sidebar_width,
            rust_ops_ui::motion::spring_policy(
                rust_ops_ui::motion::SMOOTH,
                0.95,
                0.8,
                animate_panes,
            ),
            window,
            cx,
        )
        .max(0.);
        let sidebar_reveal = panes.sidebar_reveal(anim_sidebar);
        let anim_inspector = gpui_kit::base::motion::spring(
            "pane-inspector-width",
            panes.inspector,
            rust_ops_ui::motion::spring_policy(
                rust_ops_ui::motion::SMOOTH,
                0.95,
                0.8,
                animate_panes && self.aux_tab != crate::gpui_app::AuxTab::Browser,
            ),
            window,
            cx,
        )
        .max(0.);
        let center_width = panes.chat;
        let height: f32 = window.viewport_size().height.into();
        let reading = panes.reading(viewport_width);
        if !expanded
            && (self.workspace.reading != reading || self.workspace.center_width != center_width)
        {
            self.workspace.reading = reading;
            self.workspace.center_width = center_width;
            self.chat_list
                .remeasure_items(0..self.chat_rows.borrow().len());
        }
        let card_width = if self.chat.messages.is_empty() {
            (center_width - 48.).clamp(200., crate::gpui_chat::WELCOME_WIDTH)
        } else {
            reading.inner(center_width)
        };
        self.wrap_queue_editors(card_width, cx);
        let wrap_width = (card_width - 28.0).max(120.0);
        self.composer
            .update(cx, |input, cx| input.set_wrap_width(px(wrap_width), cx));

        let file_dialog = self.render_file_dialog(window, cx);
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(palette.app)
            .text_color(palette.fg)
            .font(rust_ops_ui::theme::ui_font())
            .text_size(palette.text(13.))
            .on_action(cx.listener(Self::on_close_modal))
            .when(file_dialog.is_none(), |el| {
                el.on_action(cx.listener(Self::on_new_chat))
                    .on_action(cx.listener(Self::on_toggle_sidebar))
                    .on_action(cx.listener(Self::on_toggle_right_panel))
                    .on_action(cx.listener(Self::on_open_settings))
                    .on_action(cx.listener(Self::on_open_palette))
                    .on_action(cx.listener(Self::on_focus_composer))
                    .on_action(cx.listener(Self::on_show_aux_tasks))
                    .on_action(cx.listener(Self::on_show_aux_server))
                    .on_action(cx.listener(Self::on_show_aux_system))
                    .on_action(cx.listener(Self::on_submit_input))
                    .on_key_down(cx.listener(Self::on_root_key_down))
                    .on_drag_move::<crate::gpui_views::ResizeDrag>(
                        cx.listener(Self::on_resize_drag),
                    )
            });

        #[cfg(windows)]
        let root =
            root.capture_any_mouse_down(|_, window, _| crate::browser::reclaim_keyboard(window));

        // Draw the paper once. GPUI's overflow mask is rectangular, so painting
        // another full-size child under a rounded edge leaves square corner pixels.
        let work = div()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .relative()
            .overflow_hidden()
            .flex()
            .map(|el| {
                use crate::gpui_workspace::GUTTER;
                if new_task {
                    return el
                        .mx(px(GUTTER))
                        .mb(px(GUTTER))
                        .child(self.render_task_page(cx));
                }
                if expanded {
                    return el.child(self.render_right_panel(panes.inspector, cx));
                }
                let sidebar_el = if sidebar_reveal > 0. {
                    div()
                        .w(px(anim_sidebar))
                        .h_full()
                        .flex_none()
                        .overflow_hidden()
                        .opacity(sidebar_reveal)
                        .child(self.render_sidebar(panes.sidebar_extent, cx))
                        .into_any_element()
                } else {
                    div().into_any_element()
                };
                let inset = if sidebar_reveal > 0. {
                    panes
                        .inset
                        .max(crate::gpui_workspace::GUTTER * (anim_sidebar / 190.).min(1.))
                } else {
                    0.
                };
                let el = el.pl(px(inset)).child(sidebar_el);
                let surface = div()
                    .relative()
                    .flex_1()
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .h_full()
                    .flex()
                    .bg(palette.content)
                    .border_t_1()
                    .when(sidebar_reveal > 0., |s| s.border_l_1().rounded_tl(px(10.)))
                    .border_color(palette.hairline)
                    .overflow_hidden();
                if managing {
                    let key = format!(
                        "operations-{:?}-{}",
                        self.workspace.native.page,
                        self.workspace.native.jobs.editing.is_some()
                    );
                    let page =
                        self.render_operations(viewport_width - inset - anim_sidebar - 1., cx);
                    return el.child(rust_ops_ui::motion::settle(
                        key,
                        motion,
                        surface.child(page),
                    ));
                }
                let canvas = surface.child(self.render_center(center_width, height, window, cx));
                if !self.config.ui.right_panel_visible && anim_inspector <= 1. {
                    return el.child(canvas);
                }
                let render_inspector_w = if panes.inspector > 0. {
                    panes.inspector
                } else {
                    self.config.ui.right_panel_width.clamp(300., 680.)
                };
                let panel = if self.config.ui.right_panel_visible {
                    self.render_right_panel(render_inspector_w, cx)
                } else {
                    div()
                        .w(px(render_inspector_w))
                        .h_full()
                        .bg(palette.content)
                        .border_l_1()
                        .border_color(palette.hairline)
                        .into_any_element()
                };
                let panel_shell = div()
                    .w(px(anim_inspector))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .opacity((anim_inspector / render_inspector_w.max(1.)).clamp(0., 1.))
                    .child(panel);
                if panes.overlay {
                    el.child(
                        canvas.child(
                            div()
                                .absolute()
                                .right(px(0.))
                                .top(px(0.))
                                .h_full()
                                .w(px(anim_inspector))
                                .bg(palette.content)
                                .occlude()
                                .shadow_md()
                                .overflow_hidden()
                                .child(panel_shell),
                        ),
                    )
                } else {
                    el.child(canvas.child(panel_shell))
                }
            })
            // Keep both halves of each hit area above the clipped pane contents.
            .when(!new_task && sidebar_width > 0., |row| {
                row.child(self.split_handle(
                    crate::gpui_views::ResizeDrag::Sidebar,
                    panes.inset + sidebar_width,
                    sidebar_width,
                    cx,
                ))
            })
            .when(
                !new_task && !managing && !expanded && panes.inspector > 0.,
                |row| {
                    row.child(self.split_handle(
                        crate::gpui_views::ResizeDrag::RightPanel,
                        viewport_width - panes.inspector,
                        panes.inspector,
                        cx,
                    ))
                },
            );
        let body = div().flex().flex_1().min_h(px(0.)).w_full().child(work);
        let topbar_sidebar = if self.workspace.picker == Some(Picker::NewTask) {
            240.
        } else if expanded {
            0.
        } else {
            sidebar_width
        };
        let root = root
            .child(gpui_kit::base::TextSelectionLayer)
            .child(self.render_topbar(topbar_sidebar, sidebar_reveal, window, cx));
        let mut body = body.relative();
        if let Some(mode) = self.workspace.picker.filter(|m| *m != Picker::NewTask) {
            body = body.child(self.render_picker(mode, cx));
        }
        if self.palette_open {
            body =
                body.child(self.render_palette(topbar_sidebar, viewport_width, height, window, cx));
        }
        let mut root = root
            .child(body)
            .when_some(file_dialog, |root, dialog| root.child(dialog));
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
        if let Some(transition) = &self.interface_transition {
            if let Some(frame) = transition.frame(palette.dark, cx.reduce_motion()) {
                window.request_animation_frame();
                root = root.child(frame.overlay());
            } else {
                self.interface_transition = None;
            }
        }
        root.when_some(
            self.notice_banner(viewport_width, height, cx),
            |el, notice| el.child(notice),
        )
        .when_some(self.render_menu(window, cx), |el, menu| el.child(menu))
        .when_some(splash_curtain, |el, curtain| el.child(curtain))
        .into_any_element()
    }
}
