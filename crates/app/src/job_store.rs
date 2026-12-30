//! Isolated local schedule. Claim before running. Never replay an uncertain write.
#[path = "job_cron.rs"]
pub(crate) mod cron;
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
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Authority {
    pub identity: String,
    pub session: Option<rust_ops_common::ids::SessionId>,
    pub scope: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,
    pub enabled: bool,
    pub ai: bool,
    pub report: String,
    pub updated: i64,
    pub failed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) recovery: Option<crate::publication::Recovery>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub warning: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<crate::publication::Publication>,
    // Omission keeps the serialized bytes of existing optimistic-lock records intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) authority: Option<Authority>,
}
pub(super) const MAX_MINUTES: i64 = 525_600;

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
            (0..=MAX_MINUTES).contains(&delay) && (0..=MAX_MINUTES).contains(&every),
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
            cron: None,
            enabled: true,
            ai,
            report: String::new(),
            updated: 0,
            failed: false,
            recovery: None,
            warning: false,
            publication: None,
            authority: None,
        })
    }
    pub(crate) fn recurring(&self) -> bool {
        self.every > 0 || self.cron.is_some()
    }
    pub(crate) fn advance(&mut self, now: i64) -> Result<()> {
        if let Some(rule) = &self.cron {
            ensure!(
                self.publication.is_none() && self.every == 0,
                "发布任务不能重复执行"
            );
            self.next = cron::next(rule, now)?;
        } else if self.every > 0 {
            self.next = next_slot(self.next, self.every, now);
        }
        Ok(())
    }
    pub(crate) fn failure_title(&self) -> &'static str {
        use crate::publication::Recovery;
        match self.recovery {
            Some(Recovery::Verified) => "发布失败，已回滚",
            Some(Recovery::NeedsReview) => "发布失败，需核对现场",
            None => "执行失败",
        }
    }
    pub fn retryable(&self) -> bool {
        self.failed
            && self.updated > 0
            && self.publication.is_none()
            && (self.enabled || !self.recurring())
    }
    pub fn due(&self, now: i64) -> bool {
        self.enabled && self.next <= now
    }
}
pub(crate) fn db(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(3))?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,data TEXT NOT NULL,claimed INTEGER NOT NULL DEFAULT 0)")?;
    c.execute_batch(
        "PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS job_runs(
            seq INTEGER PRIMARY KEY,job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
            server TEXT NOT NULL, finished INTEGER NOT NULL, failed INTEGER NOT NULL,
            warning INTEGER NOT NULL, report TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS job_runs_latest ON job_runs(job_id,seq DESC);",
    )?;
    Ok(c)
}

pub(crate) struct Run {
    pub server: ServerId,
    pub finished: i64,
    pub failed: bool,
    pub warning: bool,
    pub report: String,
}
pub(crate) fn history(path: &Path, id: &str) -> Result<Vec<Run>> {
    let c = db(path)?;
    let mut rows=c.prepare("SELECT server,finished,failed,warning,report FROM job_runs WHERE job_id=? ORDER BY seq DESC LIMIT 30")?;
    let mut list = Vec::new();
    let mut cursor = rows.query([id])?;
    while let Some(row) = cursor.next()? {
        list.push(Run {
            server: serde_json::from_str(&row.get::<_, String>(0)?)?,
            finished: row.get(1)?,
            failed: row.get(2)?,
            warning: row.get(3)?,
            report: row.get(4)?,
        })
    }
    Ok(list)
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
            j.recovery = None;
            j.report = "上次执行尚未确认结束。请先核对现场，再决定是否重新安排。".into()
        }
        out.push(j)
    }
    Ok(out)
}
pub fn save(path: &Path, j: &Job, before: Option<&Job>) -> Result<()> {
    let db = db(path)?;
    let value = serde_json::to_string(j)?;
    let changed = match before {
        None => db.execute(
            "INSERT INTO jobs(id,data) VALUES(?,?) ON CONFLICT(id) DO NOTHING",
            params![j.id, value],
        )?,
        Some(old) => {
            ensure!(j.id == old.id, "任务标识已变化");
            db.execute(
                "UPDATE jobs SET data=? WHERE id=? AND data=? AND claimed=0",
                params![value, j.id, serde_json::to_string(old)?],
            )?
        }
    };
    ensure!(changed == 1, "任务已变动或正在执行，请重新打开后核对");
    Ok(())
}
pub(crate) fn suspend_publication(path: &Path, before: &Job) -> Result<Job> {
    ensure!(
        before.publication.is_some() && !before.recurring(),
        "只能暂停一次性发布"
    );
    let mut held = before.clone();
    held.enabled = false;
    held.authority = None;
    // Optimistic match includes the original grant and excludes claimed jobs.
    save(path, &held, Some(before))?;
    Ok(held)
}

