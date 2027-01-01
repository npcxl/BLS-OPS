//! Keep tool calls where they occurred in the visible answer. Adjacent model
//! rounds share a bounded disclosure only while their purpose and risk agree.
mod stages;
mod wait;
use super::*;
use gpui::{Animation, AnimationExt, Div, WeakEntity};
use gpui_kit::base::ScrollbarAxis;
use rust_ops_common::ids::ToolCallId;
use rust_ops_ui::motion::{AnimatedChevron, ScrollRegion};
use rust_ops_ui::{markdown::MarkdownBlock, theme::mono_font};
pub(super) use stages::objective;
use std::time::Duration;
pub(super) use wait::elapsed;
pub(crate) use wait::{activity, activity_ring};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Text(Vec<MarkdownBlock>),
    Supplement(String),
    Archive(usize),
    Activity(std::ops::Range<usize>),
}
pub(super) fn restored(content: &str, layout: &crate::legacy::cards::Layout) -> Vec<Part> {
    use crate::legacy::cards::Segment;
    let ordered = || -> Option<Vec<Part>> {
        let mut result = vec![];
        let mut cursor = 0;
        let mut cards = 0;
        for seg in &layout.segments {
            match *seg {
                Segment::TextEnd(end) => {
                    let text = content.get(cursor..end)?.trim();
                    if !text.is_empty() {
                        result.push(Part::Text(rust_ops_ui::markdown::parse_blocks(text)));
                    }
                    cursor = end;
                }
                Segment::Card(index) if index == cards => {
                    result.push(Part::Archive(index));
                    cards += 1;
                }
                _ => return None,
            }
        }
        if cursor == content.len() && cards == layout.cards.len() && !result.is_empty() {
            return Some(result);
        }
        None
    };
    if let Some(parts) = ordered() {
        return parts;
    }
    let mut result = (0..layout.cards.len())
        .map(Part::Archive)
        .collect::<Vec<_>>();
    if !content.trim().is_empty() && (layout.cards.is_empty() || content != "旧版服务列表快照")
    {
        result.push(Part::Text(rust_ops_ui::markdown::parse_blocks(
            content.trim(),
        )));
    }
    result
}

