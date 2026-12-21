//! Dedicated read-only connections. Never accept SQL, Redis commands, table names
//! or arbitrary connection strings from the watch form.
use super::catalog::{Rules, Values};
use super::Point;
use crate::database::{
    driver::{self, EndpointPlan},
    engine_registry,
    redis_driver::RedisSession,
    runtime::ProfileRuntime,
    tunnel::TunnelRegistry,
    DbErrorInfo, DbValue,
};
use anyhow::{anyhow, ensure, Result};
use mysql_async::{prelude::Queryable, Row};
use std::time::{Duration, Instant};

const MB: f64 = 1048576.0;

use super::connection::failure;

// Optional statistics may be absent or forbidden. A lost connection,
// however, invalidates the whole sample, including its latency reading.
fn optional<T>(value: Result<T, DbErrorInfo>) -> Result<Option<T>> {
    match value {
        Ok(v) => Ok(Some(v)),
        Err(e)
            if matches!(e.stage.as_str(), "tcp" | "timeout" | "tls" | "auth")
                || matches!(e.code, Some(2006 | 2013))
                || matches!(
                    e.sql_state.as_deref(),
                    Some("08006" | "08001" | "57P01" | "57P02" | "57P03")
                ) =>
        {
            Err(failure(e))
        }
        Err(_) => Ok(None),
    }
}
#[cfg(test)]
#[test]
fn optional_counters_can_be_missing_but_network_loss_invalidates_the_reading() {
    let missing = optional::<u8>(Err(DbErrorInfo::new("permission", "denied"))).unwrap();
    assert!(missing.is_none());
    let broken = optional::<u8>(Err(DbErrorInfo::new("tcp", "连接已断开")));
    assert!(broken.is_err());
}

fn redis_optional<T>(
    point: &mut Point,
    keys: &[&str],
    value: redis::RedisResult<T>,
) -> Result<Option<T>> {
    observed(
        point,
        keys,
        value.map_err(|e| {
            if e.code() == Some("NOPERM") {
                DbErrorInfo::new("permission", "")
            } else if e.is_io_error() {
                DbErrorInfo::new("tcp", e.to_string()).retryable(true)
            } else {
                DbErrorInfo::new("query", e.to_string())
            }
        }),
    )
}
fn mysql_optional<T>(
    p: &mut Point,
    keys: &[&str],
    value: mysql_async::Result<T>,
) -> Result<Option<T>> {
    observed(p, keys, value.map_err(|e| driver::map_error(&e, "query")))
}

fn put(v: &mut Values, key: &str, x: f64) {
    if x.is_finite() && x >= 0.0 {
        v.insert(key.to_owned(), x);
    }
}
fn ratio(v: &mut Values, key: &str, a: Option<f64>, b: Option<f64>) {
    if let (Some(a), Some(b)) = (a, b) {
        if b > 0.0 {
            put(v, key, 100.0 * a / b);
        }
    }
}
fn wanted(r: &Rules, keys: &[&str]) -> bool {
    keys.iter().any(|k| r.contains_key(*k))
}
fn latency(start: Instant) -> Values {
    Values::from([("latency".into(), start.elapsed().as_secs_f64() * 1000.0)])
}

