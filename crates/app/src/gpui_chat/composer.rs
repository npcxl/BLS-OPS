use super::*;

impl DesktopApp {
    pub(super) fn render_composer(
        &self,
        p: &OpsPalette,
        lang: &Language,
        large: bool,
        width: f32,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let connection = self.reconnect_controls(cx);
        let available = if large {
            (width - 48.).min(WELCOME_WIDTH)
        } else {
            self.workspace.reading.inner(width)
        };
        let active = self.chat.active_in_current();
        let waiting = self.waiting_for_files();
        let ready = (self.workspace.has_draft || self.has_files())
            && !self.connecting()
            && !waiting
            && self.workspace.loading.is_none();
        let next = self.attachment_step();
        let send_icon = if next.is_some() {
            Icon::Paperclip
        } else {
            Icon::ArrowUp
        };
        let send_hint = if self.workspace.loading.is_some() {
            lang.pick("正在载入对话", "Loading conversation")
        } else if self.connecting() {
            lang.pick(
                "连接中，可继续编辑草稿",
                "Connecting. You can keep editing.",
            )
        } else if waiting {
            lang.pick("附件就绪后自动发送", "Sending when attachments are ready")
        } else if !ready {
            lang.pick(
                "输入消息或添加附件后发送",
                "Enter a message or attach a file",
            )
        } else if let Some((_, label)) = next {
            label
        } else if self.offline_chat_draft(self.workspace.long_draft) {
            lang.pick(
                "仅发送到对话，不连接服务器",
                "Add to chat without connecting",
            )
        } else if self.offline() {
            lang.pick("连接服务器并发送", "Connect and send")
        } else {
            lang.pick("发送 · Enter", "Send · Enter")
        };
        let stopping = self.stopping_reply();
        let queued = active && ready && !stopping;
        let has_access = self.chat.current_session.is_some()
            && (self.selected_server.is_some()
                || self.cluster().is_some()
                || self.database_access().is_some());
        let layout = ControlLayout::new(available, p.scale, queued, has_access);
        let side = px(layout.side);
        let model = self.model_control(p, layout.model_width, cx);
        let send_hint = if queued && next.is_none() {
            lang.pick("按所选方式发送", "Send using the chosen mode")
        } else {
            send_hint
        };
        let motion = self.motion_enabled(cx);
        // Collapse the former status slot on success. Never keep a stale
        // connect/cancel button alive or move the input while the user is typing.
        let status_height = gpui_kit::base::motion::transition(
            format!(
                "connection-slot-{:?}-{:?}",
                self.chat.current_session, self.selected_server
            ),
            if connection.is_some() {
                1.0_f32
            } else {
                0.0_f32
            },
            rust_ops_ui::motion::transition_policy(
                rust_ops_ui::motion::NORMAL,
                motion && connection.is_none() && !self.offline(),
            ),
            window,
            cx,
        )
        .clamp(0., 1.);
        let ready_t = gpui_kit::base::motion::transition(
            "composer-send-ready",
            if ready { 1.0_f32 } else { 0.0_f32 },
            rust_ops_ui::motion::transition_policy(rust_ops_ui::motion::FAST, motion),
            window,
            cx,
        )
        .clamp(0.0, 1.0);
        let send_bg = rust_ops_ui::motion::mix_rgba(p.surface3, p.accent, ready_t);
        let send = |cx: &mut Context<Self>| {
            div()
                .id(if queued {
                    "queue-chat"
                } else if large {
                    "send-welcome"
                } else {
                    "send-docked"
                })
                .role(gpui::Role::Button)
                .aria_label(send_hint)
                .tooltip(crate::gpui_chrome::hint(p, send_hint))
                .size(side)
                .rounded_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(send_bg)
                .when(ready, |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(p.accent_hover))
                        .active(|s| s.opacity(0.9))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.send_message(w, cx)))
                })
                .map(|b| {
                    if ready {
                        b.motion_icon(send_icon, 16., IconInk::solid(p.on_accent))
                    } else {
                        b.child(send_icon.tinted(16., p.fg_subtle))
                    }
                })
        };
        let action = if stopping {
            let hint = lang.pick("正在停止", "Stopping");
            div()
                .id("stopping-chat")
                .aria_label(hint)
                .tooltip(crate::gpui_chrome::hint(p, hint))
                .size(side)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(activity(p, cx.reduce_motion()))
                .into_any_element()
        } else if active {
            div()
                .flex()
                .items_center()
                .gap(px(layout.gap))
                .flex_none()
                .when(queued, |row| {
                    row.when(next.is_none(), |r| {
                        r.child(self.send_policy(p, layout.compact_policy, layout.side, cx))
                    })
                    .child(send(cx))
                })
                .child(rust_ops_ui::motion::enter_fade(
                    "stop-gen-in",
                    rust_ops_ui::motion::FAST,
                    motion,
                    div().flex_none().child(
                        div()
                            .id("stop-generate")
                            .role(gpui::Role::Button)
                            .flex_none()
                            .aria_label(lang.pick("停止任务", "Stop task"))
                            .size(side)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .rounded_full()
                            .bg(p.fg)
                            .hover(|s| s.opacity(0.82))
                            .active(|s| s.relative().top(px(0.5)).opacity(0.68))
                            .tooltip(crate::gpui_chrome::hint(p, lang.pick("停止任务", "Stop")))
                            .child(div().size(px(9.)).rounded(px(1.8)).bg(p.content))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.stop_reply(cx))),
                    ),
                ))
                .into_any_element()
        } else {
            send(cx).into_any_element()
        };
        let tools = lang.pick("附件、上下文与工具", "Attachments, context and tools");
        let controls = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(layout.gap))
            .text_size(p.text(13.))
            .text_color(p.fg_muted)
            .child(
                icon_button(p)
                    .id("add-text")
                    .tooltip(crate::gpui_chrome::hint(p, tools))
                    .flex_none()
                    .size(side)
                    .p(px(0.))
                    .justify_center()
                    .rounded_full()
                    .motion_icon(Icon::Plus, 16., IconInk::solid(p.fg))
                    .aria_label(tools)
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.compose_menu_at(w.mouse_position(), cx)
                    })),
            )
            .child(model)
            .child(div().flex_1().min_w_0())
            .when(has_access, |el| {
                el.child(self.composer_options(p, layout.compact_options, layout.side, cx))
            })
            .child(action);
        let focused = self
            .composer
            .read(cx)
            .focus_handle_clone()
            .is_focused(window);
        let attachments = self.composer_attachments(p, cx);
        let materials = self.material_list(p, cx);
        let attached = attachments.is_some() || materials.is_some() || self.workspace.long_draft;
        // The text wrap width reserves 28 px, including both 1 px borders.
        let inset = 13.;
        let (drop_bg, drop_border) = (p.accent_soft, p.accent);
        let card =
            crate::gpui_views::surfaces::composer(p, focused, available < 460., motion, window, cx)
                .when_some(self.suggestions(p, lang, cx), |d, v| d.child(v))
                .when_some(attachments, |d, v| d.child(v))
                .when(self.workspace.long_draft, |d| {
                    let limit = rust_ops_ai::message_file::LIMIT;
                    let message = lang.pick(
                        "字，将作为 message.txt 仅发给模型，不上传服务器",
                        " characters. Sending message.txt to the model only, no server upload",
                    );
                    let label = format!("{}{limit}{message}", lang.pick("超过 ", "Over "));
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .mx(px(inset))
                            .mt(px(8.))
                            .text_color(p.fg_muted)
                            .text_size(p.text(11.5))
                            .child(Icon::File.tinted(14., p.fg_muted))
                            .child(div().min_w_0().child(label)),
                    )
                })
                .when_some(materials, |d, v| d.child(v))
                .drag_over::<gpui::ExternalPaths>(move |d, _, _, _| {
                    d.bg(drop_bg).border_color(drop_border)
                })
                .on_drop(cx.listener(|a, paths: &gpui::ExternalPaths, _, cx| {
                    cx.stop_propagation();
                    a.attach_model_drop(paths, cx)
                }))
                .child(
                    div()
                        .id("composer-area")
                        .w_full()
                        .px(px(inset))
                        .pt(px(if attached { 2. } else { 14. }))
                        .min_h(px(if attached {
                            34.
                        } else if large {
                            56.
                        } else {
                            46.
                        }))
                        .cursor_text()
                        .child(self.composer.clone())
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.focus_composer(window, cx)
                        })),
                )
                .when_some(self.workspace.error.as_ref(), |d, err| {
                    d.child(
                        div()
                            .px(px(inset))
                            .text_size(p.text(12.))
                            .text_color(p.danger)
                            .child(err.clone()),
                    )
                })
                .child(div().px(px(layout.padding)).pb(px(10.)).child(controls));
        div()
            .w_full()
            .flex()
            .justify_center()
            .flex_none()
            .when(!large, |el| {
                el.px(px(self.workspace.reading.inset))
                    .pt(px(12.))
                    .pb(px(14.))
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(self.workspace.reading.max))
                    .flex()
                    .flex_col()
                    .items_center()
                    .when_some(self.rewind_card(cx), |d, v| d.child(v))
                    .when(connection.is_none() && status_height > 0., |el| {
                        el.child(div().flex_none().h((p.text(40.) + px(6.)) * status_height))
                    })
                    .when_some(connection, |el, status| el.child(status))
                    .child(card),
            )
    }
}