pub fn remove(path: &Path, job: &Job) -> Result<()> {
    ensure!(
        db(path)?.execute(
            "DELETE FROM jobs WHERE id=? AND data=? AND claimed=0",
            params![job.id, serde_json::to_string(job)?]
        )? == 1,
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
// Anchor periodic work to the plan. Finishing late skips missed slots rather
// than repeatedly firing or adding run time to every future interval.
fn next_slot(first: i64, period: i64, now: i64) -> i64 {
    if first > now {
        return first;
    }
    now.saturating_add(period - now.saturating_sub(first).rem_euclid(period))
}
fn needs_attention(j: &Job, text: &str) -> bool {
    if text.starts_with("部分") || text.contains("无法读取 Nginx 日志") {
        return true;
    }
    if j.page != Page::Security {
        return false;
    }
    if j.ai {
        return !text.trim_start().starts_with("[OK]");
    }
    let lines = text.lines().collect::<Vec<_>>();
    let Some(index) = lines.iter().position(|s| s.starts_with("最近 15 分钟 SSH")) else {
        return true;
    };
    let Some(service) = lines.iter().position(|s| *s == "失败的服务") else {
        return true;
    };
    if service >= index
        || lines[service + 1..index]
            .iter()
            .any(|v| !v.trim().is_empty())
    {
        return true;
    }
    if lines
        .get(index + 1)
        .and_then(|s| s.trim().parse::<usize>().ok())
        != Some(0)
    {
        return true;
    }
    let Some(web) = lines.iter().find(|s| s.starts_with("5xx ")) else {
        return true;
    };
    let numbers = web
        .split_whitespace()
        .filter_map(|v| v.parse::<u64>().ok())
        .collect::<Vec<_>>();
    numbers.len() != 3
        || numbers.iter().any(|&n| n > 0)
        || lines.iter().any(|line| {
            line.split_whitespace()
                .nth(4)
                .and_then(|v| v.trim_end_matches('%').parse::<u8>().ok())
                .is_some_and(|n| n >= 90)
        })
}
pub fn finish(path: &Path, mut j: Job, result: Result<String>) -> Result<Job> {
    let now = Utc::now().timestamp();
    j.failed = result.is_err();
    j.recovery = result
        .as_ref()
        .err()
        .and_then(|e| e.downcast_ref::<crate::publication::VerificationFailure>())
        .map(|e| e.recovery);
    j.updated = now;
    let text = result.unwrap_or_else(|e| e.to_string());
    j.warning = !j.failed && needs_attention(&j, &text);
    j.report = rust_ops_common::redact::redact_str(&text)
        .chars()
        .take(16000)
        .collect();
    j.enabled = j.enabled && j.recurring() && j.publication.is_none();
    if j.enabled {
        if let Err(error) = j.advance(now) {
            j.enabled = false;
            j.failed = true;
            j.report.push_str(&format!("\n调度暂停 · {error}"));
        }
    }
    let mut c = db(path)?;
    let tx = c.transaction()?;
    let n = tx.execute(
        "UPDATE jobs SET data=?,claimed=0 WHERE id=? AND claimed=1",
        params![serde_json::to_string(&j)?, j.id],
    )?;
    ensure!(n == 1, "未能保存执行结果");
    tx.execute(
        "INSERT INTO job_runs(job_id,server,finished,failed,warning,report) VALUES(?,?,?,?,?,?)",
        params![
            j.id,
            serde_json::to_string(&j.server)?,
            now,
            j.failed,
            j.warning,
            j.report
        ],
    )?;
    tx.execute("DELETE FROM job_runs WHERE job_id=?1 AND seq NOT IN (SELECT seq FROM job_runs WHERE job_id=?1 ORDER BY seq DESC LIMIT 30)",[&j.id])?;
    tx.commit()?;
    Ok(j)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cron_schedule_survives_claim_and_old_jobs_remain_editable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("jobs.db");
        let mut job = Job::new(
            Page::Automation,
            ServerId::new(),
            "检查".into(),
            String::new(),
            0,
            0,
            false,
        )?;
        assert!(!serde_json::to_string(&job)?.contains("cron"));
        save(&path, &job, None)?;
        let old = job.clone();
        job.cron = Some("*/15 * * * *".into());
        save(&path, &job, Some(&old))?;
        claim(&path, &job)?;
        let done = finish(&path, job, Ok("ok".to_string()))?;
        assert!(done.enabled && done.next > done.updated && done.next <= done.updated + 900);
        assert_eq!(list(&path)?[0].cron, done.cron);
        Ok(())
    }
    #[test]
    fn held_publication_survives_reopen_and_cannot_replace_a_newer_review() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("jobs.db");
        let mut job = Job::new(
            Page::Automation,
            ServerId::new(),
            "release".into(),
            String::new(),
            5,
            0,
            false,
        )?;
        job.publication = Some(crate::publication::Publication {
            source: "/tmp/new".into(),
            destination: "/srv/app/index.html".into(),
            endpoint: "original".into(),
            version: "new".into(),
            previous: "old".into(),
            reviewed_identity: Some("a".into()),
            test_id: None,
            verify_url: None,
            bundle: None,
        });
        job.authority = Some(Authority {
            session: None,
            identity: "a".into(),
            scope: "test".into(),
        });
        save(&path, &job, None)?;
        suspend_publication(&path, &job)?;
        let held = list(&path)?.remove(0);
        assert!(!held.due(job.next + 1) && held.authority.is_none());
        assert_eq!(held.publication, job.publication);
        assert!(claim(&path, &job).is_err());
        let mut newer = job.clone();
        newer.next += 300;
        save(&path, &newer, Some(&held))?;
        assert!(suspend_publication(&path, &job).is_err());
        claim(&path, &newer)?;
        assert!(suspend_publication(&path, &newer).is_err());
        Ok(())
    }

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
        save(&path, &j, None).unwrap();
        claim(&path, &j).unwrap();
        assert!(claim(&path, &j).is_err());
        assert!(remove(&path, &j).is_err());
        assert!(!list(&path).unwrap()[0].enabled);
        let done = finish(&path, j.clone(), Ok("complete".into())).unwrap();
        assert!(!done.enabled);
        assert!(claim(&path, &j).is_err());
        assert_eq!(list(&path).unwrap()[0].report, "complete");
    }
    #[test]
    fn verified_rollback_is_still_a_failure_and_cannot_be_forged_by_output() {
        use crate::publication::{Recovery, VerificationFailure};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jobs.db");
        for confirmed in [true, false] {
            let j = Job::new(
                Page::Automation,
                ServerId::new(),
                "publish".into(),
                String::new(),
                0,
                0,
                false,
            )
            .unwrap();
            let id = j.id.clone();
            save(&path, &j, None).unwrap();
            claim(&path, &j).unwrap();
            let err = VerificationFailure {
                recovery: Recovery::Verified,
                reason: "HTTP 404".into(),
                detail: "已恢复旧版并通过 SFTP 回读".into(),
                backup: "old.bak".into(),
            };
            let failure = if confirmed {
                anyhow::Error::new(err)
            } else {
                anyhow::anyhow!("{}", err)
            };
            finish(&path, j, Err(failure)).unwrap();
            let done = list(&path)
                .unwrap()
                .into_iter()
                .find(|j| j.id == id)
                .unwrap();
            assert!(done.failed && !done.enabled);
            assert_eq!(done.failure_title().contains("已回滚"), confirmed);
        }
    }
    #[test]
    fn report_history_is_bounded_isolated_and_removed_with_the_job() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jobs.db");
        let mut j = Job::new(
            Page::Automation,
            ServerId::new(),
            "test".into(),
            String::new(),
            0,
            3600,
            false,
        )
        .unwrap();
        save(&path, &j, None).unwrap();
        for i in 0..32 {
            claim(&path, &j).unwrap();
            j = finish(&path, j, Ok(format!("report {i}"))).unwrap();
        }
        let rows = history(&path, &j.id).unwrap();
        assert_eq!(rows.len(), 30);
        assert_eq!(rows[0].report, "report 31");
        assert_eq!(rows[29].report, "report 2");
        assert!(history(&path, "different").unwrap().is_empty());
        remove(&path, &j).unwrap();
        assert!(history(&path, &j.id).unwrap().is_empty());
    }
    #[test]
    fn repeating_jobs_preserve_the_planned_time() {
        assert_eq!(next_slot(100, 60, 142), 160);
        assert_eq!(next_slot(100, 60, 293), 340);
        assert_eq!(next_slot(100, 60, 220), 280);
        assert_eq!(next_slot(100, 60, 80), 100);
    }
    #[test]
    fn stale_editor_cannot_overwrite_a_report_or_recreate_a_deleted_task() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jobs.db");
        let first = Job::new(
            Page::Automation,
            ServerId::new(),
            "a".into(),
            String::new(),
            2,
            5,
            false,
        )
        .unwrap();
        save(&path, &first, None).unwrap();
        let mut paused = first.clone();
        paused.enabled = false;
        save(&path, &paused, Some(&first)).unwrap();
        assert!(save(&path, &first, Some(&first)).is_err());
        assert!(remove(&path, &first).is_err());
        remove(&path, &paused).unwrap();
        assert!(save(&path, &first, Some(&paused)).is_err());
        assert!(list(&path).unwrap().is_empty());
    }
    #[test]
    fn retry_only_known_read_only_failures_and_keep_paused_jobs_paused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("jobs.db");
        let mut j = Job::new(
            Page::Automation,
            ServerId::new(),
            "检查磁盘".into(),
            String::new(),
            0,
            0,
            false,
        )
        .unwrap();
        j.failed = true;
        assert!(!j.retryable());
        j.updated = 1;
        assert!(j.retryable());
        j.every = 600;
        j.enabled = false;
        assert!(!j.retryable());
        save(&path, &j, None).unwrap();
        claim(&path, &j).unwrap();
        assert!(!finish(&path, j, Ok("检查完成".into())).unwrap().enabled);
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
