//! Saved database targets use a separate namespace and never enter SSH log collection.
use super::*;
use crate::database::{
    capability::DriverFamily, driver, engine_registry, profiles, DatabaseProfile,
};
use sha2::{Digest, Sha256};
mod catalog;
mod connection;
mod observations;
mod probe;
#[cfg(test)]
mod tests;
use catalog::{catalog, Metric, Rules, Values};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DatabaseWatchInput {
    profile_id: String,
    binding: String,
    rules: Rules,
    watch_id: Option<String>,
    revision: Option<String>,
    ai: bool,
    channels: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Point {
    pub at: i64,
    pub values: Values,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    reasons: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    clients: Vec<observations::Client>,
    unresolved: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    slow_counter: Option<f64>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    counters: std::collections::BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    hot: Vec<observations::Hot>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct History {
    profile_id: String,
    binding: String,
    name: String,
    engine: String,
    metrics: Vec<Metric>,
    pub history: Vec<Point>,
    pub checked: usize,
    pub faults: usize,
    #[serde(default)]
    pub failed_at: i64,
}

fn binding(c: &Connection, p: &DatabaseProfile) -> Result<String> {
    let ssh = p
        .ssh_server_id
        .as_deref()
        .map(|id| identity(c, id))
        .transpose()?;
    let bytes = serde_json::to_vec(&(p, ssh))?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn bound(c: &Connection, id: &str, expected: &str) -> Result<DatabaseProfile> {
    let p = profiles::get_profile(c, id)?.context("数据库连接已删除")?;
    ensure!(
        binding(c, &p).ok().as_deref() == Some(expected),
        "连接配置已变更，请重新核对并保存值守"
    );
    Ok(p)
}

fn describe(p: &DatabaseProfile) -> Result<(&'static str, Vec<Metric>)> {
    let d = engine_registry::require_implemented(&p.engine).map_err(connection::failure)?;
    ensure!(
        matches!(
            d.family,
            DriverFamily::MySql
                | DriverFamily::Postgres
                | DriverFamily::Redis
                | DriverFamily::Sqlite
        ),
        "不支持此引擎"
    );
    Ok((d.product, catalog(d.family)))
}

fn targets(c: &Connection) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    for p in profiles::list_profiles(c)? {
        let Ok((engine, metrics)) = describe(&p) else {
            continue;
        };
        let endpoint = if p.engine == "sqlite" {
            p.engine_options.path.clone().unwrap_or_default()
        } else {
            format!(
                "{}:{} / {}",
                p.host,
                p.port,
                p.default_database.as_deref().unwrap_or("—")
            )
        };
        items.push(
            json!({"profileId":p.id,"name":p.name,"engine":engine,"endpoint":endpoint,
            "binding":binding(c,&p).ok(),"metrics":metrics}),
        );
    }
    Ok(items)
}

#[tauri::command]
pub fn security_database_targets(state: State<'_, AppState>) -> Result<Vec<Value>, String> {
    ipc(state.db.open().and_then(|c| targets(&c)))
}

fn selected(mut metrics: Vec<Metric>, rules: &Rules) -> Result<Vec<Metric>> {
    ensure!(rules.contains_key("latency"), "必须检查数据库连接");
    metrics.retain(|m| rules.contains_key(&m.key));
    ensure!(metrics.len() == rules.len(), "检查项与数据库类型不匹配");
    for m in &mut metrics {
        m.limit = rules[&m.key];
        if let Some(x) = m.limit {
            ensure!(
                x > 0.0 && x <= 1e12 && (m.unit != "bool" || x == 1.0),
                "告警阈值无效"
            );
        }
    }
    Ok(metrics)
}

enum Origin<'a> {
    Interactive(Option<&'a tauri::ipc::Channel<u8>>),
    Scheduled { watch: &'a str, revision: &'a str },
}

async fn sample(
    state: &AppState,
    id: &str,
    expected: &str,
    rules: &Rules,
    origin: Origin<'_>,
) -> Result<Point> {
    connection::retry(Duration::from_secs(1), |attempt| {
        let origin = &origin;
        async move {
            let plan = {
                let c = state.db.open()?;
                if let Origin::Scheduled { watch, revision } = origin {
                    let current: bool = c.query_row(
                        "SELECT EXISTS(SELECT 1 FROM security_watch WHERE id=?1 AND revision=?2
                         AND enabled=1 AND source='database' AND binding=?3)",
                        params![watch, revision, expected],
                        |row| row.get(0),
                    )?;
                    ensure!(current, "值守已暂停或已变更");
                }
                let p = bound(&c, id, expected)?;
                selected(describe(&p)?.1, rules)?;
                driver::plan_from_profile(&c, &p, None).map_err(connection::failure)?
            };
            if let Origin::Interactive(Some(channel)) = origin {
                let _ = channel.send(attempt);
            }
            let network = plan.profile.engine != "sqlite";
            let timeout = Duration::from_millis(
                plan.profile
                    .connect_timeout_ms
                    .saturating_add(plan.profile.query_timeout_ms)
                    .clamp(1000, 15000),
            );
            tokio::time::timeout(timeout, probe::read(&state.database.tunnels, plan, rules))
                .await
                .map_err(|_| connection::timeout(network))?
        }
    })
    .await
}

fn validate_watch(c: &Connection, w: &DatabaseWatchInput) -> Result<String> {
    let server = format!("db:{}", w.profile_id);
    let current = c
        .query_row(
            "SELECT id,revision FROM security_watch WHERE server_id=?1 AND source='database'",
            [&server],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    match (&w.watch_id, &w.revision, current) {
        (None, None, None) => {}
        (Some(id), Some(rev), Some((ref i, ref r))) if id == i && rev == r => {}
        _ => anyhow::bail!("值守已存在或已变更，请刷新后在任务中编辑"),
    }
    if !w.channels.is_empty() {
        notify::validate_routes(c, &w.channels)?;
    }
    if w.ai {
        ai::binding(c)
    } else {
        Ok(String::new())
    }
}

fn persist(
    c: &mut Connection,
    w: &DatabaseWatchInput,
    mut point: Point,
    model: &str,
) -> Result<Value> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let p = bound(&tx, &w.profile_id, &w.binding)?;
    let (engine, metrics) = describe(&p)?;
    let metrics = selected(metrics, &w.rules)?;
    ensure!(
        validate_watch(&tx, w)? == model,
        "模型配置已变更，请重新确认"
    );
    let mut id = w.watch_id.clone().unwrap_or_else(uid);
    let now = AppDb::now();
    let server = format!("db:{}", p.id);
    // Keep the trend across pauses and notification edits, but never compare
    // measurements across profiles or apply a new rule to an older reading.
    let mut points = Vec::new();
    if w.watch_id.is_some() {
        let cursor: String = tx.query_row(
            "SELECT cursor FROM security_watch WHERE id=?1",
            [&id],
            |r| r.get(0),
        )?;
        let old: History = serde_json::from_str(&cursor)?;
        mail::cancel(&tx, &id)?;
        tx.execute("UPDATE security_incident SET ai_state='' WHERE watch_id=?1 AND ai_state IN ('queued','running')",[&id])?;
        if old.binding != w.binding {
            // Keep previous incidents in the archive, never recover them from the new target.
            tx.execute("DELETE FROM security_watch WHERE id=?1", [&id])?;
            id = uid();
        }
        if old.binding == w.binding
            && old
                .metrics
                .iter()
                .map(|m| (m.key.clone(), m.limit))
                .collect::<Rules>()
                == w.rules
        {
            points = old.history;
            if points.len() >= 20 {
                points.remove(0);
            }
        }
    }
    point.at = now;
    point.compare(points.last_mut(), false);
    points.push(point);
    let history = History {
        profile_id: p.id,
        binding: w.binding.clone(),
        name: p.name,
        engine: engine.into(),
        metrics,
        checked: points.last().map_or(0, |p| p.values.len()),
        failed_at: 0,
        faults: tx.query_row(
            "SELECT count(*) FROM security_incident WHERE watch_id=?1 AND status IN ('open','ack')",
            [&id],
            |r| r.get(0),
        )?,
        history: points,
    };
    tx.execute("INSERT INTO security_watch(id,server_id,binding,source,path,enabled,threshold,ai,mail,revision,cursor,last_read,last_attempt,channels)
        VALUES(?1,?2,?3,'database','database',1,2,?4,?5,?6,?7,?8,?8,?9)
        ON CONFLICT(id) DO UPDATE SET binding=excluded.binding,enabled=1,ai=excluded.ai,mail=excluded.mail,revision=excluded.revision,
        cursor=excluded.cursor,last_read=excluded.last_read,last_attempt=excluded.last_attempt,issue='',channels=excluded.channels",
        params![id,server,w.binding,model,if w.channels.is_empty(){0}else{2},uid(),serde_json::to_string(&history)?,now,serde_json::to_string(&w.channels)?])?;
    audit(&tx, &server, "database_watch", &id)?;
    tx.commit()?;
    Ok(json!({"id":id}))
}

async fn watch_database(
    state: &AppState,
    w: DatabaseWatchInput,
    once: bool,
    on_attempt: Option<&tauri::ipc::Channel<u8>>,
) -> Result<Value> {
    let model = if once {
        String::new()
    } else {
        validate_watch(&state.db.open()?, &w)?
    };
    let mut point = sample(
        state,
        &w.profile_id,
        &w.binding,
        &w.rules,
        Origin::Interactive(on_attempt),
    )
    .await?;
    let mut c = state.db.open()?;
    if once {
        bound(&c, &w.profile_id, &w.binding)?;
        point.at = AppDb::now();
        return Ok(json!(point));
    }
    persist(&mut c, &w, point, &model)
}

#[tauri::command]
pub async fn security_database_watch(
    state: State<'_, AppState>,
    input: DatabaseWatchInput,
    once: bool,
    on_attempt: tauri::ipc::Channel<u8>,
) -> Result<Value, String> {
    ipc(watch_database(&state, input, once, Some(&on_attempt)).await)
}

pub(super) async fn poll(
    state: &AppState,
    server: &str,
    expected: &str,
    cursor: &str,
    watch: &str,
    revision: &str,
) -> Result<Value> {
    let h: History = serde_json::from_str(cursor)?;
    ensure!(
        server == format!("db:{}", h.profile_id) && expected == h.binding,
        "数据库目标不一致"
    );
    let rules = h.metrics.iter().map(|m| (m.key.clone(), m.limit)).collect();
    Ok(json!(
        sample(
            state,
            &h.profile_id,
            expected,
            &rules,
            Origin::Scheduled { watch, revision }
        )
        .await?
    ))
}

impl History {
    pub fn verify(&self, c: &Connection) -> Result<()> {
        bound(c, &self.profile_id, &self.binding).map(|_| ())
    }

    // Missing metrics, a failed poll or a long sleep break the two-reading window.
    pub fn update(&mut self, mut point: Point, continuous: bool) -> Vec<(String, Option<String>)> {
        point.compare(self.history.last_mut(), continuous);
        let mut changes = vec![];
        self.checked = point.values.len();
        if let Some(prev) = self
            .history
            .last()
            .filter(|p| continuous && (1..=105000).contains(&(point.at - p.at)))
        {
            for m in &self.metrics {
                let (Some(limit), Some(&before), Some(&value)) =
                    (m.limit, prev.values.get(&m.key), point.values.get(&m.key))
                else {
                    continue;
                };
                if value >= limit && before >= limit {
                    let u = if m.unit == "bool" {
                        ""
                    } else {
                        m.unit.as_str()
                    };
                    changes.push((m.title.clone(), Some(format!("{value:.3}{u} ≥ {limit}{u}"))));
                } else if value < limit && before < limit {
                    changes.push((m.title.clone(), None));
                }
            }
        }
        self.history.push(point);
        if self.history.len() > 20 {
            self.history.remove(0);
        }
        changes
    }
}
