use super::*;
fn split(s: String) -> Vec<String> {
    s.split([',', '，'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}
impl DesktopApp {
    fn edited_work(&self) -> Override {
        self.workspace
            .work
            .scope
            .as_ref()
            .and_then(|id| self.config.ui.work.by_server.get(id))
            .cloned()
            .unwrap_or_else(|| self.defaults())
    }
    pub(crate) fn load_work_fields(&mut self, cx: &mut Context<Self>) {
        if self.workspace.work.scope != self.work_id() {
            self.workspace.work.scope = None;
        }
        let v = self.edited_work();
        let p = &v.policy;
        let o = &self.config.ui.work;
        let model = self.active_model_key();
        let budget = model
            .as_ref()
            .and_then(|key| o.model_budgets.get(key))
            .map(|v| v.to_string())
            .unwrap_or_default();
        let prices = model
            .as_ref()
            .and_then(|key| o.rates.get(key))
            .map(|values| values.map(|v| v.to_string()).join(", "))
            .unwrap_or_default();
        for (i, val) in [
            o.proxy.clone(),
            o.bypass.clone(),
            p.deny.join(", "),
            p.ask.join(", "),
            p.allow.join(", "),
            p.paths.join(", "),
            v.inspector,
            String::new(),
            String::new(),
            if v.budget == 0 { 48 } else { v.budget }.to_string(),
            if v.threshold == 0 { 100 } else { v.threshold }.to_string(),
            budget,
            prices,
        ]
        .into_iter()
        .enumerate()
        {
            self.workspace.work.fields[i].update(cx, |x, cx| x.prefill(val, cx));
        }
    }
    fn save_work_fields(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        let scope = self.workspace.work.scope.clone();
        if scope.is_some() && self.work_id() != scope {
            self.notify_error("当前连接已变化，请重新选择目标。");
            return;
        }
        let input = |i: usize| {
            self.workspace.work.fields[i]
                .read(cx)
                .text()
                .trim()
                .to_owned()
        };
        let mut v = self.edited_work();
        if tab == SettingsTab::Skills {
            let (name, text) = (input(7), input(8));
            if name.is_empty()
                || name.len() > 64
                || name
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == '/')
                || text.is_empty()
                || text.len() > 8192
            {
                self.notify_error("请填写无空格的技能名称和执行指引，指引不超过 8 KiB。");
                return;
            }
            if rust_ops_agent::runner::builtin_skills()
                .any(|(key, _)| key.eq_ignore_ascii_case(&name))
                || ["opskey", "自动化", "值守", "发布"].contains(&name.as_str())
            {
                self.notify_error("该名称已由内置功能使用。");
                return;
            }
            if [&name, &text]
                .iter()
                .any(|s| rust_ops_common::opskey::mask(s) != s.as_str() || s.contains("opskey://"))
            {
                self.notify_error("请勿在自定义技能中包含凭据。");
                return;
            }
            self.config.ui.work.skills.insert(name, text);
        } else if tab == SettingsTab::Network {
            let (url, bypass) = (input(0), input(1));
            if let Err(e) = rust_ops_common::network::configure(&url, &bypass) {
                self.notify_error(e);
                return;
            }
            self.config.ui.work.proxy = url;
            self.config.ui.work.bypass = bypass;
        } else {
            let clean = |s: &str| rust_ops_common::opskey::mask(s) == s && !s.contains("opskey://");
            if (2..9).any(|i| !clean(&input(i))) {
                self.notify_error("请移除规则或技能中的凭据，改用 OPSKey 绑定的连接。");
                return;
            }
            if tab == SettingsTab::Rules {
                v.policy.deny = split(input(2));
                v.policy.ask = split(input(3));
                v.policy.allow = split(input(4));
                v.policy.paths = split(input(5));
                if v.policy.paths.iter().any(|s| !s.starts_with('/')) {
                    self.notify_error("保护路径须为绝对路径");
                    return;
                }
            } else {
                v.inspector = input(6);
                let (Ok(b @ 8..=1024), Ok(t @ 50..=100)) =
                    (input(9).parse::<usize>(), input(10).parse::<usize>())
                else {
                    self.notify_error("上下文须为 8–1024 KiB，压缩阈值须为 50–100%。");
                    return;
                };
                if !v.inspector.is_empty() && !crate::conversation_model::valid_model(&v.inspector)
                {
                    self.notify_error("请输入有效的模型 ID。");
                    return;
                }
                v.budget = b;
                v.threshold = t;
                if scope.is_none() {
                    if let Some(model) = self.active_model_key() {
                        let budget = input(11);
                        let prices = input(12);
                        if !budget.is_empty() && !matches!(budget.parse::<usize>(), Ok(8..=1024)) {
                            self.notify_error("型号预算须为 8–1024 KiB，或留空继承。");
                            return;
                        }
                        let rates = usage::parse_rates(&prices);
                        if !prices.is_empty() && rates.is_none() {
                            self.notify_error("请输入三项非负单价，用逗号分隔。");
                            return;
                        }
                        let w = &mut self.config.ui.work;
                        if let Some(rates) = rates {
                            w.rates.insert(model.clone(), rates);
                        } else {
                            w.rates.remove(&model);
                        }
                        if let Ok(n) = budget.parse() {
                            w.model_budgets.insert(model, n);
                        } else {
                            w.model_budgets.remove(&model);
                        }
                    }
                }
            }
            self.save_overrides(scope, v);
        }
        self.load_work_fields(cx);
        self.persist_config();
        cx.notify();
        self.runtime.events().notify(
            rust_ops_common::events::NoticeLevel::Success,
            "设置已保存，新请求生效。",
        );
    }
    fn save_overrides(&mut self, scope: Option<String>, v: Override) {
        if let Some(id) = scope {
            self.config.ui.work.by_server.insert(id, v);
        } else {
            let w = &mut self.config.ui.work;
            w.always_review = v.always_review;
            w.depth = v.depth;
            w.policy = v.policy;
            w.budget = v.budget;
            w.threshold = v.threshold;
            w.inspector = v.inspector;
        }
    }
    pub(crate) fn workflow_page(&self, tab: SettingsTab, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let w = &self.config.ui.work;
        let v = self.edited_work();
        let scoped = self.workspace.work.scope.is_some();
        let mut page = div().flex().flex_col().gap(px(14.)).text_size(p.text(13.));
        let field = |i: usize, label: &str| {
            crate::gpui_settings::label_input(&p, label, self.workspace.work.fields[i].clone())
        };
        if tab == SettingsTab::Skills {
            page = page
                .child(crate::gpui_settings::setting_block(
                    &p,
                    l.pick("自定义技能", "Custom skills"),
                    l.pick(
                        "在对话输入 / 选择技能，指引会先填入草稿，发送前可修改。",
                        "Type / in the composer to insert a skill draft before sending.",
                    ),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(field(
                            7,
                            l.pick("技能名称（无空格）", "Skill name (no spaces)"),
                        ))
                        .child(field(
                            8,
                            l.pick(
                                "执行指引（同名会更新）",
                                "Prompt instructions (same name updates)",
                            ),
                        ))
                        .child(
                            div().flex().justify_end().pt(px(2.)).child(
                                button(&p, ButtonKind::Primary)
                                    .id("save-skill")
                                    .h(px(30.))
                                    .px(px(12.))
                                    .py(px(0.))
                                    .rounded(px(6.))
                                    .child(l.pick("保存技能", "Save skill"))
                                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                        a.save_work_fields(tab, cx)
                                    })),
                            ),
                        ),
                ))
                .when(!w.skills.is_empty(), |d| {
                    d.child(rust_ops_ui::widgets::h_line(p.hairline)).child(
                        crate::gpui_panels::section_label(
                            &p,
                            l.pick("已保存的自定义技能", "Saved custom skills"),
                        ),
                    )
                });
            for (i, (name, value)) in w.skills.iter().enumerate() {
                let key = name.clone();
                page = page.child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(9.))
                        .rounded_lg()
                        .bg(p.app)
                        .border_1()
                        .border_color(p.line)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(format!("/{name}")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(p.fg_muted)
                                .child(value.clone()),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id(("delete-skill", i))
                                .h(px(26.))
                                .px(px(8.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child(l.pick("移除", "Remove"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.config.ui.work.skills.remove(&key);
                                    a.persist_config();
                                    cx.notify()
                                })),
                        ),
                );
            }
            page = page.child(rust_ops_ui::widgets::h_line(p.hairline)).child(
                crate::gpui_panels::section_label(
                    &p,
                    l.pick("内置技能 · 按需使用", "Built-in skills"),
                ),
            );
            for (name, value) in rust_ops_agent::runner::builtin_skills() {
                page = page.child(
                    div()
                        .border_b_1()
                        .border_color(p.hairline)
                        .pb(px(9.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(format!("/{name}")),
                        )
                        .child(note(&p, value)),
                );
            }
            return page;
        }
        if tab == SettingsTab::Network {
            page = page
                .child(crate::gpui_settings::setting_block(
                    &p,
                    l.pick("网络与代理", "Proxy configuration"),
                    l.pick(
                        "模型、MCP 市场、版本检查和 Webhook 共用代理。回环地址始终直连，清空恢复原有策略。",
                        "Shared across model requests, MCP marketplace, update checks and webhooks. Loopback is always direct.",
                    ),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(field(
                            0,
                            l.pick("代理地址 · HTTP / HTTPS / SOCKS5", "Proxy URL · HTTP / HTTPS / SOCKS5"),
                        ))
                        .child(field(
                            1,
                            l.pick("绕过列表 · 英文逗号分隔", "Bypass list · comma-separated"),
                        )),
                ));
        } else {
            let target = self.work_id();
            let name = self
                .servers
                .iter()
                .find(|s| Some(s.id) == self.selected_server)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let mut scope = div().flex().flex_wrap().items_center().gap(px(6.));
            for (i, label) in [
                l.pick("全局默认", "Global default").to_string(),
                format!("{} · {name}", l.pick("仅此服务器", "This server only")),
            ]
            .into_iter()
            .enumerate()
            {
                if i == 1 && target.is_none() {
                    continue;
                }
                let active = scoped == (i == 1);
                scope = scope.child(
                    button(
                        &p,
                        if active {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Secondary
                        },
                    )
                    .id(("work-scope", i))
                    .h(px(28.))
                    .px(px(10.))
                    .py(px(0.))
                    .rounded(px(6.))
                    .child(label)
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        a.workspace.work.scope = if i == 1 { a.work_id() } else { None };
                        a.load_work_fields(cx);
                        cx.notify()
                    })),
                )
            }
            if scoped {
                scope = scope.child(
                    button(&p, ButtonKind::Ghost)
                        .id("clear-override")
                        .h(px(28.))
                        .px(px(8.))
                        .py(px(0.))
                        .rounded(px(6.))
                        .child(l.pick("恢复继承", "Reset override"))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            if let Some(id) = a.workspace.work.scope.take() {
                                a.config.ui.work.by_server.remove(&id);
                            }
                            a.load_work_fields(cx);
                            a.persist_config();
                            cx.notify()
                        })),
                )
            }
            page = page.child(crate::gpui_settings::setting_block(
                &p,
                l.pick("配置生效范围", "Configuration scope"),
                l.pick(
                    "可全局生效，或针对当前选中服务器单独覆盖策略与预算。",
                    "Apply globally or override specifically for the selected server.",
                ),
                scope,
            ));
            if tab == SettingsTab::Rules {
                let mut review = div().flex().flex_wrap().gap(px(6.));
                let selected = if v.always_review {
                    2
                } else if v.policy.review {
                    1
                } else {
                    0
                };
                for (n, label) in [
                    (0, l.pick("跟随权限", "Follow access")),
                    (1, l.pick("写入前询问", "Ask before writes")),
                    (2, l.pick("审阅计划与写入", "Review plan & writes")),
                ] {
                    review = review.child(
                        button(
                            &p,
                            if selected == n {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Secondary
                            },
                        )
                        .id(("review-mode", n as usize))
                        .h(px(28.))
                        .px(px(10.))
                        .py(px(0.))
                        .rounded(px(6.))
                        .child(label)
                        .on_click(cx.listener(
                            move |a, _: &ClickEvent, _, cx| {
                                let mut v = a.edited_work();
                                v.always_review = n == 2;
                                v.policy.review = n > 0;
                                a.save_overrides(a.workspace.work.scope.clone(), v);
                                a.persist_config();
                                cx.notify();
                            },
                        )),
                    );
                }
                page = page
                    .child(rust_ops_ui::widgets::h_line(p.hairline))
                    .child(crate::gpui_settings::setting_block(
                        &p,
                        l.pick("审批策略", "Review policy"),
                        l.pick(
                            "额外审阅不会提升权限。服务器设置不能放宽全局强制审阅。",
                            "Extra review never elevates access. Server overrides cannot relax global review rules.",
                        ),
                        review,
                    ))
                    .child(rust_ops_ui::widgets::h_line(p.hairline))
                    .child(crate::gpui_settings::setting_block(
                        &p,
                        l.pick("命令与路径过滤", "Command & path filters"),
                        l.pick(
                            "命令前缀用逗号分隔。禁止优先于询问和放行；全局禁止与保护路径始终保留。",
                            "Comma-separated command prefixes. Deny overrides ask/allow; global rules always apply.",
                        ),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(field(2, l.pick("禁止执行", "Deny commands")))
                            .child(field(3, l.pick("始终询问", "Always ask")))
                            .child(field(
                                4,
                                l.pick("允许 · 仅影响风险明确的普通操作", "Allow · low-risk read-only commands"),
                            ))
                            .child(field(
                                5,
                                l.pick("保护路径 · 支持 * 通配", "Protected paths · supports *"),
                            )),
                    ));
            } else {
                page = page.child(rust_ops_ui::widgets::h_line(p.hairline)).child(
                    note(&p, l.pick(
                        "默认按当前权限直接执行。需要先审阅计划时，在消息开头写「先规划」或 /plan，仅本次有效。",
                        "Tasks run under current access. Start a message with /plan to review that task first.",
                    )),
                );
                let mut levels = div().flex().flex_wrap().items_center().gap(px(6.));
                for i in 0..5u8 {
                    let label = depth_label(i, l);
                    let active = v.depth == i;
                    levels = levels.child(
                        button(
                            &p,
                            if active {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Secondary
                            },
                        )
                        .id(("work-depth", i as usize))
                        .h(px(28.))
                        .px(px(10.))
                        .py(px(0.))
                        .rounded(px(6.))
                        .child(label)
                        .on_click(cx.listener(
                            move |a, _: &ClickEvent, _, cx| {
                                let mut v = a.edited_work();
                                v.depth = i;
                                a.save_overrides(a.workspace.work.scope.clone(), v);
                                a.persist_config();
                                cx.notify()
                            },
                        )),
                    )
                }
                let mut params = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(field(
                        6,
                        l.pick(
                            "只读子代理模型 · 留空沿用主模型",
                            "Read-only inspector model (optional)",
                        ),
                    ))
                    .child(field(9, l.pick("历史预算（KiB）", "History budget (KiB)")))
                    .child(field(
                        10,
                        l.pick("压缩触发比例（%）", "Compaction threshold (%)"),
                    ));
                if !scoped {
                    if let Some(key) = self.active_model_key() {
                        params = params
                            .child(note(
                                &p,
                                format!("{} · {key}", l.pick("当前型号", "Active model")),
                            ))
                            .child(field(
                                11,
                                l.pick(
                                    "型号预算（KiB）· 与服务器预算同时设置时取较小值",
                                    "Per-model budget (KiB) · smallest limit wins",
                                ),
                            ))
                            .child(field(
                                12,
                                l.pick(
                                    "每百万 Token 单价 · 输入、缓存输入、输出。留空仅统计用量",
                                    "Price per 1M tokens · input, cached, output (optional)",
                                ),
                            ));
                    }
                }
                page = page
                    .child(crate::gpui_settings::setting_block(
                        &p,
                        l.pick("默认思考深度", "Default thinking depth"),
                        l.pick(
                            "控制下一轮对话发送给模型的推理强度。",
                            "Controls reasoning depth requested for new turns.",
                        ),
                        levels,
                    ))
                    .child(rust_ops_ui::widgets::h_line(p.hairline))
                    .child(crate::gpui_settings::setting_block(
                        &p,
                        l.pick("上下文预算与单价", "Context budget & pricing"),
                        l.pick(
                            "保留当前请求和完整工具组。超出预算时，优先合并重复读取并精简历史。",
                            "Preserves current request and tool results while pruning older turns past budget.",
                        ),
                        params,
                    ));
            }
        }
        page =
            page.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .pt(px(4.))
                    .child(note(
                        &p,
                        l.pick(
                            "上方输入项填写后请点击保存以应用。",
                            "Save after editing text fields above.",
                        ),
                    ))
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("save-work")
                            .h(px(30.))
                            .px(px(12.))
                            .py(px(0.))
                            .rounded(px(6.))
                            .child(l.pick("保存设置", "Save changes"))
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.save_work_fields(tab, cx)
                            })),
                    ),
            );
        if tab == SettingsTab::Workflow {
            page = page.child(usage::dashboard(&p, w, l));
        }
        page
    }
}
