use super::*;
use crate::gpui_management::note;
use gpui::{div, prelude::*, px, ClickEvent, Div, FontWeight};
use rust_ops_ui::{
    icons::Icon,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};

const PAGE: usize = 8;
const KINDS: [Kind; 6] = [
    Kind::Server,
    Kind::Ssh,
    Kind::Api,
    Kind::Chat,
    Kind::Database,
    Kind::Git,
];

impl Kind {
    fn details(self, l: Language) -> (Icon, &'static str, &'static str) {
        match self {
            Self::Server=>(Icon::Server,l.pick("服务器","Servers"),l.pick("同时移除关联的 SSH 凭据和 Git 授权，保留对话。","Also removes associated SSH credentials and Git grants. Keeps chats.")),
            Self::Ssh=>(Icon::KeyRound,l.pick("SSH 密码与私钥","SSH passwords and keys"),l.pick("可单独移除登录凭据，保留服务器和磁盘上的密钥文件。","Remove saved credentials without deleting servers or key files.")),
            Self::Api=>(Icon::KeyRound,l.pick("模型 API 密钥","Model API keys"),l.pick("保留供应商和模型设置。再次使用时需重新填写密钥。","Keep provider settings. Enter a new key before using the model again.")),
            Self::Chat=>(Icon::Chat,l.pick("对话记录","Conversations"),l.pick("删除所选对话、消息、操作步骤和草稿。保留已保存的记忆。","Remove chats, messages, steps and drafts. Saved memories remain.")),
            Self::Database=>(Icon::Disk,l.pick("数据库连接","Database connections"),l.pick("移除连接、已保存的密码和查询授权。保留数据库及 SQLite 文件。","Remove profiles, saved passwords and query grants. Keeps databases and SQLite files.")),
            Self::Git=>(Icon::Git,l.pick("Git 密钥授权","Git key grants"),l.pick("仅解除仓库授权，服务器上的密钥文件保持不变。","Revoke repository grants. Key files on the server stay in place.")),
        }
    }
}
impl Item {
    fn label(&self, l: Language, servers: &[ServerRecord]) -> String {
        match self {
            Self::Server(s) | Self::Ssh(s) => {
                format!("{} · {}@{}:{}", s.name, s.username, s.host, s.port)
            }
            Self::Api(p) => format!("{} · {}", p.name, p.model),
            Self::Chat(c) => format!(
                "{} · {}",
                crate::display::session_title(l, &c.title),
                chrono::DateTime::from_timestamp_millis(c.updated_at)
                    .map(|t| t
                        .with_timezone(&chrono::Local)
                        .format("%Y/%m/%d %H:%M")
                        .to_string())
                    .unwrap_or_default()
            ),
            Self::Database(p) => p.deletion_label(),
            Self::Git(g) => servers
                .iter()
                .find(|s| s.id == g.server)
                .map_or_else(|| g.repo.clone(), |s| format!("{} · {}", s.name, g.repo)),
        }
    }
}
impl Deletion {
    pub(crate) fn reviewing(&self) -> bool {
        self.review.is_some() || self.busy
    }
    pub(super) fn toggle(&mut self, keys: &[Key]) {
        if self.reviewing() {
            return;
        }
        let clear = keys.iter().all(|k| self.selected.contains(k));
        for key in keys {
            if clear {
                self.selected.remove(key);
            } else {
                self.selected.insert(*key);
            }
        }
        self.notice = None;
    }
}

fn check(p: &OpsPalette, on: bool, partial: bool) -> Div {
    div()
        .size(px(16.))
        .flex_none()
        .rounded(px(4.))
        .border_1()
        .border_color(if on || partial {
            p.accent
        } else {
            p.line_strong
        })
        .flex()
        .items_center()
        .justify_center()
        .when(on || partial, |d| d.bg(p.accent))
        .when(on, |d| d.child(Icon::Check.tinted(12., p.on_accent)))
        .when(partial, |d| {
            d.child(div().w(px(8.)).h(px(2.)).bg(p.on_accent))
        })
}

