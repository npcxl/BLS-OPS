//! Isolated local schedule. Claim before running. Never replay an uncertain write.
use anyhow::{ensure, Result};
use chrono::Utc;
use rusqlite::{params, Connection};
use rust_ops_common::ids::ServerId;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    Automation,
    Security,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub server: ServerId,
    pub page: Page,
    pub name: String,
    pub prompt: String,
    pub next: i64,
    pub every: i64,
    pub enabled: bool,
    pub ai: bool,
    pub report: String,
    pub updated: i64,
    pub failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<crate::publication::Publication>,
}
impl Job {
    pub fn new(
        page: Page,
        server: ServerId,
        name: String,
        prompt: String,
        delay: i64,
        every: i64,
        ai: bool,
    ) -> Result<Self> {
        ensure!(
            (0..=525600).contains(&delay) && (0..=525600).contains(&every),
            "分钟数需要在 0 到 525600 之间"
        );
        ensure!(
            !name.trim().is_empty() && name.chars().count() <= 100,
            "请填写 1 到 100 字的任务名称"
        );
        ensure!(
            !ai || (!prompt.trim().is_empty() && prompt.len() <= 16384),
            "请填写 AI 任务指令"
        );
        ensure!(
            rust_ops_common::redact::redact_str(&prompt) == prompt,
            "任务内容含有敏感信息，请使用已保存的凭据"
        );
        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            server,
            page,
            name,
            prompt,
            next: Utc::now().timestamp() + delay * 60,
            every: every * 60,
            enabled: true,
            ai,
            report: String::new(),
            updated: 0,
            failed: false,
            publication: None,
        })
    }
    pub fn due(&self, now: i64) -> bool {
        self.enabled && self.next <= now
    }
}
fn db(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(3))?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,data TEXT NOT NULL,claimed INTEGER NOT NULL DEFAULT 0)")?;
    Ok(c)
}
pub fn list(path: &Path) -> Result<Vec<Job>> {
    let c = db(path)?;
    let mut s = c.prepare("SELECT data,claimed FROM jobs ORDER BY rowid DESC")?;
    let mut out = vec![];
    let mut rows = s.query([])?;
    while let Some(row) = rows.next()? {
        let mut j: Job = serde_json::from_str(&row.get::<_, String>(0)?)?;
        if row.get::<_, i64>(1)? != 0 {
            j.enabled = false;
            j.failed = true;
            j.report = "上次执行尚未确认结束。请先核对现场，再决定是否重新安排。".into()
        }
        out.push(j)
    }
    Ok(out)
}
pub fn save(path: &Path, j: &Job) -> Result<()> {
    let changed=db(path)?.execute("INSERT INTO jobs(id,data) VALUES(?,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data WHERE jobs.claimed=0",params![j.id,serde_json::to_string(j)?])?;
    ensure!(changed == 1, "该任务正在运行或上一次执行结果待核实");
    Ok(())
}
pub fn remove(path: &Path, id: &str) -> Result<()> {
    ensure!(
        db(path)?.execute("DELETE FROM jobs WHERE id=? AND claimed=0", [id])? == 1,
        "未删除，任务正在运行或已被修改"
    );
    Ok(())
}
pub fn claim(path: &Path, j: &Job) -> Result<()> {
    let n = db(path)?.execute(
        "UPDATE jobs SET claimed=1 WHERE id=? AND data=? AND claimed=0",
        params![j.id, serde_json::to_string(j)?],
    )?;
    ensure!(n == 1, "任务已被另一个窗口修改或领取，请重新加载");
    Ok(())
}
pub fn finish(path: &Path, mut j: Job, result: Result<String>) -> Result<Job> {
    let now = Utc::now().timestamp();
    j.failed = result.is_err();
    j.updated = now;
    let text = result.unwrap_or_else(|e| e.to_string());
    j.report = rust_ops_common::redact::redact_str(&text)
        .chars()
        .take(16000)
        .collect();
    j.enabled = j.every > 0;
    if j.enabled {
        j.next = now + j.every
    }
    let n = db(path)?.execute(
        "UPDATE jobs SET data=?,claimed=0 WHERE id=? AND claimed=1",
        params![serde_json::to_string(&j)?, j.id],
    )?;
    ensure!(n == 1, "未能保存执行结果");
    Ok(j)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn claim_is_exclusive_and_once_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jobs.db");
        let j = Job::new(
            Page::Automation,
            ServerId::new(),
            "test".into(),
            String::new(),
            0,
            0,
            false,
        )
        .unwrap();
        save(&path, &j).unwrap();
        claim(&path, &j).unwrap();
        assert!(claim(&path, &j).is_err());
        assert!(remove(&path, &j.id).is_err());
        assert!(!list(&path).unwrap()[0].enabled);
        let done = finish(&path, j.clone(), Ok("complete".into())).unwrap();
        assert!(!done.enabled);
        assert!(claim(&path, &j).is_err());
        assert_eq!(list(&path).unwrap()[0].report, "complete");
    }
    #[test]
    fn rejects_negative_schedule() {
        assert!(Job::new(
            Page::Security,
            ServerId::new(),
            "a".into(),
            String::new(),
            -1,
            1,
            false
        )
        .is_err());
    }
}
