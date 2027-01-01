//! Full-workspace pages use the same two columns as the Extreme task picker and settings.
use crate::{
    gpui_app::DesktopApp,
    gpui_picker::{Choice, Picker},
};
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
    connection_row(id, p, active).motion_icon(icon, 16., p.nav_icon(active))
}

fn connection_row(
    id: impl Into<gpui::ElementId>,
    p: &OpsPalette,
    active: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex_none()
        .min_h(px(38.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(p.text(14.))
        .cursor_pointer()
        .text_color(if active { p.fg } else { p.fg_muted })
        .relative()
        .child(rust_ops_ui::motion::SelectionFill {
            selected: active,
            color: p.active,
        })
        .when(active, |b| b.child(rust_ops_ui::widgets::selection_bar(p)))
        .hover(move |s| s.bg(p.fg.opacity(if active { 0.105 } else { 0.055 })))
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

    fn clear_task_search(&mut self, _: &ClickEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.workspace.input.update(cx, |input, cx| {
            input.clear(w, cx);
            w.focus(&input.focus_handle_clone(), cx);
        });
    }

    pub(crate) fn render_task_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let adding = self.workspace.create_after_save;
        let query = self.workspace.input.read(cx).text().trim().to_lowercase();
        // Filtering only affects the list. Never bind the old conversation to a preview target.
        let choices = self.picker_results(Picker::NewTask, &query);
        let cursor = self.workspace.picker_nav.candidate(&choices, &query);
        let any = !choices.is_empty();
        let mut selected = None;
        let mut list = div()
            .id("task-servers")
            .mt(px(8.))
            .flex_1()
            .min_h(px(0.))
            .track_scroll(&self.workspace.picker_nav.scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        let servers: std::collections::HashMap<_, _> =
            self.servers.iter().map(|s| (s.id, s)).collect();
        let databases: std::collections::HashMap<_, _> = self
            .config
            .ui
            .database_profiles
            .iter()
            .map(|db| (db.group_label().0, db))
            .collect();
        for choice in choices {
            let active = !adding && cursor == Some(choice);
            let (row, title, address) = match choice {
                Choice::Server(id) => {
                    let Some(server) = servers.get(&id) else {
                        continue;
                    };
                    if active {
                        selected = Some((
                            choice,
                            server.name.clone(),
                            Icon::Server.tinted(22., p.ai).into_any_element(),
                            l.pick("使用此服务器开始新对话", "Start a chat with this server"),
                            vec![
                                (l.pick("主机", "Host"), server.host.clone()),
                                (l.pick("端口", "Port"), server.port.to_string()),
                                (l.pick("用户名", "Username"), server.username.clone()),
                            ],
                        ));
                    }
                    (
                        page_link(format!("task-server-{id}"), &p, Icon::Server, active),
                        server.name.clone(),
                        format!("{}@{}:{}", server.username, server.host, server.port),
                    )
                }
                Choice::Database(id) => {
                    let Some(db) = databases.get(&id) else {
                        continue;
                    };
                    let detail = db.chat_label().1;
                    if active {
                        selected = Some((
                            choice,
                            db.display_name(),
                            db.badge(&p),
                            l.pick(
                                "新对话默认不授权数据库查询。",
                                "Database queries are off by default in a new chat.",
                            ),
                            vec![
                                (l.pick("数据库连接", "Connection"), detail.clone()),
                                (
                                    l.pick("查询权限", "Access"),
                                    l.pick(
                                        "可在输入框的权限菜单选择「只读查询」",
                                        "Select read-only queries in the composer access menu",
                                    )
                                    .to_owned(),
                                ),
                            ],
                        ));
                    }
                    (
                        connection_row(format!("new-chat-db-{id}"), &p, active).child(db.badge(&p)),
                        db.display_name(),
                        db.endpoint(),
                    )
                }
                _ => continue,
            };
            list = list.child(
                row.tooltip(crate::gpui_chrome::hint(&p, &address))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().truncate().child(title))
                            .child(
                                div()
                                    .text_size(p.text(12.))
                                    .text_color(p.fg_subtle)
                                    .truncate()
                                    .child(address),
                            ),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                        if this.workspace.create_after_save {
                            this.cancel_server_form(w, cx);
                        }
                        this.workspace.picker_nav.choice = Some(choice);
                        w.focus(&this.workspace.input.read(cx).focus_handle_clone(), cx);
                        cx.notify();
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
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.content)
                    .child(Icon::Search.symbol(14., p.fg_subtle))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(self.workspace.input.clone()),
                    )
                    .when(!query.is_empty(), |bar| {
                        bar.child(
                            rust_ops_ui::widgets::icon_button(&p)
                                .id("task-search-clear")
                                .aria_label(l.pick("清空搜索", "Clear search"))
                                .child(Icon::Close.symbol(12., p.fg_muted))
                                .on_click(cx.listener(Self::clear_task_search)),
                        )
                    }),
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
                .motion_icon(Icon::Close, 14., p.icon())
                .child(l.pick("取消", "Cancel"))
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_picker(w, cx))),
        );
        let content = if adding {
            div()
                .w_full()
                .max_w(px(720.))
                .flex_none()
                .bg(p.surface1)
                .rounded(px(10.))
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
        } else if let Some((choice, title, icon, description, fields)) = selected {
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
                                        .child(icon),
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
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .mt(px(3.))
                                                .text_size(p.text(13.))
                                                .text_color(p.fg_muted)
                                                .child(description),
                                        ),
                                ),
                        )
                        .children(fields.into_iter().map(|(k, v)| field(k, v))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(p.line)
                        .p(px(16.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(p.text(12.))
                                .text_color(p.fg_subtle)
                                .child(
                                    l.pick("↑ ↓ 选择连接　Enter 开始", "↑ ↓ Select   Enter Start"),
                                ),
                        )
                        .child(
                            button(&p, ButtonKind::Primary)
                                .id("task-start")
                                .px(px(22.))
                                .min_h(px(32.))
                                .child(l.pick("开始对话", "Start chat"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    if this.workspace.picker == Some(Picker::NewTask) {
                                        this.choose_result(choice, w, cx);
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
                .child(
                    if !any && !query.is_empty() {
                        Icon::Search
                    } else {
                        Icon::Chat
                    }
                    .tinted(34., p.fg_subtle),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(p.text(17.))
                        .child(if !any && !query.is_empty() {
                            l.pick("没有匹配的连接", "No matching connections")
                        } else if any {
                            l.pick("选择服务器或数据库", "Choose a server or database")
                        } else {
                            l.pick("还没有保存的连接", "No saved connections yet")
                        }),
                )
                .when(any, |el| {
                    el.child(
                        div()
                            .text_size(p.text(13.))
                            .text_color(p.fg_muted)
                            .text_center()
                            .child(l.pick(
                                "在左侧搜索，按 ↑ ↓ 切换预览，按 Enter 开始对话。",
                                "Search on the left. Use ↑ ↓ to preview and Enter to start a chat.",
                            )),
                    )
                })
                .when(!any && !query.is_empty(), |el| {
                    el.child(
                        button(&p, ButtonKind::Secondary)
                            .id("task-reset-search")
                            .child(l.pick("清空搜索", "Clear search"))
                            .on_click(cx.listener(Self::clear_task_search)),
                    )
                })
                .when(!any && query.is_empty(), |el| {
                    el.child(
                        button(&p, ButtonKind::Secondary)
                            .id("empty-add-server")
                            .motion_icon(Icon::Plus, 14., p.icon())
                            .child(l.pick("添加服务器", "Add server"))
                            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                                this.open_new_server(w, cx)
                            })),
                    )
                })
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
                            .child(rust_ops_ui::motion::settle(
                                if adding {
                                    "new-server-form".to_owned()
                                } else {
                                    format!("target-{cursor:?}")
                                },
                                self.motion_enabled(cx),
                                div()
                                    .flex_none()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child(content),
                            )),
                    ),
            )
            .into_any_element()
    }
}
