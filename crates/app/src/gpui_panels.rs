//! Right auxiliary panel: background tasks, saved server details and runtime
//! diagnostics. Every field shown here comes from real local state.

use chrono::{Local, TimeZone};
use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClickEvent, Context, FontWeight, SharedString};
use rust_ops_common::events::NoticeLevel;
use rust_ops_ui::icons::{Icon, MotionIcon};
use rust_ops_ui::theme::{mono_font, Language, OpsPalette};
use rust_ops_ui::widgets::{badge, button, caption, h_line, progress_bar, ButtonKind};

use crate::gpui_app::{AuxTab, DesktopApp};
use crate::model::{TaskStatus, TaskView};

impl DesktopApp {
    pub(crate) fn render_right_panel(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        if !self.config.ui.right_panel_visible {
            return div().into_any_element();
        }
        let p = self.palette();
        let lang = self.lang();
        let node = self.panel_node_control(width, cx);
        let tab_width = width - node.as_ref().map_or(0., |(_, w)| *w);
        let service_list = self.aux_tab == AuxTab::Services
            && self.workspace.service_preview.is_some()
            && self.selected_service().is_none();
        let scroll_detail = !service_list
            && matches!(
                self.aux_tab,
                AuxTab::Services | AuxTab::Docker | AuxTab::Changes
            );
        let content: AnyElement = match self.aux_tab {
            AuxTab::Launcher => self.launcher(cx),
            AuxTab::Terminal => self.terminal_pane(cx),
            AuxTab::Monitor => self.monitor_pane(width, cx),
            AuxTab::Services => self.services_pane(width, cx),
            AuxTab::Docker => self.docker_pane(cx),
            AuxTab::Sql => self.sql_pane(cx),
            AuxTab::Browser => self.browser_pane(cx),
            AuxTab::Logs => self.render_logs(cx),
            AuxTab::Changes => self.render_changes(cx),
            AuxTab::Attachments => self.attachment_panel(cx),
            AuxTab::Files => self.render_files(width, cx),
            AuxTab::Output => self.render_output(cx),
            AuxTab::Access => self.render_access(cx),
            AuxTab::Overview => self.overview(cx),
            AuxTab::Tasks => self.render_tasks_tab(&p, &lang, cx).into_any_element(),
            AuxTab::Server => self.render_server_tab(&p, &lang, cx),
            AuxTab::System => self.render_system_tab(&p, &lang).into_any_element(),
        };

        let scroll_key = format!(
            "aux-scroll-{:?}-{:?}-{:?}-{}",
            self.aux_tab,
            if self.aux_tab == AuxTab::Services {
                self.selected_service()
            } else {
                None
            },
            self.panel_server(),
            if self.aux_tab == AuxTab::Tasks {
                format!("{:?}", self.workspace.notices.focused_task)
            } else if self.aux_tab == AuxTab::Changes {
                format!("{:?}", self.chat.current_session)
            } else if self.aux_tab == AuxTab::Files {
                self.workspace.files.scroll_key()
            } else {
                String::new()
            }
        );
        let fade_content = self.motion_enabled(cx) && self.aux_tab != AuxTab::Browser;
        let content = div()
            .w_full()
            // Measure the whole detail, including asynchronously discovered paths.
            // A flex_1 wrapper limits the scroll extent to the visible viewport.
            .when(scroll_detail, |d| d.flex_none().min_h_full())
            .when(!scroll_detail, |d| d.flex_1().min_h_0())
            .flex()
            .flex_col()
            .child(content);
        let panel = div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(
                if matches!(
                    self.aux_tab,
                    AuxTab::Monitor | AuxTab::Services | AuxTab::Docker
                ) {
                    p.surface2
                } else {
                    p.content
                },
            )
            .overflow_hidden()
            .when(!self.workspace.expanded, |el| {
                el.border_l_1().border_color(p.hairline)
            })
            .child(
                crate::gpui_views::surfaces::toolbar(&p)
                    .bg(p.content)
                    .px(px(6.))
                    .gap(px(2.))
                    .justify_between()
                    .when_some(node, |row, (control, _)| row.child(control))
                    .child(self.workspace_tabs(tab_width, cx))
                    .child(
                        rust_ops_ui::widgets::icon_button(&p)
                            .id("expand-panel")
                            .size(px(26.))
                            .px(px(0.))
                            .justify_center()
                            .rounded(px(6.))
                            .tooltip(crate::gpui_chrome::hint(
                                &p,
                                if self.workspace.expanded {
                                    lang.pick("还原", "Restore")
                                } else {
                                    lang.pick("展开", "Expand")
                                },
                            ))
                            .motion_icon(
                                if self.workspace.expanded {
                                    Icon::Restore
                                } else {
                                    Icon::Expand
                                },
                                14.,
                                p.icon(),
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.workspace.expanded = !this.workspace.expanded;
                                cx.notify();
                            })),
                    )
                    .child(
                        rust_ops_ui::widgets::icon_button(&p)
                            .id("close-right-panel")
                            .size(px(26.))
                            .px(px(0.))
                            .justify_center()
                            .rounded(px(6.))
                            .tooltip(crate::gpui_chrome::hint(
                                &p,
                                lang.pick("关闭面板", "Close panel"),
                            ))
                            .motion_icon(Icon::Close, 14., p.icon())
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                if this.aux_tab == AuxTab::Logs {
                                    if let Some(id) = this.chat.current_session {
                                        this.workspace.logs.forget(id);
                                    }
                                }
                                this.workspace.expanded = false;
                                this.config.ui.right_panel_visible = false;
                                this.persist_config();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id(scroll_key.clone())
                    .flex_1()
                    .min_h(px(0.))
                    .when(
                        !service_list
                            && !matches!(
                                self.aux_tab,
                                AuxTab::Logs
                                    | AuxTab::Terminal
                                    | AuxTab::Output
                                    | AuxTab::Browser
                                    | AuxTab::Sql
                                    | AuxTab::Monitor
                            ),
                        |el| el.overflow_y_scroll(),
                    )
                    .when(
                        self.aux_tab != AuxTab::Monitor
                            && (self.aux_tab != AuxTab::Files || self.file_target().is_none()),
                        |b| {
                            b.p(px(if service_list {
                                8.
                            } else if self.aux_tab == AuxTab::Services {
                                16.
                            } else {
                                12.
                            }))
                        },
                    )
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(self.aux_tab == AuxTab::Attachments, |d| {
                        d.drag_over::<gpui::ExternalPaths>(move |d, _, _, _| d.bg(p.accent_soft))
                            .on_drop(cx.listener(|a, paths: &gpui::ExternalPaths, _, cx| {
                                a.attach_server_drop(paths, cx)
                            }))
                    })
                    .child(content)
                    .map(|viewport| {
                        if scroll_detail {
                            rust_ops_ui::motion::ScrollRegion::new(
                                format!("detail-{scroll_key}"),
                                viewport,
                                gpui_kit::base::ScrollbarAxis::Vertical,
                                &p,
                            )
                            .fill()
                            .into_any_element()
                        } else {
                            viewport.into_any_element()
                        }
                    }),
            )
            .when_some(self.file_loader(cx), |pane, loader| pane.child(loader))
            .when_some(self.connection_strip(true, cx), |pane, row| {
                pane.child(div().flex_none().px(px(12.)).pb(px(6.)).child(row))
            });
        // Keep the transition outside the changing file list / service scroll namespace.
        rust_ops_ui::motion::settle(format!("panel-in-{:?}", self.aux_tab), fade_content, panel)
    }

    fn render_tasks_tab(
        &self,
        p: &OpsPalette,
        lang: &Language,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut tasks: Vec<TaskView> = self.model.ordered_tasks();
        if let Some(id) = self.workspace.notices.focused_task {
            if let Some(index) = tasks.iter().position(|task| task.id == id) {
                tasks[..=index].rotate_right(1);
            }
        }
        let task_cards: Vec<AnyElement> = tasks
            .iter()
            .map(|task| self.render_task_card(p, lang, task, cx))
            .collect();
        let empty = task_cards.is_empty();
        let check = button(p, ButtonKind::Secondary)
            .id("run-self-check")
            .motion_icon(Icon::Pulse, 16., p.icon())
            .child(lang.pick("环境自检", "Self-check"))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.run_self_check(cx)));
        let mut column = div().flex().flex_col().gap(px(14.)).w_full().pt(px(5.));
        if empty {
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .py(px(36.))
                    .child(
                        div()
                            .size(px(48.))
                            .rounded(px(16.))
                            .bg(p.surface2)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::Tasks.tinted(24., p.fg_subtle)),
                    )
                    .child(
                        div()
                            .text_size(p.text(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(lang.pick("暂无后台任务", "No background tasks")),
                    )
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_subtle)
                            .text_center()
                            .child(lang.pick(
                                "对话、文件传输和连接测试的进度会显示在这里",
                                "Track chats, file transfers and connection tests here.",
                            )),
                    )
                    .child(div().mt(px(6.)).child(check)),
            );
        } else {
            column = column
                .child(div().flex().flex_wrap().gap(px(6.)).child(check).when(
                    self.model.active_count() > 0,
                    |row| {
                        row.child(
                            button(p, ButtonKind::Ghost)
                                .id("cancel-all")
                                .text_color(p.danger)
                                .child(lang.pick("取消全部", "Cancel all"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.cancel_all_tasks(cx);
                                })),
                        )
                    },
                ))
                .children(task_cards);
        }
        let notices: Vec<_> = self.model.notices().take(12).collect();
        if !notices.is_empty() {
            column = column
                .child(h_line(p.line))
                .child(caption(p, lang.pick("通知", "Notices")));
        }
        for notice in notices {
            let (icon, color) = match notice.level {
                NoticeLevel::Info => (Icon::Bell, p.ai),
                NoticeLevel::Success => (Icon::Check, p.success),
                NoticeLevel::Warning => (Icon::Info, p.warning),
                NoticeLevel::Error => (Icon::Info, p.danger),
            };
            let time = Local
                .timestamp_opt(notice.at.timestamp(), 0)
                .single()
                .map(|value| value.format("%H:%M").to_string())
                .unwrap_or_default();
            column = column.child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded_md()
                    .bg(p.surface1)
                    .border_1()
                    .border_color(color.opacity(0.28))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(icon.tinted(14., color))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(p.text(11.))
                                    .text_color(p.fg_subtle)
                                    .child(notice_level_label(notice.level, lang)),
                            )
                            .when(!time.is_empty(), |this| {
                                this.child(
                                    div()
                                        .text_size(p.text(10.5))
                                        .text_color(p.fg_subtle)
                                        .child(time),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .line_height(gpui::relative(1.5))
                            .text_color(p.fg)
                            .child(notice.message.clone()),
                    ),
            );
        }
        column
    }

    fn render_task_card(
        &self,
        p: &OpsPalette,
        lang: &Language,
        task: &TaskView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (label, color, icon) = match &task.status {
            TaskStatus::Running => (lang.pick("运行中", "Running"), p.ai, Icon::Loader),
            TaskStatus::Succeeded => (
                lang.pick("已完成", "Completed"),
                p.success,
                Icon::CheckCircle,
            ),
            TaskStatus::Failed { .. } => (lang.pick("失败", "Failed"), p.danger, Icon::XCircle),
            TaskStatus::Cancelled => (
                lang.pick("已取消", "Cancelled"),
                p.fg_subtle,
                Icon::StopSquare,
            ),
            TaskStatus::Unknown => (
                lang.pick("状态未知", "Unknown"),
                p.warning,
                Icon::HelpCircle,
            ),
        };
        let task_id = task.id;
        let mut card = div()
            .w_full()
            .px(px(11.))
            .py(px(9.))
            .rounded_lg()
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.))
                    .child(icon.tinted(14., color))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(p.text(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(task.title.clone()),
                    )
                    .child(badge(p, label, color))
                    .when(task.status.is_running(), |this| {
                        this.child(
                            div()
                                .id(SharedString::from(format!("cancel-{task_id}")))
                                .px(px(5.))
                                .py(px(2.))
                                .rounded_sm()
                                .text_size(p.text(11.))
                                .text_color(p.fg_muted)
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.danger.opacity(0.12)).text_color(p.danger))
                                .child(lang.pick("取消", "Cancel"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.cancel_task(task_id, cx);
                                })),
                        )
                    }),
            )
            .when(!task.progress_message.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(p.text(11.5))
                        .line_height(gpui::relative(1.5))
                        .text_color(p.fg_muted)
                        .child(task.progress_message.clone()),
                )
            });
        if let Some(fraction) = task.progress {
            card = card.child(progress_bar(p, fraction, color));
        }
        if !task.output.is_empty() {
            let tail = output_tail(&task.output, 14);
            card = card.child(
                div()
                    .w_full()
                    .max_h(px(140.))
                    .overflow_hidden()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded_md()
                    .bg(p.code_bg)
                    .border_1()
                    .border_color(p.hairline)
                    .font(mono_font())
                    .text_size(p.text(11.))
                    .line_height(gpui::relative(1.5))
                    .text_color(p.fg_muted)
                    .child(tail),
            );
        }
        card.into_any_element()
    }

    fn render_system_tab(&self, p: &OpsPalette, lang: &Language) -> gpui::Div {
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(caption(p, lang.pick("运行环境", "Runtime")));
        for (label, value) in [
            (
                lang.pick("版本", "Version"),
                env!("CARGO_PKG_VERSION").to_owned(),
            ),
            (
                lang.pick("平台", "Platform"),
                crate::platform::platform_summary(),
            ),
            (
                lang.pick("数据目录", "Data directory"),
                self.paths.data_dir().display().to_string(),
            ),
            (
                lang.pick("数据库", "Database"),
                self.store.path().display().to_string(),
            ),
            (
                lang.pick("日志目录", "Log directory"),
                self.paths.log_dir().display().to_string(),
            ),
        ] {
            column = column.child(meta_line(p, label, value));
        }
        column = column
            .child(h_line(p.hairline))
            .child(caption(p, lang.pick("快捷键", "Shortcuts")));
        column = column.child(shortcut_groups(p, *lang));
        column
    }
}

