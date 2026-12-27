//! An inert list, deliberately separate from Job and the scheduler.
use super::*;
use crate::{gpui_app::DesktopApp, job_store::Page};
use gpui::{div, prelude::*, px, AnyElement};
use gpui::{ClickEvent, Context};
use rust_ops_common::ids::ServerId;
use rust_ops_common::redact::redact_str;
use rust_ops_ui::theme::OpsPalette;
use rust_ops_ui::widgets::{button, ButtonKind};

#[derive(Default)]
pub(crate) struct Archive {
    records: Vec<(Page, String, String, Option<ServerId>)>,
    unavailable: bool,
}

impl Archive {
    pub(crate) fn load() -> Self {
        let Some(path) = source_path() else {
            return Self::default();
        };
        source(&path)
            .and_then(|db| Self::read(&db))
            .unwrap_or_else(|_| Self {
                unavailable: true,
                ..Default::default()
            })
    }
    fn read(db: &Connection) -> Result<Self> {
        let mut view = Self::default();
        if table(db, "work_automations")? && table(db, "servers")? {
            let mut stmt=db.prepare("SELECT CASE WHEN json_valid(w.spec) THEN json_extract(w.spec,'$.title') END,
                w.status,w.due_at,s.name,CASE WHEN w.status='paused' AND json_valid(w.spec) THEN
                    CASE WHEN json_extract(w.spec,'$.kind')='check' THEN s.id END END FROM work_automations w LEFT JOIN servers s ON s.id=w.server_id ORDER BY w.updated_at DESC")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let title = r
                    .get::<_, Option<String>>(0)?
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or_else(|| "自动化任务".into());
                let status = match r.get::<_, String>(1)?.as_str() {
                    "failed" => "执行失败",
                    "missed" => "错过执行",
                    "succeeded" | "success" => "已完成",
                    "paused" => "已暂停",
                    "scheduled" => "已计划",
                    "cancelled" => "已取消",
                    _ => "请在旧版查看",
                };
                let time = r
                    .get::<_, Option<i64>>(2)?
                    .and_then(chrono::DateTime::from_timestamp_millis)
                    .map(|time| {
                        time.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M · ")
                            .to_string()
                    })
                    .unwrap_or_default();
                let server = r
                    .get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "未关联服务器".into());
                view.records.push((
                    Page::Automation,
                    redact_str(&title),
                    format!("{} · {time}{status}", redact_str(&server)),
                    r.get::<_, Option<String>>(4)?
                        .and_then(|id| id.parse().ok()),
                ));
            }
        }
        if table(db, "security_watch")? && table(db, "servers")? && table(db, "database_profiles")?
        {
            let mut stmt=db.prepare("SELECT w.source,w.enabled,COALESCE(s.name,d.name,'未关联目标'),CASE WHEN w.enabled=0 THEN s.id END FROM security_watch w
            LEFT JOIN servers s ON s.id=w.server_id LEFT JOIN database_profiles d ON 'db:'||d.id=w.server_id")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let title = match r.get::<_, String>(0)?.as_str() {
                    "access" => "访问日志值守",
                    "database" => "数据库值守",
                    "auth" => "登录值守",
                    _ => "安全值守",
                };
                let state = if r.get::<_, bool>(1)? {
                    "旧版已启用"
                } else {
                    "旧版已暂停"
                };
                view.records.push((
                    Page::Security,
                    title.into(),
                    format!("{} · {state}", redact_str(&r.get::<_, String>(2)?)),
                    r.get::<_, Option<String>>(3)?
                        .and_then(|id| id.parse().ok()),
                ));
            }
        }
        Ok(view)
    }

    pub(crate) fn count(&self, page: Page) -> usize {
        self.records
            .iter()
            .filter(|(p, _, _, _)| *p == page)
            .count()
    }

    pub(crate) fn panel(
        &self,
        page: Page,
        p: &OpsPalette,
        cx: &mut Context<DesktopApp>,
    ) -> Option<AnyElement> {
        let count = self.count(page);
        if self.unavailable {
            return Some(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child("暂时无法读取旧版记录，请检查旧版数据目录。")
                    .into_any_element(),
            );
        }
        if count == 0 {
            return None;
        }
        let mut section = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(p.text(13.))
            .child(format!("旧版记录 · {count} 项未接管"))
            .child(
                div()
                    .text_size(p.text(12.))
                    .text_color(p.fg_muted)
                    .child("仅显示启动时的快照，不计入原生任务。旧版暂停后，可按原服务器新建只读巡检，需重新设置内容和时间。"),
            );
        for (i, (_, title, summary, target)) in self
            .records
            .iter()
            .filter(|(p, _, _, _)| *p == page)
            .enumerate()
        {
            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .border_b_1()
                    .border_color(p.hairline)
                    .py(px(9.))
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().flex_1().truncate().child(title.clone()))
                            .when_some(*target, |v, id| {
                                let name = title.clone();
                                v.child(
                                    button(p, ButtonKind::Secondary)
                                        .id(("legacy-check", i))
                                        .child("新建只读巡检")
                                        .on_click(cx.listener(move |a, _: &ClickEvent, w, cx| {
                                            a.draft_check(page, id, name.clone(), w, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(p.text(12.))
                            .text_color(p.fg_muted)
                            .truncate()
                            .child(summary.clone()),
                    ),
            );
        }
        Some(section.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drafts_only_for_paused_server_checks() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE servers(id,name); CREATE TABLE work_automations(server_id,spec,status,due_at,updated_at);")?;
        let id = ServerId::new();
        db.execute("INSERT INTO servers VALUES(?,'example')", [id.to_string()])?;
        for (kind, status) in [
            ("check", "scheduled"),
            ("deploy", "paused"),
            ("check", "paused"),
        ] {
            let spec =
                serde_json::json!({"kind":kind,"title":"检查","prompt":"not copied"}).to_string();
            db.execute(
                "INSERT INTO work_automations VALUES(?,?,?,NULL,1)",
                rusqlite::params![id.to_string(), spec, status],
            )?;
        }
        let data = Archive::read(&db)?;
        assert_eq!(
            data.records
                .iter()
                .filter_map(|item| item.3)
                .collect::<Vec<_>>(),
            [id]
        );
        Ok(())
    }
    #[test]
    fn snapshot_never_imports_instructions_or_changes_the_original_job() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(r#"CREATE TABLE servers(id,name);
        CREATE TABLE database_profiles(id,name);
        CREATE TABLE work_automations(server_id,spec,status,due_at,updated_at);
        CREATE TABLE security_watch(server_id,source,enabled);
        INSERT INTO servers VALUES('1','local');
        INSERT INTO database_profiles VALUES('2','sample');
        INSERT INTO work_automations VALUES('1','{"title":"检查","prompt":"never-copy"}','missed',1700000000000,1);
        INSERT INTO security_watch VALUES('db:2','database',1);
        PRAGMA query_only=ON"#)?;
        let list = Archive::read(&db)?;
        assert_eq!(list.count(Page::Automation), 1);
        assert_eq!(list.count(Page::Security), 1);
        assert_eq!(list.records[0].1, "检查");
        assert!(list.records[0].3.is_none());
        assert!(list.records[1].3.is_none());
        assert!(list.records[1].2.contains("sample"));
        Ok(())
    }
}
