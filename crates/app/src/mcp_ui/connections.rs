use super::*;
impl DesktopApp {
    pub fn connections_ui(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let state = &self.workspace.mcp;
        let setup = &state.setup;
        let mut body = div().w_full().flex().flex_col().gap(px(10.));
        let l = self.lang();
        let mut rows = Vec::new();
        for s in &state.local {
            let mut row = div()
                .flex()
                .flex_col()
                .p(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.hairline)
                .gap(px(7.));
            let connected = s.enabled && s.status == "connected";
            let count = s.tools.iter().filter(|t| t.enabled).count();
            let status = if !s.enabled {
                l.pick("已停用", "Disabled")
            } else if connected {
                l.pick("已连接", "Connected")
            } else if s.status == "unknown" {
                l.pick("待检测", "Not tested")
            } else {
                l.pick("检测失败", "Check failed")
            };
            let scope = s
                .binding
                .server_id
                .as_ref()
                .map(|id| {
                    self.servers
                        .iter()
                        .find(|v| v.id.to_string() == *id)
                        .map(|server| server.name.as_str())
                        .unwrap_or(l.pick("指定服务器", "Restricted server"))
                })
                .unwrap_or(l.pick("全局", "Global"));
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(s.name.clone()),
                    )
                    .child(crate::gpui_management::note(
                        &p,
                        format!("{} · {scope}", s.transport),
                    ))
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(if connected {
                                p.success
                            } else if s.error.is_some() {
                                p.danger
                            } else {
                                p.fg_muted
                            })
                            .child(status),
                    ),
            );
            if let Some(message) = &s.error {
                row = row.child(
                    div()
                        .text_color(p.danger)
                        .text_size(p.text(12.))
                        .child(diagnostic(message)),
                );
            }
            let mut actions = div().flex().items_center().flex_wrap().gap(px(4.));
            for (key, label) in [
                (
                    "expand",
                    format!(
                        "{} {count}/{}",
                        l.pick("启用工具", "Enabled tools"),
                        s.tools.len()
                    ),
                ),
                ("edit", l.pick("编辑", "Edit").into()),
                ("test", l.pick("重新检测", "Retest").into()),
                (
                    "delete",
                    if setup.remove.as_ref() == Some(&s.id) {
                        l.pick("确认移除", "Confirm removal")
                    } else {
                        l.pick("移除", "Remove")
                    }
                    .into(),
                ),
            ] {
                let id = s.id.clone();
                actions = actions.child(
                    button(&p, ButtonKind::Ghost)
                        .id(format!("{key}-{id}"))
                        .child(label)
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            if key == "edit" {
                                a.edit_mcp(&id, w, cx)
                            } else if key == "expand" {
                                let st = &mut a.workspace.mcp.setup;
                                st.expanded = if st.expanded.as_ref() == Some(&id) {
                                    None
                                } else {
                                    Some(id.clone())
                                };
                                cx.notify()
                            } else {
                                a.update_connection(key, id.clone(), None, cx)
                            }
                        })),
                );
            }
            row = row.child(actions);
            if setup.expanded.as_ref() == Some(&s.id) {
                for t in &s.tools {
                    let id = s.id.clone();
                    let enabled = t.enabled;
                    let name = t.name.clone();
                    let risk = match t.effect() {
                        mcp::McpEffect::DeclaredReadOnly => {
                            l.pick("声明只读 · 未验证", "Read-only claim · unverified")
                        }
                        mcp::McpEffect::Unknown => {
                            l.pick("影响未知 · 需确认", "Unknown impact · review")
                        }
                        mcp::McpEffect::Write => l.pick("可能写入 · 需确认", "May write · review"),
                    };
                    row = row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .border_t_1()
                            .border_color(p.hairline)
                            .pt(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(div().truncate().child(name.clone()))
                                    .child(crate::gpui_management::note(&p, risk)),
                            )
                            .child(
                                button(
                                    &p,
                                    if enabled {
                                        ButtonKind::Secondary
                                    } else {
                                        ButtonKind::Ghost
                                    },
                                )
                                .id(format!("tool-{id}-{name}"))
                                .child(if enabled {
                                    l.pick("✓ 已启用", "✓ Enabled")
                                } else {
                                    l.pick("○ 已停用", "○ Disabled")
                                })
                                .on_click(cx.listener(
                                    move |a, _: &ClickEvent, _, cx| {
                                        a.update_connection(
                                            "toggle",
                                            id.clone(),
                                            Some((name.clone(), !enabled)),
                                            cx,
                                        )
                                    },
                                )),
                            ),
                    );
                }
            }
            rows.push(row)
        }
        if !setup.form_open && !state.local.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(crate::gpui_management::note(
                                &p,
                                setup.message.clone().unwrap_or_else(|| {
                                    l.pick(
                                        "仅显示当前数据目录中的配置。",
                                        "Configurations for this profile only.",
                                    )
                                    .into()
                                }),
                            )),
                    )
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("mcp-new")
                            .child(l.pick("添加连接", "Add connection"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                if !a.workspace.mcp.setup.busy {
                                    a.workspace.mcp.setup.form_open = true;
                                    cx.notify()
                                }
                            })),
                    ),
            );
            return body.children(rows).into_any_element();
        }
        body=body.child(div().mt(px(10.)).font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(if setup.editing.is_some(){l.pick("编辑 MCP 连接","Edit MCP connection")}else{l.pick("添加 MCP 连接","Add MCP connection")}))
            .child(div().text_size(p.text(12.)).line_height(p.text(19.)).text_color(p.fg_muted)
                .child(l.pick("保存并检测会访问服务或启动本地程序。请使用可信地址，地址和参数中请勿包含密钥。按需检索工具。声明只读且无写入信号时可直接调用，其他调用需确认。",
                    "Testing contacts the server or starts a local program. Only use trusted endpoints and keep secrets out of addresses and arguments. Consistent read-only declarations allow direct use. Other calls require confirmation.")));
        for (label, input) in [
            (l.pick("连接名称", "Name"), &setup.name),
            (
                l.pick("服务地址或程序路径", "URL or executable"),
                &setup.address,
            ),
            (
                l.pick("启动参数（可选）", "Arguments (optional)"),
                &setup.args,
            ),
            (
                l.pick(
                    "请求头或环境变量 · JSON，值保存到系统凭据库",
                    "Headers or environment · JSON, values in system vault",
                ),
                &setup.secrets,
            ),
        ] {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(div().text_size(p.text(13.)).child(label))
                    .child(
                        div()
                            .bg(p.surface1)
                            .rounded(px(5.))
                            .border_1()
                            .border_color(p.line)
                            .px(px(10.))
                            .py(px(8.))
                            .child(input.clone()),
                    ),
            );
        }
        let current = setup.scope.scope.as_str();
        let mut scope = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(l.pick("可用范围", "Available to"));
        for (server, label) in std::iter::once((None, l.pick("全局", "Global").to_owned())).chain(
            self.servers
                .iter()
                .map(|s| (Some(s.id.to_string()), s.name.clone())),
        ) {
            let selected = if current == "onlyServer" {
                setup.scope.server_id == server
            } else {
                current == "global" && server.is_none()
            };
            scope = scope.child(
                button(
                    &p,
                    if selected {
                        ButtonKind::Primary
                    } else {
                        ButtonKind::Secondary
                    },
                )
                .id(format!("binding-{server:?}"))
                .child(label)
                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                    if a.workspace.mcp.setup.busy {
                        return;
                    }
                    a.workspace.mcp.setup.scope = mcp::McpScope {
                        scope: if server.is_some() {
                            "onlyServer"
                        } else {
                            "global"
                        }
                        .into(),
                        server_id: server.clone(),
                        workspace_id: None,
                    };
                    cx.notify();
                })),
            );
        }
        let mut required = setup.required.clone();
        if let Some(existing) = &setup.editing {
            required.extend(
                existing
                    .env
                    .iter()
                    .chain(&existing.headers)
                    .map(|k| k.name.clone()),
            )
        }
        if !required.is_empty() {
            body = body.child(crate::gpui_management::note(
                &p,
                format!(
                    "{} {}",
                    l.pick(
                        "凭据字段（已有值留空保留）",
                        "Credentials (blank retains existing)"
                    ),
                    required.join(", ")
                ),
            ))
        }
        body.child(scope)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(4.))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .when_some(setup.message.clone(), |el, msg| el.child(msg)),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("mcp-clear")
                            .child(l.pick("取消", "Cancel"))
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                if !a.workspace.mcp.setup.busy {
                                    a.workspace.mcp.setup.clear(cx);
                                    cx.notify()
                                }
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("mcp-add-native")
                            .flex_none()
                            .child(if setup.busy {
                                l.pick("处理中…", "Working…")
                            } else if setup.catalog.is_some()
                                && setup.editing.is_none()
                                && !setup.address.read(cx).text().starts_with("http")
                            {
                                l.pick("下载并检测", "Download & test")
                            } else {
                                l.pick("保存并检测", "Save & test")
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.update_connection("add", String::new(), None, cx)
                            })),
                    ),
            )
            .children(rows)
            .into_any_element()
    }
}
