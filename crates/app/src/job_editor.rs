//! Shared Work task and watch editor. Reading a draft never schedules a job.
use super::*;
use crate::gpui_chrome::hint;
use gpui::Div;
use rust_ops_common::events::ServerConnectionState;
use rust_ops_ui::{
    text_input::TextInputEvent,
    theme::Language,
    widgets::{dot, h_line},
};

fn row() -> Div {
    div().flex().items_center().gap(px(8.)).min_w(px(0.))
}

fn column(gap: f32) -> Div {
    div().flex().flex_col().min_w(px(0.)).gap(px(gap))
}

fn card(p: &OpsPalette) -> Div {
    column(16.)
        .w_full()
        .flex_none()
        .bg(p.surface1)
        .border_1()
        .border_color(p.line)
        .rounded(px(10.))
        .p(px(20.))
}

fn heading(p: &OpsPalette, icon: Icon, label: &'static str) -> Div {
    row().gap(px(9.)).child(icon.symbol(16., p.accent)).child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(p.text(15.))
            .child(label),
    )
}

fn caption(p: &OpsPalette) -> Div {
    div()
        .text_size(p.text(12.))
        .line_height(p.text(18.))
        .text_color(p.fg_muted)
}

fn field(
    p: &OpsPalette,
    label: &'static str,
    input: &Entity<TextInput>,
    suffix: &'static str,
) -> Div {
    column(6.).flex_1().child(label).child(
        row()
            .w_full()
            .h(p.text(36.))
            .bg(p.surface1)
            .border_1()
            .border_color(p.line)
            .hover(move |s| s.border_color(p.line_strong))
            .rounded(px(5.))
            .px(px(10.))
            .child(
                div()
                    .min_w(px(0.))
                    .flex_1()
                    .overflow_hidden()
                    .child(input.clone()),
            )
            .when(!suffix.is_empty(), |r| {
                r.child(caption(p).flex_none().child(suffix))
            }),
    )
}

fn parse_minutes(raw: &str, l: Language) -> Result<i64> {
    let value = raw
        .trim()
        .parse::<i64>()
        .map_err(|_| anyhow::anyhow!(l.pick("时间请填写整数分钟", "Enter whole minutes")))?;
    ensure!(
        (0..=job_store::MAX_MINUTES).contains(&value),
        l.pick("分钟数需要在 0 到 525600 之间", "Enter 0 to 525600 minutes")
    );
    Ok(value)
}

fn interval(minutes: i64, l: Language) -> String {
    if minutes == 0 {
        return l.pick("仅一次", "Once").into();
    }
    let (n, zh, en) = if minutes % 1440 == 0 {
        (minutes / 1440, "天", "day")
    } else if minutes % 60 == 0 {
        (minutes / 60, "小时", "hour")
    } else {
        (minutes, "分钟", "minute")
    };
    if l == Language::Zh {
        if n == 1 {
            format!("每{zh}")
        } else {
            format!("每 {n} {zh}")
        }
    } else if n == 1 {
        format!("Every {en}")
    } else {
        format!("Every {n} {en}s")
    }
}

fn preview_width(content: f32, scale: f32) -> Option<f32> {
    (content >= 804. * scale).then(|| (content * 0.36).clamp(300. * scale, 430. * scale))
}

type ScheduleInput = (i64, i64, Option<(String, i64)>);
impl Jobs {
    pub(super) fn timing(&self, l: Language, cx: &Context<DesktopApp>) -> Result<ScheduleInput> {
        if self.cron_mode && !self.publish {
            let rule = self
                .every
                .read(cx)
                .text()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let next = job_store::cron::next(&rule, Utc::now().timestamp())?;
            return Ok((0, 0, Some((rule, next))));
        }
        Ok((
            parse_minutes(&self.delay.read(cx).text(), l)?,
            parse_minutes(&self.every.read(cx).text(), l)?,
            None,
        ))
    }

