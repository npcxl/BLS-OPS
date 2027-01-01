//! Native SQL work area, live sampling and service discovery.
#[path = "db_chat.rs"]
pub(crate) mod db_chat;
#[path = "db_clients.rs"]
mod db_clients;
#[path = "db_inline.rs"]
mod db_inline;
use crate::gpui_editor::inline::{self, Owner};
use rust_ops_ui::icons::Icon;
#[path = "db_form.rs"]
mod db_form;
#[path = "db_library.rs"]
mod db_library;
#[path = "db_objects.rs"]
mod objects;
use tokio_util::sync::CancellationToken;
struct Pending {
    id: Uuid,
    cancel: CancellationToken,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.cancel()
    }
}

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
    theme::OpsPalette,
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
    docker_only: bool,
    request: Uuid,
    busy: bool,
    refresh_again: bool,
    last: Option<Instant>,
    result: String,
    issue: Option<String>,
}
#[derive(Default)]
struct Table {
    plan: bool,
    cursor: Option<u64>,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    partial: bool,
}
#[derive(Default)]
pub(crate) struct SqlState {
    key: Uuid,
    chat_grant: Option<Profile>,
    library: db_library::Library,
    kind: Engine,
    pub(crate) form: Option<db_form::Form>,
    editors: HashMap<Engine, Entity<EditorState>>,
    previous: HashMap<Engine, Entity<EditorState>>,
    editor: Option<Entity<EditorState>>,
    path: Option<PathBuf>,
    table: Table,
    error: Option<String>,
    pending: Option<Pending>,
    browser: Option<objects::Browser>,
}
#[derive(Default)]
pub struct DataTools {
    pub(crate) docker_only: bool,
    pub(crate) containers: crate::resources::Containers,
    pub(crate) active_service_actions: std::collections::HashSet<(ServerId, String, String)>,
    pub(crate) config_files: Option<crate::resources::ConfigPanel>,
    pub(crate) sql: SqlState,
    session: Option<SessionId>,
    saved_sql: std::collections::VecDeque<(SessionId, SqlState)>,
    pub(crate) monitors: HashMap<ServerId, crate::monitor::Monitor>,
    pub(crate) raw: bool,
    pub(crate) filter: crate::resources::ServiceFilter,
    pub(crate) limit: usize,
    pub(crate) detail: Option<crate::resources::Identity>,
    pub(crate) previous_state: Option<String>,
    values: HashMap<ServerId, Sample>,
}
impl DataTools {
    pub(crate) fn reset_service_selection(&mut self) {
        self.config_files = None;
        self.detail = None;
        self.previous_state = None;
        self.raw = false;
        self.limit = 0;
    }
    pub(crate) fn invalidate_samples(&mut self, id: ServerId) {
        self.values.remove(&id);
        self.containers.invalidate(id);
        if self
            .config_files
            .as_ref()
            .is_some_and(|panel| panel.server() == id)
        {
            self.config_files = None;
        }
        self.monitors.remove(&id);
        if self.detail.as_ref().is_some_and(|v| v.0 == id) {
            self.reset_service_selection();
        }
    }
    fn finish_sample(
        &mut self,
        id: ServerId,
        request: Uuid,
        issue: Option<String>,
        result: String,
    ) -> bool {
        let Some(s) = self
            .values
            .get_mut(&id)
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
        Self::default()
    }
}
#[cfg(test)]
fn query(path: Option<PathBuf>, sql: String) -> Result<Table> {
    query_local(path, sql, CancellationToken::new(), false)
}
fn query_local(
    path: Option<PathBuf>,
    sql: String,
    cancel: CancellationToken,
    metadata: bool,
) -> Result<Table> {
    if cancel.is_cancelled() {
        bail!("查询已取消")
    }
    let plan = db_clients::is_plan(&sql);
    if plan {
        db_clients::check_statement(&sql, true)?;
    }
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
        Some(move || cancel.is_cancelled() || start.elapsed() > Duration::from_secs(10)),
    );
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    conn.authorizer(Some(move |ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Pragma {
            pragma_name: "table_info",
            ..
        } if metadata => Authorization::Allow,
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
        plan,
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
        if self.workspace.native.data.sql.pending.is_some() {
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
                    if data.pending.is_some() || data.browser.is_some() || data.key != key {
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
        if data.pending.is_some() {
            return;
        }
        let Some(editor) = &data.editor else { return };
        let text = editor.read(cx).value().to_string();
        self.query_sql(text, w, cx)
    }
    fn query_sql(&mut self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        let data = &mut self.workspace.native.data.sql;
        if data.pending.is_some() {
            return;
        }
        let key = data.key;
        let path = data.path.clone();
        let metadata = data.browser.is_some();
        if !metadata {
            data.library.record(data.kind, &text);
            data.table = Table::default();
        }
        let request = Uuid::new_v4();
        let cancel = CancellationToken::new();
        data.pending = Some(Pending {
            id: request,
            cancel: cancel.clone(),
        });
        data.error = None;
        cx.notify();
        if let Some(form) = &data.form {
            match form.request(data.kind, text, w, cx) {
                Ok(req) => self.remote_query(req, request, cancel, cx),
                Err(e) => data.finish(request, Err(e)),
            }
            return;
        }
        run_background(
            cx,
            async move { query_local(path, text, cancel, metadata) },
            move |a, r, cx| {
                if let Some(d) = a.workspace.native.data.sql_by_key(key) {
                    d.finish(request, r);
                    cx.notify()
                }
            },
        )
    }
    pub fn sql_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let d = &self.workspace.native.data.sql;
        if let Some(browser) = &d.browser {
            return self.object_pane(browser, cx);
        }
        if d.library.open {
            return self.db_library(cx);
        }
        let owner = Owner::Sql(d.key);
        if let Some(rewrite) = self.inline_panel(owner, 268., cx) {
            return div()
                .id("sql-rewrite-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(rewrite)
                .when_some(d.error.clone(), |el, error| {
                    el.child(div().text_color(p.danger).child(error))
                })
                .capture_key_down(cx.listener(move |a, e: &gpui::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        a.workspace.editors.cancel_inline_for(owner);
                        cx.notify();
                    }
                }))
                .into_any_element();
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
        if d.table.plan {
            for (index, row) in d.table.rows.iter().enumerate() {
                table = table.child(
                    div()
                        .flex_none()
                        .w_full()
                        .p(px(7.))
                        .text_size(p.text(12.))
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            div()
                                .text_color(p.fg_muted)
                                .child(format!("执行计划 · {}", index + 1)),
                        )
                        .child(db_inline::plan_line(&d.table.headers, row)),
                );
            }
        } else if !d.table.headers.is_empty() {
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
                    .gap(px(4.))
                    .flex_wrap()
                    .when(d.kind == Engine::SQLite, |el| {
                        el.child(
                            button(&p, ButtonKind::Secondary)
                                .id("sql-open")
                                .h(px(28.))
                                .px(px(9.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child("打开库")
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.pick_db(cx))),
                        )
                    })
                    .when(d.pending.is_none(), |el| {
                        el.child(
                            button(&p, ButtonKind::Secondary)
                                .id("db-schema")
                                .h(px(28.))
                                .px(px(9.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child(if d.kind == Engine::Redis {
                                    "键列表"
                                } else {
                                    "表结构"
                                })
                                .on_click(
                                    cx.listener(|a, _: &ClickEvent, w, cx| a.query_schema(w, cx)),
                                ),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("db-library")
                                .h(px(28.))
                                .px(px(8.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child("连接")
                                .tooltip(crate::gpui_chrome::hint(&p, "管理数据库连接与历史"))
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                    a.workspace.native.data.sql.library.open = true;
                                    cx.notify()
                                })),
                        )
                        .when(d.kind == Engine::Redis, |v| {
                            v.child(
                                button(&p, ButtonKind::Ghost)
                                    .id("db-keyspace")
                                    .h(px(28.))
                                    .px(px(8.))
                                    .py(px(0.))
                                    .rounded(px(6.))
                                    .child("概况")
                                    .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                        a.query_sql("INFO keyspace".into(), w, cx)
                                    })),
                            )
                        })
                    })
                    .when(
                        d.previous.contains_key(&d.kind) && d.pending.is_none(),
                        |el| {
                            el.child(
                                button(&p, ButtonKind::Ghost)
                                    .id("db-previous")
                                    .h(px(28.))
                                    .px(px(8.))
                                    .py(px(0.))
                                    .rounded(px(6.))
                                    .child("草稿")
                                    .tooltip(crate::gpui_chrome::hint(&p, "切换上一份查询草稿"))
                                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                        let d = &mut app.workspace.native.data.sql;
                                        if let Some(previous) = d.previous.remove(&d.kind) {
                                            if let Some(current) = d.editor.replace(previous) {
                                                d.previous.insert(d.kind, current);
                                            }
                                            d.error = None;
                                            d.table = Table::default();
                                            cx.notify();
                                        }
                                    })),
                            )
                        },
                    )
                    .child(div().flex_1())
                    .when(d.pending.is_some(), |el| el.child(self.stop_sql_button(cx)))
                    .when(d.pending.is_none() && d.kind != Engine::Redis, |el| {
                        el.child(
                            button(&p, ButtonKind::Ghost)
                                .id("sql-ai")
                                .h(px(28.))
                                .px(px(8.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child("AI")
                                .tooltip(crate::gpui_chrome::hint(
                                    &p,
                                    if cfg!(target_os = "macos") {
                                        "AI 辅助改写 SQL · ⌘I"
                                    } else {
                                        "AI 辅助改写 SQL · Ctrl+I"
                                    },
                                ))
                                .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                    a.begin_sql_inline(w, cx)
                                })),
                        )
                        .child(
                            button(&p, ButtonKind::Secondary)
                                .id("sql-explain")
                                .h(px(28.))
                                .px(px(9.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .child("计划")
                                .tooltip(crate::gpui_chrome::hint(&p, "查看执行计划 (EXPLAIN)"))
                                .on_click(
                                    cx.listener(|a, _: &ClickEvent, w, cx| a.explain_sql(w, cx)),
                                ),
                        )
                    })
                    .when(d.pending.is_none(), |el| {
                        el.child(
                            button(&p, ButtonKind::Primary)
                                .id("sql-query")
                                .h(px(28.))
                                .px(px(10.))
                                .py(px(0.))
                                .rounded(px(6.))
                                .gap(px(4.))
                                .child(Icon::Play.tinted(14., p.on_accent))
                                .child("运行")
                                .tooltip(crate::gpui_chrome::hint(&p, "执行单条只读查询"))
                                .on_click(
                                    cx.listener(|a, _: &ClickEvent, w, cx| a.run_query(w, cx)),
                                ),
                        )
                    }),
            )
            .when_some(d.editor.clone(), |el, e| {
                el.child(
                    div()
                        .h(px(155.))
                        .flex_none()
                        .overflow_hidden()
                        .when(d.kind != Engine::Redis, |el| {
                            el.capture_key_down(cx.listener(|a, e: &gpui::KeyDownEvent, w, cx| {
                                if inline::shortcut(e) {
                                    cx.stop_propagation();
                                    a.begin_sql_inline(w, cx)
                                }
                            }))
                        })
                        .child(Editor::new(&e).h_full()),
                )
            })
            .when_some(d.error.clone(), |el, t| {
                el.child(div().text_color(p.danger).child(t))
            })
            .when(!d.table.headers.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(4.))
                        .flex_none()
                        .child(
                            div()
                                .flex_1()
                                .text_color(p.fg_muted)
                                .text_size(p.text(12.))
                                .child(format!(
                                    "{} 行{}",
                                    d.table.rows.len(),
                                    if d.table.partial {
                                        " · 部分结果已截断"
                                    } else {
                                        ""
                                    }
                                )),
                        )
                        .when(d.table.plan && !d.table.rows.is_empty(), |el| {
                            el.child(
                                button(&p, ButtonKind::Secondary)
                                    .id("plan-quote")
                                    .child("添加到对话")
                                    .tooltip(crate::gpui_chrome::hint(
                                        &p,
                                        "将执行计划摘要加入草稿，发送前可编辑",
                                    ))
                                    .on_click(
                                        cx.listener(|a, _: &ClickEvent, w, cx| a.quote_plan(w, cx)),
                                    ),
                            )
                        })
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("db-export")
                                .gap(px(4.))
                                .child(Icon::ExportData.tinted(14., p.fg_muted))
                                .child("导出 CSV")
                                .on_click(cx.listener(|a, _: &ClickEvent, _, cx| a.export_sql(cx))),
                        )
                        .child(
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
                        ),
                )
            })
            .child(table)
            .into_any_element()
    }

    pub fn sample_tick(&mut self, cx: &mut Context<Self>) {
        if self.workspace.notices.hidden
            || self.settings_open
            || self.workspace.native.page.is_some()
            || !self.config.ui.right_panel_visible
            || self.workspace.picker.is_some()
        {
            return;
        }
        if self.aux_tab == AuxTab::Docker {
            self.poll_docker(false, cx);
            return;
        }
        if self.aux_tab == AuxTab::Monitor {
            self.poll_monitor(false, cx);
            return;
        }
        if self.aux_tab != AuxTab::Services || self.workspace.service_preview.is_some() {
            return;
        }
        let Some((_, id)) = self.file_target() else {
            return;
        };
        if self.workspace.native.data.values.get(&id).is_none_or(|s| {
            !s.busy
                && (s.docker_only != self.workspace.native.data.docker_only
                    || s.last.is_none_or(|t| t.elapsed().as_secs() >= 60))
        }) {
            self.sample_services(cx);
        }
    }
    pub(crate) fn open_live_services(
        &mut self,
        server: ServerId,
        docker_only: bool,
        cx: &mut Context<Self>,
    ) {
        if self.panel_server() != Some(server) {
            return;
        }
        self.reset_service_filters(cx);
        self.workspace.native.data.docker_only = docker_only;
        self.show_inspector(AuxTab::Services, cx);
        self.sample_services(cx);
    }
    pub(crate) fn recheck_service(
        &mut self,
        target: &crate::resources::Identity,
        previous: &str,
        cx: &mut Context<Self>,
    ) {
        if self.panel_server() != Some(target.0) {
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
        self.workspace.native.data.docker_only = target.1 == "Docker";
        self.workspace.native.data.detail = Some(target.clone());
        self.discover_service_config(target.clone(), cx);
        self.workspace.native.data.previous_state = Some(previous.to_owned());
        self.show_inspector(AuxTab::Services, cx);
        self.sample_services(cx);
    }
    pub(crate) fn sample_services(&mut self, cx: &mut Context<Self>) {
        let Some((_, id)) = self.file_target() else {
            return;
        };
        let Some(rt) = self.runtime.handle() else {
            return;
        };
        let docker_only = self.workspace.native.data.docker_only;
        let state = self.workspace.native.data.values.entry(id).or_default();
        if state.docker_only != docker_only {
            *state = Sample {
                docker_only,
                ..Default::default()
            };
        }
        if state.busy {
            state.refresh_again = true;
            return;
        }
        let request = Uuid::new_v4();
        state.request = request;
        state.busy = true;
        let ssh = self.server_service.clone();
        let cmd = if docker_only {
            crate::resources::DOCKER
        } else {
            SERVICES
        };
        let task = rt.spawn(async move {
            let mut issue = None;
            let result = match tokio::time::timeout(
                Duration::from_secs(20),
                ssh.exec(id, cmd, Duration::from_secs(15)),
            )
            .await
            {
                Ok(Ok(r)) => {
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
                    if docker_only && issue.is_some() && output.trim() == "::containers" {
                        output.clear();
                    }
                    output
                }
                Ok(Err(e)) => {
                    issue = Some(e.to_string());
                    String::new()
                }
                Err(e) => {
                    issue = Some(e.to_string());
                    String::new()
                }
            };
            (issue, result)
        });
        cx.spawn(async move |weak, cx| {
            let (issue, result) = task
                .await
                .unwrap_or_else(|e| (Some(e.to_string()), String::new()));
            let _ = weak.update(cx, |a, cx| {
                let refresh = a
                    .workspace
                    .native
                    .data
                    .finish_sample(id, request, issue, result);
                if refresh
                    && !a.workspace.notices.hidden
                    && a.aux_tab == AuxTab::Services
                    && a.config.ui.right_panel_visible
                    && a.workspace.service_preview.is_none()
                    && a.file_target().is_some_and(|(_, current)| current == id)
                {
                    a.sample_services(cx);
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub fn services_pane(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        self.render_service_preview(width, cx)
            .unwrap_or_else(|| self.service_report(cx))
    }
    fn service_report(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let d = &self.workspace.native.data;
        let Some((_, id)) = self.file_target() else {
            return self.inspector_offline(cx).min_h_full().into_any_element();
        };
        let sample = d.values.get(&id).filter(|s| s.docker_only == d.docker_only);
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w_full()
            .child(
                div().flex().flex_wrap().gap(px(4.)).child(
                    button(&p, ButtonKind::Secondary)
                        .id("report-refresh")
                        .child(if sample.is_some_and(|s| s.busy) {
                            "采集中…"
                        } else {
                            "刷新"
                        })
                        .on_click(
                            cx.listener(move |a, _: &ClickEvent, _, cx| a.sample_services(cx)),
                        ),
                ),
            )
            .when(d.docker_only, |v| {
                v.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(Icon::Docker.tinted(16., p.fg_muted))
                                .child("Docker"),
                        )
                        .child(
                            button(&p, ButtonKind::Ghost)
                                .id("show-host-services")
                                .child(self.lang().pick("查看全部服务", "All services"))
                                .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                    a.open_live_services(id, false, cx)
                                })),
                        ),
                )
            })
            .child(self.service_search(cx))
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
            .child(if sample.is_some_and(|s| s.busy) {
                div()
                    .text_color(p.fg_muted)
                    .child("正在重新核验服务…")
                    .into_any_element()
            } else {
                self.render_resources(
                    id,
                    sample.map(|s| s.result.as_str()).unwrap_or("等待采集…"),
                    cx,
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sqlite_plan_uses_the_existing_readonly_connection() {
        let statement = db_clients::explain(Engine::SQLite, "SELECT 1").unwrap();
        let plan = query(None, statement).unwrap();
        assert!(plan.plan);
        assert!(plan.headers.iter().any(|h| h == "detail") && !plan.rows.is_empty());
        assert!(query(None, "EXPLAIN ANALYZE SELECT 1".into()).is_err());
        assert!(query(None, "EXPLAIN DELETE FROM sqlite_schema".into()).is_err());
    }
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
            id,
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
            id,
            Sample {
                request: new,
                busy: true,
                refresh_again: true,
                ..Default::default()
            },
        );
        assert!(!d.finish_sample(id, old, None, "old".into()));
        assert!(d.values[&id].busy);
        assert!(d.finish_sample(id, new, None, "fresh".into()));
        assert_eq!(d.values[&id].result, "fresh");
        assert!(!d.values[&id].refresh_again);
    }
}