pub(super) fn parts(content: &str, steps: &[AgentToolStep]) -> Vec<Part> {
    let text = content.trim_start();
    let mut parts = Vec::new();
    let mut cursor = 0;
    let mut index = 0;
    let mut previous = None;
    for s in steps {
        let end = s.content_offset.clamp(cursor, text.len());
        let end = if text.is_char_boundary(end) {
            end
        } else {
            cursor
        };
        let segment = text[cursor..end].trim();
        if !segment.is_empty() {
            parts.push(Part::Text(rust_ops_ui::markdown::parse_blocks(segment)));
        }
        cursor = end;
        if steering::is_receipt(s) {
            parts.push(Part::Supplement(s.output.clone()));
            continue;
        }
        match parts.last_mut() {
            Some(Part::Activity(r))
                if r.len() < stages::MAX_ACTIONS
                    && previous.is_some_and(|prev| !stages::boundary(prev, s)) =>
            {
                r.end = index + 1
            }
            _ => parts.push(Part::Activity(index..index + 1)),
        }
        previous = Some(s);
        index += 1;
    }
    let end = text[cursor..].trim();
    if !end.is_empty() {
        parts.push(Part::Text(rust_ops_ui::markdown::parse_blocks(end)));
    }
    parts
}
pub(crate) fn kind(tool: &str, l: Language) -> (Icon, &'static str) {
    match tool {
        "run_command" => (Icon::CommandBlock, l.pick("执行命令", "Command")),
        "grep_search" => (Icon::Search, l.pick("搜索文件", "Search files")),
        "write_file" => (Icon::FilePlus, l.pick("写入文件", "Write file")),
        "edit_file" => (Icon::FileCode, l.pick("编辑文件", "Edit file")),
        "read_file" => (Icon::File, l.pick("读取文件", "Read file")),
        "list_dir" => (Icon::Folder, l.pick("列出目录", "List directory")),
        "inspect_database" => (
            Icon::SqlQuery,
            l.pick("数据库只读查询", "Database inspection"),
        ),
        "service_snapshot" => (Icon::ServiceUnit, l.pick("服务发现", "Services")),
        "server_info" => (Icon::Server, l.pick("核对服务器", "Server context")),
        "parallel_inspections" => (Icon::Subagents, l.pick("子任务", "Subtask")),
        "search_local_tools" => (Icon::Search, l.pick("查找工具", "Find tool")),
        "use_local_tool" => (Icon::Plug, l.pick("本地工具", "Tool")),
        _ => (Icon::Output, l.pick("操作", "Action")),
    }
}
pub(super) fn status(
    s: &AgentToolStep,
    live: bool,
    approval: bool,
    p: &OpsPalette,
    l: Language,
) -> (gpui::Rgba, &'static str) {
    match s.status {
        AgentToolStatus::Running if !live => (p.fg_subtle, l.pick("未完成", "Unfinished")),
        AgentToolStatus::Running if approval => (p.warning, l.pick("待确认", "Approval")),
        AgentToolStatus::Running => (p.ai, l.pick("执行中", "Running")),
        AgentToolStatus::Blocked => (p.warning, l.pick("权限限制", "Blocked")),
        AgentToolStatus::Unapproved => (p.fg_muted, l.pick("未获批准", "Not approved")),
        AgentToolStatus::Failed => (p.danger, l.pick("失败", "Failed")),
        AgentToolStatus::Succeeded => (p.success, l.pick("完成", "Done")),
    }
}
// Never infer a skill from the user's words, current settings or command output.
// Only choose a glyph for a recognizable command. The displayed summary is
// never used to classify permissions or to decide whether a step ran.
fn step_icon(s: &AgentToolStep, fallback: Icon) -> Icon {
    if s.tool == "run_command" {
        let mut words = s.summary.split_ascii_whitespace();
        match (words.next(), words.next()) {
            (Some("mkdir"), _) => return Icon::FolderPlus,
            (Some("touch"), _) => return Icon::FilePlus,
            (Some("git"), Some("branch" | "switch" | "checkout")) => return Icon::GitBranch,
            (Some("git"), _) => return Icon::Git,
            (Some("docker"), _) => return Icon::Docker,
            (Some("kubectl"), _) => return Icon::Kubernetes,
            (Some("systemctl"), _) => return Icon::Systemd,
            (Some("nginx"), _) => return Icon::Nginx,
            _ => {}
        }
    }
    fallback
}

fn skill_tag(
    s: &AgentToolStep,
    live: bool,
    waiting: bool,
    l: Language,
) -> Option<(Icon, &'static str)> {
    match s.status {
        AgentToolStatus::Blocked | AgentToolStatus::Unapproved => return None,
        AgentToolStatus::Running if !live || waiting => return None,
        _ => (),
    }
    let id = s.context.as_ref()?.skill_id.as_deref()?;
    let name = match id {
        "mcp" if s.tool == "use_local_tool" => return Some((Icon::Plug, "MCP")),
        "files" => l.pick("远程文件", "Remote files"),
        "inspect" => l.pick("服务器巡检", "Inspection"),
        "security" => l.pick("安全巡检", "Security"),
        "logs" => l.pick("日志分析", "Logs"),
        "dns" => "DNS / TLS / HTTP",
        "docker" => "Docker / Compose",
        "nginx" => l.pick("Nginx / 站点", "Nginx / Sites"),
        "systemd" => "systemd",
        "database" => l.pick("数据库排查", "Database"),
        "cluster" => "Kubernetes",
        "git" => "Git",
        "release" => l.pick("构建部署", "Deployment"),
        "resources" => l.pick("资源分析", "Resources"),
        "timers" => l.pick("定时任务", "Schedules"),
        "backups" => l.pick("备份恢复", "Backups"),
        "apps" => l.pick("应用诊断", "Apps"),
        "latency" => l.pick("性能分析", "Performance"),
        _ => return None,
    };
    Some((skill_icon(id), name))
}