    fn mode(&self, sec: bool, l: Language) -> (&'static str, &'static str) {
        if self.publish {
            (l.pick("定时发布文件","Publish file"), l.pick("选择同一服务器上的两个已有文件，支持配置、脚本、网页和二进制文件。发布前备份目标，替换后回读核对 SHA-256。","Select two existing files on this server. Back up the target, replace it, then verify its SHA-256 by reading it back."))
        } else if self.ai {
            (l.pick("AI 自定义巡检","AI inspection"),l.pick("使用默认模型进行只读检查。检查结果会发送给模型，请勿在指令中填写密钥。","Read-only checks use the default model. Results are shared with it. Do not include secrets."))
        } else if sec {
            (l.pick("综合值守","Security watch"),l.pick("检查失败登录、Nginx 异常请求样本、服务故障和磁盘。报告会注明缺失的日志。","Check failed logins, suspicious Nginx requests, failed services and disks. Missing evidence is noted."))
        } else {
            (
                l.pick("资源巡检", "Resources"),
                l.pick(
                    "只读采集 Linux 服务器的负载、内存、磁盘和进程。",
                    "Read Linux load, memory, disk and process information.",
                ),
            )
        }
    }
}

impl DesktopApp {
    pub(super) fn observe_job_editor(&mut self, cx: &mut Context<Self>) {
        let j = &self.workspace.native.jobs;
        for field in [&j.name, &j.delay, &j.every, &j.src, &j.dst, &j.prompt] {
            cx.subscribe(field, |a, _, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Changed)
                    && a.workspace.native.jobs.editing.is_some()
                {
                    a.workspace.native.jobs.error = None;
                    cx.notify();
                }
            })
            .detach();
        }
    }

    fn job_targets(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let target = self.workspace.native.jobs.target;
        let mut servers = row().flex_wrap().w_full().gap(px(7.));
        for server in &self.servers {
            let id = server.id;
            let selected = target == Some(id);
            let text = format!("{} · {}", server.name, server.host);
            let ink = if selected { p.accent } else { p.fg_muted };
            servers = servers.child(
                button(&p, ButtonKind::Secondary)
                    .id(format!("choose-{id}"))
                    .max_w(gpui::relative(1.))
                    .min_w(px(0.))
                    .min_h(px(33.))
                    .rounded(px(6.))
                    .when(selected, |b| {
                        b.border_color(p.accent)
                            .bg(p.accent_soft)
                            .text_color(p.accent)
                    })
                    .tooltip(hint(&p, &text))
                    .child(Icon::Server.symbol(14., ink))
                    .child(div().min_w(px(0.)).truncate().child(text))
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        let j = &mut a.workspace.native.jobs;
                        if j.target != Some(id) {
                            j.target = Some(id);
                            j.review = None;
                            j.error = None;
                            cx.notify();
                        }
                    })),
            );
        }
        if self.servers.is_empty() {
            servers = servers.child(
                button(&p, ButtonKind::Secondary)
                    .id("register-job-target")
                    .child(Icon::Plus.symbol(14., p.fg_muted))
                    .child(l.pick("添加服务器", "Add server"))
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        a.workspace.native.page = None;
                        a.open_new_server(w, cx)
                    })),
            );
        }
        column(7.)
            .child(l.pick("目标服务器", "Target server"))
            .child(
                div()
                    .id("job-server-list")
                    .max_h(p.text(124.))
                    .overflow_y_scroll()
                    .child(servers),
            )
    }

    fn job_options(&self, sec: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let j = &self.workspace.native.jobs;
        let mut choices = row().w_full().flex_wrap().gap(px(6.));
        for (ai, publish, icon, label) in [
            (
                false,
                false,
                if sec { Icon::ScanSearch } else { Icon::Pulse },
                if sec {
                    l.pick("综合值守", "Security watch")
                } else {
                    l.pick("资源巡检", "Resources")
                },
            ),
            (
                true,
                false,
                Icon::Bot,
                l.pick("AI 自定义巡检", "AI inspection"),
            ),
            (
                false,
                true,
                Icon::Deploy,
                l.pick("定时发布文件", "Publish file"),
            ),
        ] {
            if sec && publish {
                continue;
            }
            let selected = j.ai == ai && j.publish == publish;
            let ink = if selected { p.accent } else { p.fg_muted };
            choices = choices.child(
                button(&p, ButtonKind::Secondary)
                    .id(if publish {
                        "html-mode"
                    } else if ai {
                        "mode-true"
                    } else {
                        "mode-false"
                    })
                    .min_h(px(34.))
                    .rounded(px(6.))
                    .when(selected, |b| {
                        b.border_color(p.accent)
                            .bg(p.accent_soft)
                            .text_color(p.accent)
                    })
                    .child(icon.symbol(15., ink))
                    .child(label)
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        let j = &mut a.workspace.native.jobs;
                        if (j.publish, j.ai) == (publish, ai) {
                            return;
                        }
                        j.ai = ai;
                        j.publish = publish;
                        j.review = None;
                        j.error = None;
                        if publish {
                            j.cron_mode = false;
                            if j.name.read(cx).text() == "服务器巡检" {
                                j.name.update(cx, |i, cx| i.set_text("定时文件发布", w, cx));
                            }
                            j.every.update(cx, |i, cx| i.set_text("0", w, cx));
                            w.focus(&j.src.read(cx).focus_handle_clone(), cx);
                        } else if ai {
                            w.focus(&j.prompt.read(cx).focus_handle_clone(), cx);
                        }
                        cx.notify();
                    })),
            );
        }
        let mut content = card(&p)
            .child(heading(&p, Icon::Tune, l.pick("任务设置", "Task settings")))
            .child(field(&p, l.pick("任务名称", "Name"), &j.name, "").flex_none())
            .child(self.job_targets(cx))
            .child(
                column(7.)
                    .child(l.pick("任务类型", "Task type"))
                    .child(choices)
                    .child(caption(&p).child(j.mode(sec, l).1)),
            );
        if j.publish {
            content = content
                .child(field(&p, l.pick("待发布文件", "Source file"), &j.src, "").flex_none())
                .child(
                    field(
                        &p,
                        l.pick("目标文件（将被覆盖）", "Target to replace"),
                        &j.dst,
                        "",
                    )
                    .flex_none(),
                );
        } else if j.ai {
            content = content
                .child(field(&p, l.pick("巡检指令", "Instructions"), &j.prompt, "").flex_none());
        }
        content
    }

    fn job_timing(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let j = &self.workspace.native.jobs;
        let every = parse_minutes(&j.every.read(cx).text(), l).ok();
        let mut timing = card(&p).child(heading(
            &p,
            Icon::CalendarClock,
            l.pick("执行时间", "Schedule"),
        ));
        if j.cron_mode && !j.publish {
            timing=timing.child(field(&p,l.pick("Cron 表达式","Cron expression"), &j.every,""))
                .child(caption(&p).child(l.pick("本地时间 · 分 时 日 月 周（周日 0 或 7） · 0 9 * * 1-5 表示工作日 09:00","Local time · minute hour day month weekday · 0 9 * * 1-5 runs weekdays at 09:00")));
        } else {
            timing = timing.child(
                row()
                    .w_full()
                    .gap(px(14.))
                    .items_start()
                    .child(field(
                        &p,
                        l.pick("首次执行", "Start in"),
                        &j.delay,
                        l.pick("分钟后", "min"),
                    ))
                    .when(!j.publish, |d| {
                        d.child(field(
                            &p,
                            l.pick("重复间隔", "Repeat every"),
                            &j.every,
                            l.pick("分钟", "min"),
                        ))
                    }),
            );
        }
        if j.publish {
            timing = timing.child(caption(&p).child(l.pick(
                "仅替换一次。源文件或目标文件版本变化时停止发布。",
                "Runs once. Stops if either version changes.",
            )));
        } else {
            let mut options = row().flex_wrap().gap(px(6.));
            for minutes in [0, 15, 60, 1440] {
                options = options.child(
                    button(&p, ButtonKind::Ghost)
                        .id(("job-interval", minutes as usize))
                        .text_size(p.text(12.))
                        .px(px(10.))
                        .rounded(px(5.))
                        .when(every == Some(minutes), |e| {
                            e.bg(p.accent_soft).text_color(p.accent)
                        })
                        .child(interval(minutes, l))
                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                            a.workspace.native.jobs.cron_mode = false;
                            a.workspace
                                .native
                                .jobs
                                .every
                                .update(cx, |i, cx| i.set_text(minutes.to_string(), w, cx));
                        })),
                );
            }
            options = options.child(
                button(&p, ButtonKind::Ghost)
                    .id("job-cron")
                    .when(j.cron_mode, |v| v.bg(p.accent_soft).text_color(p.accent))
                    .child("Cron")
                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                        let j = &mut a.workspace.native.jobs;
                        if !j.cron_mode {
                            j.cron_mode = true;
                            j.every
                                .update(cx, |field, cx| field.set_text("0 9 * * 1-5", w, cx));
                        }
                        w.focus(&j.every.read(cx).focus_handle_clone(), cx);
                        cx.notify();
                    })),
            );
            timing = timing.child(options);
        }
        timing
    }
}

