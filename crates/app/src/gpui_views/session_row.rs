use crate::gpui_app::{AuxTab, DesktopApp};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight, SharedString};
use rust_ops_storage::ChatSessionRecord;
use rust_ops_ui::icons::{Icon, MotionIcon};

pub(super) fn render_session_row(
    p: &rust_ops_ui::theme::OpsPalette,
    lang: &rust_ops_ui::theme::Language,
    app: &DesktopApp,
    session: &ChatSessionRecord,
    cx: &mut Context<DesktopApp>,
) -> AnyElement {
    let hover = p.hover;
    let selected =
        app.workspace.native.page.is_none() && app.chat.current_session == Some(session.id);
    let title = crate::display::session_title(*lang, &session.title);
    let session_id = session.id;
    let menu_open = app.workspace.menu.as_ref().and_then(|m| m.session) == Some(session_id);
    let pinned = app.config.ui.pinned.contains(&session_id);
    let active = app.chat.active_for(session_id);
    let reconnecting = app
        .config
        .ui
        .targets
        .get(&session_id)
        .is_some_and(|id| app.workspace.native.health.is_reconnecting(*id));
    let waiting = active.is_some() && app.workspace.native.approvals.waiting(session_id);
    let status = if active.is_some_and(|r| app.workspace.stopping.contains(&r.message_id)) {
        Some((
            lang.pick("正在停止", "Stopping"),
            Icon::Clock.tinted(14., p.fg_muted).into_any_element(),
        ))
    } else if waiting {
        Some((
            lang.pick("待确认", "Review"),
            div()
                .text_size(p.text(11.5))
                .text_color(p.warning)
                .whitespace_nowrap()
                .child(lang.pick("待确认", "Review"))
                .into_any_element(),
        ))
    } else if reconnecting {
        Some((
            lang.pick("重连中", "Reconnecting"),
            Icon::Refresh.tinted(14., p.accent).into_any_element(),
        ))
    } else if active.is_some() {
        Some((
            lang.pick("运行中", "Running"),
            crate::gpui_chat::bouncing_dots(p.fg_muted, cx.reduce_motion()).into_any_element(),
        ))
    } else {
        None
    };
    div()
        .id(SharedString::from(format!("session-{}", session.id)))
        .w_full()
        .flex_none()
        .relative()
        .pl(px(if pinned { 10. } else { 27. }))
        .pr(px(4.))
        .min_h(px(32.))
        .py(px(4.))
        .rounded(px(8.))
        .child(rust_ops_ui::motion::SelectionFill {
            selected,
            color: p.active,
        })
        .flex()
        .flex_row()
        .items_center()
        .group("chat-row")
        .when(menu_open && !selected, |row| row.bg(p.hover))
        .when(app.workspace.menu.is_none(), |row| {
            let hint = status.as_ref().map_or_else(
                || session.title.clone(),
                |(state, _)| format!("{state} · {}", session.title),
            );
            row.tooltip(crate::gpui_chrome::hint(p, &hint))
        })
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.session_menu(session_id, event.position, cx);
            }),
        )
        .active(move |s| s.bg(p.active))
        .gap(px(6.))
        .when(pinned, |row| row.child(Icon::Pin.tinted(12., p.fg_subtle)))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if selected { p.active } else { p.hover })
                .text_color(p.fg)
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(p.text(13.))
                .text_color(if selected { p.fg } else { p.fg_muted })
                .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                .flex()
                .flex_col()
                .child(div().truncate().child(title)),
        )
        .when(app.workspace.logs.following(session_id), |row| {
            row.child(
                div()
                    .id(format!("session-live-{session_id}"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .text_size(p.text(11.))
                    .text_color(p.success)
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .hover(move |s| s.bg(hover))
                    .child(Icon::Radio.tinted(14., p.success))
                    .child(lang.pick("日志", "Live"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.aux_tab = AuxTab::Logs;
                        this.select_session(session_id, window, cx);
                        this.show_inspector(AuxTab::Logs, cx);
                    })),
            )
        })
        .child(
            div()
                .relative()
                .h(px(24.))
                .min_w(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_end()
                .when_some(status.filter(|_| !menu_open), |slot, (label, mark)| {
                    slot.child(
                        div()
                            .id(format!("session-status-{session_id}"))
                            .px(px(if waiting { 4. } else { 0. }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .aria_label(label)
                            .group_hover("chat-row", |s| s.invisible())
                            .child(mark),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("actions-{}", session.id)))
                        .absolute()
                        .right_0()
                        .top_0()
                        .px(px(4.))
                        .rounded(px(6.))
                        .text_size(p.text(12.))
                        .text_color(p.fg_subtle)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.hover).text_color(p.fg))
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .aria_label(lang.pick("对话操作", "Chat actions"))
                        .when(!menu_open, |el| {
                            el.invisible().group_hover("chat-row", |el| el.visible())
                        })
                        .motion_icon(Icon::More, 14., p.icon())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            cx.stop_propagation();
                            this.session_menu(session_id, _window.mouse_position(), cx);
                        })),
                ),
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            if event.click_count() == 2 {
                this.open_picker(crate::gpui_picker::Picker::Rename(session_id), window, cx);
                return;
            }
            this.select_session(session_id, window, cx);
        }))
        .into_any_element()
}
