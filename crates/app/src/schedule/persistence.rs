//! A task and its receipt must commit together. A second window may have
//! changed the draft between rendering the card and pressing Confirm.
use super::{
    plan::{Plan, Stage},
    Job,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use rust_ops_common::ids::{MessageId, SessionId};
use rust_ops_storage::{ChatMessageRecord, Store};
use std::path::Path;

pub(super) struct Change {
    pub session: SessionId,
    pub before: Option<String>,
    pub text: Option<String>,
    pub plan: Plan,
    pub submit: bool,
}

pub(super) struct Receipt {
    pub messages: Vec<ChatMessageRecord>,
    pub job: Option<Job>,
    pub title: String,
}
impl Change {
    pub fn save(
        mut self,
        store: &Store,
        path: &Path,
        authorized: Option<(crate::job_store::Authority, i64)>,
    ) -> Result<Receipt> {
        let mut conn = store.open()?;
        if self.submit {
            drop(crate::job_store::db(path)?);
            conn.execute(
                "ATTACH DATABASE ? AS scheduler",
                [path.to_str().context("无效的任务存储路径")?],
            )?;
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let session = self.session.to_string();
        let previous:Option<String>=tx.query_row(
            "SELECT content FROM chat_messages WHERE session_id=? AND role='work_plan' ORDER BY created_at DESC,rowid DESC LIMIT 1",
            [&session],|r|r.get(0)).optional()?;
        ensure!(
            previous == self.before,
            "当前任务已更新，请重新打开对话核对"
        );
        let id = self.plan.key.to_string();
        let old = previous
            .as_deref()
            .map(serde_json::from_str::<Plan>)
            .transpose()?;
        match old {
            Some(p) if self.plan.key == p.key => {
                ensure!(p.stage == Stage::Draft, "该任务已处理");
                if self.submit {
                    ensure!(
                        previous.as_deref() == Some(serde_json::to_string(&self.plan)?.as_str()),
                        "任务已修改，请重新核对"
                    );
                }
                ensure!(tx.execute("DELETE FROM chat_messages WHERE id=? AND session_id=? AND role='work_plan'",params![id,session])?==1,"找不到这条草稿");
            }
            old => {
                ensure!(
                    !self.submit && self.plan.stage == Stage::Draft,
                    "没有待提交的草稿"
                );
                ensure!(
                    !old.is_some_and(|p| p.stage == Stage::Draft),
                    "请先处理当前草稿"
                );
            }
        }
        let now = Store::now();
        let job = if self.submit {
            let mut job = self.plan.job(now / 1000)?;
            let (approval, approved_at) = authorized.context("缺少已核对的执行目标")?;
            approval.validate(&self.plan.job(approved_at)?, &approval.identity)?;
            ensure!(
                job.publication.is_none() || approval.session == Some(self.session),
                "发布授权对话不匹配"
            );
            // The immutable draft was checked in this transaction. Relative
            // times become absolute at commit, and bind that exact timestamp.
            job.authority = Some(crate::job_store::Authority::bind(
                &job,
                approval.identity,
                approval.session,
            )?);
            tx.execute(
                "INSERT INTO scheduler.jobs(id,data,claimed) VALUES(?,?,0)",
                params![id, serde_json::to_string(&job)?],
            )?;
            self.plan.stage = Stage::Scheduled;
            Some(job)
        } else {
            ensure!(self.plan.stage != Stage::Scheduled, "任务尚未保存");
            None
        };
        let mut messages = Vec::new();
        let mut append = |key: MessageId, role: &str, content: String| -> Result<()> {
            tx.execute("INSERT INTO chat_messages(id,session_id,role,content,created_at) VALUES(?,?,?,?,?)",params![key.to_string(),session,role,content,now])?;
            messages.push(ChatMessageRecord {
                id: key,
                session_id: self.session,
                role: role.to_owned(),
                content,
                model: String::new(),
                created_at: now,
            });
            Ok(())
        };
        if let Some(text) = self.text {
            append(MessageId::new(), "work_request", text)?;
        }
        append(
            self.plan.key,
            "work_plan",
            serde_json::to_string(&self.plan)?,
        )?;
        tx.execute("UPDATE chat_sessions SET updated_at=?, title=CASE WHEN title IN ('新对话','New chat','') THEN ? ELSE title END WHERE id=?",
            params![now,self.plan.title,session])?;
        let title = tx.query_row(
            "SELECT title FROM chat_sessions WHERE id=?",
            [session],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(Receipt {
            messages,
            job,
            title,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job_store;
    use rust_ops_common::ids::ServerId;
    #[test]
    fn schedule_once_even_when_reopened_or_confirmed_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("jobs.db");
        let store = Store::new(tmp.path().join("chat.db"));
        store.init().unwrap();
        let ws = store.default_workspace().unwrap().id;
        let s = store.create_session(ws, None).unwrap().id;
        let s2 = store.create_session(ws, None).unwrap().id;
        let text = "15 分钟后检查磁盘";
        let p = Plan::from_text(text, Some(ServerId::new()), chrono::Local::now());
        let send = |session, before, submit| {
            Change {
                session,
                before,
                text: Some(text.into()),
                plan: p.clone(),
                submit,
            }
            .save(
                &store,
                &db,
                submit.then(|| {
                    (
                        crate::job_store::Authority::bind(
                            &p.job(1000).unwrap(),
                            "test".into(),
                            None,
                        )
                        .unwrap(),
                        1000,
                    )
                }),
            )
        };
        send(s, None, false).unwrap();
        assert!(job_store::list(&db).unwrap().is_empty());
        let draft = Some(store.list_messages(s).unwrap()[1].content.clone());
        assert!(send(s2, draft.clone(), true).is_err());
        assert!(send(s2, None, true).is_err());
        let j = send(s, draft.clone(), true).unwrap().job.unwrap();
        assert!(send(s, draft, true).is_err());
        let messages = store.list_messages(s).unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[2].id, p.key);
        assert_eq!(
            serde_json::from_str::<Plan>(&messages[2].content)
                .unwrap()
                .stage,
            Stage::Scheduled
        );
        assert_eq!(job_store::list(&db).unwrap().len(), 1);
        job_store::claim(&db, &j).unwrap();
        assert!(job_store::claim(&db, &j).is_err());
    }
}