fn detail(p: &OpsPalette, icon: Icon, label: &'static str, value: String) -> Div {
    row()
        .w_full()
        .items_start()
        .gap(px(10.))
        .child(div().mt(px(2.)).child(icon.symbol(15., p.fg_muted)))
        .child(caption(p).flex_none().child(label))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_right()
                .line_height(p.text(19.))
                .child(value),
        )
}

impl DesktopApp {
    fn time_preview(&self, cx: &Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let j = &self.workspace.native.jobs;
        let block = column(6.)
            .bg(p.accent_soft)
            .rounded(px(8.))
            .px(px(15.))
            .py(px(14.));
        let (delay, every, cron) = match j.timing(l, cx) {
            Ok(t) => t,
            Err(e) => {
                return block
                    .child(heading(
                        &p,
                        Icon::AlertTriangle,
                        l.pick("请检查执行时间", "Check the schedule"),
                    ))
                    .child(caption(&p).text_color(p.danger).child(e.to_string()))
            }
        };
        let now = Local::now();
        let when = cron
            .as_ref()
            .and_then(|(_, ts)| chrono::DateTime::from_timestamp(*ts, 0))
            .map(|x| x.with_timezone(&Local))
            .unwrap_or_else(|| now + chrono::Duration::minutes(delay));
        let date = match (when.date_naive() - now.date_naive()).num_days() {
            0 => l.pick("今天", "Today").to_string(),
            1 => l.pick("明天", "Tomorrow").to_string(),
            _ => when.format("%Y-%m-%d").to_string(),
        };
        let start = if let Some((rule, _)) = &cron {
            format!("{} · {rule}", l.pick("本地时间", "Local time"))
        } else if delay == 0 {
            l.pick("保存后立即执行", "Runs immediately after saving")
                .to_string()
        } else if l == Language::Zh {
            format!("保存后 {delay} 分钟执行")
        } else {
            format!("Starts {delay} min after saving")
        };
        block
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .flex_wrap()
                    .child(caption(&p).child(l.pick("预计首次执行", "Estimated start")))
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.accent)
                            .child(if cron.is_some() {
                                "Cron".to_string()
                            } else {
                                interval(every, l)
                            }),
                    ),
            )
            .child(
                row()
                    .gap(px(10.))
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(p.text(29.))
                            .line_height(p.text(36.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(when.format("%H:%M").to_string()),
                    )
                    .child(div().text_color(p.fg_muted).child(date)),
            )
            .child(
                row()
                    .gap(px(5.))
                    .when(cron.is_none() && delay == 0, |r| {
                        r.child(Icon::Zap.symbol(14., p.accent))
                    })
                    .child(caption(&p).child(start)),
            )
    }

    fn job_preview(&self, page: Page, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let l = self.lang();
        let j = &self.workspace.native.jobs;
        let server = self.servers.iter().find(|s| Some(s.id) == j.target);
        let (status, tone) = match server.map(|s| self.server_states.get(&s.id)) {
            None => (l.pick("未选择", "Not selected"), p.fg_muted),
            Some(Some(ServerConnectionState::Connected { .. })) => {
                (l.pick("已连接", "Connected"), p.success)
            }
            Some(Some(ServerConnectionState::Connecting)) => {
                (l.pick("连接中", "Connecting"), p.accent)
            }
            _ => (l.pick("未连接", "Offline"), p.warning),
        };
        let name = j.name.read(cx).text();
        let mut preview = card(&p)
            .gap(px(17.))
            .child(heading(
                &p,
                Icon::Workflow,
                l.pick("执行预览", "Run preview"),
            ))
            .child(self.time_preview(cx))
            .child(detail(
                &p,
                Icon::Tasks,
                l.pick("任务名称", "Name"),
                if name.trim().is_empty() {
                    l.pick("待填写", "Not set").into()
                } else {
                    name.trim().to_owned()
                },
            ))
            .child(detail(
                &p,
                Icon::Tune,
                l.pick("任务类型", "Type"),
                j.mode(page == Page::Security, l).0.into(),
            ))
            .child(
                row()
                    .w_full()
                    .items_start()
                    .gap(px(10.))
                    .child(div().mt(px(2.)).child(Icon::Server.symbol(15., p.fg_muted)))
                    .child(
                        caption(&p)
                            .flex_none()
                            .child(l.pick("目标服务器", "Server")),
                    )
                    .child(
                        column(4.)
                            .flex_1()
                            .items_end()
                            .when_some(server, |el, s| {
                                el.child(div().w_full().text_right().child(s.name.clone()))
                            })
                            .child(
                                row()
                                    .gap(px(5.))
                                    .child(dot(tone))
                                    .child(caption(&p).child(status)),
                            ),
                    ),
            );
        if j.ai {
            let model = self
                .default_provider
                .as_ref()
                .filter(|v| v.enabled && v.api_key_ref.is_some())
                .map(|v| crate::brands::model_label(&v.model))
                .unwrap_or_else(|| l.pick("请配置默认模型", "Configure a default model").into());
            preview = preview.child(detail(
                &p,
                Icon::Model,
                l.pick("默认模型", "Default model"),
                model,
            ));
        }
        if j.publish {
            let src = j.src.read(cx).text();
            let dst = j.dst.read(cx).text();
            let path = dst.trim();
            let (zh, en) =
                crate::publication::category(if path.is_empty() { src.trim() } else { path });
            let show = |v: &str| {
                if v.trim().is_empty() {
                    l.pick("待填写", "Required").to_owned()
                } else {
                    v.trim().to_owned()
                }
            };
            if !src.trim().is_empty() || !path.is_empty() {
                preview = preview
                    .child(detail(
                        &p,
                        Icon::File,
                        l.pick("文件类型", "File type"),
                        l.pick(zh, en).into(),
                    ))
                    .child(detail(
                        &p,
                        Icon::Upload,
                        l.pick("来源", "Source"),
                        show(&src),
                    ))
                    .child(detail(
                        &p,
                        Icon::File,
                        l.pick("覆盖目标", "Replace"),
                        show(path),
                    ));
            }
            let note = if crate::publication::is_page(path) {
                l.pick(
                    "HTML 需为 128 KiB 以内的 UTF-8 网页，核对页面结构，不验证网址。",
                    "HTML requires UTF-8 up to 128 KiB. Checks markup, not HTTP.",
                )
            } else {
                l.pick("仅替换文件，不执行脚本、不解压、不重载服务。配置语法需另行验证。","File replacement only. No execution, extraction, service reload or configuration syntax checks.")
            };
            preview = preview.child(caption(&p).child(note));
            if let Some(plan) = j.reviewed(cx) {
                preview = preview.child(
                    column(5.)
                        .child(caption(&p).text_color(p.warning).child(l.pick(
                            "已核对 SHA-256 · 旧版 → 新版",
                            "Verified SHA-256 · old → new",
                        )))
                        .child(caption(&p).child(format!(
                            "{} → {}",
                            plan.previous.chars().take(10).collect::<String>(),
                            plan.version.chars().take(10).collect::<String>()
                        ))),
                );
            } else {
                preview = preview.child(detail(
                    &p,
                    Icon::File,
                    l.pick("文件版本", "Versions"),
                    l.pick("待核对", "Not verified").into(),
                ));
            }
        }
        let action = if j.saving {
            l.pick("正在保存…", "Saving…")
        } else if !j.publish {
            l.pick("保存并启用", "Save & enable")
        } else if j.preparing {
            l.pick("核对中…", "Checking…")
        } else if j.reviewed(cx).is_some() {
            l.pick("确认定时替换", "Confirm replacement")
        } else {
            l.pick("核对文件版本", "Check versions")
        };
        preview.child(h_line(p.hairline))
            .child(column(10.)
                .child(row().items_start().gap(px(10.))
                    .child(div().mt(px(2.)).child(Icon::Display.symbol(15.,p.fg_muted)))
                    .child(caption(&p).flex_1().child(l.pick("按本机时间执行。请保持 Work 运行，并在执行时连接目标服务器。","Uses local time. Keep Work running and the server connected when the task is due."))))
                .child(row().items_start().gap(px(10.))
                    .child(div().mt(px(2.)).child(Icon::Bell.symbol(15.,p.fg_muted)))
                    .child(caption(&p).flex_1().child(l.pick("报告保存在本机，结果可在通知中心查看。","Reports stay on this device. Check Notifications for results.")))))
            .when_some(j.error.clone(),|view,err|view.child(caption(&p).text_color(p.danger).child(err)))
            .child(row().w_full().justify_end().gap(px(8.)).flex_wrap()
                .child(button(&p,ButtonKind::Secondary).id("cancel").min_h(px(33.)).px(px(17.))
                    .child(l.pick("取消","Cancel")).on_click(cx.listener(|a,_:&ClickEvent,_,cx|a.cancel_job_edit(cx))))
                .child(button(&p,ButtonKind::Primary).id("save-job").min_h(px(33.)).px(px(17.))
                    .when(j.saving || j.preparing,|el|el.opacity(0.6))
                    .child(action).on_click(cx.listener(move|a,_:&ClickEvent,_,cx|a.save_job(page,cx)))))
    }

    fn cancel_job_edit(&mut self, cx: &mut Context<Self>) {
        let j = &mut self.workspace.native.jobs;
        if !j.saving {
            j.editing = None;
            j.error = None;
            j.review = None;
            cx.notify();
        }
    }

    pub(super) fn job_editor(&self, page: Page, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.lang();
        let sec = page == Page::Security;
        let edit = self.workspace.native.jobs.baseline.is_some();
        let title = match (sec, edit) {
            (false, false) => l.pick("新建自动化任务", "New automation"),
            (false, true) => l.pick("编辑自动化任务", "Edit automation"),
            (true, false) => l.pick("新建安全值守", "New security watch"),
            (true, true) => l.pick("编辑安全值守", "Edit security watch"),
        };
        let gutter = if width < 720. { 16. } else { 32. };
        let content = (width - 2. * gutter).clamp(0., 1260.);
        let right = preview_width(content, p.scale);
        let back = l.pick("返回列表", "Back to list");
        let header = row()
            .gap(px(10.))
            .child(
                button(&p, ButtonKind::Ghost)
                    .id("back-to-jobs")
                    .p(px(6.))
                    .aria_label(back)
                    .tooltip(hint(&p, back))
                    .child(Icon::Back.symbol(16., p.fg))
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.cancel_job_edit(cx))),
            )
            .child(
                div()
                    .text_size(p.text(23.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        let form = column(16.)
            .when(right.is_some(), |v| v.flex_1())
            .when(right.is_none(), |v| v.w_full())
            .child(self.job_options(sec, cx))
            .child(self.job_timing(cx));
        let review = self
            .job_preview(page, cx)
            .when_some(right, |v, n| v.w(px(n)));
        let body = div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(18.))
            .when(right.is_none(), |v| v.flex_col())
            .child(form)
            .child(review);
        div()
            .id("job-editor")
            .size_full()
            .min_w(px(0.))
            .flex_1()
            .overflow_y_scroll()
            .bg(p.surface2)
            .rounded_tl(px(8.))
            .flex()
            .flex_col()
            .items_center()
            .child(
                column(20.)
                    .flex_none()
                    .py(px(26.))
                    .w(px(content))
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedule_is_validated_before_preview_and_save() {
        assert_eq!(parse_minutes(" 0 ", Language::Zh).unwrap(), 0);
        assert_eq!(parse_minutes("525600", Language::Zh).unwrap(), 525600);
        for bad in ["", "1.5", "-1", "525601", "9223372036854775807"] {
            assert!(parse_minutes(bad, Language::Zh).is_err());
        }
        assert_eq!(interval(0, Language::Zh), "仅一次");
        assert_eq!(interval(15, Language::Zh), "每 15 分钟");
        assert_eq!(interval(60, Language::Zh), "每小时");
        assert_eq!(interval(1440, Language::Zh), "每天");
        assert_eq!(interval(75, Language::En), "Every 75 minutes");
    }
    #[test]
    fn fitting_columns_accounts_for_sidebar_and_font_size() {
        let standard = 1440. - 250. - 64.;
        let right = preview_width(standard, 1.).unwrap();
        assert!(right > 360. && standard - right - 18. > 650.);
        assert_eq!(preview_width(720., 1.), None);
        assert_eq!(preview_width(830., 1.15), None);
    }
}
