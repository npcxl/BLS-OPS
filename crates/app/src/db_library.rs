//! SQL editor state is local to a conversation. A saved connection never
//! implicitly connects or fills a password field.
use super::{db_clients::Request, *};
use anyhow::{anyhow, ensure};
use rust_ops_common::{events::NoticeLevel, secrets};
use serde::{Deserialize, Serialize};
use std::io::Write;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Profile {
    pub(super) id: Uuid,
    engine: Engine,
    host: String,
    port: u16,
    database: String,
    user: String,
    pub(super) path: Option<PathBuf>,
    pub(super) protected: bool,
    #[serde(default)]
    work_name: Option<String>,
}
impl Profile {
    pub(crate) fn from_work(db: &Connection, skipped: &mut usize) -> Result<Vec<Self>> {
        if !crate::legacy::table(db, "database_profiles")? {
            return Ok(Vec::new());
        }
        let mut stmt=db.prepare("SELECT id,engine,host,port,COALESCE(default_database,''),COALESCE(username,''),secret_ref,name,
        ssh_server_id IS NULL AND tls_mode='disabled' AND COALESCE(redis_mode,'standalone')='standalone' AND COALESCE(engine_options,'{}') IN ('','{}')
        FROM database_profiles ORDER BY updated_at DESC")?;
        let mut rows = stmt.query([])?;
        let mut result = Vec::new();
        while let Some(r) = rows.next()? {
            let key: String = r.get(0)?;
            let (Ok(id), true) = (key.parse::<Uuid>(), r.get::<_, bool>(8)?) else {
                *skipped += 1;
                continue;
            };
            let engine = match r.get::<_, String>(1)?.as_str() {
                "mysql" | "mariadb" => Engine::MySQL,
                "postgres" | "postgresql" => Engine::Postgres,
                "redis" => Engine::Redis,
                _ => {
                    *skipped += 1;
                    continue;
                }
            };
            let port: i64 = r.get(3)?;
            let reference: Option<String> = r.get(6)?;
            if !(1..=65535).contains(&port)
                || reference
                    .as_ref()
                    .is_some_and(|s| *s != format!("db-profile:{id}"))
            {
                *skipped += 1;
                continue;
            }
            let request = Request {
                kind: engine,
                host: r.get(2)?,
                port: port as u16,
                db: r.get(4)?,
                user: r.get(5)?,
                password: String::new(),
                query: String::new(),
            };
            let Ok(mut profile) = Self::new(&request) else {
                *skipped += 1;
                continue;
            };
            profile.id = id;
            profile.protected = reference.is_some();
            profile.work_name = Some(r.get(7)?);
            result.push(profile);
        }
        Ok(result)
    }
    fn new(r: &Request) -> Result<Self> {
        r.validate_address()?;
        Ok(Self {
            id: Uuid::new_v4(),
            engine: r.kind,
            host: r.host.clone(),
            port: r.port,
            database: r.db.clone(),
            user: r.user.clone(),
            path: None,
            protected: !r.password.is_empty(),
            work_name: None,
        })
    }
    pub(super) fn engine(&self) -> Engine {
        self.engine
    }
    pub(super) fn readonly_request(&self, query: String) -> Result<Request> {
        let mut request = Request {
            kind: self.engine,
            host: self.host.clone(),
            port: self.port,
            db: self.database.clone(),
            user: self.user.clone(),
            password: String::new(),
            query,
        };
        self.resolve(&mut request)?;
        Ok(request)
    }
    fn matches(&self, r: &Request) -> bool {
        self.engine == r.kind
            && self.user == r.user
            && self.database == r.db
            && self.host == r.host
            && self.port == r.port
    }
    pub(crate) fn badge(&self, p: &OpsPalette) -> AnyElement {
        if self.engine == Engine::MySQL
            && self
                .work_name
                .as_deref()
                .is_some_and(|n| n.to_lowercase().contains("mariadb"))
        {
            return crate::brands::database("mariadb", p.dark);
        }
        self.engine.badge(p)
    }
    pub(crate) fn endpoint(&self) -> String {
        match &self.path {
            Some(path) => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            None => format!("{}:{}", self.host, self.port),
        }
    }

    pub(crate) fn display_name(&self) -> String {
        if let Some(alias) = self
            .work_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return alias.to_owned();
        }
        if let Some(file) = self.path.as_deref().and_then(|path| path.file_name()) {
            return file.to_string_lossy().into_owned();
        }
        if self.database.trim().is_empty() {
            return self.engine.label().to_owned();
        }
        format!("{} · {}", self.engine.label(), self.database)
    }
    pub(crate) fn group_label(&self) -> (Uuid, String) {
        (
            self.id,
            self.work_name
                .as_ref()
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| self.engine.label().to_owned()),
        )
    }
    pub(crate) fn chat_label(&self) -> (Uuid, String) {
        let label = match self.path.as_ref() {
            Some(path) => format!(
                "SQLite · {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            None => format!(
                "{} · {} · {}:{}",
                self.engine.label(),
                self.database,
                self.host,
                self.port
            ),
        };
        let label = match &self.work_name {
            Some(name) => format!("{name} · {label}"),
            None => label,
        };
        (self.id, label)
    }
    pub(crate) fn deletion_label(&self) -> String {
        if let Some(path) = &self.path {
            return format!("SQLite · {}", path.display());
        }
        format!(
            "{} · {}@{}:{}/{}",
            self.group_label().1,
            self.user,
            self.host,
            self.port,
            self.database
        )
    }
    fn label(&self) -> String {
        if let Some(path) = &self.path {
            return format!("SQLite · {}", path.display());
        }
        format!(
            "{} · {}@{}:{}/{}{}",
            self.engine.label(),
            self.user,
            self.host,
            self.port,
            self.database,
            if self.protected {
                " · 已保存密码"
            } else {
                ""
            }
        )
    }
    pub(crate) fn local_account(&self) -> Option<String> {
        (self.protected && self.work_name.is_none()).then(|| self.account())
    }
    pub(crate) fn linked_password(&self) -> bool {
        self.protected && self.work_name.is_some()
    }
    fn account(&self) -> String {
        format!("work-database-{}", self.id)
    }
    fn store(self, password: String) -> Result<Self> {
        if self.protected {
            let password = crate::opskey::form_secret(password)?;
            let raw = serde_json::to_string(&(&self, &password))?;
            secrets::save_secret(&self.account(), &raw)
                .map_err(|_| anyhow!("无法写入系统凭据库"))?;
        }
        Ok(self)
    }
    fn unlock(&self, raw: &str) -> Result<String> {
        let (binding, password): (Profile, String) =
            serde_json::from_str(raw).map_err(|_| anyhow!("凭据格式异常"))?;
        ensure!(&binding == self, "连接信息已变更，请重新保存凭据");
        Ok(password)
    }
    pub(super) fn resolve(&self, req: &mut Request) -> Result<()> {
        if !req.password.is_empty() || !self.protected {
            return Ok(());
        }
        ensure!(self.matches(req), "连接信息已变更，无法沿用已保存的密码");
        if self.work_name.is_some() {
            req.password = crate::legacy::database_password(self)?;
            return Ok(());
        }
        let raw = secrets::read_secret(&self.account())
            .map_err(|_| anyhow!("无法读取已保存的密码，请重新填写"))?;
        req.password = self.unlock(&raw)?;
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Library {
    pub(super) open: bool,
    pub(super) selected: Option<Uuid>,
    pub(super) restore: Option<Uuid>,
    removing: Option<Uuid>,
    busy: bool,
    history: Vec<(Engine, String)>,
}
impl Library {
    pub(super) fn record(&mut self, engine: Engine, text: &str) {
        let s = text.trim();
        if s.is_empty() || s.len() > 8192 || s.to_lowercase().contains("password") {
            return;
        }
        self.history.retain(|(k, q)| *k != engine || q != s);
        self.history.insert(0, (engine, s.to_owned()));
        self.history.truncate(24);
    }
}
impl SqlState {
    fn forget_profiles(
        &mut self,
        ids: &std::collections::HashSet<Uuid>,
        fresh_form: impl FnOnce() -> db_form::Form,
    ) {
        if self
            .chat_grant
            .as_ref()
            .is_some_and(|p| ids.contains(&p.id))
        {
            self.chat_grant = None;
        }
        self.library.restore = self.library.restore.filter(|id| !ids.contains(id));
        self.library.removing = self.library.removing.filter(|id| !ids.contains(id));
        if self.library.selected.is_some_and(|id| ids.contains(&id)) {
            // Invalidate callbacks and connection data, keeping SQL drafts and query history.
            self.key = Uuid::new_v4();
            self.library.selected = None;
            self.form = (self.kind != Engine::SQLite).then(fresh_form);
            self.path = None;
            self.table = Table::default();
            self.browser = None;
            self.error = None;
        }
    }
}

impl DataTools {
    pub(crate) fn sql_busy_for_deletion(&self) -> bool {
        std::iter::once(&self.sql)
            .chain(self.saved_sql.iter().map(|(_, s)| s))
            .any(|s| s.pending.is_some() || s.library.busy)
    }

    pub(crate) fn forget_local_sql(
        &mut self,
        profiles: &std::collections::HashSet<Uuid>,
        chats: &std::collections::HashSet<SessionId>,
        p: &OpsPalette,
        cx: &mut Context<DesktopApp>,
    ) {
        self.saved_sql.retain(|(id, _)| !chats.contains(id));
        if self.session.is_some_and(|id| chats.contains(&id)) {
            self.sql = SqlState::default();
            self.session = None;
        }
        for s in std::iter::once(&mut self.sql).chain(self.saved_sql.iter_mut().map(|(_, s)| s)) {
            s.forget_profiles(profiles, || db_form::Form::new(p, cx));
        }
    }

    pub(super) fn sql_by_key(&mut self, key: Uuid) -> Option<&mut SqlState> {
        if self.sql.key == key {
            return Some(&mut self.sql);
        }
        self.saved_sql
            .iter_mut()
            .find(|(_, s)| s.key == key)
            .map(|(_, s)| s)
    }
}
fn csv_field(value: &str) -> String {
    let risky = value
        .trim_start()
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        || value.starts_with(['\r', '\n', '\t']);
    format!(
        "\"{}{}\"",
        if risky { "'" } else { "" },
        value.replace('"', "\"\"")
    )
}
fn csv_rows(out: &mut impl Write, rows: &[Vec<String>]) -> std::io::Result<()> {
    out.write_all(b"\xEF\xBB\xBF")?;
    for row in rows {
        let cells = row.iter().map(|v| csv_field(v)).collect::<Vec<_>>();
        write!(out, "{}\r\n", cells.join(","))?;
    }
    out.flush()
}
impl DesktopApp {
    pub(super) fn sync_sql_session(&mut self, cx: &mut Context<Self>) {
        let id = self.chat.current_session;
        let p = self.palette();
        let d = &mut self.workspace.native.data;
        if d.sql.key.is_nil() {
            d.sql.key = Uuid::new_v4();
        }
        if id == d.session {
            return;
        }
        if let Some(prev) = d.session {
            let mut old = std::mem::take(&mut d.sql);
            if let Some(form) = &mut old.form {
                form.password = cx.new(|cx| {
                    rust_ops_ui::text_input::TextInput::new(
                        "密码",
                        true,
                        p.fg.into(),
                        p.text(13.),
                        cx,
                    )
                });
            }
            d.saved_sql.push_front((prev, old));
        }
        d.session = id;
        d.sql = d
            .saved_sql
            .iter()
            .position(|(key, _)| Some(*key) == id)
            .and_then(|i| d.saved_sql.remove(i))
            .map(|(_, s)| s)
            .unwrap_or_else(|| SqlState {
                library: Library {
                    restore: id.and_then(|key| self.config.ui.database_targets.get(&key).copied()),
                    ..Default::default()
                },
                key: Uuid::new_v4(),
                ..Default::default()
            });
        d.saved_sql.truncate(8);
    }
    pub(super) fn export_sql(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) else {
            self.notify_error("找不到下载目录");
            return;
        };
        let table = &self.workspace.native.data.sql.table;
        let rows = std::iter::once(&table.headers)
            .chain(&table.rows)
            .cloned()
            .collect::<Vec<_>>();
        let path = cx.prompt_for_new_path(&dir, Some("results.csv"));
        cx.spawn(async move |this, cx| match path.await {
            Ok(Ok(Some(file))) => {
                let _ = this.update(cx, |_, cx| {
                    run_background(
                        cx,
                        async move {
                            let mut file = std::fs::File::create_new(file)?;
                            csv_rows(&mut file, &rows)
                        },
                        |a, res, _| match res {
                            Ok(()) => {
                                a.runtime
                                    .events()
                                    .notify(NoticeLevel::Info, "已导出当前查询结果");
                            }
                            Err(e) => a.notify_error(format!("未能导出，请选择新文件 · {e}")),
                        },
                    );
                });
            }
            Ok(Ok(None)) => (),
            _ => {
                let _ = this.update(cx, |a, _| a.notify_error("无法打开保存对话框"));
            }
        })
        .detach()
    }
    fn capture_profile(&self, w: &mut Window, cx: &mut Context<Self>) -> Result<(Profile, String)> {
        let d = &self.workspace.native.data.sql;
        if let Some(form) = &d.form {
            let r = form.request(d.kind, String::new(), w, cx)?;
            let profile = Profile::new(&r)?;
            return Ok((profile, r.password));
        }
        let path = d
            .path
            .clone()
            .ok_or_else(|| anyhow!("请先打开本机 SQLite 文件"))?;
        Ok((
            Profile {
                id: Uuid::new_v4(),
                engine: Engine::SQLite,
                path: Some(path),
                host: String::new(),
                port: 0,
                database: String::new(),
                user: String::new(),
                protected: false,
                work_name: None,
            },
            String::new(),
        ))
    }
    fn save_profile(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let d = &self.workspace.native.data.sql;
        if d.library.busy || d.pending.is_some() {
            return;
        }
        let key = d.key;
        let (profile, password) = match self.capture_profile(w, cx) {
            Ok(value) => value,
            Err(e) => {
                self.notify_error(e.to_string());
                return;
            }
        };
        self.workspace.native.data.sql.library.busy = true;
        run_background(
            cx,
            async move { profile.store(password) },
            move |a, r, cx| {
                if let Some(d) = a.workspace.native.data.sql_by_key(key) {
                    d.library.busy = false;
                    if let Ok(p) = &r {
                        d.library.selected = Some(p.id);
                    }
                }
                match r {
                    Ok(p) => {
                        if p.local_account().is_some() {
                            a.opskey_notice("数据库密码", "Database password");
                        }
                        a.config.ui.database_profiles.push(p);
                        a.persist_config();
                    }
                    Err(e) => a.notify_error(e.to_string()),
                }
                cx.notify()
            },
        )
    }
    pub(crate) fn open_database_from_chat(
        &mut self,
        id: Option<Uuid>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_sql_session(cx);
        self.show_inspector(AuxTab::Sql, cx);
        if let Some(id) = id {
            self.use_profile(id, w, cx);
        } else {
            self.workspace.native.data.sql.library.open = true;
        }
        cx.notify();
    }
    pub(super) fn use_profile(&mut self, id: Uuid, w: &mut Window, cx: &mut Context<Self>) {
        let d = &self.workspace.native.data.sql;
        if d.pending.is_some() || d.library.busy {
            return;
        }
        let Some(p) = self
            .config
            .ui
            .database_profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
        else {
            return;
        };
        self.switch_database(p.engine, w, cx);
        let d = &mut self.workspace.native.data.sql;
        if let Some(f) = &d.form {
            for (field, text) in [
                (&f.host, p.host),
                (&f.user, p.user),
                (&f.port, p.port.to_string()),
                (&f.db, p.database),
                (&f.password, String::new()),
            ] {
                field.update(cx, |input, cx| input.set_text(&text, w, cx));
            }
        }
        d.library.open = false;
        d.library.selected = Some(id);
        d.browser = None;
        d.library.restore = None;
        d.library.removing = None;
        d.table = Table::default();
        d.error = None;
        d.path = p.path;
        cx.notify();
    }
    fn remove_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let d = &mut self.workspace.native.data.sql;
        if d.library.busy {
            return;
        }
        if d.library.removing != Some(id) {
            d.library.removing = Some(id);
            cx.notify();
            return;
        }
        let Some(p) = self
            .config
            .ui
            .database_profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
        else {
            return;
        };
        d.library.busy = true;
        let key = d.key;
        run_background(
            cx,
            async move {
                if let Some(account) = p.local_account() {
                    secrets::delete_secret(&account)
                } else {
                    Ok(())
                }
            },
            move |a, r, cx| {
                if let Some(d) = a.workspace.native.data.sql_by_key(key) {
                    d.library.busy = false;
                    d.library.removing = None;
                }
                if r.is_ok() {
                    a.config.ui.database_profiles.retain(|p| p.id != id);
                    a.config.ui.database_targets.retain(|_, k| *k != id);
                    a.persist_config()
                } else {
                    a.notify_error("系统凭据删除失败，已保留连接")
                }
                cx.notify()
            },
        );
    }
    pub(super) fn db_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let d = &self.workspace.native.data.sql;
        let lib = &d.library;
        let mut view = div()
            .id("sql-history")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(12.))
            .gap(px(8.))
            .text_size(p.text(13.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("db-back")
                            .child(rust_ops_ui::icons::Icon::Back.tinted(14., p.fg_muted))
                            .child("返回查询")
                            .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                                let lib = &mut a.workspace.native.data.sql.library;
                                lib.open = false;
                                lib.removing = None;
                                cx.notify()
                            })),
                    )
                    .child(
                        button(&p, ButtonKind::Secondary)
                            .id("db-save")
                            .gap(px(5.))
                            .child(rust_ops_ui::icons::Icon::Bookmark.tinted(14., p.fg_muted))
                            .child(if lib.busy {
                                "处理中…"
                            } else {
                                "保存当前连接"
                            })
                            .on_click(
                                cx.listener(|a, _: &ClickEvent, w, cx| a.save_profile(w, cx)),
                            ),
                    ),
            )
            .child(div().flex_none().text_color(p.fg_muted).child(
                "保存时将已填写的密码存入系统凭据库。选择连接只回填参数，点击查询后才连接。",
            ))
            .child(format!(
                "已保存 · {}",
                self.config.ui.database_profiles.len()
            ));
        for item in &self.config.ui.database_profiles {
            let id = item.id;
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(px(4.))
                    .child(
                        button(
                            &p,
                            if lib.selected == Some(id) {
                                ButtonKind::Secondary
                            } else {
                                ButtonKind::Ghost
                            },
                        )
                        .id(format!("db-item-{id}"))
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .child(item.label())
                        .on_click(
                            cx.listener(move |a, _: &ClickEvent, w, cx| a.use_profile(id, w, cx)),
                        ),
                    )
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id(format!("db-remove-{id}"))
                            .child(if lib.removing == Some(id) {
                                "确认移除"
                            } else {
                                "移除"
                            })
                            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                                a.remove_profile(id, cx)
                            })),
                    ),
            );
        }
        view = view
            .child(
                div()
                    .mt(px(8.))
                    .child(format!("本次会话 · {} 查询记录", d.kind.label())),
            )
            .child(
                div()
                    .text_color(p.fg_muted)
                    .child("仅在内存保留，点击填入编辑器。"),
            );
        for (i, (_, text)) in lib
            .history
            .iter()
            .filter(|(kind, _)| *kind == d.kind)
            .enumerate()
        {
            let query = text.clone();
            view = view.child(
                button(&p, ButtonKind::Ghost)
                    .id(("recent-sql", i))
                    .flex_none()
                    .w_full()
                    .justify_start()
                    .truncate()
                    .child(text.replace(['\r', '\n'], " "))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        let d = &mut a.workspace.native.data.sql;
                        d.editor =
                            Some(cx.new(|cx| EditorState::new(w, cx).default_value(query.clone())));
                        d.library.open = false;
                        cx.notify()
                    })),
            );
        }
        view.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_is_bound_to_original_address() {
        let mut req = Request {
            kind: Engine::Postgres,
            host: "db.invalid".into(),
            port: 5432,
            user: "read".into(),
            db: "one".into(),
            query: String::new(),
            password: "example".into(),
        };
        let mut p = Profile::new(&req).unwrap();
        let secret = serde_json::to_string(&(&p, &req.password)).unwrap();
        assert!(!serde_json::to_string(&p).unwrap().contains("example"));
        req.host = "other.invalid".into();
        req.password.clear();
        assert!(p.resolve(&mut req).is_err());
        p.host = req.host.clone();
        assert!(p.unlock(&secret).is_err());
    }
    #[test]
    fn csv_escapes_quotes_and_formulas() {
        let mut data = Vec::new();
        csv_rows(
            &mut data,
            &[vec!["a,\"b".into(), " =1+1".into(), "日期".into()]],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(data).unwrap(),
            "\u{feff}\"a,\"\"b\",\"' =1+1\",\"日期\"\r\n"
        );
    }
    #[test]
    fn deleting_a_profile_keeps_query_history_and_other_targets() {
        let id = Uuid::new_v4();
        let keep = Uuid::new_v4();
        let mut s = SqlState::default();
        s.library.selected = Some(keep);
        s.library.restore = Some(id);
        s.library.record(Engine::SQLite, "SELECT 1");
        s.table.headers.push("value".into());
        s.forget_profiles(&[id].into(), || panic!());
        assert_eq!(s.library.selected, Some(keep));
        assert_eq!(s.library.restore, None);
        assert_eq!(s.table.headers, ["value"]);
        let old = s.key;
        s.forget_profiles(&[keep].into(), || panic!());
        assert_ne!(s.key, old);
        assert!(s.library.selected.is_none() && s.table.headers.is_empty());
        assert_eq!(s.library.history[0].1, "SELECT 1");
    }
    #[test]
    fn late_result_stays_in_its_original_session() {
        let mut d = DataTools::default();
        d.sql.key = Uuid::new_v4();
        assert!(d.sql_by_key(Uuid::new_v4()).is_none());
        let key = d.sql.key;
        assert!(d.sql_by_key(key).is_some());
    }
}