impl DesktopApp {
    fn material_list(&self, p: &OpsPalette, cx: &Context<Self>) -> Option<AnyElement> {
        let items = self.composer.read(cx).materials();
        if items.is_empty() {
            return None;
        }
        let l = self.lang();
        let motion = self.motion_enabled(cx);
        let mut view = div()
            .id("draft-materials")
            .flex_none()
            .max_h(px(144.))
            .overflow_y_scroll()
            .mx(px(13.))
            .mt(px(8.));
        for (i, item) in items.iter().enumerate() {
            let title = if item.quote {
                l.pick("引用文本", "Quote")
            } else {
                l.pick("粘贴文本", "Pasted text")
            };
            let label = format!(
                "{title} · {} {} · {}",
                item.source.lines().count(),
                l.pick("行", "lines"),
                item.source
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(90)
                    .collect::<String>()
            );
            let update = |remove: bool| {
                cx.listener(move |a, _: &ClickEvent, w, cx| {
                    a.composer
                        .update(cx, |input, cx| input.change_material(i, remove, cx));
                    a.focus_composer(w, cx);
                    cx.notify();
                })
            };
            view = view.child(
                div()
                    .mb(px(3.))
                    .rounded(px(8.))
                    .bg(p.fg.opacity(0.045))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .px(px(5.))
                            .child(
                                button(p, ButtonKind::Ghost)
                                    .id(("preview-text", i))
                                    .min_w(px(0.))
                                    .flex_1()
                                    .justify_start()
                                    .child(rust_ops_ui::motion::AnimatedChevron::new(
                                        format!("mat-ch-{i}"),
                                        item.expanded,
                                        12.,
                                        p.fg_muted,
                                        motion,
                                    ))
                                    .child(
                                        div()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(p.text(12.))
                                            .child(label),
                                    )
                                    .on_click(update(false)),
                            )
                            .child(
                                rust_ops_ui::widgets::icon_button(p)
                                    .id(("remove-text", i))
                                    .aria_label(l.pick("移除", "Remove"))
                                    .motion_icon(Icon::Close, 14., p.icon())
                                    .on_click(update(true)),
                            ),
                    )
                    .when(item.expanded, |d| {
                        d.child(rust_ops_ui::motion::enter_slide(
                            format!("mat-open-{i}"),
                            0.,
                            -4.,
                            rust_ops_ui::motion::FAST,
                            motion,
                            div()
                                .px(px(10.))
                                .pb(px(8.))
                                .text_size(p.text(12.5))
                                .text_color(p.fg_muted)
                                .child(
                                    gpui_kit::base::SelectableText::new(
                                        format!("material-source-{i}"),
                                        item.source.clone(),
                                    )
                                    .in_paint_order(),
                                ),
                        ))
                    }),
            );
        }
        Some(view.into_any_element())
    }
}

