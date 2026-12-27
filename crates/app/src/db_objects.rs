//! User-initiated metadata browser. It never grants model access or runs a generated SELECT.
use super::*;
use rust_ops_ui::text_input::{TextInput, TextInputEvent};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
struct Object {
    schema: String,
    name: String,
}
pub(super) fn identifier(engine: Engine, s: &str) -> String {
    let q = if engine == Engine::MySQL { '`' } else { '"' };
    format!("{q}{}{q}", s.replace(q, &format!("{q}{q}")))
}
impl Object {
    fn from_row(row: &[String]) -> Option<Self> {
        let [schema, name, ..] = row else { return None };
        if name.is_empty()
            || [schema, name]
                .iter()
                .any(|s| s.len() > 512 || s.contains('\\') || s.chars().any(char::is_control))
        {
            return None;
        }
        Some(Self {
            schema: schema.clone(),
            name: name.clone(),
        })
    }
    fn qualified(&self, kind: Engine) -> String {
        let name = identifier(kind, &self.name);
        if self.schema.is_empty() {
            name
        } else {
            format!("{}.{name}", identifier(kind, &self.schema))
        }
    }
    fn describe(&self, kind: Engine) -> String {
        if kind == Engine::SQLite {
            return format!("PRAGMA table_info({})", self.qualified(kind));
        }
        let literal = |s: &str| s.replace('\'', "''");
        format!("SELECT column_name, data_type, is_nullable FROM information_schema.columns WHERE table_schema='{}' AND table_name='{}' ORDER BY ordinal_position",literal(&self.schema),literal(&self.name))
    }
}
pub(super) fn listing(engine: Engine, cursor: u64) -> String {
    match engine{
        Engine::SQLite=>"SELECT '' AS db_name, name, type FROM sqlite_schema WHERE type IN ('table','view') AND name NOT GLOB 'sqlite_*' ORDER BY name".into(),
        Engine::MySQL=>"SELECT table_schema, table_name, table_type FROM information_schema.tables WHERE table_schema=DATABASE() ORDER BY table_name".into(),
        Engine::Postgres=>"SELECT table_schema, table_name, table_type FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY 1,2".into(),
        Engine::Redis=>format!("SCAN {cursor} COUNT 50"),
    }
}
pub(super) fn normalize(mut table: Table, kind: Engine) -> Table {
    if kind == Engine::SQLite {
        // Never propagate column defaults (which can contain sensitive literals).
        table.rows = table
            .rows
            .into_iter()
            .filter_map(|r| {
                let [_, name, ty, required, _, pk, ..] = r.as_slice() else {
                    return None;
                };
                Some(vec![
                    name.clone(),
                    ty.clone(),
                    if pk != "0" {
                        "PK"
                    } else if required == "1" {
                        "NO"
                    } else {
                        "YES"
                    }
                    .into(),
                ])
            })
            .collect();
        table.headers = vec!["name".into(), "type".into(), "nullable".into()];
    }
    table
}
pub(super) struct Browser {
    search: Entity<TextInput>,
    tables: Table,
    selected: Option<Object>,
    fields: Table,
    checked: BTreeSet<usize>,
    limit: usize,
    cursor: u64,
}
impl Browser {
    fn rows(&self) -> &Table {
        if self.selected.is_some() {
            &self.fields
        } else {
            &self.tables
        }
    }
    fn projection(&self, kind: Engine, reference: bool) -> Option<String> {
        let obj = self.selected.as_ref()?;
        let columns = self
            .fields
            .rows
            .iter()
            .enumerate()
            .filter(|(i, _)| self.checked.is_empty() || self.checked.contains(i))
            .map(|(_, row)| {
                let name = row.first()?;
                if name.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
                    return None;
                }
                let quoted = identifier(kind, name);
                if reference {
                    Some(format!("{quoted} {}", row.get(1)?))
                } else {
                    Some(quoted)
                }
            })
            .collect::<Option<Vec<_>>>()?;
        if columns.is_empty() || columns.len() > 100 {
            return None;
        }
        let names = columns.join(", ");
        let target = obj.qualified(kind);
        Some(if reference {
            format!("{} · {target} ({names})", kind.label())
        } else {
            format!("SELECT {names}\nFROM {target}\nLIMIT 100;")
        })
    }
}
impl SqlState {
    pub(super) fn finish(&mut self, id: Uuid, r: Result<Table>) {
        if self.pending.as_ref().map(|p| p.id) != Some(id) {
            return;
        }
        self.pending = None;
        match r {
            Err(e) => self.error = Some(e.to_string()),
            Ok(t) => match &mut self.browser {
                Some(b) if b.selected.is_some() => b.fields = normalize(t, self.kind),
                Some(b) => b.tables = t,
                None => self.table = t,
            },
        }
    }
}
impl DesktopApp {
    pub(super) fn stop_sql_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = &self.workspace.native.data.sql;
        let id = d.pending.as_ref().map(|p| p.id);
        button(&self.palette(), ButtonKind::Secondary)
            .id("sql-stop")
            .child(if d.kind == Engine::SQLite {
                "停止查询"
            } else {
                "停止等待"
            })
            .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                let d = &mut a.workspace.native.data.sql;
                if d.pending.as_ref().map(|p| p.id) == id {
                    d.pending = None;
                    d.error = Some(
                        if d.kind == Engine::SQLite {
                            "查询已取消"
                        } else {
                            "已停止等待，服务端可能仍在执行"
                        }
                        .into(),
                    );
                    cx.notify();
                }
            }))
            .into_any_element()
    }
    pub(super) fn query_schema(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let p = self.palette();
        let d = &mut self.workspace.native.data.sql;
        if d.pending.is_some() || d.browser.is_some() {
            return;
        }
        let search = cx.new(|cx| {
            TextInput::new(
                if d.kind == Engine::Redis {
                    "筛选本页键名"
                } else {
                    "筛选表或字段"
                },
                false,
                p.fg.into(),
                p.text(13.),
                cx,
            )
        });
        cx.subscribe(&search, |_, _, _: &TextInputEvent, cx| cx.notify())
            .detach();
        d.browser = Some(Browser {
            search,
            tables: Table::default(),
            selected: None,
            fields: Table::default(),
            checked: BTreeSet::new(),
            limit: 50,
            cursor: 0,
        });
        self.load_objects(None, 0, w, cx);
    }
    fn load_objects(
        &mut self,
        obj: Option<Object>,
        cursor: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = &mut self.workspace.native.data.sql;
        if d.pending.is_some() {
            return;
        }
        let Some(b) = &mut d.browser else { return };
        let sql = match &obj {
            Some(t) => t.describe(d.kind),
            None => listing(d.kind, cursor),
        };
        if obj.is_none() {
            b.tables = Table::default();
        }
        b.fields = Table::default();
        b.checked.clear();
        b.selected = obj;
        b.cursor = cursor;
        b.limit = 50;
        b.search.update(cx, |field, cx| field.set_text("", w, cx));
        self.query_sql(sql, w, cx);
    }
    fn insert_query(&mut self, sql: String, w: &mut Window, cx: &mut Context<Self>) {
        let d = &mut self.workspace.native.data.sql;
        if d.pending.is_some() || d.browser.is_none() {
            return;
        }
        if let Some(editor) = &d.editor {
            let draft = editor.read(cx).value().to_string();
            if !draft.trim().is_empty() && draft != d.kind.sample() && draft != sql {
                d.previous.insert(d.kind, editor.clone());
            }
        }
        d.editor = Some(cx.new(|cx| EditorState::new(w, cx).default_value(sql)));
        d.browser = None;
        d.table = Table::default();
        d.error = None;
        cx.notify();
    }
    pub(super) fn object_pane(&self, b: &Browser, cx: &mut Context<Self>) -> AnyElement {
        let d = &self.workspace.native.data.sql;
        let p = self.palette();
        let kind = d.kind;
        let selected = b.selected.clone();
        let fields = selected.is_some();
        let redis = kind == Engine::Redis;
        let cursor = b.cursor;
        let title = selected
            .as_ref()
            .map(|o| o.qualified(kind))
            .unwrap_or_else(|| {
                if redis {
                    "Redis 键名".into()
                } else {
                    format!("{} · 表与视图", kind.label())
                }
            });
        let mut view = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .size_full()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap(px(5.))
                    .child(
                        button(&p, ButtonKind::Ghost)
                            .id("schema-back")
                            .child(if fields {
                                "‹ 表列表"
                            } else {
                                "‹ 查询"
                            })
                            .on_click(cx.listener(|a, _: &ClickEvent, w, cx| {
                                let d = &mut a.workspace.native.data.sql;
                                d.pending = None;
                                d.error = None;
                                if let Some(b) = &mut d.browser {
                                    if b.selected.take().is_some() {
                                        b.search.update(cx, |v, cx| v.set_text("", w, cx));
                                    } else {
                                        d.browser = None
                                    }
                                }
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .when(d.pending.is_some(), |v| v.child(self.stop_sql_button(cx)))
                    .when(d.pending.is_none(), |v| {
                        v.child(
                            button(&p, ButtonKind::Ghost)
                                .id("schema-refresh")
                                .child("刷新")
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    a.load_objects(selected.clone(), cursor, w, cx)
                                })),
                        )
                    }),
            );
        if d.pending.is_some() {
            return view
                .child(div().text_color(p.fg_muted).child("正在读取结构…"))
                .into_any_element();
        }
        if let Some(form) = &d.form {
            if !d
                .library
                .selected
                .and_then(|id| self.config.ui.database_profiles.iter().find(|p| p.id == id))
                .is_some_and(|p| p.protected)
            {
                view = view
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .child("需要密码时，请在下次请求前重新填写。"),
                    )
                    .child(
                        div()
                            .bg(p.hover)
                            .p(px(7.))
                            .rounded_md()
                            .child(form.password.clone()),
                    );
            }
        }
        if let Some(e) = &d.error {
            view = view.child(div().text_color(p.warning).child(e.clone()));
        }
        let query = b.search.read(cx).text().trim().to_lowercase();
        let table = b.rows();
        let rows = table
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                query.is_empty() || r.iter().any(|s| s.to_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        let count = rows.len();
        view = view.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .flex_none()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .rounded_md()
                        .p(px(7.))
                        .bg(p.hover)
                        .child(b.search.clone()),
                )
                .child(
                    div()
                        .text_color(p.fg_muted)
                        .child(format!("{count} / {}", table.rows.len())),
                ),
        );
        if table.partial {
            view = view.child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.warning)
                    .child(if redis {
                        "已省略二进制、含空白或超长键名"
                    } else {
                        "仅显示部分结果，筛选仅限已加载项"
                    }),
            );
        }
        if let Some(cursor) = table.cursor {
            view = view.child(
                button(&p, ButtonKind::Secondary)
                    .id("key-next")
                    .child("扫描下一页")
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.load_objects(None, cursor, w, cx)
                    })),
            );
        }
        if fields && !table.rows.is_empty() {
            let checked = b.checked.len();
            let projection = b.projection(kind, false);
            let invalid = projection.is_none();
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .flex_none()
                    .flex_wrap()
                    .child(div().text_size(p.text(12.)).text_color(p.fg_muted).child(
                        if checked == 0 {
                            "未勾选时使用全部列".into()
                        } else {
                            format!("已选 {checked} 列")
                        },
                    ))
                    .when_some(projection, |v, sql| {
                        v.child(
                            button(&p, ButtonKind::Primary)
                                .id("generate-select")
                                .child("生成查询")
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    a.insert_query(sql.clone(), w, cx)
                                })),
                        )
                    })
                    .when_some(b.projection(kind, true), |v, text| {
                        v.child(
                            button(&p, ButtonKind::Secondary)
                                .id("reference-columns")
                                .child("引用到对话")
                                .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                    a.composer
                                        .update(cx, |input, cx| input.append_line(&text, w, cx));
                                    a.focus_composer(w, cx);
                                    cx.notify()
                                })),
                        )
                    })
                    .when(invalid, |v| v.child("请选择 1–100 个有效字段")),
            );
        }
        let mut list = div()
            .id(if fields { "db-columns" } else { "db-objects" })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        if count == 0 && d.error.is_none() {
            list = list.child(
                div()
                    .p(px(12.))
                    .text_color(p.fg_muted)
                    .child(if query.is_empty() {
                        "暂无可见条目"
                    } else {
                        "没有匹配项"
                    }),
            );
        }
        for (i, r) in rows.into_iter().take(b.limit) {
            let Some(first) = r.first() else { continue };
            let mut line = div()
                .id(("object-entry", i))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_md()
                .px(px(8.))
                .py(px(7.))
                .hover(|v| v.bg(p.hover));
            if redis {
                line = line.child(div().flex_1().min_w_0().truncate().child(first.clone()));
                for verb in ["TYPE", "TTL"] {
                    let sql = format!("{verb} {first}");
                    line = line.child(
                        button(&p, ButtonKind::Ghost)
                            .id((verb, i))
                            .child(verb)
                            .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                a.insert_query(sql.clone(), w, cx)
                            })),
                    );
                }
            } else if fields {
                let marker = match r.get(2).map(String::as_str) {
                    Some("NO") => " · 非空",
                    Some("PK") => " · 主键",
                    _ => "",
                };
                let checked = b.checked.contains(&i);
                line = line
                    .cursor_pointer()
                    .when(checked, |v| v.bg(p.active))
                    .child(if checked { "☑" } else { "☐" })
                    .child(div().flex_1().min_w_0().truncate().child(first.clone()))
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(format!(
                                "{}{marker}",
                                r.get(1).map(String::as_str).unwrap_or_default()
                            )),
                    )
                    .on_click(cx.listener(move |a, _: &ClickEvent, _, cx| {
                        if let Some(b) = &mut a.workspace.native.data.sql.browser {
                            if !b.checked.insert(i) {
                                b.checked.remove(&i);
                            }
                            cx.notify()
                        }
                    }));
            } else if let Some(object) = Object::from_row(r) {
                let label = if object.schema.is_empty() {
                    object.name.clone()
                } else {
                    format!("{}.{}", object.schema, object.name)
                };
                line = line
                    .cursor_pointer()
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(div().text_size(p.text(12.)).text_color(p.fg_muted).child(
                        if r.get(2).is_some_and(|s| s.eq_ignore_ascii_case("view")) {
                            "视图  ›"
                        } else {
                            "表  ›"
                        },
                    ))
                    .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                        a.load_objects(Some(object.clone()), 0, w, cx)
                    }));
            } else {
                line = line.child("无法读取该名称")
            }
            list = list.child(line);
        }
        if count > b.limit {
            list = list.child(
                button(&p, ButtonKind::Ghost)
                    .id("more-objects")
                    .flex_none()
                    .child("显示更多")
                    .on_click(cx.listener(|a, _: &ClickEvent, _, cx| {
                        if let Some(b) = &mut a.workspace.native.data.sql.browser {
                            b.limit += 50;
                            cx.notify()
                        }
                    })),
            );
        }
        view.child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_is_scoped_to_browser_and_omits_defaults() -> Result<()> {
        let path = std::env::temp_dir().join(format!("work-{}.sqlite", Uuid::new_v4()));
        let conn = Connection::open(&path)?;
        conn.execute_batch(r#"CREATE TABLE "order ""排期" ("my id" INTEGER PRIMARY KEY, label TEXT NOT NULL DEFAULT 'private-default');
            CREATE VIEW v AS SELECT label FROM "order ""排期";"#)?;
        drop(conn);
        let db = Some(path.clone());
        let rows = query(db.clone(), listing(Engine::SQLite, 0))?;
        assert_eq!(rows.rows.len(), 2);
        let object = Object::from_row(&rows.rows[0]).unwrap();
        let sql = object.describe(Engine::SQLite);
        assert!(query(db.clone(), sql.clone()).is_err());
        let data = normalize(
            query_local(db.clone(), sql, CancellationToken::new(), true)?,
            Engine::SQLite,
        );
        assert_eq!(data.rows[0], ["my id", "INTEGER", "PK"]);
        assert_eq!(data.rows[1], ["label", "TEXT", "NO"]);
        assert!(query_local(
            db,
            "PRAGMA writable_schema=1".into(),
            CancellationToken::new(),
            true
        )
        .is_err());
        std::fs::remove_file(path)?;
        Ok(())
    }
    #[test]
    fn identifiers_and_metadata_are_escaped() {
        let obj = Object::from_row(&["my schema".into(), "a'o\"列".into()]).unwrap();
        assert!(obj
            .describe(Engine::Postgres)
            .contains("table_name='a''o\"列'"));
        assert_eq!(obj.qualified(Engine::Postgres), r#""my schema"."a'o""列""#);
        assert_eq!(
            identifier(Engine::MySQL, "abc\x60b"),
            "\x60abc\x60\x60b\x60"
        );
        assert!(Object::from_row(&["db".into(), "invalid\\name".into()]).is_none());
    }
    #[test]
    fn cancelled_query_cannot_replace_a_new_result() {
        let cancel = CancellationToken::new();
        let old = Uuid::new_v4();
        let mut state = SqlState {
            pending: Some(Pending {
                id: old,
                cancel: cancel.clone(),
            }),
            ..Default::default()
        };
        let latest = Uuid::new_v4();
        state.pending = Some(Pending {
            id: latest,
            cancel: CancellationToken::new(),
        });
        assert!(cancel.is_cancelled());
        assert!(query_local(None, "SELECT 1".into(), cancel, false).is_err());
        state.finish(old, Err(anyhow::anyhow!("stale")));
        assert!(state.pending.is_some() && state.error.is_none());
        state.finish(latest, query(None, "SELECT 2".into()));
        state.finish(old, query(None, "SELECT 1".into()));
        assert_eq!(state.table.rows[0], ["2"]);
    }
}