impl DesktopApp {
    pub(crate) fn deletion_page(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let state = &self.deletion;
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(p.text(13.));
        if state.busy {
            return body.child(note(
                &p,
                l.pick("正在删除本地数据…", "Deleting local data…"),
            ));
        }
        if state.checking.is_some() {
            return body.child(note(
                &p,
                l.pick("正在核对所选记录…", "Checking selected records…"),
            ));
        }
        if let Some(review) = &state.review {
            let plan = &review.confirmed;
            body=body.child(div().font_weight(FontWeight::SEMIBOLD).text_size(p.text(16.)).child(l.pick("确认删除所选数据？","Delete selected data?")))
                .child(note(&p,l.pick("删除后无法撤销。只清理本机保存的数据，服务器和数据库中的内容保持不变。","This cannot be undone. Only local app data will be removed. Server and database contents are unchanged.")));
            for kind in KINDS {
                let rows: Vec<_> = plan.items.iter().filter(|i| i.key().0 == kind).collect();
                if rows.is_empty() {
                    continue;
                }
                let (icon, label, help) = kind.details(l);
                let expanded = state.review_details == Some(kind);
                let limit = if expanded { rows.len() } else { 3 };
                let names = rows
                    .iter()
                    .take(limit)
                    .map(|i| i.label(l, &self.servers).replace(['\r', '\n'], " "))
                    .collect::<Vec<_>>()
                    .join("\n");
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .pb(px(10.))
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .items_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(icon.tinted(16., p.fg_muted))
                                .child(format!("{label} · {}", rows.len())),
                        )
                        .child(note(&p, help))
                        .child(
                            div()
                                .w_full()
                                .text_size(p.text(12.))
                                .text_color(p.fg_muted)
                                .child(names),
                        )
                        .when(rows.len() > 3, |d| {
                            d.child(
                                div().flex().child(
                                    button(&p, ButtonKind::Ghost)
                                        .id(format!("details-{kind:?}"))
                                        .child(if expanded {
                                            l.pick("收起明细", "Show less").to_string()
                                        } else {
                                            format!(
                                                "{} · {}",
                                                l.pick("查看全部", "Show all"),
                                                rows.len()
                                            )
                                        })
                                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                            a.deletion.review_details = (!expanded).then_some(kind);
                                            cx.notify();
                                        })),
                                ),
                            )
                        }),
                );
            }
            if plan.replace.is_some() {
                body = body.child(note(
                    &p,
                    l.pick(
                        "当前对话将被删除，随后打开一个空白对话。",
                        "The current chat will be replaced with an empty one.",
                    ),
                ));
            }
            if plan.items.iter().any(Item::linked) {
                body = body.child(note(&p, linked_note(l)));
            }
            return body.child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("revise-delete")
                            .child(l.pick("返回修改", "Back"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.deletion.review = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Danger)
                            .id("confirm-local-delete")
                            .child(format!(
                                "{} · {}",
                                l.pick("永久删除", "Delete permanently"),
                                plan.items.len()
                            ))
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, _, cx| a.confirm_deletion(cx)),
                            ),
                    ),
            );
        }
        let inventory = self.deletion_inventory();
        let count = inventory
            .iter()
            .filter(|i| i.selected(&state.selected))
            .count();
        body = body.child(self.diagnostic_controls(cx)).child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(l.pick("删除本机数据", "Delete local data")),
        );
        body=body.child(note(&p,l.pick("勾选整类，或展开后单独选择。只清理本机数据，下一步可核对明细。","Select a category or expand it to choose items. Review local changes before deleting.")));
        if let Some((msg, error)) = &state.notice {
            body = body.child(
                div()
                    .text_color(if *error { p.danger } else { p.success })
                    .child(msg.clone()),
            );
        }
        let mut list = div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.line)
            .rounded(px(9.))
            .overflow_hidden();
        for kind in KINDS {
            let rows = inventory
                .iter()
                .filter(|i| i.key().0 == kind)
                .collect::<Vec<_>>();
            let total = rows.len();
            let selected = rows.iter().filter(|r| r.selected(&state.selected)).count();
            let editable = rows
                .iter()
                .filter(|r| !r.included(&state.selected))
                .map(|r| r.key())
                .collect::<Vec<_>>();
            let open = state.expanded == Some(kind);
            let (icon, label, hint) = kind.details(l);
            let full = selected > 0 && selected == total;
            let partial = selected > 0 && !full;
            let locked = editable.is_empty();
            let toggle = div()
                .id(format!("select-{kind:?}"))
                .py(px(12.))
                .px(px(12.))
                .aria_label(label)
                .role(gpui::Role::CheckBox)
                .aria_toggled(if full {
                    gpui::Toggled::True
                } else if partial {
                    gpui::Toggled::Mixed
                } else {
                    gpui::Toggled::False
                })
                .child(check(&p, full, partial))
                .when(locked, |d| d.opacity(0.42))
                .when(!locked, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                            a.deletion.toggle(&editable);
                            cx.notify();
                        }))
                });
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .pr(px(12.))
                    .when(kind != Kind::Server, |d| {
                        d.border_t_1().border_color(p.hairline)
                    })
                    .child(toggle)
                    .child(
                        div()
                            .id(format!("expand-{kind:?}"))
                            .flex_1()
                            .min_w(px(0.))
                            .py(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .when(total > 0, |d| {
                                d.cursor_pointer()
                                    .hover(move |s| s.text_color(p.accent))
                                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                        a.deletion.expanded = (!open).then_some(kind);
                                        a.deletion.offset = 0;
                                        cx.notify();
                                    }))
                            })
                            .child(icon.tinted(16., p.fg_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                                    .child(
                                        div()
                                            .mt(px(2.))
                                            .text_size(p.text(12.))
                                            .text_color(p.fg_subtle)
                                            .child(hint),
                                    ),
                            )
                            .child(
                                div()
                                    .text_color(if selected > 0 { p.accent } else { p.fg_muted })
                                    .child(if selected > 0 {
                                        format!("{selected} / {total}")
                                    } else {
                                        total.to_string()
                                    }),
                            )
                            .child(
                                (if open { Icon::Down } else { Icon::Next }).tinted(
                                    13.,
                                    if total > 0 { p.fg_muted } else { p.line_strong },
                                ),
                            ),
                    ),
            );
            if open && total > 0 {
                let offset = state.offset.min((total - 1) / PAGE * PAGE);
                for item in rows.iter().skip(offset).take(PAGE) {
                    let key = item.key();
                    let on = item.selected(&state.selected);
                    let required = item.included(&state.selected);
                    let name = item.label(l, &self.servers).replace(['\r', '\n'], " ");
                    list = list.child(
                        div()
                            .id(format!("local-row-{key:?}"))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pl(px(39.))
                            .pr(px(14.))
                            .py(px(8.))
                            .bg(p.surface2)
                            .role(gpui::Role::CheckBox)
                            .aria_label(name.clone())
                            .aria_toggled(if on {
                                gpui::Toggled::True
                            } else {
                                gpui::Toggled::False
                            })
                            .tooltip(crate::gpui_chrome::hint(&p, &name))
                            .child(check(&p, on, false))
                            .child(div().min_w(px(0.)).flex_1().truncate().child(name))
                            .when(required || item.linked(), |d| {
                                d.child(div().text_color(p.fg_subtle).text_size(p.text(12.)).child(
                                    if required {
                                        l.pick("随服务器移除", "With server")
                                    } else {
                                        l.pick("旧版关联", "Linked")
                                    },
                                ))
                            })
                            .when(!required, |d| {
                                d.cursor_pointer().hover(move |s| s.bg(p.hover)).on_click(
                                    cx.listener(move |a, _: &ClickEvent, _, cx| {
                                        a.deletion.toggle(&[key]);
                                        cx.notify();
                                    }),
                                )
                            }),
                    );
                }
                if total > PAGE {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(10.))
                            .pr(px(10.))
                            .when(offset > 0, |d| {
                                d.child(
                                    button(&p, ButtonKind::Ghost)
                                        .id("data-prev")
                                        .child(l.pick("上一页", "Previous"))
                                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                            a.deletion.offset = offset - PAGE;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(format!(
                                "{} – {} / {total}",
                                offset + 1,
                                (offset + PAGE).min(total)
                            ))
                            .when(offset + PAGE < total, |d| {
                                d.child(
                                    button(&p, ButtonKind::Ghost)
                                        .id("data-next")
                                        .child(l.pick("下一页", "Next"))
                                        .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                            a.deletion.offset = offset + PAGE;
                                            cx.notify();
                                        })),
                                )
                            }),
                    );
                }
            }
        }
        body = body.child(list);
        if inventory.iter().any(Item::linked) {
            body = body.child(note(&p, linked_note(l)));
        }
        body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(format!("{} {count}", l.pick("已选", "Selected")))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .when(count > 0, |d| {
                            d.child(
                                button(&p, ButtonKind::Ghost)
                                    .id("reset-deletion")
                                    .child(l.pick("清空选择", "Clear selection"))
                                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                        a.deletion = Default::default();
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            button(&p, ButtonKind::Primary)
                                .id("review-deletion")
                                .child(l.pick("核对所选数据", "Review selection"))
                                .when(count == 0, |d| d.opacity(0.42).cursor_default())
                                .when(count > 0, |d| {
                                    d.on_click(
                                        cx.listener(|a, _: &ClickEvent, _, cx| {
                                            a.review_deletion(cx)
                                        }),
                                    )
                                }),
                        ),
                ),
        )
    }
}
fn linked_note(l: Language) -> &'static str {
    l.pick(
        "旧版凭据只解除关联，原凭据库中的内容会保留。",
        "Linked credentials are detached only. Their original vault entries remain.",
    )
}