// Size against the actual card, including both action buttons while queueing.
// Shrink labels first, keeping model selection and the rightmost action accessible.
struct ControlLayout {
    side: f32,
    padding: f32,
    gap: f32,
    compact_options: bool,
    compact_policy: bool,
    model_width: f32,
}

impl ControlLayout {
    fn new(width: f32, scale: f32, queued: bool, access: bool) -> Self {
        let (side, padding, gap) = if width < 248. {
            (24., 6., 2.)
        } else if width < 360. {
            (28., 8., 3.)
        } else {
            (30., 10., 5.)
        };
        let scale = scale.max(1.);
        let slots = 3 + usize::from(access) + if queued { 2 } else { 0 };
        // Add, spacer, model, send/stop, optionally permission, policy and send.
        let mut room = width - 2. * (padding + 1.) - slots as f32 * gap - side * (slots - 1) as f32;
        let permission_extra = 45. + 78. * scale - side;
        let policy_extra = 32. + 55. * scale - side;
        let compact_options = room < 135. * scale + permission_extra;
        if access && !compact_options {
            room -= permission_extra;
        }
        let compact_policy = room < 112. * scale + policy_extra;
        if queued && !compact_policy {
            room -= policy_extra;
        }
        Self {
            side,
            padding,
            gap,
            compact_options,
            compact_policy,
            model_width: room.clamp(48., 240. * scale),
        }
    }
}

#[test]
fn composer_keeps_model_and_actions_on_one_line() {
    for scale in [0.85_f32, 1., 1.35] {
        for width in [
            200., 247., 248., 256., 320., 359., 360., 410., 535., 720., 864.,
        ] {
            for queued in [false, true] {
                for access in [false, true] {
                    let layout = ControlLayout::new(width, scale, queued, access);
                    let mut used = 2. * (layout.padding + 1.)
                        + layout.side * 2.
                        + layout.gap * 3.
                        + layout.model_width;
                    if access {
                        used += layout.gap
                            + if layout.compact_options {
                                layout.side
                            } else {
                                45. + 78. * scale
                            };
                    }
                    if queued {
                        used += 2. * layout.gap
                            + layout.side
                            + if layout.compact_policy {
                                layout.side
                            } else {
                                32. + 55. * scale
                            };
                    }
                    assert!(used <= width + 0.01, "toolbar {used} exceeds {width}");
                    assert!(layout.model_width >= 48.);
                }
            }
        }
    }
    let tiny = ControlLayout::new(256., 1., true, true);
    assert!(tiny.compact_options && tiny.compact_policy);
    let wide = ControlLayout::new(720., 1.35, true, true);
    assert!(!wide.compact_options && !wide.compact_policy);
}
