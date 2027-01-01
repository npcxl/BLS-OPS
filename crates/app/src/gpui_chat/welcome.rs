use super::*;
use crate::gpui_app::AuxTab;

impl DesktopApp {
    pub(super) fn render_welcome(
        &self,
        p: &OpsPalette,
        lang: &Language,
        width: f32,
        height: f32,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = width < 600. * p.scale;
        let database = self.bound_database();
        let suggestions = match &database {
            Some(db) if db.is_redis() => [
                (
                    Icon::RedisKey,
                    "键数量",
                    "Key count",
                    "查看当前 Redis 数据库的键数量。",
                    "Count keys in this Redis database.",
                ),
                (
                    Icon::Clock,
                    "有效期",
                    "Time to live",
                    "查看这个 Redis 键的剩余有效期，键名为 ",
                    "Check the remaining TTL for Redis key ",
                ),
                (
                    Icon::RedisKey,
                    "键类型",
                    "Key type",
                    "查看这个 Redis 键的类型，键名为 ",
                    "Show the type of Redis key ",
                ),
            ],
            Some(_) => [
                (
                    Icon::Table,
                    "查看表",
                    "Tables",
                    "列出当前数据库的表和视图，说明清单是否完整。",
                    "List the tables and views. Flag any incomplete results.",
                ),
                (
                    Icon::Columns,
                    "查看字段",
                    "Columns",
                    "查看这张表的字段、类型和可空性，表名为 ",
                    "Describe the columns, types and nullability for table ",
                ),
                (
                    Icon::Link2,
                    "梳理结构",
                    "Schema",
                    "根据当前库的表和字段梳理业务结构，区分实测与推测。",
                    "Summarize the schema and distinguish observations from guesses.",
                ),
            ],
            None if self.cluster().is_some() => [
                (Icon::ScanSearch,"集群巡检","Check nodes","只读检查所有节点的负载、内存和磁盘，按节点汇总异常。","Check load, memory and disk across nodes. Summarize issues per node. Read only."),
                (Icon::ServiceUnit,"对比服务","Compare services","只读对比各节点的运行服务与版本差异，标注未验证项。","Compare services and versions across nodes, read only. Mark unknowns."),
                (Icon::File,"变更计划","Plan a rollout","只制定集群滚动变更、验证和回滚计划，先不要执行。","Plan a rolling change with checks and rollback. Do not execute."),
            ],
            None if self.selected_server.is_some() => [
                (
                    Icon::Disk,
                    "磁盘空间",
                    "Disk usage",
                    "检查服务器磁盘空间，列出使用率较高的分区。",
                    "Check server disk usage and list the busiest partitions.",
                ),
                (
                    Icon::ServiceUnit,
                    "服务状态",
                    "Services",
                    "查看服务运行状态，标出异常并说明依据。",
                    "Check service health and explain any issues you find.",
                ),
                (
                    Icon::Cable,
                    "端口占用",
                    "Ports",
                    "检查服务器监听端口及对应进程。",
                    "Show listening ports and their corresponding processes.",
                ),
            ],
            None => [
                (Icon::Pulse, "分析日志", "Analyze logs",
                 "请分析下面的日志，按时间说明异常、可能原因和下一步检查方法。", "Review these logs. Summarize the timeline, likely causes and next checks."),
                (Icon::File, "检查配置", "Review config",
                 "请检查下面的配置，指出可能的问题和修改建议，先不要改动文件。", "Review this configuration and suggest fixes. Do not change files."),
                (Icon::Compass, "制定方案", "Plan a change",
                 "请针对以下需求整理操作步骤、验证方法和回滚方案，先不要执行。", "Outline steps, verification and rollback for the following change. Do not run it yet."),
            ],
        };
        let server = self
            .selected_server
            .and_then(|id| self.servers.iter().find(|s| s.id == id));
        let subtitle = if self.cluster().is_some() {
            lang.pick(
                "共用当前对话权限。可指定某台服务器，也可对全部节点下达任务。",
                "One access mode for this chat. Name one node or address the entire cluster.",
            )
        } else if database.is_some() {
            if matches!(
                self.database_access(),
                Some(crate::data_tools::db_chat::Access::Off)
            ) {
                lang.pick(
                    "当前仅对话，可在输入框的权限菜单选择「只读查询」。",
                    "Chat only. Select read-only queries in the composer access menu.",
                )
            } else {
                lang.pick(
                    "已允许在此对话中只读查询。",
                    "Read-only queries are enabled for this chat.",
                )
            }
        } else if server.is_some() && self.config.ui.hide_suggestions {
            lang.pick(
                "描述你想在这台服务器上完成的任务。",
                "Describe your task for this server.",
            )
        } else if server.is_some() {
            lang.pick(
                "描述任务，或从下方选择一项检查。",
                "Describe a task or choose a check below.",
            )
        } else {
            lang.pick(
                "直接提问，或选择要操作的服务器或数据库。",
                "Ask a question or choose a server or database.",
            )
        };
        let session = self.chat.current_session;
        // Leave space for the composer and suggestions on shorter displays.
        let stacked = width < 465. * p.scale;
        let stack_height = if stacked && !self.config.ui.hide_suggestions {
            82.
        } else {
            0.
        };
        let top = ((height - 470. * p.scale - stack_height) * 0.42).clamp(10., 176.);
        let target = |id: &'static str| {
            button(p, ButtonKind::Secondary)
                .id(id)
                .h(px(30.))
                .max_w(px(if compact { 210. } else { 320. }))
                .gap(px(6.))
                .px(px(12.))
                .rounded(px(8.))
                .bg(p.surface2)
                .border_color(p.surface2)
                .text_size(p.text(12.5))
        };
        let choices = div()
            .mt(px(15.))
            .w_full()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(9.))
            .when_some(database.as_ref(), |el, db| {
                el.child(
                    target("welcome-database")
                        .child(db.badge(p))
                        .tooltip(crate::gpui_chrome::hint(p, &db.chat_label().1))
                        .child(div().min_w(px(0.)).truncate().child(db.display_name()))
                        .child(Icon::Next.symbol(12., p.fg_subtle))
                        .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                            a.show_inspector(AuxTab::Sql, cx)
                        })),
                )
            })
            .when_some(server, |el, s| {
                el.child(
                    target("welcome-server")
                        .motion_icon(Icon::Server, 14., p.icon())
                        .tooltip(crate::gpui_chrome::hint(
                            p,
                            &format!("{}@{}:{}", s.username, s.host, s.port),
                        ))
                        .child(div().min_w(px(0.)).truncate().child(s.name.clone()))
                        .child(Icon::Down.symbol(12., p.fg_muted))
                        .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                            a.open_picker(Picker::Servers, w, cx)
                        })),
                )
            })
            .when(self.cluster().is_some(), |el| {
                el.child(
                    target("cluster-members")
                        .motion_icon(Icon::Cluster, 14., p.icon())
                        .child(div().max_w(px(240.)).truncate().child(self.cluster_title()))
                        .child(Icon::Down.symbol(12., p.fg_muted))
                        .on_click(
                            cx.listener(|a, _: &ClickEvent, w, cx| a.open_cluster(true, w, cx)),
                        ),
                )
            })
            .when(
                database.is_none() && server.is_none() && self.cluster().is_none(),
                |el| {
                    el.child(
                        target("welcome-new-task")
                            .motion_icon(Icon::Server, 14., p.icon())
                            .child(if self.servers.is_empty() {
                                lang.pick("添加服务器", "Add server")
                            } else {
                                lang.pick("选择服务器", "Choose server")
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                a.pick_remote_target(AuxTab::Server, w, cx)
                            })),
                    )
                    .child(
                        target("welcome-sql")
                            .motion_icon(Icon::Database, 14., p.icon())
                            .child(lang.pick("数据库连接", "Database connections"))
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                a.open_database_from_chat(None, w, cx)
                            })),
                    )
                },
            );
        let motion = self.motion_enabled(cx);
        let welcome_key = session
            .map(|s| s.to_string())
            .unwrap_or_else(|| "none".into());
        let composer = self.render_composer(p, lang, true, width, window, cx);
        let cards = suggestions.into_iter().enumerate().map(
            |(idx, (icon, zh, en, zh_prompt, en_prompt))| {
                let prompt = lang.pick(zh_prompt, en_prompt);
                let card = div()
                    .id(SharedString::from(format!("suggest-{en}")))
                    .w_full()
                    .aria_label(format!(
                        "{} · {}",
                        lang.pick("添加到草稿", "Add to draft"),
                        lang.pick(zh, en)
                    ))
                    .tooltip(crate::gpui_chrome::hint(
                        p,
                        &format!("{}\n{}", lang.pick("添加到草稿", "Add to draft"), prompt),
                    ))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.content)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(if compact { 10. } else { 13. }))
                    .py(px(if compact { 7. } else { 10. }))
                    .rounded(px(10.))
                    .text_size(p.text(13.))
                    .text_color(p.fg_muted)
                    .cursor_pointer()
                    .hover(move |s| {
                        s.relative()
                            .top(px(-1.5))
                            .bg(p.hover)
                            .border_color(p.line_strong)
                            .text_color(p.fg)
                    })
                    .active(|s| s.relative().top(px(0.5)).opacity(0.76))
                    .motion_icon(icon, 14., p.icon())
                    .child(div().min_w_0().truncate().child(lang.pick(zh, en)))
                    .when(!compact || stacked, |el| {
                        el.child(div().flex_1())
                            .child(Icon::Next.tinted(12., p.fg_subtle))
                    })
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        if session == a.chat.current_session && a.workspace.loading.is_none() {
                            a.append_suggestion(prompt, w, cx);
                        }
                    }));
                rust_ops_ui::motion::enter_stagger(
                    SharedString::from(format!("wel-card-{welcome_key}-{idx}")),
                    6.,
                    70 + idx as u64 * 35,
                    170,
                    motion,
                    div()
                        .when(!stacked, |el| el.flex_1().min_w(px(0.)))
                        .when(stacked, |el| el.w_full())
                        .child(card),
                )
            },
        );
        let hero = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(div().mb(px(12.)).child(rust_ops_ui::icons::app_mark(
                p,
                if height < 650. { 26. } else { 34. },
            )))
            .child(
                div()
                    .text_size(p.text(if compact { 21. } else { 24. }))
                    .line_height(relative(1.35))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(if self.cluster().is_some() {
                        lang.pick("集群运维", "Cluster operations")
                    } else {
                        lang.pick("今天要处理什么？", "What would you like to work on?")
                    }),
            )
            .child(
                div()
                    .mt(px(7.))
                    .text_size(p.text(13.))
                    .text_color(p.fg_muted)
                    .text_center()
                    .child(subtitle),
            )
            .child(choices);
        div()
            .id("welcome-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(24.))
            .pt(px(top))
            .pb(px(26.))
            .child(
                div()
                    .w_full()
                    .max_w(px(WELCOME_WIDTH))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(rust_ops_ui::motion::enter_stagger(
                        SharedString::from(format!("wel-hero-{welcome_key}")),
                        6.,
                        0,
                        170,
                        motion,
                        hero,
                    ))
                    .child(div().h(px((height * 0.032).clamp(16., 30.))))
                    .child(rust_ops_ui::motion::enter_stagger(
                        SharedString::from(format!("wel-comp-{welcome_key}")),
                        6.,
                        35,
                        170,
                        motion,
                        composer,
                    ))
                    .when(!self.config.ui.hide_suggestions, |body| {
                        body.child(
                            div()
                                .w_full()
                                .mt(px(15.))
                                .flex()
                                .when(stacked, |el| el.flex_col())
                                .justify_center()
                                .gap(px(if compact { 7. } else { 10. }))
                                .children(cards),
                        )
                    }),
            )
            .into_any_element()
    }

    fn append_suggestion(&mut self, prompt: &str, w: &mut gpui::Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |input, cx| {
            if !input.text().trim_end().ends_with(prompt.trim_end()) {
                input.append_line(prompt, w, cx);
            }
        });
        self.focus_composer(w, cx);
        cx.notify();
    }
}
