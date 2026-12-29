//! Manual notes and separate, read-only server correction records.
use crate::{
    gpui_app::{run_background, DesktopApp},
    gpui_management::note,
};
use gpui::{div, prelude::*, px, ClickEvent, Context, Div, Entity, FontWeight, Window};
use rust_ops_storage::library::{Memory, MemoryAction};
use rust_ops_ui::{
    icons::{Icon, IconInk, MotionIcon},
    text_area::TextArea,
    text_input::TextInput,
    theme::OpsPalette,
    widgets::{button, ButtonKind},
};

pub(crate) struct MemoryUi {
    pub(crate) items: Vec<Memory>,
    corrections: Vec<crate::recovery::Record>,
    pub title: Entity<TextInput>,
    pub text: Entity<TextArea>,
    editing: Option<Option<(String, i64)>>,
    pub removing: Option<String>,
    pending: bool,
    error: Option<String>,
}

impl MemoryUi {
    pub fn new(p: &OpsPalette, cx: &mut Context<DesktopApp>) -> Self {
        Self {
            items: vec![],
            corrections: vec![],
            title: cx.new(|cx| TextInput::new("", false, p.fg.into(), p.text(13.), cx)),
            text: cx.new(|cx| TextArea::new("", p.fg.into(), p.text(14.), cx)),
            editing: None,
            removing: None,
            pending: false,
            error: None,
        }
    }
    pub fn apply_theme(&self, p: &OpsPalette, cx: &mut Context<DesktopApp>) {
        self.text.update(cx, |i, cx| {
            i.set_color(p.fg.into(), cx);
            i.set_font_size(p.text(14.), cx);
        });
    }
}

impl DesktopApp {
    pub(crate) fn load_memories(&mut self, cx: &mut Context<Self>) {
        self.memory_action(MemoryAction::List, cx);
    }
    fn memory_action(&mut self, action: MemoryAction, cx: &mut Context<Self>) {
        self.update_memory(action, None, cx);
    }

