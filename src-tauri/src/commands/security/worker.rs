use super::*;
use std::net::IpAddr;
use std::sync::Arc;
use tauri::Emitter;

const COLLECT: &str = include_str!("../../../../scripts/security/openresty/collect.py");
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

fn scheduled(c: &Connection) -> Result<Vec<Job>> {
    let now = AppDb::now();
    let mut stmt = c.prepare(
        "SELECT id,server_id,binding,revision,source,path,cursor,threshold,mail,ai!='',last_read
        FROM security_watch WHERE enabled=1 AND last_attempt<?1 ORDER BY last_attempt LIMIT 12",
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
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(jobs)
}

async fn read(state: &AppState, j: &Job) -> Result<Value> {
    let sid = {
        let c = state.db.open()?;
        ensure!(
            identity(&c, &j.server)? == j.binding,
            "服务器配置已变化，请重新授权"
        );
        session(&c, &j.server)?
    };
    ensure!(state.ssh.is_connected(&sid).await, "SSH 连接已断开");
    let cursor: Value = serde_json::from_str(&j.cursor)?;
    remote(
        state,
        &sid,
        COLLECT,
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
    let health = signal.starts_with("collection_");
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
        || signal == "waf_suspected"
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

fn save(state: &AppState, j: &Job, report: Result<Value>) -> Result<bool> {
    let mut c = state.db.open()?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let current:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM security_watch WHERE id=?1 AND revision=?2 AND enabled=1 AND cursor=?3)",
        params![j.id,j.revision,j.cursor],|r|r.get(0))?;
    if !current {
        return Ok(false);
    }
    let now = AppDb::now();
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
        Ok((r, events)) => {
            let gap = r["gap"].as_str().unwrap_or("");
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
            let mut degraded = !issue.is_empty();
            for event in events {
                if event.0.starts_with("collection_") {
                    degraded = true;
                }
                notify |= record(&tx, j, event, now)?;
            }
            if invalid > 0 || !gap.is_empty() {
                notify |= record(&tx, j, health("collection_gap", now), now)?;
            }
            if !degraded {
                let restored = {
                    let mut s=tx.prepare("SELECT id FROM security_incident WHERE watch_id=?1 AND signal='collection_disconnected'
                        AND status IN ('open','ack') AND last_seen<?2")?;
                    let ids = s
                        .query_map(params![j.id, now - 45000], |r| r.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    ids
                };
                for id in restored {
                    tx.execute(
                        "UPDATE security_incident SET status='recovered' WHERE id=?1",
                        [&id],
                    )?;
                    if j.mail >= 2 {
                        notify::incident(&tx, &id, "recovered")?;
                    }
                    notify = true;
                }
            }
            tx.execute("UPDATE security_watch SET last_read=?2,cursor=?3,issue=?4,last_event=CASE WHEN ?5 THEN ?2 ELSE last_event END WHERE id=?1",
                params![j.id,now,r["cursor"].to_string(),issue,found])?;
        }
        Err(e) => {
            tx.execute(
                "UPDATE security_watch SET issue=?2 WHERE id=?1",
                params![j.id, e.to_string()],
            )?;
            if now - j.last_read >= 120000 {
                notify |= record(&tx, j, health("collection_disconnected", now), now)?;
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

pub fn start_security_workers(state: AppState, app: AppHandle) {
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
            for job in jobs {
                if !occupied.insert(job.server.clone()) {
                    continue;
                }
                let Ok(permit) = gate.clone().try_acquire_owned() else {
                    break;
                };
                let Ok(c) = state.db.open() else { break };
                if c.execute("UPDATE security_watch SET last_attempt=?2 WHERE id=?1 AND revision=?3 AND enabled=1",
                    params![job.id,now,job.revision]).ok()!=Some(1){continue}
                let state = state.clone();
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _permit = permit;
                    let report = read(&state, &job).await;
                    match save(&state, &job, report) {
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
