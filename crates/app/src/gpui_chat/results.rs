//! Small drill-downs for typed Work results. Never interpret arbitrary shell output as a target.
use super::*;
use gpui::Div;
use rust_ops_common::ids::ServerId;
use rust_ops_ui::widgets::icon_button;

#[derive(Debug)]
struct Location<'a> {
    path: &'a str,
    directory: bool,
    amount: u64,
    step: &'a AgentToolStep,
}

fn location(step: &AgentToolStep) -> Option<Location<'_>> {
    if step.status != AgentToolStatus::Succeeded {
        return None;
    }
    let mut lines = step.output.lines();
    let (path, amount, directory) = match step.tool.as_str() {
        "read_file" => {
            let path = lines.next()?.strip_prefix("path: ")?;
            let size = lines.next()?.strip_prefix("size: ")?;
            if lines.next()? != "--- content ---" {
                return None;
            }
            (path, size, false)
        }
        "list_dir" => (
            lines.next()?.strip_prefix("目录: ")?,
            lines.next()?.strip_prefix("条目数: ")?,
            true,
        ),
        _ => return None,
    };
    if !crate::resources::safe_service_path(path) && !(directory && path == "/") {
        return None;
    }
    Some(Location {
        path,
        amount: amount.parse().ok()?,
        directory,
        step,
    })
}

fn recent_locations(steps: &[AgentToolStep]) -> Vec<Location<'_>> {
    let mut seen = std::collections::HashSet::new();
    steps
        .iter()
        .rev()
        .filter_map(location)
        .filter(|v| seen.insert((v.step.context.as_ref().map(|c| c.server), v.path)))
        .collect()
}

#[derive(serde::Deserialize)]
struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    partial: bool,
}

fn table(step: &AgentToolStep) -> Option<Table> {
    if step.tool != "inspect_database" || step.status != AgentToolStatus::Succeeded {
        return None;
    }
    let data: Table = serde_json::from_str(&step.output).ok()?;
    (!data.columns.is_empty() && data.rows.iter().all(|r| r.len() == data.columns.len()))
        .then_some(data)
}

struct Host<'a> {
    name: &'a str,
    host: &'a str,
    port: u16,
    connected: bool,
}
fn host(step: &AgentToolStep) -> Option<Host<'_>> {
    if step.tool != "server_info" || step.status != AgentToolStatus::Succeeded {
        return None;
    }
    let mut lines = step.output.lines();
    let id: ServerId = lines.next()?.strip_prefix("server_id: ")?.parse().ok()?;
    if id != step.context.as_ref()?.server {
        return None;
    }
    let name = lines.next()?.strip_prefix("name: ")?;
    let host = lines.next()?.strip_prefix("host: ")?;
    let port = lines.next()?.strip_prefix("port: ")?.parse().ok()?;
    for field in ["username: ", "credential_type: ", "proxy_jump_id: "] {
        lines.next()?.strip_prefix(field)?;
    }
    let connected = lines.next()?.strip_prefix("connected: ")?.parse().ok()?;
    Some(Host {
        name,
        host,
        port,
        connected,
    })
}

// Select the last valid result once per turn, including during streaming.
#[derive(Default)]
pub(super) struct ResultIndex {
    database: Option<usize>,
    files: Option<usize>,
    server: Option<usize>,
}
impl ResultIndex {
    pub(super) fn for_message(message: &RenderMessage) -> Self {
        let mut index = Self::default();
        for (i, step) in message.steps.iter().enumerate().rev() {
            match step.tool.as_str() {
                "inspect_database" if index.database.is_none() && table(step).is_some() => {
                    index.database = Some(i)
                }
                "list_dir" | "read_file" if index.files.is_none() && location(step).is_some() => {
                    index.files = Some(i)
                }
                "server_info"
                    if index.server.is_none()
                        && message.service_cards.is_empty()
                        && host(step).is_some() =>
                {
                    index.server = Some(i)
                }
                _ => {}
            }
        }
        index
    }
}