    fn update_memory(
        &mut self,
        action: MemoryAction,
        forget: Option<crate::recovery::Record>,
        cx: &mut Context<Self>,
    ) {
        let m = &mut self.workspace.memory;
        if m.pending {
            return;
        }
        let refresh = matches!(action, MemoryAction::List);
        m.pending = true;
        m.error = None;
        let store = self.store.clone();
        run_background(
            cx,
            async move {
                if let Some(item) = forget {
                    item.delete(&store)?;
                }
                Ok::<_, anyhow::Error>((
                    store.user_memories(action)?,
                    crate::recovery::list(&store, None)?,
                ))
            },
            move |app, result, cx| {
                let l = app.lang();
                let m = &mut app.workspace.memory;
                m.pending = false;
                match result {
                    Ok((rows, corrections)) => {
                        m.items = rows;
                        m.corrections = corrections;
                        m.removing = None;
                        if !refresh {
                            m.editing = None;
                            m.removing = None;
                            m.title.update(cx, |i, cx| i.reset_text(cx));
                            m.text.update(cx, |i, cx| i.reset_text(cx));
                        }
                    }
                    Err(e) => {
                        m.error = Some(
                            match e.to_string().as_str() {
                                "sensitive" => l.pick(
                                    "请勿在记忆中保存密码、密钥或令牌。",
                                    "Do not store credentials in memories.",
                                ),
                                "invalid length" => l.pick(
                                    "请输入 1 到 800 字的内容，标题最多 120 字。",
                                    "Enter 1–800 characters and a title of up to 120 characters.",
                                ),
                                "changed" => l.pick(
                                    "这条记忆已更改。请刷新后重新编辑。",
                                    "The memory changed. Refresh before editing.",
                                ),
                                _ => l.pick(
                                    "无法读取或保存本地记忆，请重试。",
                                    "Could not read or save memories. Try again.",
                                ),
                            }
                            .to_owned(),
                        )
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }
    fn edit_memory(&mut self, item: Option<&Memory>, w: &mut Window, cx: &mut Context<Self>) {
        let m = &mut self.workspace.memory;
        if m.pending {
            return;
        }
        m.editing = Some(item.map(|v| (v.id.clone(), v.updated)));
        m.error = None;
        m.removing = None;
        m.title.update(cx, |i, cx| {
            i.set_text(item.map(|v| v.title.clone()).unwrap_or_default(), w, cx)
        });
        m.text.update(cx, |i, cx| {
            i.set_text(item.map(|v| v.content.clone()).unwrap_or_default(), w, cx);
            w.focus(&i.focus_handle_clone(), cx);
        });
        cx.notify();
    }
    pub(crate) fn memory_page(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let m = &self.workspace.memory;
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when_some(m.error.clone(), |b, e| {
                b.child(div().text_color(p.danger).child(e))
            });
        if let Some(existing) = &m.editing {
            let existing = existing.clone();
            return body
                .child(l.pick("记忆标题（可选）", "Title (optional)"))
                .child(
                    div()
                        .p(px(10.))
                        .border_1()
                        .border_color(p.line)
                        .rounded_md()
                        .child(m.title.clone()),
                )
                .child(l.pick("记忆内容", "Memory"))
                .child(
                    div()
                        .p(px(12.))
                        .min_h(px(140.))
                        .border_1()
                        .border_color(p.line)
                        .rounded_md()
                        .child(m.text.clone()),
                )
                .child(note(
                    &p,
                    l.pick(
                        "最多 800 字。请勿填写凭据。",
                        "Up to 800 characters. Keep credentials out.",
                    ),
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .justify_end()
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("cancel-memory")
                                .child(l.pick("取消", "Cancel"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    if !this.workspace.memory.pending {
                                        this.workspace.memory.editing = None;
                                        this.workspace.memory.error = None;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Primary)
                                .id("save-memory")
                                .child(if m.pending {
                                    l.pick("保存中…", "Saving…")
                                } else {
                                    l.pick("保存", "Save")
                                })
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    let m = &this.workspace.memory;
                                    let action = MemoryAction::Save {
                                        existing: existing.clone(),
                                        title: m.title.read(cx).text(),
                                        content: m.text.read(cx).text(),
                                    };
                                    this.memory_action(action, cx);
                                })),
                        ),
                );
        }
        if !m.corrections.is_empty() {
            body = body
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                    "{} · {}",
                    l.pick("操作自动纠错", "Automatic corrections"),
                    m.corrections.len()
                )))
                .child(note(
                    &p,
                    if self.config.ui.disable_recovery_memory {
                        l.pick(
                            "已停用，不再读取或新增。",
                            "Disabled. New requests will not read or save methods.",
                        )
                    } else {
                        l.pick(
                            "仅供同一服务器的相关任务参考，30 天后过期。",
                            "Relevant tasks on the same server only. Expires after 30 days.",
                        )
                    },
                ));
            for item in &m.corrections {
                let key = item.key();
                let record = item.clone();
                let host = self
                    .servers
                    .iter()
                    .find(|s| s.id == item.server)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| l.pick("未知服务器", "Unknown server").to_owned());
                let date = chrono::DateTime::from_timestamp_millis(item.updated)
                    .map(|t| {
                        t.with_timezone(&chrono::Local)
                            .format("%m/%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                let mut line = div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(Icon::Memory.tinted(14., p.fg_muted))
                    .child(item.title(l))
                    .child(div().min_w(px(0.)).truncate().child(host))
                    .child(note(&p, date))
                    .child(div().flex_1());
                if m.removing.as_ref() == Some(&key) {
                    line = line
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id(format!("keep-{key}"))
                                .child(l.pick("取消", "Cancel"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.workspace.memory.removing = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Danger)
                                .id(format!("forget-{key}"))
                                .child(l.pick("确认删除", "Confirm delete"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.update_memory(MemoryAction::List, Some(record.clone()), cx)
                                })),
                        );
                } else {
                    line = line.child(
                        button(&p, ButtonKind::Ghost)
                            .id(format!("delete-{key}"))
                            .child(l.pick("删除", "Delete"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.workspace.memory.removing = Some(key.clone());
                                cx.notify();
                            })),
                    );
                }
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pb(px(10.))
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(line)
                        .when(!self.config.ui.hide_memory_preview, |d| {
                            let (failed, verified) = item.evidence(l);
                            let row = |label: &'static str, detail: &'static str, color| {
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .items_start()
                                    .text_size(p.text(13.))
                                    .child(div().flex_none().text_color(color).child(label))
                                    .child(div().min_w(px(0.)).child(detail))
                            };
                            d.child(row(l.pick("失败", "Failed"), failed, p.danger))
                                .child(row(l.pick("成功", "Succeeded"), verified, p.success))
                                .child(note(&p, item.text(l)))
                        }),
                );
            }
        }
        body =
            body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(note(
                        &p,
                        l.pick("本机保存的记忆", "Memories saved on this device"),
                    ))
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("add-memory")
                            .motion_icon(Icon::Plus, 14., IconInk::solid(p.on_accent))
                            .child(l.pick("添加记忆", "Add memory"))
                            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                                this.edit_memory(None, w, cx)
                            })),
                    ),
            );
        if m.items.is_empty() && m.corrections.is_empty() {
            return body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py(px(80.))
                    .gap(px(15.))
                    .child(Icon::Memory.tinted(32., p.fg_subtle))
                    .child(if m.pending {
                        l.pick("正在读取…", "Loading…")
                    } else {
                        l.pick("暂无已保存的记忆", "No saved memories")
                    })
                    .child(note(
                        &p,
                        l.pick(
                            "保存常用偏好或项目约定，在对话中按需插入。",
                            "Save preferences and project notes to insert into a chat.",
                        ),
                    )),
            );
        }
        for item in &m.items {
            let entry = item.clone();
            let content = item.content.clone();
            let id = item.id.clone();
            let revision = item.updated;
            let removing = m.removing.as_ref() == Some(&id);
            let mut actions = div().flex().items_center().gap(px(6.)).flex_wrap();
            if removing {
                actions = actions
                    .child(l.pick("确认删除这条记忆？", "Delete this memory?"))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id(format!("keep-{id}"))
                            .child(l.pick("取消", "Cancel"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.workspace.memory.removing = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Danger)
                            .id(format!("confirm-{id}"))
                            .child(l.pick("确认删除", "Delete"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.memory_action(MemoryAction::Delete(id.clone(), revision), cx)
                            })),
                    );
            } else {
                actions = actions
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id(format!("insert-{id}"))
                            .child(l.pick("插入对话", "Insert into chat"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.close_settings(w, cx);
                                this.workspace.expanded = false;
                                this.composer.update(cx, |input, cx| {
                                    let mut draft = input.text();
                                    if !draft.is_empty() {
                                        draft.push('\n');
                                    }
                                    draft.push_str(&content);
                                    input.set_text(draft, w, cx);
                                });
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id(format!("edit-{id}"))
                            .child(l.pick("编辑", "Edit"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.edit_memory(Some(&entry), w, cx)
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id(format!("delete-{id}"))
                            .child(l.pick("删除", "Delete"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.workspace.memory.removing = Some(id.clone());
                                cx.notify();
                            })),
                    );
            }
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(
                        if item.title.is_empty() {
                            l.pick("未命名记忆", "Untitled memory").to_string()
                        } else {
                            item.title.clone()
                        },
                    ))
                    .when(item.from_chat, |b| {
                        let label = item
                            .server_id
                            .as_ref()
                            .map(|id| {
                                self.servers
                                    .iter()
                                    .find(|s| s.id.to_string() == *id)
                                    .map(|s| s.name.as_str())
                                    .unwrap_or(l.pick("服务器不可用", "Server unavailable"))
                            })
                            .unwrap_or(l.pick("全局", "Global"));
                        b.child(note(
                            &p,
                            format!("{} · {label}", l.pick("对话记忆", "Chat note")),
                        ))
                    })
                    .when(!self.config.ui.hide_memory_preview, |b| {
                        b.child(note(&p, item.content.clone()))
                    })
                    .child(actions),
            );
        }
        body
    }
}