pub(super) async fn read(
    tunnels: &TunnelRegistry,
    mut plan: EndpointPlan,
    rules: &Rules,
) -> Result<Point> {
    let mut point = Point::default();
    plan.profile.read_only = true;
    let start = Instant::now();
    let values = match plan.profile.engine.as_str() {
        "sqlite" => {
            let path = plan
                .profile
                .engine_options
                .path
                .clone()
                .ok_or_else(|| anyhow!("SQLite 文件路径无效"))?;
            let rules = rules.clone();
            tokio::task::spawn_blocking(move || sqlite(&path, &rules, start))
                .await
                .map_err(|_| anyhow!("SQLite 读取失败"))??
        }
        "redis" => {
            let index = plan
                .profile
                .default_database
                .as_deref()
                .unwrap_or("0")
                .parse::<i64>()
                .unwrap_or(0);
            let session = RedisSession::open(tunnels, plan).await.map_err(failure)?;
            let mut conn = session.acquire(index).await.map_err(failure)?;
            let mut v = latency(start);
            if rules.keys().any(|key| key != "latency" && key != "slowLog") {
                if let Some(raw) = redis_optional(
                    &mut point,
                    &rules
                        .keys()
                        .filter(|k| k.as_str() != "slowLog")
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    redis::cmd("INFO").query_async::<String>(&mut conn).await,
                )? {
                    redis_stats(&mut v, &raw, index);
                    if raw.lines().any(|x| x == "maxmemory:0") {
                        point.reason(&["memPct"], "noLimit");
                    }
                    if raw.lines().any(|x| x == "role:master") {
                        point.reason(&["disconnected"], "primary");
                    }
                    if raw.lines().any(|x| x == "aof_enabled:0") {
                        v.remove("aof");
                        point.reason(&["aof"], "aofOff");
                    }
                }
            }
            if rules.contains_key("slowLog") {
                if let Some(n) = redis_optional(
                    &mut point,
                    &["slowLog"],
                    redis::cmd("SLOWLOG")
                        .arg("LEN")
                        .query_async::<u64>(&mut conn)
                        .await,
                )? {
                    put(&mut v, "slowLog", n as f64);
                }
            }
            v
        }
        "postgres" => {
            let rt = ProfileRuntime::connect(tunnels, plan)
                .await
                .map_err(failure)?;
            let conn = rt
                .postgres()
                .ok_or_else(|| anyhow!("PostgreSQL 连接未就绪"))?;
            let mut v = latency(start);
            pg_activity(conn, rules, &mut point).await?;
            for (keys, sql) in PG {
                if !wanted(rules, keys) {
                    continue;
                }
                let Some(sets) = observed(&mut point, keys, conn.simple_query(sql, 1).await)?
                else {
                    continue;
                };
                if keys.contains(&"active") && sets.first().is_none_or(|s| s.rows.is_empty()) {
                    point.reason(keys, "hiddenSessions");
                }
                if let Some(row) = sets.first().and_then(|s| s.rows.first()) {
                    for (key, cell) in keys.iter().zip(row) {
                        if let DbValue::Text { value, .. } = cell {
                            if let Ok(n) = value.parse() {
                                put(&mut v, key, n)
                            }
                        }
                    }
                }
            }
            if v.get("replicas") == Some(&0.0) {
                point.reason(&["walLag"], "noChannels");
            }
            rt.close().await;
            v
        }
        _ => mysql(tunnels, plan, rules, start, &mut point).await?,
    };
    point.values = values;
    point.finish(rules);
    Ok(point)
}

// No query text, parameters or role names. At most eight normalized IPs
// and three interval leaders are displayed. Never install extensions or
// enable instrumentation on a monitored target.
const MY_CLIENTS:&str="SELECT COALESCE(HOST,''),COUNT(*) FROM information_schema.PROCESSLIST
    WHERE ID<>CONNECTION_ID() AND USER NOT IN ('system user','event_scheduler') GROUP BY HOST LIMIT 257";
const MY_DIGESTS: &str =
    "SELECT SHA2(CONCAT_WS(':',COALESCE(SCHEMA_NAME,''),DIGEST,FIRST_SEEN),256),COUNT_STAR
    FROM performance_schema.events_statements_summary_by_digest
    WHERE DIGEST IS NOT NULL AND (DATABASE() IS NULL OR SCHEMA_NAME=DATABASE())
    ORDER BY LAST_SEEN DESC, COUNT_STAR DESC LIMIT 128";
const PG_CLIENTS: &str =
    "SELECT coalesce(host(client_addr),''),count(*) FROM pg_catalog.pg_stat_activity
    WHERE datname=current_database() AND pid<>pg_backend_pid() AND backend_type='client backend'
    GROUP BY client_addr LIMIT 257";
const PG_DIGESTS:&str="SELECT queryid::text,sum(calls)::bigint FROM public.pg_stat_statements
    WHERE dbid=(SELECT oid FROM pg_catalog.pg_database WHERE datname=current_database()) AND queryid IS NOT NULL
    GROUP BY queryid ORDER BY sum(calls) DESC LIMIT 128";