pub(crate) fn skill_icon(id: &str) -> Icon {
    match id {
        "docker" => Icon::Docker,
        "nginx" => Icon::Nginx,
        "systemd" => Icon::Systemd,
        "cluster" => Icon::Kubernetes,
        "git" => Icon::Git,
        "files" => Icon::Folder,
        "security" => Icon::ScanSearch,
        "logs" => Icon::Journal,
        "dns" => Icon::GlobeLock,
        "database" => Icon::Database,
        "release" => Icon::Deploy,
        "resources" => Icon::TrendingUp,
        "timers" => Icon::CalendarClock,
        "backups" => Icon::Archive,
        "latency" => Icon::Gauge,
        "apps" => Icon::AppWindow,
        "inspect" => Icon::Diagnostics,
        _ => Icon::Sparkles,
    }
}
fn action_count(n: usize, l: Language) -> String {
    if l == Language::En {
        format!("{n} action{}", if n == 1 { "" } else { "s" })
    } else {
        format!("{n} 项操作")
    }
}

fn describe(
    steps: &[AgentToolStep],
    live: bool,
    pending: bool,
    l: Language,
    objective: bool,
) -> String {
    if let [s] = steps {
        if s.status == AgentToolStatus::Succeeded {
            match s.tool.as_str() {
                "service_snapshot" => {
                    return l.pick("已查看服务状态", "Checked services").to_owned()
                }
                "server_info" => return l.pick("已核对服务器", "Checked server").to_owned(),
                "search_local_tools" => {
                    return l.pick("已查找本地工具", "Searched local tools").to_owned()
                }
                _ => (),
            }
        }
    }
    let mut buckets = [0usize; 5];
    let mut blocked = 0;
    let mut unapproved = 0;
    let mut failed = 0;
    let mut unfinished = 0;
    for step in steps {
        buckets[match step.tool.as_str() {
            "parallel_inspections" => 0,
            "run_command" => 1,
            "read_file" => 2,
            "list_dir" => 3,
            _ => 4,
        }] += 1;
        match step.status {
            AgentToolStatus::Blocked => blocked += 1,
            AgentToolStatus::Unapproved => unapproved += 1,
            AgentToolStatus::Failed => failed += 1,
            AgentToolStatus::Running => unfinished += 1,
            _ => (),
        }
    }
    let mut items = Vec::new();
    let current = unfinished > 0 && live && !pending && steps.len() == unfinished;
    // The detailed breakdown remains in each section. Keep the goal row
    // short so a mix of tools cannot push failures off the screen.
    if objective {
        items.push(action_count(steps.len(), l));
    } else {
        for (i, n) in buckets.into_iter().enumerate() {
            if n == 0 {
                continue;
            }
            let noun = ["个子任务", "条命令", "个文件", "个目录", "项操作"][i];
            let verb = ["执行", "执行", "读取", "查看", "调用"][i];
            items.push(if l == Language::En {
                format!(
                    "{} {n} {}",
                    if current { "Running" } else { "Total" },
                    ["subtasks", "commands", "files", "directories", "actions"][i]
                )
            } else if current {
                format!("正在{verb} {n} {noun}")
            } else if failed + unfinished + blocked + unapproved > 0 {
                format!("{n} {noun}")
            } else {
                format!("{verb}了 {n} {noun}")
            });
        }
    }
    if blocked > 0 {
        items.push(format!(
            "{blocked} {}",
            l.pick("项受权限限制", "blocked by policy")
        ))
    }
    if unapproved > 0 {
        items.push(format!(
            "{unapproved} {}",
            l.pick("项未获批准", "not approved")
        ))
    }
    if failed > 0 {
        items.push(format!("{failed} {}", l.pick("项失败", "failed")))
    }
    if unfinished > 0 && live && (!current || objective) && !pending {
        items.push(format!("{unfinished} {}", l.pick("项进行中", "running")))
    }
    if unfinished > 0 && !live {
        items.push(format!("{unfinished} {}", l.pick("项未完成", "unfinished")))
    }
    items.join(" · ")
}
// Keep the time label fixed as the pointer moves between rows.
fn trailing_chevron(group: SharedString, open: bool, color: gpui::Rgba, motion: bool) -> Div {
    div()
        .size(px(12.))
        .flex_none()
        .opacity(0.)
        .group_hover(group.clone(), |style| style.opacity(1.))
        .child(AnimatedChevron::new(group, open, 12., color, motion))
}

