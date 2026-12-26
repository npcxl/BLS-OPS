//! Full-workspace pages use the same two columns as the Extreme task picker and settings.
use crate::{gpui_app::DesktopApp, gpui_picker::Picker};
use gpui::{div, prelude::*, px, AnyElement, ClickEvent, Context, Div, FontWeight, Window};
use rust_ops_ui::{
    icons::{Icon, MotionIcon},
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};

pub(crate) fn page_navigation(p: &OpsPalette, heading: &str) -> Div {
    div()
        .w(px(240.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .pr(px(9.))
        .pt(px(12.))
        .pb(px(4.))
        .child(
            div()
                .px(px(12.))
                .mb(px(14.))
                .text_size(p.text(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(heading.to_owned()),
        )
}

pub(crate) fn page_link(
    id: impl Into<gpui::ElementId>,
    p: &OpsPalette,
    icon: Icon,
    active: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex_none()
        .min_h(px(38.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(5.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(p.text(14.))
        .cursor_pointer()
        .text_color(if active { p.fg } else { p.fg_muted })
        .when(active, |b| {
            b.relative()
                .bg(p.active)
                .child(rust_ops_ui::widgets::selection_bar(p))
        })
        .hover(move |s| s.bg(p.fg.opacity(if active { 0.105 } else { 0.055 })))
        .motion_icon(icon, 15., p.nav_icon(active))
}

pub(crate) fn page_header(p: &OpsPalette, title: &str) -> Div {
    div()
        .w_full()
        .flex_none()
        .h(px(78.))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(p.text(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
}

impl DesktopApp {
    pub(crate) fn full_page(&self) -> bool {
        self.settings_open || self.workspace.picker == Some(Picker::NewTask)
    }

    pub(crate) fn leave_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.close_settings(w, cx);
        }
        if self.workspace.picker == Some(Picker::NewTask) {
            self.close_picker(w, cx);
        }
    }

    pub(crate) fn render_task_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let adding = self.workspace.create_after_save;
        let query = self.workspace.input.read(cx).text().trim().to_lowercase();
        // Filtering only affects the list. Never bind the old conversation to a preview target.
        let mut selected = None;
        let mut list = div()
            .id("task-servers")
            .mt(px(8.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        let mut any = false;
        for server in &self.servers {
            let id = server.id;
            let address = format!("{}@{}:{}", server.username, server.host, server.port);
            if !query.is_empty()
                && !format!("{} {address} {}", server.name, server.group_name)
                    .to_lowercase()
                    .contains(&query)
            {
                continue;
            }
            any = true;
            if self.workspace.task_target == Some(id) {
                selected = Some(server);
            }
            list = list.child(
                page_link(
                    format!("task-server-{id}"),
                    &p,
                    Icon::Server,
                    !adding && self.workspace.task_target == Some(id),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(div().truncate().child(server.name.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(p.text(12.))
                                .text_color(p.fg_subtle)
                                .child(address),
                        ),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    if this.workspace.create_after_save {
                        this.cancel_server_form(w, cx);
                    }
                    this.workspace.task_target = Some(id);
                    cx.notify();
                })),
            );
        }
        let mut has_database = false;
        for profile in &self.config.ui.database_profiles {
            let (id, name) = profile.group_label();
            let (_, detail) = profile.chat_label();
            if !query.is_empty() && !format!("{name} {detail}").to_lowercase().contains(&query) {
                continue;
            }
            if !has_database {
                list = list.child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .text_size(p.text(12.))
                        .text_color(p.fg_subtle)
                        .child(l.pick("数据库 · 新建对话", "Database · New chat")),
                );
                has_database = true;
            }
            any = true;
            list = list.child(
                div()
                    .id(format!("new-chat-db-{id}"))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_none()
                    .px(px(10.))
                    .h(px(35.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |d| d.bg(p.hover))
                    .child(profile.badge(&p))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(name))
                    .child(Icon::Plus.tinted(14., p.fg_muted))
                    .tooltip(crate::gpui_chrome::hint(&p, &detail))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.create_group_task(crate::gpui_workspace::TaskGroup::Database(id), w, cx)
                    })),
            );
        }
        if !any {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(14.))
                    .text_color(p.fg_subtle)
                    .text_size(p.text(12.))
                    .child(if query.is_empty() {
                        l.pick("暂无连接", "No connections")
                    } else {
                        l.pick("没有匹配的连接", "No matching connections")
                    }),
            );
        }
        let nav = page_navigation(&p, l.pick("选择连接", "Choose a connection"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.content)
                    .child(Icon::Search.symbol(14., p.fg_subtle))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.workspace.input.clone()),
                    ),
            )
            .child(list)
            .child(
                page_link("task-local", &p, Icon::Chat, false)
                    .child(l.pick("仅对话", "Chat only"))
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                        this.close_picker(w, cx);
                        this.create_task(None, w, cx);
                    })),
            )
            .child(
                page_link("task-add-server", &p, Icon::Plus, adding)
                    .child(l.pick("添加服务器", "Add server"))
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                        if !this.workspace.create_after_save {
                            this.open_new_server(w, cx);
                        }
                    })),
            )
            .child(self.settings_button(cx));
        let head = page_header(
            &p,
            if adding {
                l.pick("添加服务器", "Add server")
            } else {
                l.pick("新建对话", "New chat")
            },
        )
        .child(
            button(&p, ButtonKind::Ghost)
                .id("task-cancel")
                .motion_icon(Icon::Close, 15., p.icon())
                .child(l.pick("取消", "Cancel"))
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_picker(w, cx))),
        );
        let content = if adding {
            div()
                .w_full()
                .max_w(px(720.))
                .flex_none()
                .bg(p.surface1)
                .rounded(px(8.))
                .border_1()
                .border_color(p.line)
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .when_some(self.server_error.as_ref(), |b, message| {
                    b.child(div().text_color(p.danger).child(message.clone()))
                })
                .child(self.render_server_form(&p, &l, cx))
                .into_any_element()
        } else if let Some(server) = selected {
            let id = server.id;
            let field = |name: &'static str, value: String| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(p.hairline)
                    .child(div().w(px(108.)).text_color(p.fg_muted).child(name))
                    .child(div().flex_1().min_w(px(0.)).child(value))
            };
            div()
                .w_full()
                .max_w(px(720.))
                .flex_none()
                .text_size(p.text(14.))
                .rounded(px(8.))
                .bg(p.surface1)
                .border_1()
                .border_color(p.line)
                .child(
                    div()
                        .px(px(24.))
                        .pt(px(24.))
                        .pb(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.))
                                .mb(px(20.))
                                .child(
                                    div()
                                        .size(px(42.))
                                        .rounded(px(8.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(p.ai_soft)
                                        .child(Icon::Server.tinted(22., p.ai)),
                                )
                                .child(
                                    div()
                                        .min_w(px(0.))
                                        .flex_1()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(p.text(18.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(server.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .mt(px(3.))
                                                .text_size(p.text(13.))
                                                .text_color(p.fg_muted)
                                                .child(l.pick(
                                                    "使用此服务器开始新对话",
                                                    "Start a chat with this server",
                                                )),
                                        ),
                                ),
                        )
                        .child(field(l.pick("主机", "Host"), server.host.clone()))
                        .child(field(l.pick("端口", "Port"), server.port.to_string()))
                        .child(field(l.pick("用户名", "Username"), server.username.clone())),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .border_t_1()
                        .border_color(p.line)
                        .p(px(16.))
                        .child(
                            button(&p, ButtonKind::Primary)
                                .id("task-start")
                                .px(px(22.))
                                .min_h(px(32.))
                                .child(l.pick("开始对话", "Start chat"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    if this.servers.iter().any(|s| s.id == id) {
                                        this.close_picker(w, cx);
                                        this.create_task(Some(id), w, cx);
                                    }
                                })),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap(px(14.))
                .pb(px(65.))
                .child(Icon::Server.tinted(36., p.fg_subtle))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(p.text(17.))
                        .child(if query.is_empty() || any {
                            l.pick("选择服务器", "Choose a server")
                        } else {
                            l.pick("没有匹配的连接", "No matching connections")
                        }),
                )
                .child(
                    button(&p, ButtonKind::Secondary)
                        .id("empty-add-server")
                        .motion_icon(Icon::Plus, 15., p.icon())
                        .child(l.pick("添加服务器", "Add server"))
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, w, cx| this.open_new_server(w, cx)),
                        ),
                )
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .child(nav)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .bg(p.surface2)
                    .rounded_tl(px(8.))
                    .border_t_1()
                    .border_l_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .id(if adding { "task-form" } else { "task-details" })
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .px(px(24.))
                            .pb(px(24.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(div().w_full().max_w(px(720.)).flex_none().child(head))
                            .child(content),
                    ),
            )
            .into_any_element()
    }
}