fn accept_activity(point: &mut Point, key: &str, rows: Vec<(String, u64)>, mysql: bool) {
    if key == "clientSessions" {
        point.sources(rows, mysql);
    } else {
        for (id, count) in rows {
            if !id.is_empty() {
                point.fingerprint(&id, count);
            }
        }
        if point.counters.is_empty() {
            point.reason(&[key], "noStats");
        } else {
            point.reason(&[key], "waiting");
        }
    }
}

fn observed<T>(p: &mut Point, keys: &[&str], result: Result<T, DbErrorInfo>) -> Result<Option<T>> {
    if let Err(e) = &result {
        p.problem(keys, e);
    }
    optional(result)
}

async fn pg_activity(conn: &driver::PostgresConn, rules: &Rules, p: &mut Point) -> Result<()> {
    for (key, sql, limit) in [
        ("clientSessions", PG_CLIENTS, 257),
        ("repeatRate", PG_DIGESTS, 128),
    ] {
        if !rules.contains_key(key) {
            continue;
        }
        let Some(sets) = observed(p, &[key], conn.simple_query(sql, limit).await)? else {
            continue;
        };
        let Some(set) = sets.first() else { continue };
        let rows = set
            .rows
            .iter()
            .map(|row| {
                let [DbValue::Text { value: id, .. }, DbValue::Text { value: count, .. }] =
                    row.as_slice()
                else {
                    return None;
                };
                Some((id.clone(), count.parse::<u64>().ok()?))
            })
            .collect::<Option<Vec<_>>>();
        if let Some(rows) = rows {
            accept_activity(p, key, rows, false);
        }
    }
    Ok(())
}

// No SQL text or personal data in the general metric queries.
// pg_stat_activity can hide other sessions' fields: don't report those as zero.
const PG:&[(&[&str],&str)]=&[
    (&["uptime"],"SELECT extract(epoch FROM now()-pg_postmaster_start_time())"),
    (&["connections","utilization"],"SELECT count(*),100.0*count(*)/current_setting('max_connections')::int FROM pg_stat_activity WHERE backend_type='client backend'"),
    (&["active","longest","idleTx","transaction","runningSlow"],"SELECT count(*) FILTER(WHERE state='active'),
        coalesce(max(extract(epoch FROM now()-query_start)) FILTER(WHERE state='active'),0),
        count(*) FILTER(WHERE state LIKE 'idle in transaction%'),
        coalesce(max(extract(epoch FROM now()-xact_start)),0),
        count(*) FILTER(WHERE state='active' AND now()-query_start>=interval '30 seconds')
        FROM pg_stat_activity WHERE datname=current_database() AND pid<>pg_backend_pid()
        AND backend_type='client backend' HAVING count(*)=count(state)"),
    (&["waits"],"SELECT count(*) FROM pg_locks WHERE NOT granted"),
    (&["deadlocks","commits","rollbacks","reads","writes","temp","miss"],
        "SELECT deadlocks,xact_commit,xact_rollback,tup_returned,tup_inserted+tup_updated+tup_deleted,temp_bytes/1048576.0,
         100.0*blks_read/nullif(blks_read+blks_hit,0) FROM pg_stat_database WHERE datname=current_database()"),
    (&["size"],"SELECT pg_database_size(current_database())/1048576.0"),
    (&["tables","deadTuples"],"SELECT count(*),sum(n_dead_tup) FROM pg_stat_user_tables"),
    (&["invalidIndexes"],"SELECT count(*) FROM pg_index WHERE NOT indisvalid"),
    (&["admins"],"SELECT count(*) FROM pg_roles WHERE rolsuper AND rolcanlogin"),
    (&["noTls"],"SELECT count(*) FROM pg_stat_ssl s JOIN pg_stat_activity a USING(pid) WHERE NOT ssl AND a.datname=current_database() AND a.backend_type='client backend'"),
    (&["standby"],"SELECT pg_is_in_recovery()::int"),
    (&["replicas"],"SELECT count(*) FROM pg_stat_replication"),
    (&["walLag"],"SELECT max(pg_wal_lsn_diff(pg_current_wal_lsn(),replay_lsn))/1048576.0 FROM pg_stat_replication HAVING count(*)=count(replay_lsn)"),
    (&["inactiveSlots"],"SELECT count(*) FROM pg_replication_slots WHERE NOT active"),
    (&["archiveErrors"],"SELECT failed_count FROM pg_stat_archiver"),
];

fn sqlite(path: &str, rules: &Rules, start: Instant) -> Result<Values> {
    let file = std::path::Path::new(path);
    ensure!(
        file.is_absolute() && file.is_file(),
        "SQLite 文件不存在或路径无效"
    );
    let c = rusqlite::Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| anyhow!("无法只读打开 SQLite 文件"))?;
    c.busy_timeout(Duration::from_secs(2))?;
    c.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let pages: f64 = c
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .map_err(|_| anyhow!("无法读取 SQLite 页信息"))?;
    let page: f64 = c.query_row("PRAGMA page_size", [], |r| r.get(0))?;
    let mut v = latency(start);
    put(&mut v, "size", pages * page / MB);
    put(&mut v, "page", page);
    if rules.contains_key("free") {
        ratio(
            &mut v,
            "free",
            c.query_row("PRAGMA freelist_count", [], |r| r.get(0)).ok(),
            Some(pages),
        );
    }
    for (key, kind) in [
        ("tables", "table"),
        ("indexes", "index"),
        ("views", "view"),
        ("triggers", "trigger"),
    ] {
        if rules.contains_key(key) {
            if let Ok(n) = c.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type=?1 AND name NOT GLOB 'sqlite_*'",
                [kind],
                |r| r.get(0),
            ) {
                put(&mut v, key, n)
            }
        }
    }
    for (key, sql) in [
        ("schema", "PRAGMA schema_version"),
        ("version", "PRAGMA user_version"),
    ] {
        if rules.contains_key(key) {
            if let Ok(n) = c.query_row(sql, [], |r| r.get(0)) {
                put(&mut v, key, n)
            }
        }
    }
    if wanted(rules, &["wal", "walSize"]) {
        if let Ok(mode) = c.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0)) {
            put(&mut v, "wal", if mode == "wal" { 1.0 } else { 0.0 });
        }
        match std::fs::symlink_metadata(format!("{path}-wal")) {
            Ok(m) if m.is_file() => put(&mut v, "walSize", m.len() as f64 / MB),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => put(&mut v, "walSize", 0.0),
            _ => {}
        }
    }
    Ok(v)
}

