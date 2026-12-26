//! Native SQL work area, live sampling and service discovery.
#[path = "db_clients.rs"]
mod db_clients;
#[path = "db_form.rs"]
mod db_form;
#[path = "db_library.rs"]
mod db_library;
use crate::gpui_app::{run_background, AuxTab, DesktopApp};
use anyhow::{bail, Result};
use db_clients::Engine;
pub(crate) use db_library::Profile;
use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, Entity, PathPromptOptions,
    Window,
};
use gpui_kit::component::input::{Editor, EditorState};
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use rust_ops_common::ids::ServerId;
use rust_ops_common::ids::SessionId;
use rust_ops_ui::{
    theme::{mono_font, OpsPalette},
    widgets::{button, ButtonKind},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Default)]
struct Sample {
    request: Uuid,
    busy: bool,
    refresh_again: bool,
    last: Option<Instant>,
    result: String,
    issue: Option<String>,
}
#[derive(Default)]
struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    partial: bool,
}
#[derive(Default)]
pub(crate) struct SqlState {
    key: Uuid,
    library: db_library::Library,
    kind: Engine,
    pub(crate) form: Option<db_form::Form>,
    editors: HashMap<Engine, Entity<EditorState>>,
    editor: Option<Entity<EditorState>>,
    path: Option<PathBuf>,
    table: Table,
    error: Option<String>,
    querying: bool,
}
#[derive(Default)]
pub struct DataTools {
    pub(crate) sql: SqlState,
    session: Option<SessionId>,
    saved_sql: std::collections::VecDeque<(SessionId, SqlState)>,
    pub paused: bool,
    pub(crate) raw: bool,
    pub(crate) filter: crate::resources::ServiceFilter,
    pub(crate) limit: usize,
    pub(crate) detail: Option<crate::resources::Identity>,
    pub(crate) previous_state: Option<String>,
    interval: usize,
    values: HashMap<(ServerId, bool), Sample>,
}
impl DataTools {
    pub(crate) fn reset_service_selection(&mut self) {
        self.detail = None;
        self.previous_state = None;
        self.raw = false;
        self.limit = 0;
    }
    pub(crate) fn invalidate_samples(&mut self, id: ServerId) {
        self.values.remove(&(id, true));
        self.values.remove(&(id, false));
        if self.detail.as_ref().is_some_and(|v| v.0 == id) {
            self.reset_service_selection();
        }
    }
    fn finish_sample(
        &mut self,
        id: ServerId,
        services: bool,
        request: Uuid,
        issue: Option<String>,
        result: String,
    ) -> bool {
        let Some(s) = self
            .values
            .get_mut(&(id, services))
            .filter(|s| s.busy && s.request == request)
        else {
            return false;
        };
        s.busy = false;
        s.issue = issue;
        s.result = result;
        s.last = Some(Instant::now());
        std::mem::take(&mut s.refresh_again)
    }
    pub fn new(_p: &OpsPalette, _cx: &mut Context<DesktopApp>) -> Self {
        Self {
            interval: 5,
            ..Default::default()
        }
    }
}
fn query(path: Option<PathBuf>, sql: String) -> Result<Table> {
    let conn = match path {
        Some(path) => Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?,
        None => Connection::open_in_memory()?,
    };
    conn.execute_batch(
        "PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;",
    )?;
    conn.busy_timeout(Duration::from_secs(2))?;
    let start = Instant::now();
    conn.progress_handler(
        10000,
        Some(move || start.elapsed() > Duration::from_secs(10)),
    );
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Select
        | AuthAction::Read { .. }
        | AuthAction::Function { .. }
        | AuthAction::Recursive => Authorization::Allow,
        _ => Authorization::Deny,
    }));
    let mut batch = rusqlite::Batch::new(&conn, &sql);
    let mut st = batch.next()?.ok_or_else(|| anyhow::anyhow!("请输入 SQL"))?;
    if batch.next()?.is_some() {
        bail!("每次只能执行一条查询")
    };
    if !st.readonly() || st.column_count() == 0 || st.column_count() > 100 {
        bail!("仅允许单条只读查询，最多 100 列")
    }
    let headers = st
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut data = Table {
        headers,
        ..Default::default()
    };
    let mut rows = st.query([])?;
    let mut size = 0;
    while let Some(row) = rows.next()? {
        if data.rows.len() >= 500 || size > 2_000_000 {
            data.partial = true;
            break;
        }
        let mut values = Vec::new();
        for i in 0..data.headers.len() {
            let s = match row.get_ref(i)? {
                ValueRef::Null => "NULL".into(),
                ValueRef::Integer(v) => v.to_string(),
                ValueRef::Real(v) => v.to_string(),
                ValueRef::Text(bytes) => {
                    if bytes.len() > 4096 {
                        data.partial = true;
                    }
                    String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_string()
                }
                ValueRef::Blob(bytes) => format!("<{} bytes>", bytes.len()),
            };
            size += s.len();
            values.push(s)
        }
        data.rows.push(values);
    }
    Ok(data)
}