pub(super) fn database_detail(step: &AgentToolStep, p: &OpsPalette, l: Language) -> Option<Div> {
    let data = table(step)?;
    let columns = data.columns.len();
    let row = |cells: Vec<String>, i: usize| {
        div()
            .flex_none()
            .w_full()
            .flex()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .when(i == 0, |d| {
                d.bg(p.surface2).font_weight(FontWeight::SEMIBOLD)
            })
            .when(i > 0, |d| d.border_t_1().border_color(p.hairline))
            .children(cells.into_iter().enumerate().map(|(j, value)| {
                div().flex_1().min_w_0().child(
                    gpui_kit::base::SelectableText::new(
                        format!("result-{}-{i}-{j}", step.step_id),
                        value,
                    )
                    .in_paint_order(),
                )
            }))
    };
    let total = data.rows.len();
    Some(
        div()
            .flex_none()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().text_color(p.fg_muted).child(format!(
                "{total} {} · {columns} {}{}",
                l.pick("行", "rows"),
                l.pick("列", "columns"),
                if data.partial {
                    l.pick(" · 部分结果", " · Partial results")
                } else {
                    ""
                }
            )))
            .child(
                div()
                    .id(format!("data-{}", step.step_id))
                    .overflow_x_scroll()
                    .border_1()
                    .border_color(p.line)
                    .rounded(px(7.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(110. * columns as f32))
                            .w_full()
                            .child(row(data.columns, 0))
                            .children(
                                data.rows
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, r)| row(r, i + 1)),
                            ),
                    ),
            ),
    )
}