pub(super) fn redis_stats(v: &mut Values, raw: &str, index: i64) {
    let fields = raw
        .lines()
        .filter_map(|line| line.split_once(':'))
        .collect::<std::collections::HashMap<_, _>>();
    let n = |key: &str| fields.get(key).and_then(|x| x.parse::<f64>().ok());
    for (key, field) in [
        ("connections", "connected_clients"),
        ("blocked", "blocked_clients"),
        ("ops", "instantaneous_ops_per_sec"),
        ("evictions", "evicted_keys"),
        ("rejected", "rejected_connections"),
        ("uptime", "uptime_in_seconds"),
        ("denied", "acl_access_denied_auth"),
        ("replicas", "connected_slaves"),
        ("changes", "rdb_changes_since_last_save"),
        ("fragmentation", "mem_fragmentation_ratio"),
        ("input", "instantaneous_input_kbps"),
        ("output", "instantaneous_output_kbps"),
        ("errorReplies", "total_error_replies"),
    ] {
        if let Some(x) = n(field) {
            put(v, key, x)
        }
    }
    if let Some(x) = n("used_memory") {
        put(v, "memory", x / MB)
    }
    ratio(v, "memPct", n("used_memory"), n("maxmemory"));
    ratio(v, "utilization", n("connected_clients"), n("maxclients"));
    if let (Some(m), Some(h)) = (n("keyspace_misses"), n("keyspace_hits")) {
        ratio(v, "miss", Some(m), Some(m + h))
    }
    if let (Some(now), Some(saved)) = (n("server_time_usec"), n("rdb_last_save_time")) {
        put(v, "lastSave", now / 1e6 - saved)
    }
    if let Some(x) = fields
        .get(format!("db{index}").as_str())
        .and_then(|s| s.strip_prefix("keys="))
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse().ok())
    {
        put(v, "keys", x)
    }
    for (key, field, ok, bad) in [
        ("disconnected", "master_link_status", "up", "down"),
        ("rdb", "rdb_last_bgsave_status", "ok", "err"),
        ("aof", "aof_last_write_status", "ok", "err"),
    ] {
        if let Some(&value) = fields.get(field) {
            if value == ok || value == bad {
                put(v, key, if value == ok { 0.0 } else { 1.0 })
            }
        }
    }
}