pub const METRICS: &str = r#"export LC_ALL=C
printf '负载  '; cat /proc/loadavg || uptime
printf '\n内存\n'; free -h
printf '\n文件系统\n'; df -hP -x tmpfs -x devtmpfs | head -n 16
printf '\n进程   CPU%  MEM%  名称\n'; ps -e -o pid=,pcpu=,pmem=,comm= --sort=-pcpu | head -12"#;
pub const SERVICES: &str = crate::resources::DISCOVER;

impl DesktopApp {
    pub fn init_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_sql_session(cx);
        if self.aux_tab == AuxTab::Sql {
            if let Some(id) = self.workspace.native.data.sql.library.restore.take() {
                self.use_profile(id, w, cx)
            }
        }
        let data = &mut self.workspace.native.data.sql;
        if self.aux_tab == AuxTab::Sql && data.editor.is_none() {
            data.editor =
                Some(cx.new(|cx| EditorState::new(w, cx).default_value(data.kind.sample())));
        }
    }
    fn pick_db(&mut self, cx: &mut Context<Self>) {
        if self.workspace.native.data.sql.querying {
            return;
        }
        let key = self.workspace.native.data.sql.key;
        let path = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 SQLite 数据库".into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(files))) = path.await {
                let _ = weak.update(cx, |a, cx| {
                    let data = &mut a.workspace.native.data.sql;
                    if data.querying || data.key != key {
                        return;
                    }
                    data.library.selected = None;
                    data.path = files.into_iter().next();
                    data.table = Table::default();
                    data.error = None;
                    cx.notify()
                });
            }
        })
        .detach()
    }
    fn run_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let data = &mut self.workspace.native.data.sql;
        if data.querying {
            return;
        }
        let Some(editor) = &data.editor else { return };
        let text = editor.read(cx).value().to_string();
        self.query_sql(text, w, cx)
    }
    fn query_sql(&mut self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        let data = &mut self.workspace.native.data.sql;
        if data.querying {
            return;
        }
        let key = data.key;
        let path = data.path.clone();
        data.library.record(data.kind, &text);
        data.querying = true;
        data.error = None;
        data.table = Table::default();
        cx.notify();
        if let Some(form) = &data.form {
            match form.request(data.kind, text, w, cx) {
                Ok(req) => self.remote_query(req, cx),
                Err(e) => {
                    data.querying = false;
                    data.error = Some(e.to_string());
                    cx.notify();
                }
            }
            return;
        }
        run_background(cx, async move { query(path, text) }, move |a, r, cx| {
            let Some(d) = a.workspace.native.data.sql_by_key(key) else {
                return;
            };
            d.querying = false;
            match r {
                Ok(table) => d.table = table,
                Err(e) => d.error = Some(e.to_string()),
            };
            cx.notify()
        })
    }
    pub fn sql_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let d = &self.workspace.native.data.sql;
        if d.library.open {
            return self.db_library(cx);
        }
        let file = d
            .path
            .as_ref()
            .map(|s| s.display().to_string())
            .unwrap_or_else(|| "SQLite · 内存数据库".to_owned());
        let mut table = div()
            .id("sql-result")
            .flex_1()
            .w_full()
            .min_h(px(0.))
            .overflow_scroll()
            .flex()
            .flex_col();
        if !d.table.headers.is_empty() {
            for (i, row) in std::iter::once(&d.table.headers)
                .chain(&d.table.rows)
                .enumerate()
            {
                table = table.child(
                    div()
                        .flex()
                        .flex_none()
                        .w(px(row.len() as f32 * 149.))
                        .when(i == 0, |r| r.bg(p.active))
                        .children(row.iter().map(|s| {
                            div()
                                .w(px(149.))
                                .flex_none()
                                .text_size(p.text(12.))
                                .p(px(6.))
                                .border_b_1()
                                .border_color(p.hairline)
                                .truncate()
                                .child(s.clone())
                        })),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.))
            .gap(px(7.))
            .child(self.database_form(cx))
            .when(d.kind == Engine::SQLite, |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_color(p.fg_muted)
                        .text_size(p.text(12.))
                        .truncate()
                        .child(file),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .flex_wrap()
                    .when(d.kind == Engine::SQLite, |el| {
                        el.child(
                            button(&p, ButtonKind::Secondary)
                                .id("sql-open")
                                .child("打开数据库")
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.pick_db(cx))),
                        )
                    })
                    .child(
                        button(&p, ButtonKind::Primary)
                            .id("sql-query")
                            .child(if d.querying {
                                "执行中…"
                            } else {
                                "只读查询"
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| a.run_query(w, cx))),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("db-library")
                            .child("连接与历史")
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                a.workspace.native.data.sql.library.open = true;
                                cx.notify()
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("db-schema")
                            .child(if d.kind == Engine::Redis {
                                "概况"
                            } else {
                                "查看表"
                            })
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, w, cx| a.query_schema(w, cx)),
                            ),
                    )
                    .when(!d.table.headers.is_empty(), |el| {
                        el.child(
                            button(&p, ButtonKind::Ghost)
                                .id("db-export")
                                .child("导出 CSV")
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.export_sql(cx))),
                        )
                    })
                    .when(!d.table.headers.is_empty(), |el| {
                        el.child(
                            button(&p, ButtonKind::Ghost)
                                .id("sql-copy")
                                .child("复制结果")
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    let t = &a.workspace.native.data.sql.table;
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        std::iter::once(&t.headers)
                                            .chain(&t.rows)
                                            .map(|r| r.join("\t"))
                                            .collect::<Vec<_>>()
                                            .join("\n"),
                                    ));
                                })),
                        )
                    }),
            )
            .when_some(d.editor.clone(), |el, e| {
                el.child(
                    div()
                        .h(px(155.))
                        .flex_none()
                        .overflow_hidden()
                        .child(Editor::new(&e).h_full()),
                )
            })
            .when_some(d.error.clone(), |el, t| {
                el.child(div().text_color(p.danger).child(t))
            })
            .when(!d.table.headers.is_empty(), |el| {
                el.child(format!(
                    "{} 行{}",
                    d.table.rows.len(),
                    if d.table.partial {
                        " · 部分结果已截断"
                    } else {
                        ""
                    }
                ))
            })
            .child(table)
            .into_any_element()
    }

    pub fn sample_tick(&mut self, cx: &mut Context<Self>) {
        if self.settings_open
            || self.workspace.native.page.is_some()
            || !self.config.ui.right_panel_visible
            || self.workspace.picker.is_some()
        {
            return;
        }
        let services = self.aux_tab == AuxTab::Services;
        if !services && self.aux_tab != AuxTab::Monitor {
            return;
        }
        let Some((_, id)) = self.file_target() else {
            return;
        };
        let d = &self.workspace.native.data;
        if !services && d.paused {
            return;
        }
        let due = d.values.get(&(id, services)).is_none_or(|s| {
            !s.busy
                && s.last.is_none_or(|t| {
                    t.elapsed().as_secs() >= if services { 60 } else { d.interval as u64 }
                })
        });
        if due {
            self.sample(services, cx)
        }
    }
    pub(crate) fn open_live_services(&mut self, server: ServerId, cx: &mut Context<Self>) {
        if self.selected_server != Some(server) {
            return;
        }
        self.reset_service_filters(cx);
        self.show_inspector(AuxTab::Services, cx);
        self.sample(true, cx);
    }
    pub(crate) fn recheck_service(
        &mut self,
        target: &crate::resources::Identity,
        previous: &str,
        cx: &mut Context<Self>,
    ) {
        if self.selected_server != Some(target.0) {
            return;
        }
        if self.file_target().map(|t| t.1) != Some(target.0) {
            self.notify_error(self.lang().pick(
                "请先连接这台服务器，再重新核验。",
                "Connect to this server before rechecking.",
            ));
            self.show_inspector(AuxTab::Server, cx);
            return;
        }
        self.reset_service_filters(cx);
        self.workspace.native.data.detail = Some(target.clone());
        self.workspace.native.data.previous_state = Some(previous.to_owned());
        self.show_inspector(AuxTab::Services, cx);
        self.sample(true, cx);
    }
    fn sample(&mut self, services: bool, cx: &mut Context<Self>) {
        let Some((_, id)) = self.file_target() else {
            return;
        };
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let state = self
            .workspace
            .native
            .data
            .values
            .entry((id, services))
            .or_default();
        if state.busy {
            state.refresh_again = true;
            return;
        }
        let request = Uuid::new_v4();
        state.request = request;
        state.busy = true;
        let ssh = self.server_service.clone();
        let cmd = if services { SERVICES } else { METRICS };
        let task = rt.spawn(async move { ssh.exec(id, cmd, Duration::from_secs(15)).await });
        cx.spawn(async move |weak, cx| {
            let mut issue = None;
            let result = match task.await {
                Ok(Ok(r)) if services => {
                    let raw = if r.truncated {
                        r.stdout.rsplit_once('\n').map_or("", |v| v.0)
                    } else {
                        &r.stdout
                    };
                    let mut output = raw.chars().take(262144).collect::<String>();
                    if raw.len() > output.len() {
                        output.truncate(output.rfind('\n').unwrap_or(0));
                    }
                    if r.truncated
                        || raw.len() > output.len()
                        || r.exit_code != Some(0)
                        || !r.stderr.trim().is_empty()
                    {
                        issue = Some(format!(
                            "服务采集不完整 {}",
                            rust_ops_common::redact::redact_str(&r.stderr)
                                .chars()
                                .take(260)
                                .collect::<String>()
                        ));
                    }
                    output
                }
                Ok(Ok(r)) => format!(
                    "{}{}{}",
                    r.stdout,
                    r.stderr,
                    if r.exit_code == Some(0) && !r.truncated {
                        ""
                    } else {
                        "\n采集不完整，请查看上述错误"
                    }
                )
                .chars()
                .take(30000)
                .collect(),
                Ok(Err(e)) if services => {
                    issue = Some(e.to_string());
                    String::new()
                }
                Err(e) if services => {
                    issue = Some(e.to_string());
                    String::new()
                }
                Ok(Err(e)) => e.to_string(),
                Err(e) => e.to_string(),
            };
            let _ = weak.update(cx, |a, cx| {
                let refresh = a
                    .workspace
                    .native
                    .data
                    .finish_sample(id, services, request, issue, result);
                if refresh && a.file_target().is_some_and(|(_, current)| current == id) {
                    a.sample(services, cx);
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub fn monitor_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        self.report(false, cx)
    }
    pub fn services_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        self.report(true, cx)
    }
    fn report(&self, services: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let d = &self.workspace.native.data;
        let Some((_, id)) = self.file_target() else {
            return button(&p, ButtonKind::Secondary)
                .id("report-server")
                .child("选择并连接服务器")
                .on_click(
                    cx.listener(|a, _: &ClickEvent, _, cx| a.show_inspector(AuxTab::Server, cx)),
                )
                .into_any_element();
        };
        let sample = d.values.get(&(id, services));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("report-refresh")
                            .child(if sample.is_some_and(|s| s.busy) {
                                "采集中…"
                            } else {
                                "刷新"
                            })
                            .on_click(
                                cx.listener(move |a, _: &ClickEvent, _, cx| a.sample(services, cx)),
                            ),
                    )
                    .when(!services, |el| {
                        el.child(
                            button(&p, ButtonKind::Ghost)
                                .id("pause-report")
                                .child(if d.paused { "继续" } else { "暂停" })
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    let d = &mut a.workspace.native.data;
                                    d.paused = !d.paused;
                                    cx.notify()
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("report-rate")
                                .child(format!("{} 秒 ▾", d.interval))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    let d = &mut a.workspace.native.data;
                                    d.interval = match d.interval {
                                        5 => 10,
                                        10 => 30,
                                        30 => 60,
                                        _ => 5,
                                    };
                                    cx.notify()
                                })),
                        )
                    }),
            )
            .when(services, |el| el.child(self.service_search(cx)))
            .when_some(sample.and_then(|s| s.last), |el, last| {
                el.child(
                    div()
                        .text_size(p.text(11.))
                        .text_color(p.fg_subtle)
                        .child(format!("上次采集 · {} 秒前", last.elapsed().as_secs())),
                )
            })
            .when_some(
                sample.filter(|s| !s.busy).and_then(|s| s.issue.clone()),
                |el, issue| {
                    el.child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.warning)
                            .child(issue),
                    )
                },
            )
            .child(if services && sample.is_some_and(|s| s.busy) {
                div()
                    .text_color(p.fg_muted)
                    .child("正在重新核验服务…")
                    .into_any_element()
            } else if services {
                self.render_resources(
                    id,
                    sample.map(|s| s.result.as_str()).unwrap_or("等待采集…"),
                    cx,
                )
            } else {
                div()
                    .font(mono_font())
                    .text_size(p.text(12.))
                    .line_height(p.text(21.))
                    .child(
                        sample
                            .map(|s| s.result.clone())
                            .unwrap_or_else(|| "等待采集…".into()),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn query_is_bounded_and_read_only() {
        let result=query(None,"WITH RECURSIVE n(x) AS (SELECT 0 UNION ALL SELECT x+1 FROM n WHERE x<700) SELECT x FROM n".into()).unwrap();
        assert_eq!(result.rows.len(), 500);
        assert!(result.partial);
        assert!(query(None, "CREATE TABLE t(v)".into()).is_err());
        assert!(query(None, "SELECT 1; SELECT 2".into()).is_err());
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;
    #[test]
    fn late_report_cannot_overwrite_a_new_connection() {
        let mut d = DataTools::default();
        let id = ServerId::new();
        let old = Uuid::new_v4();
        let new = Uuid::new_v4();
        d.values.insert(
            (id, true),
            Sample {
                request: old,
                busy: true,
                ..Default::default()
            },
        );
        d.detail = Some((id, "systemd".into(), "a.service".into(), "a.service".into()));
        d.previous_state = Some("failed".into());
        d.invalidate_samples(id);
        assert!(d.detail.is_none() && d.previous_state.is_none());
        d.values.insert(
            (id, true),
            Sample {
                request: new,
                busy: true,
                refresh_again: true,
                ..Default::default()
            },
        );
        assert!(!d.finish_sample(id, true, old, None, "old".into()));
        assert!(d.values[&(id, true)].busy);
        assert!(d.finish_sample(id, true, new, None, "fresh".into()));
        assert_eq!(d.values[&(id, true)].result, "fresh");
        assert!(!d.values[&(id, true)].refresh_again);
    }
}
