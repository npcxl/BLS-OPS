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
        if self.connecting() {
            return div()
                .w_full()
                .flex()
                .flex_col()
                .px(px(26.))
                .pb(px(16.))
                .when_some(connection, |el, status| {
                    el.child(status.rounded(px(12.)).bg(p.hover))
                })
                .when(self.chat.active_in_current(), |el| {
                    el.child(
                        button(p, ButtonKind::Ghost)
                            .id("stop-while-offline")
                            .child(lang.pick("停止任务", "Stop task"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.stop_reply(cx))),
                    )
                });
        }
        let available = if large {
            (width - 48.).min(WELCOME_WIDTH)
        } else {
            self.workspace.reading.inner(width)
        };
        let compact = available < 535. * p.scale;
        let provider = self.chat_provider();
        let model = provider
            .as_ref()
            .map(|v| v.model.clone())
            .unwrap_or_else(|| {
                if self.chat_choice().is_some() {
                    lang.pick("重新选择模型", "Reselect model")
                } else {
                    lang.pick("选择模型", "Choose model")
                }
                .to_owned()
            });
        let model_label = crate::brands::model_label(&model);
        let model_hint = if !self.providers.iter().any(|v| v.enabled) {
            lang.pick("配置模型与供应商", "Set up a model provider")
        } else {
            &model
        };
        let model_button = div()
            .id("composer-model")
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w(px(0.))
            .max_w(px(if compact { 165. } else { 215. }))
            .aria_label(model_label.clone())
            .tooltip(crate::gpui_chrome::hint(p, model_hint))
            .rounded(px(4.))
            .min_h(px(30.))
            .px(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .text_size(p.text(14.))
            .line_height(p.text(22.))
            .text_color(p.fg_muted)
            .when(provider.is_none() && !compact, |el| {
                el.child(Icon::Model.tinted(16., p.ai))
            })
            .when_some(provider.as_ref(), |el, v| {
                el.child(crate::brands::ai(&v.base_url, &v.model, 20.))
            })
            .child(div().truncate().min_w(px(0.)).child(model_label))
            .motion_icon(Icon::Down, 12., p.icon())
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                if this.providers.iter().any(|v| v.enabled) {
                    this.open_picker(Picker::Models, w, cx);
                } else {
                    this.open_settings(crate::gpui_app::SettingsTab::Model, cx);
                }
            }));
        let active = self.chat.active_in_current();
        let waiting = self.waiting_for_files();
        let ready = (self.workspace.has_draft || self.has_files())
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
        } else if waiting {
            lang.pick("附件就绪后自动发送", "Sending when attachments are ready")
        } else if !ready {
            lang.pick(
                "输入消息或添加附件后发送",
                "Enter a message or attach a file",
            )
        } else if let Some((_, label)) = next {
            label
        } else if self.offline() {
            lang.pick("连接服务器并发送", "Connect and send")
        } else {
            lang.pick("发送 · Enter", "Send · Enter")
        };
        let queued = active && ready && !self.stopping_reply();
        let layout = ControlLayout::new(available, p.scale, queued);

        let action = if self.stopping_reply() {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(p.text(12.))
                .text_color(p.fg_muted)
                .child(activity_dots(p, cx.reduce_motion()))
                .child(lang.pick("正在停止", "Stopping"))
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
                            rust_ops_ui::widgets::icon_button(p)
                                .id("queue-chat")
                                .size(px(30.))
                                .p(px(0.))
                                .justify_center()
                                .rounded(px(5.))
                                .bg(p.accent)
                                .child(send_icon.tinted(16., p.on_accent))
                                .hover(move |s| s.bg(p.accent_hover))
                                .aria_label(send_hint)
                                .tooltip(crate::gpui_chrome::hint(
                                    p,
                                    next.map_or(
                                        lang.pick(
                                            "按左侧选定的方式发送",
                                            "Send using the chosen mode",
                                        ),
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
                        .aria_label(lang.pick("停止任务", "Stop task"))
                        .size(px(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .rounded(px(5.))
                        .bg(p.fg)
                        .hover(|s| s.opacity(0.82))
                        .tooltip(crate::gpui_chrome::hint(p, lang.pick("停止任务", "Stop")))
                        .child(div().size(px(7.)).rounded(px(1.)).bg(p.content))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.stop_reply(cx))),
                )
                .into_any_element()
        } else {
            div()
                .id(if large { "send-welcome" } else { "send-docked" })
                .aria_label(send_hint)
                .tooltip(crate::gpui_chrome::hint(p, send_hint))
                .size(px(30.))
                .rounded(px(5.))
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
                        b.motion_svg(send_icon, 16., IconInk::solid(p.on_accent))
                    } else {
                        b.child(Icon::Send.tinted(16., p.fg_subtle))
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
            .gap(px(if compact { 3. } else { 5. }))
            .min_h(px(28.))
            .text_size(p.text(12.5))
            .text_color(p.fg_muted)
            .child(
                rust_ops_ui::widgets::icon_button(p)
                    .id("add-text")
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        lang.pick("附件、任务和工具", "Attachments, tasks and tools"),
                    ))
                    .px(px(4.))
                    .motion_icon(Icon::Plus, 16., p.icon())
                    .aria_label(lang.pick("附件、任务和工具", "Attachments, tasks and tools"))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.compose_menu_at(w.mouse_position(), cx)
                    })),
            )
            .child(model_button)
            .child(div().flex_1())
            .child(self.composer_options(p, layout.compact_options, cx));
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
        let card =
            div()
                .relative()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(8.))
                .bg(p.surface1)
                .border_1()
                .border_color(p.line)
                .shadow(vec![gpui::BoxShadow::new(
                    px(0.),
                    px(2.),
                    gpui::black().opacity(if p.dark { 0.14 } else { 0.065 }),
                )
                .blur_radius(px(5.))])
                .child(
                    div()
                        .absolute()
                        .left(px(4.))
                        .right(px(4.))
                        .bottom(px(-1.))
                        .h(px(if focused { 2. } else { 1. }))
                        .rounded_full()
                        .bg(if focused { p.accent } else { p.line_strong }),
                )
                .when_some(self.suggestions(p, lang, cx), |d, v| d.child(v))
                .when_some(attachments, |d, v| d.child(v))
                .when_some(self.material_list(p, cx), |d, v| d.child(v))
                .on_drop(cx.listener(|a, paths: &gpui::ExternalPaths, _, cx| {
                    a.attach_dropped_text(paths, cx)
                }))
                .hover(move |s| s.border_color(p.line_strong))
                .child(
                    div()
                        .id("composer-area")
                        .w_full()
                        .px(px(13.))
                        .pt(px(if attached { 2. } else { 13. }))
                        .min_h(px(if attached { 40. } else { 54. }))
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
                .child(div().px(px(10.)).pb(px(10.)).child(controls));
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
                    .when_some(connection, |el, status| el.child(status))
                    .when_some(self.answer_bar(p, cx), |el, row| el.child(row))
                    .when_some(self.render_dock(p, width, cx), |el, row| el.child(row))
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
        // The task controls include a mode picker and separate send/stop buttons.
        let split_actions = queued && card_width < 370. * scale.max(1.);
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
    assert!(ControlLayout::new(560., 1., true).compact_options);
    let wide = ControlLayout::new(864., 1.35, true);
    assert!(!wide.compact_options && !wide.split_actions);
}
