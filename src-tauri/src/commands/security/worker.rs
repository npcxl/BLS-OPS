use super::*;
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use tauri::Emitter;

#[derive(Clone)]
struct Job {
    id: String,
    server: String,
    binding: String,
    revision: String,
    source: String,
    path: String,
    cursor: String,
    threshold: i64,
    mail: i64,
    ai: bool,
    last_read: i64,
    issue: String,
    last_attempt: i64,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Sample(String, String, String, String, String, String, i64, i64);
pub(super) fn samples(report: &Value) -> Result<Vec<Sample>> {
    let events: Vec<Sample> = serde_json::from_value(report["events"].clone())?;
    ensure!(events.len() <= 150, "采集结果超过上限");
    for Sample(signal, ip, basis, site, route, reference, minute, count) in &events {
        ensure!(
            matches!(
                signal.as_str(),
                "sqli_blocked"
                    | "http_flood"
                    | "distributed_flood"
                    | "syn_flood"
                    | "port_scan"
                    | "account_change"
                    | "ssh_after_failures"
                    | "waf_rce"
                    | "waf_file"
                    | "waf_xss"
                    | "waf_ssrf"
                    | "nginx_inactive"
                    | "systemd_inactive"
                    | "container_unstable"
                    | "container_unhealthy"
                    | "container_stopped"
                    | "container_exit"
                    | "node_not_ready"
                    | "pod_crashloop"
                    | "pod_image_pull"
                    | "pod_failed"
                    | "sqli_suspected"
                    | "waf_blocked"
                    | "waf_suspected"
                    | "rate_limit_rejected"
                    | "authentication_required"
                    | "access_denied"
                    | "too_many_requests"
                    | "server_error"
                    | "ssh_failure"
                    | "service_failure"
                    | "collection_pressure"
                    | "collection_sampled"
                    | "collection_error"
            ) && (ip.is_empty() || ip.parse::<IpAddr>().is_ok())
                && matches!(basis.as_str(), "direct" | "trusted_proxy" | "unverified")
                && site.len() <= 255
                && route.len() <= 48
                && reference.len() <= 32
                && site
                    .bytes()
                    .chain(route.bytes())
                    .all(|b| b.is_ascii_alphanumeric() || b"._-:*".contains(&b))
                && reference.bytes().all(|b| b.is_ascii_hexdigit())
                && *minute > 0
                && *minute < 100000000000
                && (1..=1000000000).contains(count),
            "事件字段无效"
        );
    }
    Ok(events)
}

type ActivePolls = Arc<Mutex<HashSet<String>>>;

struct PollGuard(ActivePolls, String);

impl PollGuard {
    fn claim(active: &ActivePolls, id: &str) -> Option<Self> {
        let mut ids = active.lock().unwrap_or_else(|e| e.into_inner());
        ids.insert(id.to_owned())
            .then(|| Self(active.clone(), id.to_owned()))
    }
}

impl Drop for PollGuard {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}

// Bring the normal poll forward. Never reset the cursor, reopen a paused watch
// or invalidate a running poll's compare-and-swap on last_attempt.
pub(super) fn retry(c: &Connection, active: &ActivePolls, id: &str, revision: &str) -> Result<()> {
    let ids = active.lock().unwrap_or_else(|e| e.into_inner());
    let (server, attempt): (String, i64) = c.query_row(
        "SELECT server_id,last_attempt FROM security_watch WHERE id=?1 AND revision=?2 AND enabled=1",
        params![id, revision],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).context("值守状态已变化，请刷新后重试。")?;
    if !ids.contains(id) && attempt != 0 {
        c.execute(
            "UPDATE security_watch SET last_attempt=0 WHERE id=?1 AND revision=?2 AND enabled=1",
            params![id, revision],
        )?;
        audit(c, &server, "retry", id)?;
    }
    Ok(())
}

fn scheduled(c: &Connection) -> Result<Vec<Job>> {
    let now = AppDb::now();
    let mut stmt = c.prepare(
        "SELECT id,server_id,binding,revision,source,path,cursor,threshold,mail,ai!='',last_read,issue,last_attempt
        FROM security_watch WHERE enabled=1 AND last_attempt<?1 - CASE WHEN source='database' THEN 45000 ELSE 0 END ORDER BY last_attempt LIMIT 12",
    )?;
    let jobs = stmt
        .query_map([now - 15000], |r| {
            Ok(Job {
                id: r.get(0)?,
                server: r.get(1)?,
                binding: r.get(2)?,
                revision: r.get(3)?,
                source: r.get(4)?,
                path: r.get(5)?,
                cursor: r.get(6)?,
                threshold: r.get(7)?,
                mail: r.get(8)?,
                ai: r.get(9)?,
                last_read: r.get(10)?,
                issue: r.get(11)?,
                last_attempt: r.get(12)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(jobs)
}

async fn read(state: &AppState, j: &Job) -> Result<Value> {
    if j.source == "database" {
        return database::poll(state, &j.server, &j.binding, &j.cursor, &j.id, &j.revision).await;
    }
    let candidates = {
        let c = state.db.open()?;
        ensure!(
            identity(&c, &j.server)? == j.binding,
            "服务器配置已变化，请重新授权"
        );
        session_candidates(&c, &j.server)?
    };
    // A saved session can outlive its transport. Try another live session
    // for this exact server identity before reporting a local interruption.
    let mut live = None;
    for id in candidates {
        if state.ssh.is_connected(&id).await {
            live = Some(id);
            break;
        }
    }
    let sid = live.context("ops_ssh_waiting")?;
    let cursor: Value = if service_source(&j.source) && !j.issue.is_empty() {
        json!({})
    } else {
        serde_json::from_str(&j.cursor)?
    };
    remote(
        state,
        &sid,
        collector(&j.source),
        json!({"path":j.path,"source":j.source,"cursor":cursor,"once":false}),
        12,
    )
    .await
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    at: i64,
    slot: i64,
    total: i64,
    reference: String,
}

fn record(c: &Connection, j: &Job, event: Sample, now: i64) -> Result<bool> {
    let Sample(signal, ip, basis, site, route, reference, slot, amount) = event;
    let health =
        j.source == "database" || signal.starts_with("collection_") || service_source(&j.source);
    let previous = c
        .query_row(
            "SELECT id,count,severity,evidence,muted_until,baseline FROM security_incident
        WHERE watch_id=?1 AND signal=?2 AND address=?3 AND site=?4 AND route=?5
        AND status IN ('open','ack') AND (last_seen>=?6 OR muted_until>?7 OR ?8)
        ORDER BY last_seen DESC LIMIT 1",
            params![j.id, signal, ip, site, route, now - 600000, now, health],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )
        .optional()?;
    let fresh = previous.is_none();
    let (id, count, old_level, evidence, muted, baseline) = match previous {
        Some(v) => v,
        None => {
            let baseline=c.query_row("SELECT CASE WHEN count(*)>=5 THEN CAST(avg(count) AS INTEGER) ELSE 0 END
                FROM (SELECT count FROM security_incident WHERE watch_id=?1 AND signal=?2 AND site=?3
                AND route=?4 AND first_seen>?5 AND last_seen<?6 AND status!='false_positive' ORDER BY last_seen DESC LIMIT 50)",
                params![j.id,signal,site,route,now-604800000,now-600000],|r|r.get::<_,i64>(0))?;
            (uid(), 0, 4, "[]".to_owned(), 0, baseline)
        }
    };
    let mut points: Vec<Observation> = serde_json::from_str(&evidence)?;
    // Lua counters are cumulative lower bounds. Native logs contain deltas.
    let previous = points
        .iter()
        .rev()
        .find(|p| p.slot == slot)
        .map_or(0, |p| p.total);
    let total = if j.source == "lua" && !health {
        amount.max(previous)
    } else {
        amount + previous
    };
    if total == previous {
        return Ok(false);
    }
    let count = count + total - previous;
    points.push(Observation {
        at: now,
        slot,
        total,
        reference,
    });
    if points.len() > 20 {
        points.drain(..points.len() - 20);
    }
    let deviation = baseline > 0 && count >= baseline.saturating_mul(4) && count >= 5;
    let impact = matches!(signal.as_str(), "service_failure" | "server_error");
    let level = if impact && count >= j.threshold * 5 {
        1
    } else if health
        || signal == "sqli_suspected"
        || signal.starts_with("waf_")
        || matches!(
            signal.as_str(),
            "port_scan"
                | "syn_flood"
                | "distributed_flood"
                | "http_flood"
                | "account_change"
                | "ssh_after_failures"
        )
        || count >= j.threshold
        || deviation
        || signal == "service_failure"
    {
        2
    } else {
        3
    };
    let level = level.min(old_level);
    let changed = level < old_level;
    let should_analyze = j.ai && changed && level <= 2;
    c.execute("INSERT INTO security_incident(id,watch_id,server_id,signal,address,basis,site,route,first_seen,last_seen,
        count,severity,status,evidence,ai_state,baseline) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10,?11,'open',?12,?13,?14)
        ON CONFLICT(id) DO UPDATE SET last_seen=excluded.last_seen,count=excluded.count,severity=excluded.severity,
        evidence=excluded.evidence,ai_state=CASE WHEN ?15 THEN 'queued' ELSE ai_state END,
        muted_until=CASE WHEN ?16 THEN 0 ELSE muted_until END",
        params![id,j.id,j.server,signal,ip,basis,site,route,now,count,level,serde_json::to_string(&points)?,
            if should_analyze{"queued"}else{""},baseline,should_analyze,changed])?;
    if changed && level <= j.mail && (now >= muted || !fresh) {
        notify::incident(c, &id, &format!("P{level}"))?;
    }
    Ok(changed)
}

fn save_database(c: &Connection, j: &Job, report: Result<Value>, now: i64) -> Result<()> {
    let mut h: database::History = serde_json::from_str(&j.cursor)?;
    if let Err(e) = h.verify(c) {
        c.execute(
            "UPDATE security_watch SET issue=?2 WHERE id=?1",
            params![j.id, e.to_string()],
        )?;
        return Ok(());
    }
    let mut point: database::Point = match report {
        Ok(v) => serde_json::from_value(v)?,
        Err(e) => {
            if h.failed_at > 0 && (1..=105000).contains(&(now - h.failed_at)) {
                record(
                    c,
                    j,
                    Sample(
                        "database_collection".into(),
                        String::new(),
                        String::new(),
                        "连接与可用性".into(),
                        String::new(),
                        "采集失败，状态未知".into(),
                        now / 60000 * 60,
                        1,
                    ),
                    now,
                )?;
            }
            h.failed_at = now;
            c.execute("UPDATE security_watch SET issue=?2,cursor=?3,last_event=coalesce((SELECT max(last_seen) FROM security_incident WHERE watch_id=?1),0) WHERE id=?1",
                params![j.id,e.to_string(),serde_json::to_string(&h)?])?;
            return Ok(());
        }
    };
    let continuous = j.issue.is_empty()
        && h.failed_at == 0
        && h.history
            .last()
            .is_some_and(|p| (1..=105000).contains(&(now - p.at)));
    if continuous {
        c.execute("UPDATE security_incident SET status='recovered' WHERE watch_id=?1 AND signal='database_collection' AND status IN ('open','ack')",[&j.id])?;
    }
    h.failed_at = 0;
    point.at = now;
    for (metric, breach) in h.update(point, continuous) {
        if let Some(reference) = breach {
            record(
                c,
                j,
                Sample(
                    "database_threshold".into(),
                    String::new(),
                    String::new(),
                    metric,
                    String::new(),
                    reference,
                    now / 60000 * 60,
                    1,
                ),
                now,
            )?;
        } else {
            c.execute("UPDATE security_incident SET status='recovered' WHERE watch_id=?1 AND signal='database_threshold' AND site=?2 AND status IN ('open','ack')",
                params![j.id,metric])?;
        }
    }
    h.faults = c.query_row(
        "SELECT count(*) FROM security_incident WHERE watch_id=?1 AND status IN ('open','ack')",
        [&j.id],
        |r| r.get(0),
    )?;
    c.execute("UPDATE security_watch SET cursor=?2,last_read=?3,issue='',last_event=coalesce((SELECT max(last_seen) FROM security_incident WHERE watch_id=?1),0) WHERE id=?1",
        params![j.id,serde_json::to_string(&h)?,now])?;
    Ok(())
}

#[cfg(test)]
pub(super) fn verify_database_polls(c: &mut Connection) -> Result<()> {
    let sample = |n| Ok(json!({"values":{"latency":1.0,"tables":n}}));
    let failure = || Err(anyhow::anyhow!("test"));
    let count = |c: &Connection, signal: &str| {
        c.query_row(
            "SELECT count(*) FROM security_incident WHERE signal=?1 AND status='open'",
            [signal],
            |r| r.get::<_, i64>(0),
        )
    };
    let now = AppDb::now();
    assert!(scheduled(c)?.is_empty());
    for (i, (report, alerts, failures)) in [
        (sample(1), 1, 0),
        (failure(), 1, 0),
        (failure(), 1, 1),
        (sample(0), 1, 1),
        (Ok(json!({"values":{"latency":1.0}})), 1, 0),
        (sample(0), 1, 0),
        (sample(0), 0, 0),
    ]
    .into_iter()
    .enumerate()
    {
        c.execute("UPDATE security_watch SET last_attempt=0", [])?;
        let job = scheduled(c)?.pop().unwrap();
        save_database(c, &job, report, now + (i as i64 + 1) * 60000)?;
        assert_eq!(count(c, "database_threshold")?, alerts);
        assert_eq!(count(c, "database_collection")?, failures);
        assert!(!save(c, &job, sample(1))?);
    }
    assert_eq!(
        c.query_row("SELECT count(*) FROM notify_job", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

fn save(c: &mut Connection, j: &Job, report: Result<Value>) -> Result<bool> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let current:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM security_watch WHERE id=?1 AND revision=?2 AND enabled=1 AND cursor=?3 AND last_attempt=?4)",
        params![j.id,j.revision,j.cursor,j.last_attempt],|r|r.get(0))?;
    if !current {
        return Ok(false);
    }
    let now = AppDb::now();
    if j.source == "database" {
        save_database(&tx, j, report, now)?;
        tx.commit()?;
        return Ok(true);
    }
    let mut notify = false;
    let parsed = report.and_then(|v| {
        let rows = samples(&v)?;
        ensure!(
            v["cursor"]["offset"].is_u64() && v["cursor"]["inode"].is_string(),
            "游标无效"
        );
        Ok((v, rows))
    });
    match parsed {
        Ok((mut r, events)) => {
            let gap = r["gap"].as_str().unwrap_or("").to_owned();
            let invalid = r["invalid"].as_u64().unwrap_or(0);
            let issue = if invalid > 0 {
                format!("本次有 {invalid} 行格式不符")
            } else if !gap.is_empty() {
                format!("存在采集缺口 · {gap}")
            } else if r["behind"] == true {
                "日志积压，正在追赶".into()
            } else {
                String::new()
            };
            let found = !events.is_empty();
            if !service_source(&j.source) {
                // Use the desktop clock, never a remote timestamp. Quiet reads do not
                // renew the last processed line or fabricate an incident.
                let previous: Value = serde_json::from_str(&j.cursor)?;
                let last_log = if r["processed"].as_u64().unwrap_or(0) > 0 {
                    now
                } else if gap.is_empty() && r["cursor"]["inode"] == previous["inode"] {
                    previous["lastLogAt"].as_i64().unwrap_or(0)
                } else {
                    0
                };
                r["cursor"]["lastLogAt"] = json!(last_log);
            }
            if service_source(&j.source) && r["comparable"] == true && j.issue.is_empty() {
                // Resolve each object separately, only when its fault is absent
                // in two successful observations. Other objects can still be down.
                notify |= tx.execute(
                    "UPDATE security_incident SET status='recovered'
                     WHERE watch_id=?1 AND status IN ('open','ack')
                     AND (signal||'/'||site) NOT IN (
                         SELECT value FROM json_each(?2,'$.seen')
                         UNION SELECT value FROM json_each(?3,'$.seen')
                     )",
                    params![j.id, j.cursor, r["cursor"].to_string()],
                )? > 0;
            }
            // Keep real observations even in the first batch after a reconnect.
            for event in events {
                notify |= record(&tx, j, event, now)?;
            }
            // A rotated file or backlog after sleep is a local coverage gap.
            // Surface it on the task without sending a second disconnect alert.
            let resumed = j.issue == "ops_ssh_waiting" || now - j.last_read > 90_000;
            let local_gap = resumed && matches!(gap.as_str(), "backlog" | "rotated");
            if invalid > 0 || (!gap.is_empty() && !local_gap) {
                notify |= record(&tx, j, health("collection_gap", now), now)?;
            }
            // Retain historical incidents, but close them silently after a
            // successful read. No server recovery can be inferred from this.
            notify |= tx.execute(
                "UPDATE security_incident SET status='recovered'
                 WHERE watch_id=?1 AND signal='collection_disconnected' AND status IN ('open','ack')",
                [&j.id],
            )? > 0;
            notify |= j.issue != issue;
            tx.execute("UPDATE security_watch SET last_read=?2,cursor=?3,issue=?4,last_event=CASE WHEN ?5 THEN ?2 ELSE last_event END WHERE id=?1",
                params![j.id,now,r["cursor"].to_string(),issue,found])?;
        }
        Err(e) => {
            // No observation means no evidence of a host outage. Keep the
            // cursor and last successful read intact, regardless of downtime.
            let issue = e.to_string();
            if j.issue != issue {
                tx.execute(
                    "UPDATE security_watch SET issue=?2 WHERE id=?1",
                    params![j.id, issue],
                )?;
                notify = true;
            }
        }
    }
    tx.commit()?;
    Ok(notify)
}

fn health(reason: &str, now: i64) -> Sample {
    Sample(
        reason.into(),
        String::new(),
        "unverified".into(),
        String::new(),
        "other".into(),
        String::new(),
        now / 60000 * 60,
        1,
    )
}

// Older releases queued both disconnect and recovery messages for failed
// desktop reads. Cancel only unsent jobs, preserving delivery history.
fn cancel_legacy_disconnects(c: &Connection) -> Result<()> {
    c.execute_batch(
        "UPDATE notify_job SET status='cancelled',reason='OPS 采集状态仅在本机显示'
         WHERE status='queued' AND owner!='automation' AND event IN
             (SELECT id FROM security_incident WHERE signal='collection_disconnected');
         UPDATE security_outbox SET state='cancelled',reason='OPS 采集状态仅在本机显示'
         WHERE state='queued' AND incident_id IN
             (SELECT id FROM security_incident WHERE signal='collection_disconnected');
         UPDATE security_incident SET ai_state='' WHERE signal='collection_disconnected' AND ai_state='queued';"
    )?;
    Ok(())
}

pub fn start_security_workers(state: AppState, app: AppHandle) {
    if state
        .db
        .open()
        .and_then(|c| cancel_legacy_disconnects(&c))
        .is_err()
    {
        eprintln!("[security] 旧采集通知清理失败，投递时仍会过滤");
    }
    tauri::async_runtime::spawn(notify::dispatch(state.clone()));
    let model = state.clone();
    let mail_state = state.clone();
    tauri::async_runtime::spawn(async move { ai::run(model).await });
    tauri::async_runtime::spawn(async move { mail::run(mail_state).await });
    tauri::async_runtime::spawn(async move {
        let gate = Arc::new(tokio::sync::Semaphore::new(4));
        let mut cleanup_at = 0;
        loop {
            let now = AppDb::now();
            if now >= cleanup_at {
                if let Ok(c) = state.db.open() {
                    let _ = c.execute(
                        "DELETE FROM notify_job WHERE updated<?1",
                        [now - 2592000000],
                    );
                    let _=c.execute("DELETE FROM security_outbox WHERE incident_id IN (SELECT id FROM security_incident WHERE last_seen<?1)",[now-2592000000]);
                    let _ = c.execute(
                        "DELETE FROM security_incident WHERE last_seen<?1",
                        [now - 2592000000],
                    );
                    let _ = c.execute("DELETE FROM security_audit WHERE at<?1", [now - 7776000000]);
                }
                cleanup_at = now + 3600000;
            }
            let jobs = state
                .db
                .open()
                .and_then(|c| scheduled(&c))
                .unwrap_or_default();
            let mut occupied = std::collections::HashSet::new();
            for mut job in jobs {
                if !occupied.insert(job.server.clone()) {
                    continue;
                }
                let Ok(permit) = gate.clone().try_acquire_owned() else {
                    break;
                };
                let Some(guard) = PollGuard::claim(&state.watch_polls, &job.id) else {
                    continue;
                };
                let Ok(c) = state.db.open() else { break };
                if c.execute("UPDATE security_watch SET last_attempt=?2 WHERE id=?1 AND revision=?3 AND enabled=1 AND last_attempt=?4",
                    params![job.id,now,job.revision,job.last_attempt]).ok()!=Some(1){continue}
                job.last_attempt = now;
                let state = state.clone();
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _permit = permit;
                    let report = read(&state, &job).await;
                    let outcome = state.db.open().and_then(|mut c| save(&mut c, &job, report));
                    drop(guard);
                    match outcome {
                        Ok(true) => {
                            let _ = app.emit("security-changed", &job.server);
                        }
                        Err(_) => {
                            eprintln!("[security] 事件保存失败，保留上次游标");
                        }
                        _ => {}
                    }
                });
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Connection, Job) {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("../../db/security.sql"))
            .unwrap();
        c.execute_batch(
            "ALTER TABLE security_watch ADD COLUMN channels TEXT NOT NULL DEFAULT '[]'",
        )
        .unwrap();
        c.execute_batch(include_str!("../../db/notification_channels.sql"))
            .unwrap();
        c.execute_batch(
            "INSERT INTO notify_channel(id,name,kind,created) VALUES('a','mail','smtp',0);
             INSERT INTO security_watch(id,server_id,binding,revision,source,path,enabled,threshold,mail,ai,channels,last_read)
             VALUES('w','s','binding','rev','auth','/var/log/auth.log',1,3,2,'enabled',json_array('a'),1);"
        ).unwrap();
        let job = scheduled(&c).unwrap().pop().unwrap();
        (c, job)
    }

    fn count(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn retry_only_advances_idle_enabled_watches_at_the_expected_revision() {
        let (c, _) = fixture();
        let polls = ActivePolls::default();
        c.execute("UPDATE security_watch SET last_attempt=?1", [AppDb::now()])
            .unwrap();
        let running = PollGuard::claim(&polls, "w").unwrap();
        assert!(PollGuard::claim(&polls, "w").is_none());
        retry(&c, &polls, "w", "rev").unwrap();
        assert!(scheduled(&c).unwrap().is_empty());
        drop(running);
        assert!(retry(&c, &polls, "w", "old").is_err());
        retry(&c, &polls, "w", "rev").unwrap();
        retry(&c, &polls, "w", "rev").unwrap();
        assert_eq!(scheduled(&c).unwrap().len(), 1);
        assert_eq!(count(&c, "SELECT count(*) FROM security_audit"), 1);
        c.execute("UPDATE security_watch SET enabled=0", [])
            .unwrap();
        assert!(retry(&c, &polls, "w", "rev").is_err());
    }

    #[test]
    fn normal_lines_count_as_log_activity_without_inventing_an_incident() {
        let (mut c, mut j) = fixture();
        let report = |n| json!({"events":[],"cursor":{"inode":"a","offset":50},"processed":n});
        save(&mut c, &j, Ok(report(1))).unwrap();
        let row = watch_rows(&c).unwrap().pop().unwrap();
        assert_eq!(row["lastLogAt"], row["lastRead"]);
        assert_eq!(row["lastEvent"], 0);
        j.cursor = c
            .query_row("SELECT cursor FROM security_watch", [], |r| r.get(0))
            .unwrap();
        save(&mut c, &j, Ok(report(0))).unwrap();
        assert_eq!(watch_rows(&c).unwrap()[0]["lastLogAt"], row["lastLogAt"]);
        assert_eq!(count(&c, "SELECT count(*) FROM security_incident"), 0);
    }

    #[test]
    fn missing_transport_timeout_and_log_errors_never_send() {
        let (mut c, mut j) = fixture();
        for error in [
            "ops_ssh_waiting",
            "OPS 未收到 SSH 执行结果，服务器状态未确认",
            "日志不可读",
            "需要远端 Python 3.8+",
        ] {
            assert!(save(&mut c, &j, Err(anyhow::anyhow!(error))).unwrap());
            j = scheduled(&c).unwrap().pop().unwrap();
            assert_eq!(j.issue, error);
            assert_eq!(j.last_read, 1);
            assert_eq!(j.cursor, "{}");
            assert!(!save(&mut c, &j, Err(anyhow::anyhow!(error))).unwrap());
        }
        assert_eq!(count(&c, "SELECT count(*) FROM security_incident"), 0);
        assert_eq!(count(&c, "SELECT count(*) FROM notify_job"), 0);
        assert_eq!(count(&c, "SELECT count(*) FROM security_outbox"), 0);
    }

    #[test]
    fn reconnect_after_sleep_keeps_real_failed_logins_but_does_not_send_for_backlog() {
        let (mut c, j) = fixture();
        let report = json!({"events":[["ssh_failure","192.0.2.3","direct","","","",1700000000,5]],
            "cursor":{"inode":"a","offset":50},"gap":"backlog"});
        save(&mut c, &j, Ok(report)).unwrap();
        assert_eq!(count(&c, "SELECT count(*) FROM security_incident"), 1);
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM notify_job n JOIN security_incident i ON i.id=n.event
            WHERE i.signal='ssh_failure' AND n.phase='P2' AND n.status='queued'"
            ),
            1
        );
    }

    #[test]
    fn old_disconnect_and_recovery_are_cancelled_without_affecting_automation_or_history() {
        let (mut c, j) = fixture();
        record(
            &c,
            &j,
            health("collection_disconnected", AppDb::now()),
            AppDb::now(),
        )
        .unwrap();
        c.execute_batch(
            "INSERT INTO security_outbox(id,incident_id,phase,state,destination,next_at)
                SELECT 'old',id,'recovered','queued','a',0 FROM security_incident;
             INSERT INTO notify_job(id,owner,event,phase,channel,label,status,summary,due,updated,dedup)
                VALUES ('auto','automation','task','Automation success','a','test','queued','',0,0,'task');
             INSERT INTO security_outbox(id,incident_id,phase,state,destination,next_at)
                SELECT 'sent',id,'P2','accepted','a',0 FROM security_incident;"
        ).unwrap();
        assert_eq!(
            count(&c, "SELECT count(*) FROM notify_job WHERE status='queued'"),
            2
        );
        cancel_legacy_disconnects(&c).unwrap();
        save(
            &mut c,
            &j,
            Ok(json!({"events":[],"cursor":{"inode":"a","offset":8}})),
        )
        .unwrap();
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM security_incident WHERE status='recovered' AND ai_state=''"
            ),
            1
        );
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM notify_job WHERE owner='w' AND status!='cancelled'"
            ),
            0
        );
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM security_outbox WHERE state='cancelled' AND id='old'"
            ),
            1
        );
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM security_outbox WHERE state='accepted'"
            ),
            1
        );
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM notify_job WHERE status='queued' AND owner='automation'"
            ),
            1
        );
    }

    #[test]
    fn late_failure_cannot_replace_newer_poll_state() {
        let (mut c, j) = fixture();
        c.execute("UPDATE security_watch SET last_attempt=2", [])
            .unwrap();
        assert!(!save(&mut c, &j, Err(anyhow::anyhow!("ops_ssh_waiting"))).unwrap());
        assert_eq!(
            count(&c, "SELECT count(*) FROM security_watch WHERE issue!=''"),
            0
        );
    }

    #[test]
    fn service_probes_reject_noncanonical_targets_and_preserve_confirmed_failures() {
        assert!(validate_target("systemd", "systemd:sshd.service"));
        assert!(validate_target("docker", "docker:web-1"));
        assert!(validate_target("kubernetes", "kubernetes:prod"));
        assert!(!validate_target("kubernetes", "kubernetes:--help"));
        assert!(!validate_target("docker", "docker:web; echo"));
        assert!(!validate_target("systemd", "systemd:../other.service"));
        assert!(!validate_target("nginx", "systemd:nginx.service"));
        let (mut c, mut j) = fixture();
        c.execute(
            "UPDATE security_watch SET source='docker',path='docker:*'",
            [],
        )
        .unwrap();
        j.source = "docker".into();
        let report = json!({"cursor":{"inode":"docker","offset":0},"events":[["container_unhealthy","","unverified","front-web","unhealthy","",1700000000,1],["container_unhealthy","","unverified","other","unhealthy","",1700000000,1]]});
        save(&mut c, &j, Ok(report)).unwrap();
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM notify_job WHERE phase='P2' AND status='queued'"
            ),
            1
        );
        let j = scheduled(&c).unwrap().pop().unwrap();
        save(&mut c, &j, Err(anyhow::anyhow!("ops_ssh_waiting"))).unwrap();
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM security_incident WHERE status='open'"
            ),
            2
        );
        assert_eq!(
            count(&c, "SELECT count(*) FROM notify_job WHERE status='merged'"),
            1
        );
        let j = scheduled(&c).unwrap().pop().unwrap();
        save(
            &mut c,
            &j,
            Ok(json!({"cursor":{"inode":"docker","offset":0,"seen":[]},"events":[],"comparable":false})),
        )
        .unwrap();
        let j = scheduled(&c).unwrap().pop().unwrap();
        save(&mut c, &j, Ok(json!({"cursor":{"inode":"docker","offset":0,"seen":["container_unhealthy/other"]},"events":[],"comparable":true}))).unwrap();
        assert_eq!(
            count(
                &c,
                "SELECT count(*) FROM security_incident WHERE status='recovered'"
            ),
            1
        );
    }
}