async fn mysql(
    tunnels: &TunnelRegistry,
    plan: EndpointPlan,
    rules: &Rules,
    start: Instant,
    p: &mut Point,
) -> Result<Values> {
    let endpoint = driver::resolve_plan(tunnels, plan).await.map_err(failure)?;
    let product = engine_registry::mysql_product(&endpoint.profile.engine)
        .ok_or_else(|| anyhow!("不支持此引擎"))?;
    let opts = driver::build_opts(&endpoint, false).map_err(failure)?;
    let mut conn = driver::connect_once(
        opts,
        Duration::from_millis(endpoint.profile.connect_timeout_ms),
    )
    .await
    .map_err(failure)?;
    driver::apply_session_settings(&mut conn, true, product)
        .await
        .map_err(failure)?;
    let mut v = latency(start);
    for (key, sql) in [("clientSessions", MY_CLIENTS), ("repeatRate", MY_DIGESTS)] {
        if rules.contains_key(key) {
            if let Some(rows) =
                mysql_optional(p, &[key], conn.query::<(String, u64), _>(sql).await)?
            {
                accept_activity(p, key, rows, true);
            }
        }
    }
    let status_keys = &[
        "connections",
        "utilization",
        "uptime",
        "slow",
        "newSlow",
        "queries",
        "active",
        "deadlocks",
        "waits",
        "miss",
        "dirty",
        "aborted",
        "errors",
        "diskTemps",
        "inbound",
        "outbound",
    ];
    if wanted(rules, status_keys) {
        let sql="SHOW GLOBAL STATUS WHERE Variable_name IN ('Threads_connected','Threads_running','Uptime','Slow_queries','Questions','Innodb_deadlocks','Innodb_row_lock_current_waits','Innodb_buffer_pool_reads','Innodb_buffer_pool_read_requests','Innodb_buffer_pool_pages_dirty','Innodb_buffer_pool_pages_total','Aborted_connects','Access_denied_errors','Created_tmp_disk_tables','Bytes_received','Bytes_sent')";
        if let Some(rows) =
            mysql_optional(p, status_keys, conn.query::<(String, String), _>(sql).await)?
        {
            let fields = rows
                .into_iter()
                .filter_map(|(k, v)| Some((k.to_lowercase(), v.parse::<f64>().ok()?)))
                .collect::<std::collections::HashMap<_, _>>();
            let n = |k: &str| fields.get(k).copied();
            for (key, field) in [
                ("connections", "threads_connected"),
                ("active", "threads_running"),
                ("uptime", "uptime"),
                ("slow", "slow_queries"),
                ("queries", "questions"),
                ("deadlocks", "innodb_deadlocks"),
                ("waits", "innodb_row_lock_current_waits"),
                ("aborted", "aborted_connects"),
                ("errors", "access_denied_errors"),
                ("diskTemps", "created_tmp_disk_tables"),
            ] {
                if let Some(x) = n(field) {
                    put(&mut v, key, x)
                }
            }
            if rules.contains_key("newSlow") {
                p.slow_counter = n("slow_queries");
                if p.slow_counter.is_some() {
                    p.reason(&["newSlow"], "waiting");
                }
            }
            if n("access_denied_errors").is_none() {
                p.reason(&["errors"], "notExposed");
            }
            if n("innodb_buffer_pool_read_requests") == Some(0.) {
                p.reason(&["miss"], "noRequests");
            }
            if let Some(x) = n("bytes_received") {
                put(&mut v, "inbound", x / MB)
            }
            if let Some(x) = n("bytes_sent") {
                put(&mut v, "outbound", x / MB)
            }
            ratio(
                &mut v,
                "miss",
                n("innodb_buffer_pool_reads"),
                n("innodb_buffer_pool_read_requests"),
            );
            ratio(
                &mut v,
                "dirty",
                n("innodb_buffer_pool_pages_dirty"),
                n("innodb_buffer_pool_pages_total"),
            );
            if rules.contains_key("utilization") {
                let max = mysql_optional(
                    p,
                    &["utilization"],
                    conn.query_first::<u64, _>("SELECT @@GLOBAL.max_connections")
                        .await,
                )?
                .flatten();
                ratio(
                    &mut v,
                    "utilization",
                    n("threads_connected"),
                    max.map(|x| x as f64),
                );
            }
        }
    }
    for (keys,sql) in [
        (&["longest","runningSlow"][..],"SELECT COALESCE(MAX(TIME),0),COUNT(CASE WHEN TIME>=30 THEN 1 END) FROM information_schema.PROCESSLIST WHERE ID<>CONNECTION_ID() AND COMMAND IN ('Query','Execute')"),
        (&["transaction"],"SELECT COALESCE(MAX(TIMESTAMPDIFF(SECOND,trx_started,NOW())),0) FROM information_schema.innodb_trx"),
        (&["tables","size"],"SELECT COUNT(*),SUM(DATA_LENGTH+INDEX_LENGTH)/1048576 FROM information_schema.TABLES WHERE TABLE_SCHEMA=DATABASE() AND TABLE_TYPE='BASE TABLE' HAVING DATABASE() IS NOT NULL"),
        (&["admins","anonymous"],"SELECT SUM(Super_priv='Y'),SUM(User='') FROM mysql.user"),
        (&["binaryLog","readonly"],"SELECT @@GLOBAL.log_bin+0,@@GLOBAL.read_only+0")
    ]{
        if wanted(rules,keys){
            if keys.contains(&"tables") && endpoint.profile.default_database.as_deref().unwrap_or("").trim().is_empty(){
                p.reason(keys,"noDatabase");
                continue;
            }
            if let Some(Some(row))=mysql_optional(p,keys,conn.query_first::<Row,_>(sql).await)? {
                for (i,k) in keys.iter().enumerate(){
                    if let Some(Ok(x))=row.get_opt::<f64,_>(i){put(&mut v,k,x)}
                }
            }
        }
    }
    if wanted(rules, &["replicas", "lag", "broken"]) {
        let rows = match conn.query::<Row, _>("SHOW REPLICA STATUS").await {
            Err(mysql_async::Error::Server(e)) if e.code == 1064 => {
                conn.query::<Row, _>("SHOW SLAVE STATUS").await
            }
            result => result,
        };
        if let Some(rows) = mysql_optional(p, &["replicas", "lag", "broken"], rows)? {
            if rows.is_empty() {
                p.reason(&["lag", "broken"], "noChannels");
            }
            put(&mut v, "replicas", rows.len() as f64);
            let mut lag = f64::default();
            let mut known = true;
            let mut broken = 0;
            let mut running = true;
            for row in &rows {
                let value = |key: &str| row.get_opt::<String, _>(key).and_then(Result::ok);
                if let Some(n) = value("Seconds_Behind_Source")
                    .or_else(|| value("Seconds_Behind_Master"))
                    .and_then(|s| s.parse::<f64>().ok())
                {
                    lag = lag.max(n)
                } else {
                    known = false
                }
                let io = value("Replica_IO_Running").or_else(|| value("Slave_IO_Running"));
                let sql = value("Replica_SQL_Running").or_else(|| value("Slave_SQL_Running"));
                match (io, sql) {
                    (Some(a), Some(b)) => {
                        if a != "Yes" || b != "Yes" {
                            broken += 1
                        }
                    }
                    _ => running = false,
                }
            }
            if !rows.is_empty() && !known {
                p.reason(&["lag"], "lagUnavailable");
            }
            if !rows.is_empty() && known {
                put(&mut v, "lag", lag)
            }
            if !rows.is_empty() && running {
                put(&mut v, "broken", broken as f64)
            }
        }
    }
    let _ = conn.disconnect().await;
    Ok(v)
}
