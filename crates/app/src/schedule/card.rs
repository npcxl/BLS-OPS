//! The same message changes from draft to receipt and then reads the live job.
use super::super::clock;
use super::{Action, DesktopApp, Kind, Plan, Stage};
use crate::gpui_chat::RenderMessage;
use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, FontWeight, WeakEntity};
use rust_ops_agent::PermissionMode;
use rust_ops_ui::{
    icons::Icon,
    theme::OpsPalette,
    widgets::{button, dot, ButtonKind},
};

pub(crate) fn render(
    p: &OpsPalette,
    m: &RenderMessage,
    owner: WeakEntity<DesktopApp>,
    cx: &App,
) -> AnyElement {
    let Some(entity) = owner.upgrade() else {
        return div().into_any_element();
    };
    let app = entity.read(cx);
    let Ok(plan) = serde_json::from_str::<Plan>(&m.content) else {
        return div()
            .p(px(16.))
            .child("无法读取这条自动化任务，请在任务列表核对。")
            .into_any_element();
    };
    let jobs = &app.workspace.native.jobs;
    let id = plan.key.to_string();
    let job = jobs.items.iter().find(|j| j.id == id);
    let draft = plan.stage == Stage::Draft;
    let submitted = plan.stage == Stage::Scheduled;
    let latest = app.latest_plan() == Some(m.content.as_ref());
    let editing = draft && latest;
    let busy = editing && app.chat.current_session.is_some_and(|s| app.scheduling(s));
    let error = app
        .chat
        .current_session
        .and_then(|s| jobs.conversation.errors.get(&s))
        .filter(|_| editing);
    let html = job.map_or(matches!(plan.kind, Kind::Site | Kind::File), |j| {
        j.publication.is_some()
    });
    let review = plan.review.as_ref();
    let missing = plan.missing(chrono::Utc::now().timestamp());
    let server = app.servers.iter().find(|s| Some(s.id) == plan.server);
    let mismatch = server.is_none() || plan.server != app.selected_server;
    let readonly = html && app.access() == PermissionMode::ReadOnly;
    let needs_ai = plan.ai && app.default_provider.is_none();
    let (status, color) = if busy {
        (
            if html && review.is_none() {
                "正在核对"
            } else {
                "正在保存"
            },
            p.accent,
        )
    } else if draft {
        if missing.is_some() || mismatch {
            ("待补充", p.warning)
        } else if html && review.is_none() {
            ("待核对", p.warning)
        } else {
            ("待确认", p.accent)
        }
    } else if !submitted {
        ("已取消", p.fg_muted)
    } else if !jobs.loaded {
        ("正在加载", p.fg_muted)
    } else if jobs.busy.contains(&id) {
        ("处理中", p.accent)
    } else if let Some(j) = job {
        if j.failed {
            (
                j.failure_title(),
                if j.recovery == Some(crate::publication::Recovery::Verified) {
                    p.warning
                } else {
                    p.danger
                },
            )
        } else if j.warning {
            ("需关注", p.warning)
        } else if j.enabled {
            ("已计划", p.success)
        } else if j.updated != 0 && !j.recurring() {
            ("已完成", p.success)
        } else {
            ("已暂停", p.fg_muted)
        }
    } else {
        ("已移除", p.fg_muted)
    };
    let icon = match plan.kind {
        Kind::Security => Icon::ScanSearch,
        Kind::File | Kind::Site => Icon::Deploy,
        Kind::Inspect => Icon::CalendarClock,
        Kind::Clarify => Icon::HelpCircle,
    };
    let mut card = div()
        .w_full()
        .max_w(px(556.))
        .rounded(px(14.))
        .border_1()
        .border_color(p.hairline)
        .bg(p.content)
        .p(px(15.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(p.text(13.))
        .text_color(p.fg)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .size(px(32.))
                        .flex_none()
                        .rounded(px(9.))
                        .bg(p.surface2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon.tinted(16., p.fg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            job.map(|j| j.name.clone())
                                .unwrap_or_else(|| plan.title.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(color)
                        .text_size(p.text(12.))
                        .child(dot(color))
                        .child(status),
                ),
        );
    let row = |label: &'static str, value: String| {
        div()
            .flex()
            .w_full()
            .gap(px(8.))
            .child(
                div()
                    .w(px(68.))
                    .flex_none()
                    .text_color(p.fg_muted)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
    };
    if editing || job.is_some() {
        let target = job.map(|j| j.server).or(plan.server);
        let name = app
            .servers
            .iter()
            .find(|s| Some(s.id) == target)
            .map(|s| format!("{}  ·  {}", s.name, s.host))
            .unwrap_or_else(|| {
                if target.is_some() {
                    "服务器已移除"
                } else {
                    "待选择"
                }
                .to_owned()
            });
        let every = job.map_or(plan.every, |j| j.every / 60);
        let interval = match every {
            _ if job.is_some_and(|j| j.cron.is_some()) => format!(
                "Cron · {}",
                job.and_then(|j| j.cron.as_deref()).unwrap_or_default()
            ),
            0 => "仅一次".into(),
            n if n % 60 == 0 => format!("每 {} 小时", n / 60),
            n => format!("每 {n} 分钟"),
        };
        let when = job
            .map(|j| {
                clock(if !j.enabled && j.updated > 0 {
                    j.updated
                } else {
                    j.next
                })
            })
            .or_else(|| plan.start.as_ref().map(|t| t.label()))
            .unwrap_or_else(|| "待指定".into());
        let mut details = div()
            .rounded(px(10.))
            .p(px(12.))
            .bg(p.surface1)
            .flex()
            .flex_col()
            .gap(px(7.))
            .line_height(p.text(19.))
            .child(row("服务器", name))
            .child(row(
                if job.is_some_and(|j| !j.enabled && j.updated > 0) {
                    "最近执行"
                } else {
                    "计划时间"
                },
                format!("{when}  ·  {interval}"),
            ));
        if html {
            let publication = job.and_then(|j| j.publication.as_ref()).or(review);
            let src = publication.map_or(&plan.source, |v| &v.source);
            let dst = publication.map_or(&plan.destination, |v| &v.destination);
            let page = if plan.test {
                "内置 HTML 测试页".into()
            } else if src.is_empty() {
                "待指定".into()
            } else {
                src.clone()
            };
            details = details.child(row("发布内容", page)).child(row(
                if plan.kind == Kind::Site {
                    "目标目录"
                } else {
                    "目标文件"
                },
                if dst.is_empty() {
                    "待指定".into()
                } else {
                    dst.clone()
                },
            ));
            if plan.kind == Kind::File && !dst.is_empty() {
                details = details.child(row(
                    "文件类型",
                    crate::publication::category(dst).0.to_owned(),
                ));
            }
            if let Some(spec) = &plan.bundle {
                if !spec.branch.is_empty() {
                    details = details.child(row("Git 分支", spec.branch.clone()))
                }
                if let Some(g) = &spec.grant {
                    details =
                        details.child(row("SSH 授权", format!("{} · {}", g.repo, g.key_path)));
                }
                if !spec.output.is_empty() {
                    details = details.child(row("产物目录", spec.output.clone()))
                }
            }
            if let Some(url) = &plan.url {
                details = details.child(row(
                    if plan.kind == Kind::Site {
                        "本机检查"
                    } else {
                        "网页验证"
                    },
                    url.clone(),
                ))
            }
            if let Some(v) = publication {
                details = details.child(row(
                    "版本核对",
                    format!("{:.10}  →  {:.10}", v.previous, v.version),
                ))
            }
        } else if plan.kind != Kind::Clarify {
            let mode = if job.map_or(plan.ai, |j| j.ai) {
                "AI 只读巡检"
            } else if plan.kind == Kind::Security {
                "基础值守 · 系统、登录与 Web 日志"
            } else {
                "基础巡检 · CPU、内存、磁盘与负载"
            };
            details = details.child(row("执行方式", mode.into()));
            if job.map_or(plan.ai, |j| j.ai) {
                let prompt = job.map_or(&plan.request, |j| &j.prompt);
                let mut preview = prompt.chars().take(100).collect::<String>();
                if preview.len() < prompt.len() {
                    preview.push('…');
                }
                details = details.child(row("巡检要求", preview));
            }
        }
        card = card.child(details);
    }
    let help = if let Some(error) = error {
        Some((error.clone(), p.danger))
    } else if editing {
        let hint = if let Some(reason) = missing.clone() {
            reason
        } else if mismatch {
            "已切换服务器，请重新确认目标。".into()
        } else if readonly {
            "当前为只读权限，请先调整本次对话的权限。".into()
        } else if needs_ai {
            "AI 巡检需要默认模型。也可以改用固定范围的基础巡检。".into()
        } else if plan.kind == Kind::Site {
            if review.is_none() {
                "先检查已上线的站点和来源版本。仅发布已构建的静态文件，不运行仓库脚本。".into()
            } else {
                "将替换整个站点目录。先验证入口和资源，切换后复检，复检失败尝试回退原目录。".into()
            }
        } else if html && !crate::publication::is_page(&plan.destination) {
            if review.is_none() {
                "先核对两个文件的 SHA-256。确认后才会加入自动化任务。".into()
            } else {
                "版本变化会停止发布。备份目标并替换后回读核对，不执行文件、不解压、不重载服务。"
                    .into()
            }
        } else if html && review.is_none() {
            "先只读核对页面结构和线上版本，确认发布后才会加入自动化任务。".into()
        } else if html && plan.url.is_some() {
            "执行前复核版本并备份。若网页内容不一致，将尝试恢复原版。".into()
        } else if html {
            "执行前复核版本并备份，替换后回读文件。未指定网址，不验证网页。".into()
        } else {
            "请保持 Work 运行，并在执行时连接目标服务器。".into()
        };
        Some((hint, p.fg_muted))
    } else if let Some(j) = job {
        if let Some(recovery) = j.recovery {
            use crate::publication::Recovery;
            Some(match recovery {
                Recovery::Verified => (
                    "网页验证未通过。已恢复发布前的文件，SFTP 回读与旧版一致。".to_owned(),
                    p.warning,
                ),
                Recovery::NeedsReview => (
                    "网页验证未通过，无法确认旧版已恢复。请打开报告核对现场和备份。".to_owned(),
                    p.danger,
                ),
            })
        } else if !j.failed
            && j.updated > 0
            && j.publication
                .as_ref()
                .is_some_and(|v| v.bundle.is_none() && v.verify_url.is_some())
        {
            Some((
                "已通过 SFTP 回读和网页验证，HTTP 200，内容与发布版本一致。".to_owned(),
                p.fg_muted,
            ))
        } else if !j.report.is_empty() {
            Some((
                j.report
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(100)
                    .collect(),
                if j.failed { p.danger } else { p.fg_muted },
            ))
        } else if j.enabled {
            Some((
                "已加入任务列表。执行时需保持 Work 运行并连接目标服务器。".into(),
                p.fg_muted,
            ))
        } else {
            None
        }
    } else {
        None
    };
    if let Some((hint, color)) = help {
        card = card.child(
            div()
                .text_color(color)
                .text_size(p.text(12.))
                .line_height(p.text(18.))
                .child(hint),
        )
    }
    let btn = |label: &'static str, action: Action, kind: ButtonKind| {
        let weak = owner.clone();
        let key = m.id;
        let expected = m.content.clone();
        button(p, kind)
            .id(format!("{id}-{label}"))
            .child(label)
            .on_click(move |_: &ClickEvent, w, cx| {
                let _ = weak.update(cx, |a, cx| a.card_action(key, &expected, action, w, cx));
            })
    };
    let mut actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .justify_end()
        .items_center()
        .border_t_1()
        .border_color(p.hairline)
        .pt(px(10.));
    if editing && !busy {
        actions = actions.child(btn("取消草稿", Action::Cancel, ButtonKind::Ghost));
        let (label, action) = if mismatch {
            if app.selected_server.is_some() {
                ("使用当前服务器", Action::Bind)
            } else {
                ("选择服务器", Action::Select)
            }
        } else if missing.is_some() {
            if plan.kind == Kind::Site
                && plan.source.ends_with(".zip")
                && plan.bundle.as_ref().is_some_and(|b| b.output.is_empty())
            {
                actions = actions.child(btn(
                    "使用压缩包根目录",
                    Action::ArchiveRoot,
                    ButtonKind::Secondary,
                ));
            }
            ("补充信息", Action::Input)
        } else if readonly {
            ("查看权限", Action::Access)
        } else if needs_ai {
            actions = actions.child(btn("改用基础巡检", Action::Basic, ButtonKind::Secondary));
            ("配置模型", Action::Provider)
        } else if html && review.is_none() {
            if error.is_some() {
                actions = actions.child(btn("服务器详情", Action::Connect, ButtonKind::Secondary))
            }
            ("核对版本", Action::Confirm)
        } else if html {
            ("确认发布", Action::Confirm)
        } else {
            ("保存并启用", Action::Confirm)
        };
        card = card.child(actions.child(btn(label, action, ButtonKind::Primary)))
    } else if let Some(j) = job {
        if j.retryable() && !jobs.busy.contains(&id) && app.selected_server == Some(j.server) {
            let (label, action) = if app.file_target().is_some() {
                ("重新巡检", Action::Retry)
            } else {
                ("服务器详情", Action::Connect)
            };
            actions = actions.child(btn(label, action, ButtonKind::Ghost));
        }
        card = card.child(actions.child(btn(
            if j.report.is_empty() {
                "查看任务"
            } else {
                "查看报告"
            },
            Action::View,
            ButtonKind::Secondary,
        )))
    }
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(app.workspace.reading.outer()))
                .px(px(app.workspace.reading.inset))
                .py(px(12.))
                .child(card),
        )
        .into_any_element()
}
