use super::*;

impl DesktopApp {
    pub(super) fn render_composer(
        &self,
        p: &OpsPalette,
        lang: &Language,
        large: bool,
        width: f32,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let connection = self.reconnect_controls(cx);
        let available = if large {
            (width - 48.).min(WELCOME_WIDTH)
        } else {
            self.workspace.reading.inner(width)
        };
        let compact = available < 535. * p.scale;
        let model_button = self.model_depth_control(p, compact, cx);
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
            Icon::Send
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
        } else if self.offline_chat_draft() {
            lang.pick(
                "仅发送到对话，不连接服务器",
                "Add to chat without connecting",
            )
        } else if self.offline() {
            lang.pick("连接服务器并发送", "Connect and send")
        } else {
            lang.pick("发送 · Enter", "Send · Enter")
        };
        let queued = active && ready && !self.stopping_reply();
        let layout = ControlLayout::new(available, p.scale, queued);

        let action = if self.stopping_reply() {
            let hint = lang.pick("正在停止", "Stopping");
            div()
                .id("stopping-chat")
                .aria_label(hint)
                .tooltip(crate::gpui_chrome::hint(p, hint))
                .size(px(26.))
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
                .gap(px(8.))
                .flex_none()
                .when(ready, |row| {
                    row.when(next.is_none(), |r| r.child(self.send_policy(p, cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .id("queue-chat")
                                .flex_none()
                                .role(gpui::Role::Button)
                                .active(|s| s.opacity(0.68))
                                .size(px(26.))
                                .p(px(0.))
                                .justify_center()
                                .rounded_full()
                                .bg(p.accent)
                                .child(send_icon.tinted(14., p.on_accent))
                                .hover(move |s| s.bg(p.accent_hover))
                                .aria_label(send_hint)
                                .tooltip(crate::gpui_chrome::hint(
                                    p,
                                    next.map_or(
                                        lang.pick("按所选方式发送", "Send using the chosen mode"),
                                        |(_, l)| l,
                                    ),
                                ))
                                .on_click(
                                    cx.listener(|a, _: &ClickEvent, w, cx| a.send_message(w, cx)),
                                ),
                        )
                })
                .child(
                    div()
                        .id("stop-generate")
                        .flex_none()
                        .aria_label(lang.pick("停止任务", "Stop task"))
                        .size(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .rounded_full()
                        .bg(p.fg)
                        .hover(|s| s.opacity(0.82))
                        .tooltip(crate::gpui_chrome::hint(p, lang.pick("停止任务", "Stop")))
                        .child(div().size(px(6.5)).rounded(px(1.)).bg(p.content))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.stop_reply(cx))),
                )
                .into_any_element()
        } else {
            div()
                .id(if large { "send-welcome" } else { "send-docked" })
                .aria_label(send_hint)
                .tooltip(crate::gpui_chrome::hint(p, send_hint))
                .size(px(26.))
                .rounded_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(if ready { p.accent } else { p.fg.opacity(0.08) })
                .when(ready, |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(p.accent_hover))
                        .active(|s| s.opacity(0.72))
                })
                .map(|b| {
                    if ready {
                        b.motion_svg(send_icon, 14., IconInk::solid(p.on_accent))
                    } else {
                        b.child(Icon::Send.tinted(14., p.fg_subtle))
                    }
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if ready {
                        this.send_message(window, cx)
                    }
                }))
                .into_any_element()
        };
        let controls = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(if compact { 2. } else { 4. }))
            .min_h(px(26.))
            .text_size(p.text(12.))
            .text_color(p.fg_muted)
            .child(
                rust_ops_ui::widgets::icon_button(p)
                    .id("add-text")
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        lang.pick("附件、上下文与工具", "Attachments, context and tools"),
                    ))
                    .size(px(24.))
                    .px(px(0.))
                    .justify_center()
                    .rounded(px(6.))
                    .motion_icon(Icon::Plus, 14., p.icon())
                    .aria_label(lang.pick("附件、上下文与工具", "Attachments, context and tools"))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.compose_menu_at(w.mouse_position(), cx)
                    })),
            )
            .child(self.composer_options(p, layout.compact_options, cx))
            .child(div().flex_1())
            .child(model_button);
        let controls = if layout.split_actions {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(controls)
                .child(div().flex().justify_end().child(action))
        } else {
            controls.child(action)
        };
        let focused = self
            .composer
            .read(cx)
            .focus_handle_clone()
            .is_focused(window);
        let attachments = self.composer_attachments(p, cx);
        let attached = attachments.is_some();
        let (drop_bg, drop_border) = (p.accent_soft, p.accent);
        let card = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .rounded(px(12.))
            .bg(p.surface1)
            .border_1()
            .border_color(if focused { p.line_strong } else { p.line })
            .when_some(self.suggestions(p, lang, cx), |d, v| d.child(v))
            .when_some(attachments, |d, v| d.child(v))
            .when_some(self.material_list(p, cx), |d, v| d.child(v))
            .drag_over::<gpui::ExternalPaths>(move |d, _, _, _| {
                d.bg(drop_bg).border_color(drop_border)
            })
            .on_drop(cx.listener(|a, paths: &gpui::ExternalPaths, _, cx| {
                cx.stop_propagation();
                a.attach_model_drop(paths, cx)
            }))
            .when(!focused, |el| {
                el.hover(move |s| s.border_color(p.line_strong))
            })
            .child(
                div()
                    .id("composer-area")
                    .w_full()
                    .px(px(12.))
                    .pt(px(if attached { 2. } else { 10. }))
                    .min_h(px(if attached { 34. } else { 40. }))
                    .cursor_text()
                    .child(self.composer.clone())
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.focus_composer(window, cx)
                    })),
            )
            .when_some(self.workspace.error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(12.))
                        .text_size(p.text(12.))
                        .text_color(p.danger)
                        .child(err.clone()),
                )
            })
            .child(div().px(px(8.)).pb(px(7.)).child(controls));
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
        let mut view = div()
            .id("draft-materials")
            .flex_none()
            .max_h(px(144.))
            .overflow_y_scroll()
            .mx(px(10.))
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
                                    .child(
                                        if item.expanded {
                                            Icon::Down
                                        } else {
                                            Icon::Next
                                        }
                                        .tinted(12., p.fg_muted),
                                    )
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
                                    .motion_icon(Icon::Close, 13., p.icon())
                                    .on_click(update(true)),
                            ),
                    )
                    .when(item.expanded, |d| {
                        d.child(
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
                        )
                    }),
            );
        }
        Some(view.into_any_element())
    }
}

struct ControlLayout {
    compact_options: bool,
    split_actions: bool,
}

impl ControlLayout {
    fn new(card_width: f32, scale: f32, queued: bool) -> Self {
        // Leave room for append/queue and the separate send and stop actions.
        let split_actions = queued && card_width < 410. * scale.max(1.);
        let threshold = if queued && !split_actions { 600. } else { 470. };
        Self {
            compact_options: card_width < threshold * scale.max(1.),
            split_actions,
        }
    }
}

#[test]
fn draft_actions_fit_the_card_instead_of_measuring_the_whole_window() {
    let tiny = ControlLayout::new(256., 1., true);
    assert!(tiny.compact_options && tiny.split_actions);
    assert!(!ControlLayout::new(256., 1., false).split_actions);
    assert!(ControlLayout::new(430., 1.35, true).split_actions);
    assert!(ControlLayout::new(395., 1., true).split_actions);
    assert!(!ControlLayout::new(395., 1., false).split_actions);
    assert!(ControlLayout::new(560., 1., true).compact_options);
    let wide = ControlLayout::new(864., 1.35, true);
    assert!(!wide.compact_options && !wide.split_actions);
}