impl timeline::Timeline<'_> {
    pub(super) fn result_frame(&self, icon: Icon, title: &str, detail: String) -> Div {
        let p = self.p;
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.line)
            .rounded(px(9.))
            .overflow_hidden()
            .bg(p.surface1)
            .text_size(p.text(12.5))
            .text_color(p.fg)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(12.))
                    .py(px(9.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(26.))
                            .flex_none()
                            .rounded(px(6.))
                            .bg(p.accent_soft)
                            .child(icon.symbol(15., p.accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(p.text(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child(detail),
                    ),
            )
    }
    pub(super) fn result_row(&self) -> Div {
        let p = self.p;
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(p.hairline)
            .px(px(12.))
            .py(px(7.))
    }
    pub(super) fn details_link(
        &self,
        step: &AgentToolStep,
        label: &'static str,
    ) -> impl IntoElement {
        let owner = self.owner.clone();
        let id = self.message.id;
        let key = step.step_id;
        let p = self.p;
        button(p, ButtonKind::Ghost)
            .id(format!("result-{key}"))
            .text_color(p.accent)
            .aria_label(self.lang.pick("查看执行详情", "View execution details"))
            .child(label)
            .child(Icon::Next.symbol(12., p.accent))
            .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                let _ = owner.update(cx, |a, cx| a.inspect_turn(id, Some(key), false, cx));
            })
    }

    pub(super) fn inspections(&self, steps: &[AgentToolStep]) -> Div {
        let l = self.lang;
        let p = self.p;
        let passed = steps
            .iter()
            .filter(|s| s.status == AgentToolStatus::Succeeded)
            .count();
        let active =
            self.message.streaming && steps.iter().any(|s| s.status == AgentToolStatus::Running);
        let progress = if active {
            let done = steps
                .iter()
                .filter(|s| s.status != AgentToolStatus::Running)
                .count();
            format!("{done}/{} {}", steps.len(), l.pick("已结束", "finished"))
        } else {
            format!("{passed}/{} {}", steps.len(), l.pick("成功", "passed"))
        };
        // Use the permission captured at send time, never the current selector.
        let title = match self.sent_mode() {
            Some(rust_ops_agent::PermissionMode::Full) => l.pick(
                "并行检查 · 主任务完全访问",
                "Parallel checks · Main task has full access",
            ),
            Some(rust_ops_agent::PermissionMode::Ask) => l.pick(
                "并行检查 · 主任务按需确认",
                "Parallel checks · Main task asks before changes",
            ),
            _ => l.pick("并行检查", "Parallel checks"),
        };
        let mut card = self.result_frame(Icon::Tasks, title, progress);
        for step in steps {
            let running = self.message.streaming && step.status == AgentToolStatus::Running;
            let succeeded = step.status == AgentToolStatus::Succeeded;
            let (color, status) = timeline::status(step, self.message.streaming, false, p, l);
            let indicator = if running {
                timeline::activity_ring(14., p.ai, self.reduce).into_any_element()
            } else if succeeded {
                Icon::Check.tinted(12., p.fg_muted).into_any_element()
            } else {
                Icon::Info.tinted(13., color).into_any_element()
            };
            let mut row = self.result_row().child(indicator).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if succeeded { p.fg_muted } else { p.fg })
                    .child(step.summary.clone()),
            );
            if !succeeded {
                row = row.child(div().text_size(px(11.)).text_color(color).child(status));
            }
            card = card.child(row.child(self.details_link(step, "")));
        }
        card
    }

    fn file_result(&self, steps: &[AgentToolStep]) -> Option<Div> {
        let l = self.lang;
        let p = self.p;
        let paths = recent_locations(steps);
        let latest = paths.first()?;
        let key = steps.first()?.step_id;
        let expanded = self.app.workspace.expanded_files.contains(&key);
        let mut list = div()
            .id(format!("read-paths-{key}"))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_size(p.text(12.))
            .max_h(px(204. * p.scale))
            .overflow_y_scroll();
        for item in paths
            .iter()
            .take(if expanded { paths.len() } else { 3 })
            .rev()
        {
            let key = item.step.step_id;
            let name = item
                .path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("/");
            let info = if item.directory {
                format!("{} {}", item.amount, l.pick("项", "entries"))
            } else if item.amount < 1024 {
                format!("{} B", item.amount)
            } else if item.amount < 1048576 {
                format!("{:.1} KB", item.amount as f64 / 1024.)
            } else {
                format!("{:.1} MB", item.amount as f64 / 1048576.)
            };
            let copy = item.path.to_owned();
            let target = self.app.file_target().filter(|(_, server)| {
                item.step
                    .context
                    .as_ref()
                    .is_some_and(|c| c.server == *server)
            });
            let label = l.pick("复制路径", "Copy path");
            let mut row = div()
                .id(format!("path-{key}"))
                .w_full()
                .min_w_0()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .h(px(29. * p.scale))
                .rounded(px(5.))
                .hover(|s| s.bg(p.hover))
                .child(if item.directory {
                    Icon::Folder
                        .tinted(15., gpui::rgb(0xdba225))
                        .into_any_element()
                } else {
                    crate::file_icons::file(name, 15. * p.scale, p.fg_muted)
                });
            let mut entry = div()
                .id(format!("reveal-location-{key}"))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .tooltip(crate::gpui_chrome::hint(p, item.path))
                .child(
                    div()
                        .min_w_0()
                        .max_w(gpui::relative(0.62))
                        .text_color(p.fg)
                        .child(crate::file_icons::filename(name)),
                );
            if let Some((parent, _)) = item.path.trim_end_matches('/').rsplit_once('/') {
                entry = entry.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(p.text(11.))
                        .text_color(p.fg_subtle)
                        .child(if parent.is_empty() { "/" } else { parent }.to_owned()),
                );
            }
            if let Some(target) = target {
                let path = item.path.to_owned();
                let owner = self.owner.clone();
                entry = entry
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .aria_label(format!(
                        "{} {path}",
                        l.pick("在远程文件中定位", "Reveal in Remote Files")
                    ))
                    .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                        let _ = owner.update(cx, |a, cx| {
                            if a.file_target() == Some(target) {
                                a.reveal_reply_path(&path, cx)
                            }
                        });
                    });
            }
            row = row
                .child(entry)
                .child(
                    div()
                        .flex_none()
                        .text_size(p.text(11.))
                        .text_color(p.fg_muted)
                        .child(info),
                )
                .child(
                    icon_button(p)
                        .id(format!("copy-location-{key}"))
                        .size(px(23.))
                        .p(px(0.))
                        .justify_center()
                        .aria_label(label)
                        .tooltip(crate::gpui_chrome::hint(p, label))
                        .child(Icon::Copy.tinted(12., p.fg_muted))
                        .on_click(move |_: &ClickEvent, _, cx: &mut App| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                        }),
                );
            list = list.child(row);
        }
        let mut group = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .child(list);
        if paths.len() > 3 {
            let owner = self.owner.clone();
            let message = self.message.id;
            let text = if expanded {
                l.pick("收起", "Show less").to_owned()
            } else {
                format!("{} {}", l.pick("展开全部", "Show all"), paths.len())
            };
            group = group.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .min_w_0()
                    .child(
                        button(p, ButtonKind::Ghost)
                            .id(format!("toggle-paths-{key}"))
                            .h(px(24.))
                            .py(px(0.))
                            .px(px(6.))
                            .text_size(p.text(11.5))
                            .text_color(p.fg_muted)
                            .child(
                                if expanded { Icon::Up } else { Icon::Down }
                                    .tinted(11., p.fg_muted),
                            )
                            .child(text)
                            .on_click(move |_: &ClickEvent, window, cx: &mut App| {
                                let _ = owner.update(cx, |app, cx| {
                                    let Some(index) =
                                        app.chat.messages.iter().position(|m| m.id == message)
                                    else {
                                        return;
                                    };
                                    if !app.workspace.expanded_files.remove(&key) {
                                        app.workspace.expanded_files.insert(key);
                                    }
                                    app.resize_disclosure(index, window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .child(self.details_link(latest.step, l.pick("执行记录", "Operations"))),
            );
        }
        Some(group)
    }

    fn db_result(&self, step: &AgentToolStep, data: Table) -> Div {
        let p = self.p;
        let l = self.lang;
        let total = data.rows.len();
        let count = format!(
            "{total}{} {}",
            if data.partial { "+" } else { "" },
            l.pick("行", "rows")
        );
        let compact = self
            .app
            .workspace
            .reading
            .inner(self.app.workspace.center_width)
            < 480. * p.scale;
        let cols = if compact { 2 } else { 4 };
        let cells = |row: &[String]| {
            self.result_row().children(
                row.iter()
                    .take(cols)
                    .map(|s| div().flex_1().min_w_0().truncate().child(s.clone())),
            )
        };
        let mut card = self.result_frame(Icon::Disk, &step.summary, count).child(
            cells(&data.columns)
                .bg(p.surface2)
                .text_color(p.fg_muted)
                .font_weight(FontWeight::MEDIUM),
        );
        for row in data.rows.iter().take(4) {
            card = card.child(cells(row));
        }
        let note = if data.partial {
            l.pick("部分结果", "Partial results")
        } else if total == 0 {
            l.pick("无匹配记录", "No matches")
        } else if total > 4 || data.columns.len() > cols {
            l.pick("结果预览", "Preview")
        } else {
            l.pick("只读查询", "Read only")
        };
        card.child(
            self.result_row()
                .child(div().flex_1().text_color(p.fg_muted).child(note))
                .child(self.details_link(step, l.pick("查看结果", "View result"))),
        )
    }

    pub(super) fn result_card(
        &self,
        range: std::ops::Range<usize>,
        latest: &ResultIndex,
        deployment: bool,
    ) -> Option<Div> {
        let steps = &self.message.steps[range.clone()];
        if deployment
            && !self
                .app
                .workspace
                .expanded_steps
                .contains(&steps.first()?.step_id)
        {
            return None;
        }
        if let Some(index) = latest.database.filter(|i| range.contains(i)) {
            let step = &self.message.steps[index];
            return Some(self.db_result(step, table(step)?));
        }
        // Connection and file reads are supporting evidence. Keep them inside
        // the operation disclosure instead of interrupting the answer.
        if !self
            .app
            .workspace
            .expanded_steps
            .contains(&steps.first()?.step_id)
        {
            return None;
        }
        if latest.files.is_some_and(|i| range.contains(&i)) {
            return self.file_result(steps);
        }
        let index = latest.server.filter(|i| range.contains(i))?;
        let step = &self.message.steps[index];
        let host = host(step)?;
        let p = self.p;
        let l = self.lang;
        Some(
            self.result_frame(
                Icon::Server,
                host.name,
                l.pick("连接快照", "Connection snapshot").to_owned(),
            )
            .child(
                self.result_row()
                    .child(if host.connected {
                        Icon::Check.tinted(14., p.success)
                    } else {
                        Icon::Plug.tinted(14., p.fg_muted)
                    })
                    .child(l.pick(
                        if host.connected {
                            "采集时已连接"
                        } else {
                            "采集时未连接"
                        },
                        if host.connected {
                            "Connected at capture"
                        } else {
                            "Offline at capture"
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(p.fg_muted)
                            .child(format!("{} · {}", host.host, host.port)),
                    )
                    .child(self.details_link(step, l.pick("详情", "Details"))),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_ops_common::{events::StepContext, ids::ToolCallId};
    fn step(tool: &str, output: &str) -> AgentToolStep {
        AgentToolStep {
            context: Some(StepContext {
                read_only: None,
                deployment: None,
                skill_id: None,
                server: ServerId::new(),
                batch: 0,
                phase: None,
            }),
            content_offset: 0,
            elapsed_ms: None,
            step_id: ToolCallId::new(),
            tool: tool.into(),
            summary: String::new(),
            status: AgentToolStatus::Succeeded,
            output: output.into(),
        }
    }
    #[test]
    fn paths_only_come_from_completed_file_tools() {
        let mut read = step(
            "read_file",
            "path: /etc/example.ini\nsize: 20\n--- content ---\npath: /other",
        );
        assert_eq!(location(&read).unwrap().path, "/etc/example.ini");
        read.status = AgentToolStatus::Failed;
        assert!(location(&read).is_none());
        assert!(location(&step("run_command", &read.output)).is_none());
        assert!(location(&step("read_file", "path: /etc/file\nsize: 0")).is_none());
        assert!(location(&step("list_dir", "目录: /root/.ssh/keys\n条目数: 5")).is_none());
        assert_eq!(
            location(&step("list_dir", "目录: /tmp/test\n条目数: 0\n（空目录）"))
                .unwrap()
                .amount,
            0
        );
    }
    #[test]
    fn directory_rows_keep_the_latest_result_for_each_server_and_path() {
        let first = step("list_dir", "目录: /opt/app\n条目数: 1");
        let other_host = step("list_dir", "目录: /opt/app\n条目数: 4");
        let mut last = step("list_dir", "目录: /opt/app\n条目数: 8");
        last.context = first.context.clone();
        let steps = [first, other_host, last];
        let recent = recent_locations(&steps);
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].amount, 8);
        assert_eq!(recent[1].amount, 4);
    }

    #[test]
    fn database_uses_only_consistent_typed_rows() {
        let mut s = step(
            "inspect_database",
            r#"{"columns":["name"],"rows":[["worker"]],"partial":true}"#,
        );
        assert!(table(&s).unwrap().partial);
        s.tool = "run_command".into();
        assert!(table(&s).is_none());
        assert!(table(&step(
            "inspect_database",
            r#"{"columns":["name"],"rows":[["one","two"]],"partial":false}"#
        ))
        .is_none());
    }
    #[test]
    fn host_result_is_bound_to_the_observed_server() {
        let mut s = step("server_info", "");
        s.output=format!("server_id: {}\nname: Test\nhost: example.invalid\nport: 22\nusername: x\ncredential_type: password\nproxy_jump_id: 无\nconnected: false\nlast_connected_at: 0",s.context.as_ref().unwrap().server);
        assert!(!host(&s).unwrap().connected);
        s.context.as_mut().unwrap().server = ServerId::new();
        assert!(host(&s).is_none());
    }
}