fn notice_level_label(level: NoticeLevel, lang: &Language) -> String {
    match level {
        NoticeLevel::Info => lang.pick("信息", "Info"),
        NoticeLevel::Success => lang.pick("成功", "Success"),
        NoticeLevel::Warning => lang.pick("警告", "Warning"),
        NoticeLevel::Error => lang.pick("错误", "Error"),
    }
    .to_owned()
}

fn output_tail(output: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = output.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

pub(crate) fn section_label(p: &OpsPalette, text: &str) -> gpui::Div {
    div()
        .pt(px(4.))
        .text_size(p.text(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.fg_subtle)
        .child(text.to_owned())
}

pub(crate) fn empty_hint(p: &OpsPalette, text: &str) -> gpui::Div {
    div()
        .py(px(4.))
        .text_size(p.text(11.5))
        .line_height(gpui::relative(1.55))
        .text_color(p.fg_subtle)
        .child(text.to_owned())
}

pub(crate) fn meta_line(p: &OpsPalette, label: &str, value: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .text_size(p.text(10.5))
                .text_color(p.fg_subtle)
                .child(label.to_owned()),
        )
        .child(
            div()
                .text_size(p.text(11.5))
                .font(mono_font())
                .text_color(p.fg_muted)
                .child(value),
        )
}

pub(crate) fn shortcut_groups(p: &OpsPalette, lang: Language) -> gpui::Div {
    let mut column = div().w_full().flex().flex_col().gap(px(14.));
    for (title, rows) in [
        (
            lang.pick("常用", "General"),
            &[
                ("cmd-shift-p", "命令面板", "Command palette"),
                ("cmd-n", "新建对话", "New chat"),
                ("cmd-,", "打开设置", "Open settings"),
                ("escape", "关闭弹层", "Close overlay"),
            ][..],
        ),
        (
            lang.pick("对话", "Chat"),
            &[
                ("cmd-l", "聚焦输入框", "Focus composer"),
                ("enter", "发送消息", "Send message"),
                ("shift-enter", "插入换行", "Insert line break"),
            ][..],
        ),
        (
            lang.pick("工作区", "Workspace"),
            &[
                ("cmd-b", "切换侧边栏", "Toggle sidebar"),
                ("cmd-shift-b", "切换辅助面板", "Toggle auxiliary panel"),
                ("cmd-1", "后台任务", "Background tasks"),
                ("cmd-2", "服务器详情", "Server details"),
                ("cmd-3", "系统信息", "System information"),
            ][..],
        ),
    ] {
        let mut group = div().flex().flex_col().w_full().flex_none().child(
            div()
                .pb(px(4.))
                .text_size(p.text(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        );
        for &(key, zh, en) in rows {
            let keys = rust_ops_ui::theme::shortcut_label(key);
            let caps = keys.split('+').map(|k| {
                let label = match k {
                    "ENTER" => "Enter",
                    "ESCAPE" => "Esc",
                    _ => k,
                };
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(25.))
                    .h(p.text(24.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.surface2)
                    .text_size(p.text(12.))
                    .text_color(p.fg)
                    .child(label.to_owned())
            });
            group = group.child(
                div()
                    .w_full()
                    .min_h(p.text(38.))
                    .py(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .text_size(p.text(13.))
                            .child(lang.pick(zh, en)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(4.))
                            .items_center()
                            .children(caps),
                    ),
            );
        }
        column = column.child(group);
    }
    column
}

impl AuxTab {
    pub(crate) fn presentation(self, l: Language) -> (Icon, &'static str) {
        match self {
            Self::Launcher => (Icon::Plus, l.pick("新标签页", "New tab")),
            Self::Terminal => (Icon::Terminal, l.pick("终端", "Terminal")),
            Self::Monitor => (Icon::Pulse, l.pick("实时监控", "Live monitor")),
            Self::Services => (Icon::ServiceUnit, l.pick("服务列表", "Services")),
            Self::Docker => (Icon::Docker, l.pick("Docker 容器", "Docker containers")),
            Self::Sql => (Icon::SqlQuery, "SQL"),
            Self::Browser => (Icon::Globe, l.pick("浏览器", "Browser")),
            Self::Overview => (Icon::Tasks, l.pick("任务总览", "Overview")),
            Self::Tasks => (Icon::Workflow, l.pick("后台任务", "Tasks")),
            Self::Files => (Icon::Folder, l.pick("远程文件", "Remote files")),
            Self::Logs => (Icon::Journal, l.pick("实时日志", "Live logs")),
            Self::Changes => (Icon::Diff, l.pick("文件变更", "File changes")),
            Self::Output => (Icon::Output, l.pick("执行输出", "Output")),
            Self::Server => (Icon::ServiceUnit, l.pick("服务详情", "Server details")),
            Self::System => (Icon::Cpu, l.pick("系统信息", "System")),
            Self::Attachments => (Icon::Paperclip, l.pick("附件", "Attachments")),
            Self::Access => (Icon::Shield, l.pick("权限", "Permissions")),
        }
    }
}
impl DesktopApp {
    fn attachment_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        self.file_panel(cx)
    }
}