#[derive(Clone, Copy)]
enum Disclosure {
    Group,
    Section(bool),
    Output(bool),
}
fn toggle(
    owner: &WeakEntity<DesktopApp>,
    msg: MessageId,
    key: ToolCallId,
    detail: Disclosure,
    window: &mut gpui::Window,
    cx: &mut App,
) {
    let _ = owner.update(cx, |a, cx| {
        let Some(i) = a.chat.messages.iter().position(|m| m.id == msg) else {
            return;
        };
        match detail {
            Disclosure::Group => {
                if !a.workspace.expanded_steps.remove(&key) {
                    a.workspace.expanded_steps.insert(key);
                }
            }
            Disclosure::Output(open) => {
                a.workspace.show_output.insert(key, open);
            }
            Disclosure::Section(open) => {
                a.workspace.open_sections.insert(key, open);
            }
        }
        a.resize_disclosure_step(i, key, window, cx);
        cx.notify();
    });
}
pub(super) struct Timeline<'a> {
    pub p: &'a OpsPalette,
    pub lang: Language,
    pub app: &'a DesktopApp,
    pub owner: WeakEntity<DesktopApp>,
    pub message: &'a RenderMessage,
    pub index: usize,
    pub reduce: bool,
}
impl Timeline<'_> {
    pub fn render(&self) -> Div {
        let m = self.message;
        let p = self.p;
        let mut body = div().w_full().min_w(px(0.)).flex().flex_col().gap(px(18.));
        if let Some(nodes) = self.app.cluster_progress(&m.steps, m.streaming) {
            body = body.child(nodes);
        }
        let latest = &m.result_index;
        let view = self.presentation();
        let mut rendered_until = 0;
        for (i, part) in m.parts.iter().enumerate() {
            if i < rendered_until {
                continue;
            }
            match part {
                Part::Supplement(text) => {
                    body = body.child(pending::applied_supplement(text, p));
                }
                Part::Archive(index) => {
                    let snapshot = &m.history_layout.cards[*index];
                    let key = format!("archive-{}-{index}", m.id);
                    if view.at(i).service.as_ref() == Some(&key) {
                        body = body.child(self.requested_services(view.at(i), key, snapshot, true));
                    }
                }
                Part::Text(blocks) => {
                    body = body.child(
                        div()
                            .id(format!("text-{}-{i}", m.id))
                            .w_full()
                            .child(self.report(i, blocks, view.at(i).service.is_some())),
                    )
                }
                Part::Activity(range) => {
                    let (range, n) = stages::objective(&m.parts[i + 1..], &m.steps, range, |s| {
                        m.streaming
                            && s.status == AgentToolStatus::Running
                            && self.app.approval_for(s.step_id)
                    });
                    rendered_until = i + n;
                    let group = &m.steps[range.clone()];
                    body = body.child(self.group(group, &m.parts[i..rendered_until]));
                    if let Some(card) = self.result_card(range.clone(), latest, view.deployment) {
                        body = body.child(card);
                    }
                    if let Some(card) = self.service_result(i, group) {
                        body = body.child(card);
                    }
                }
            }
        }
        if view.deployment && !m.streaming && m.question.is_none() {
            if let Some(card) = self.deployment_card() {
                body = body.child(card);
            }
        }
        if let Some(line) = self.wait_indicator() {
            body = body.child(line);
        }
        body
    }
    pub(super) fn wait_indicator(&self) -> Option<Div> {
        let p = self.p;
        let title = self.wait_title()?;
        let mut line = div()
            .flex()
            .items_center()
            .text_size(p.text(13.))
            .text_color(p.fg_muted);
        if self.reduce {
            line = line.child(title.to_owned());
        } else {
            let n = title.chars().count() as f32;
            for (i, c) in title.chars().enumerate() {
                line = line.child(div().child(c.to_string()).with_animation(
                    ("wait-character", i),
                    Animation::new(Duration::from_millis(1450)).repeat(),
                    move |d, t| {
                        let center = t * (n + 4.) - 2.;
                        d.opacity(0.48 + 0.52 * (1. - ((i as f32 - center) / 2.).abs()).max(0.))
                    },
                ));
            }
        }
        Some(line)
    }
    pub(super) fn group(&self, steps: &[AgentToolStep], sections: &[Part]) -> Div {
        let p = self.p;
        let l = self.lang;
        let m = self.message;
        let msg = m.id;
        let key = steps[0].step_id;
        let expanded = self.app.workspace.expanded_steps.contains(&key);
        let waiting = steps.iter().find(|s| {
            m.streaming && s.status == AgentToolStatus::Running && self.app.approval_for(s.step_id)
        });
        let running = waiting.or_else(|| {
            steps
                .iter()
                .find(|s| m.streaming && s.status == AgentToolStatus::Running)
        });
        let pending = waiting.is_some();
        let quiet = m.quiet_row(steps);
        let review = !quiet
            && steps
                .iter()
                .any(|s| evidence::needs_review(s.status, m.streaming));
        let tone = if review { p.warning } else { p.fg_subtle };
        let inventory = steps
            .iter()
            .filter_map(|step| m.service_cards.get(&step.step_id))
            .next_back()
            .filter(|_| {
                steps.iter().all(|s| {
                    s.status == AgentToolStatus::Succeeded
                        && matches!(
                            s.tool.as_str(),
                            "run_command" | "server_info" | "service_snapshot"
                        )
                })
            });
        let icon = if let Some(snapshot) = inventory {
            if snapshot.docker_only {
                Icon::Docker
            } else {
                Icon::ServiceUnit
            }
        } else {
            let step = running.unwrap_or(&steps[0]);
            step_icon(step, kind(&step.tool, l).0)
        };
        let summary = if let Some(snapshot) = inventory {
            let actions = steps.len();
            if snapshot.docker_only {
                if l == Language::En {
                    format!(
                        "Docker · {} containers · {actions} operations",
                        snapshot.count
                    )
                } else {
                    format!(
                        "已检查 {} 个 Docker 容器 · {actions} 项操作",
                        snapshot.count
                    )
                }
            } else if l == Language::En {
                format!(
                    "Inspected {} service{} · {actions} action{}",
                    snapshot.count,
                    if snapshot.count == 1 { "" } else { "s" },
                    if actions == 1 { "" } else { "s" }
                )
            } else {
                format!("已检查 {} 项服务 · {actions} 项操作", snapshot.count)
            }
        } else {
            stages::heading(steps, m.streaming, pending, l, quiet)
        };
        let summary = self.app.cluster_step_title(&steps[0], summary);
        let all_ok = running.is_none()
            && !review
            && steps.iter().all(|s| s.status == AgentToolStatus::Succeeded);
        let owner = self.owner.clone();
        let hover = p.hover;
        let lead: AnyElement = if running.is_some() && !pending {
            activity_ring(14., p.ai, self.reduce).into_any_element()
        } else if pending {
            Icon::HelpCircle.tinted(14., p.warning)
        } else if review {
            Icon::AlertTriangle.tinted(14., p.warning)
        } else if inventory.is_some() {
            icon.tinted(14., p.fg_subtle).into_any_element()
        } else if all_ok {
            Icon::CheckCircle
                .tinted(14., p.fg_subtle)
                .into_any_element()
        } else {
            icon.tinted(14., tone).into_any_element()
        };
        let group: SharedString = format!("grp-ch-{key}").into();
        let mut header = div()
            .group(group.clone())
            .id(format!("steps-{msg}-{key}"))
            .aria_label(summary.clone())
            .when(sections.len() > 1, |d| {
                d.tooltip(crate::gpui_chrome::hint(p, &summary))
            })
            .w_full()
            .flex()
            .gap(px(6.))
            .items_center()
            .rounded(px(8.))
            .px(px(6.))
            .py(px(4.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .text_size(p.text(12.5))
            .text_color(if running.is_some() { p.fg_muted } else { tone })
            .child(lead)
            .child(
                div()
                    .min_w(px(0.))
                    .truncate()
                    .when(running.is_some(), |d| d.text_color(p.fg))
                    .child(summary),
            )
            .on_click(move |_: &ClickEvent, w, cx| {
                toggle(&owner, msg, key, Disclosure::Group, w, cx)
            });
        if pending {
            header = header.child(
                div()
                    .flex_none()
                    .text_color(p.warning)
                    .child(l.pick("待确认", "Approval")),
            );
        }
        header = header.child(div().flex_1());
        if running.is_none() && !steps.iter().any(|s| s.tool == "parallel_inspections") {
            if let Some(ms) = steps.iter().map(|s| s.elapsed_ms).sum::<Option<u64>>() {
                header = header.child(
                    div()
                        .flex_none()
                        .text_size(p.text(12.))
                        .text_color(p.fg_subtle)
                        .child(elapsed(ms)),
                );
            }
        }
        let motion = self.app.config.ui.interface_motion && !self.reduce;
        header = header.child(trailing_chevron(group, expanded, tone, motion));
        let mut el = div().flex().flex_col().w_full().gap(px(4.)).child(header);
        if expanded && steps.iter().all(|s| s.tool == "parallel_inspections") {
            return el.child(rust_ops_ui::motion::enter_slide(
                format!("insp-open-{key}"),
                0.,
                -4.,
                rust_ops_ui::motion::FAST,
                motion,
                self.inspections(steps),
            ));
        }
        if expanded {
            let mut list = div()
                .id(format!("batch-{key}"))
                .w_full()
                .max_h(px(352.))
                .overflow_y_scroll()
                .border_l_1()
                .pl(px(10.))
                .pr(px(10.))
                .border_color(p.hairline);
            // Start at the current or first unresolved step. Explicit toggles win.
            let focus = running
                .or_else(|| {
                    steps
                        .iter()
                        .find(|s| evidence::needs_review(s.status, m.streaming))
                })
                .unwrap_or(&steps[0])
                .step_id;
            for section in sections {
                let Part::Activity(range) = section else {
                    continue;
                };
                let items = &m.steps[range.clone()];
                if sections.len() > 1 {
                    let key = items[0].step_id;
                    let open = self
                        .app
                        .workspace
                        .open_sections
                        .get(&key)
                        .copied()
                        .unwrap_or_else(|| items.iter().any(|s| s.step_id == focus));
                    let owner = self.owner.clone();
                    let warning = items
                        .iter()
                        .any(|s| evidence::needs_review(s.status, m.streaming));
                    list = list.child(
                        div()
                            .id(format!("section-{key}"))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .py(px(5.))
                            .px(px(5.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .text_size(p.text(12.))
                            .text_color(if warning { p.warning } else { p.fg_muted })
                            .child(AnimatedChevron::new(
                                format!("sec-ch-{key}"),
                                open,
                                12.,
                                p.fg_subtle,
                                motion,
                            ))
                            .child(div().min_w(px(0.)).truncate().child(stages::section_title(
                                items,
                                m.streaming,
                                l,
                            )))
                            .on_click(move |_: &ClickEvent, w, cx| {
                                toggle(&owner, msg, key, Disclosure::Section(!open), w, cx)
                            }),
                    );
                    if !open {
                        continue;
                    }
                }
                for item in items {
                    list = list.child(self.step(item));
                }
            }
            el = el.child(rust_ops_ui::motion::enter_slide(
                format!("batch-open-{key}"),
                0.,
                -4.,
                rust_ops_ui::motion::FAST,
                motion,
                div().w_full().pl(px(6.)).child(ScrollRegion::new(
                    format!("batch-scroll-{key}"),
                    list,
                    ScrollbarAxis::Vertical,
                    p,
                )),
            ));
        }
        el
    }
    fn step(&self, s: &AgentToolStep) -> Div {
        let p = self.p;
        let l = self.lang;
        let msg = self.message.id;
        let key = s.step_id;
        let (fallback, name) = kind(&s.tool, l);
        let icon = step_icon(s, fallback);
        let waiting = self.app.approval_for(key);
        let running = self.message.streaming && s.status == AgentToolStatus::Running && !waiting;
        let succeeded = s.status == AgentToolStatus::Succeeded;
        let (color, status) = status(s, self.message.streaming, waiting, p, l);
        let open = self
            .app
            .workspace
            .show_output
            .get(&key)
            .copied()
            .unwrap_or(!self.app.config.ui.compact_steps && self.message.steps.len() == 1);
        let owner = self.owner.clone();
        let hover = p.hover;
        let indicator: AnyElement = if running {
            activity_ring(14., p.ai, self.reduce).into_any_element()
        } else if succeeded && self.message.streaming {
            rust_ops_ui::motion::pop_icon(
                format!("step-ok-{key}"),
                Icon::Check,
                12.,
                p.fg_subtle,
                self.app.config.ui.interface_motion && !self.reduce,
            )
        } else if succeeded {
            Icon::Check.tinted(12., p.fg_subtle).into_any_element()
        } else if matches!(
            s.status,
            AgentToolStatus::Blocked | AgentToolStatus::Unapproved
        ) {
            Icon::Ban.tinted(12., color)
        } else {
            icon.tinted(12., color)
        };
        let group: SharedString = format!("step-ch-{key}").into();
        let mut entry = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w_full()
            .child(
                div()
                    .group(group.clone())
                    .id(format!("tool-{key}"))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(px(6.))
                    .py(px(5.))
                    .px(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child(indicator)
                    .child(div().flex_none().text_color(p.fg_subtle).child(name))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .text_color(if succeeded { p.fg_muted } else { p.fg })
                            .child(stages::step_label(s, waiting, l)),
                    )
                    .when(!succeeded, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(p.text(11.))
                                .text_color(color)
                                .child(status),
                        )
                    })
                    .when_some(s.elapsed_ms, |el, ms| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(p.text(11.5))
                                .text_color(p.fg_subtle)
                                .child(elapsed(ms)),
                        )
                    })
                    .child(trailing_chevron(
                        group,
                        open,
                        p.fg_subtle,
                        self.app.config.ui.interface_motion && !self.reduce,
                    ))
                    .on_click(move |_: &ClickEvent, w, cx| {
                        toggle(&owner, msg, key, Disclosure::Output(!open), w, cx)
                    }),
            );
        if open {
            let output = if let Some(data) = self.message.service_cards.get(&s.step_id) {
                data.items
                    .iter()
                    .map(|r| r.evidence.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            } else if s.output.is_empty() {
                s.summary.clone()
            } else {
                format!("{}\n\n{}", s.summary, s.output)
            };
            let copy = output.clone();
            let owner = self.owner.clone();
            let tag = skill_tag(s, self.message.streaming, waiting, l);
            let card = div()
                .rounded(px(8.))
                .border_1()
                .border_color(p.hairline)
                .bg(p.surface1)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(9.))
                        .py(px(5.))
                        .bg(p.surface2)
                        .border_b_1()
                        .border_color(p.hairline)
                        .text_size(p.text(11.5))
                        .text_color(p.fg_muted)
                        .child(icon.tinted(12., p.fg_subtle))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .font(mono_font())
                                .child(s.summary.clone()),
                        )
                        .when_some(tag, |row, (glyph, label)| {
                            row.child(glyph.tinted(13., p.fg_muted)).child(
                                div()
                                    .flex_none()
                                    .text_size(p.text(11.))
                                    .text_color(p.fg_subtle)
                                    .child(label),
                            )
                        })
                        .child(
                            div()
                                .id(format!("copy-log-wrap-{key}"))
                                .tooltip(crate::gpui_chrome::hint(
                                    p,
                                    l.pick("复制详情", "Copy details"),
                                ))
                                .child(rust_ops_ui::motion::CopyActionButton::icon_only(
                                    format!("copy-log-{key}"),
                                    copy,
                                    l.pick("已复制", "Copied"),
                                    14.,
                                    p,
                                    self.app.config.ui.interface_motion,
                                )),
                        )
                        .child(
                            icon_button(p)
                                .id(format!("right-log-{key}"))
                                .size(px(22.))
                                .p(px(0.))
                                .justify_center()
                                .rounded(px(6.))
                                .tooltip(crate::gpui_chrome::hint(
                                    p,
                                    l.pick("在右侧面板查看", "Open in panel"),
                                ))
                                .motion_icon(Icon::Expand, 14., p.icon())
                                .on_click(move |_: &ClickEvent, _, cx| {
                                    let _ = owner.update(cx, |a, cx| {
                                        a.inspect_turn(msg, Some(key), false, cx)
                                    });
                                }),
                        ),
                )
                .child(ScrollRegion::new(
                    format!("log-scroll-{key}"),
                    div()
                        .id(format!("log-{key}"))
                        .w_full()
                        .max_h(px(180.))
                        .overflow_scroll()
                        .pl(px(10.))
                        .pr(px(14.))
                        .pt(px(8.))
                        .pb(px(12.))
                        .font(mono_font())
                        .text_size(p.text(12.))
                        .line_height(relative(1.5))
                        .text_color(p.fg)
                        .child(output),
                    ScrollbarAxis::Both,
                    p,
                ));
            entry = entry.child(rust_ops_ui::motion::enter_slide(
                format!("log-open-{key}"),
                0.,
                -4.,
                rust_ops_ui::motion::FAST,
                self.app.config.ui.interface_motion && !self.reduce,
                card,
            ));
        }
        entry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(offset: usize) -> AgentToolStep {
        AgentToolStep {
            context: None,
            step_id: ToolCallId::new(),
            tool: "run_command".into(),
            summary: "check".into(),
            output: "".into(),
            status: AgentToolStatus::Succeeded,
            content_offset: offset,
            elapsed_ms: Some(987),
        }
    }
    #[test]
    fn skill_tags_survive_history_but_never_guess_or_claim_denied_calls() {
        let mut s = step(0);
        s.summary = "nginx".into();
        assert_eq!(skill_tag(&s, false, false, Language::Zh), None);
        s.context = Some(rust_ops_common::events::StepContext {
            read_only: None,
            server: rust_ops_common::ids::ServerId::new(),
            phase: None,
            batch: 1,
            deployment: None,
            skill_id: Some("nginx".into()),
        });
        let mut saved = serde_json::to_value(&s).unwrap();
        let restored = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(
            skill_tag(&restored, false, false, Language::Zh),
            Some((Icon::Nginx, "Nginx / 站点"))
        );
        saved["context"].as_object_mut().unwrap().remove("skill_id");
        assert_eq!(
            skill_tag(
                &serde_json::from_value(saved).unwrap(),
                false,
                false,
                Language::Zh
            ),
            None
        );
        for status in [
            AgentToolStatus::Blocked,
            AgentToolStatus::Unapproved,
            AgentToolStatus::Running,
        ] {
            s.status = status;
            assert_eq!(skill_tag(&s, true, true, Language::Zh), None);
        }
        s.status = AgentToolStatus::Succeeded;
        s.context.as_mut().unwrap().skill_id = Some("mcp".into());
        s.tool = "search_local_tools".into();
        assert_eq!(skill_tag(&s, false, false, Language::Zh), None);
        s.tool = "use_local_tool".into();
        assert_eq!(
            skill_tag(&s, false, false, Language::Zh),
            Some((Icon::Plug, "MCP"))
        );
    }
    #[test]
    fn updates_split_the_active_group_before_the_next_step_or_reply() {
        let offset = "收到。".len();
        let mut marker = step(offset);
        marker.tool = steering::RECEIPT.into();
        marker.output = "先检查再更新".into();
        let result = parts("收到。下一步", &[step(offset), marker, step(offset)]);
        assert!(
            matches!(&result[..], [Part::Text(_),Part::Activity(a),Part::Supplement(t),Part::Activity(b),Part::Text(_)] if *a==(0..1) && *b==(1..2) && t=="先检查再更新")
        );
    }

    #[test]
    fn narration_and_retries_keep_their_order() {
        let result = parts(
            "先确认\n\n再核对\n\n已完成",
            &[step(11), step(11), step(22)],
        );
        assert!(
            matches!(&result[..],[Part::Text(_),Part::Activity(r),Part::Text(_),Part::Activity(q),Part::Text(_)] if *r==(0..2)&&*q==(2..3))
        );
    }
    #[test]
    fn denied_actions_are_not_reported_as_executed_or_failed() {
        let mut refused = step(0);
        refused.status = AgentToolStatus::Unapproved;
        let mut blocked = step(0);
        blocked.status = AgentToolStatus::Blocked;
        let line = describe(&[refused, blocked], false, false, Language::Zh, false);
        assert!(line.contains("未获批准") && line.contains("权限限制"));
        assert!(!line.contains("执行了") && !line.contains("失败"));
    }
    #[test]
    fn snapshot_stays_at_its_call_before_followup_work() {
        let mut s = step(0);
        s.tool = "service_snapshot".to_owned();
        assert!(
            matches!(&parts("",&[step(0),s,step(0)])[..],[Part::Activity(a),Part::Activity(b),Part::Activity(c)] if *a==(0..1) && *b==(1..2) && *c==(2..3))
        );
    }
    #[test]
    fn old_and_interrupted_replies_do_not_show_false_progress() {
        let mut child = step(0);
        child.tool = "parallel_inspections".into();
        child.status = AgentToolStatus::Running;
        let group = [child, step(1)];
        assert!(describe(&group, false, false, Language::Zh, false).contains("未完成"));
        assert!(matches!(
            &parts("结果", &group)[..],
            [Part::Activity(_), Part::Activity(_), Part::Text(_)]
        ));
    }
}
