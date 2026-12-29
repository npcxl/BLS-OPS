//! Short-lived, explicit database connections. No DSN with an embedded password is stored.
use super::Table;
use anyhow::{bail, ensure, Context, Result};
use futures_util::TryStreamExt;
use std::{net::IpAddr, time::Duration};

#[derive(
    PartialEq, Eq, Copy, Clone, Default, Hash, Debug, serde::Serialize, serde::Deserialize,
)]
pub(super) enum Engine {
    #[default]
    SQLite,
    MySQL,
    Postgres,
    Redis,
}
impl Engine {
    pub fn label(self) -> &'static str {
        match self {
            Self::SQLite => "SQLite",
            Self::MySQL => "MySQL",
            Self::Postgres => "PostgreSQL",
            Self::Redis => "Redis",
        }
    }
    pub fn sample(self) -> &'static str {
        match self {
            Self::SQLite => "SELECT name, type FROM sqlite_schema ORDER BY name;",
            Self::MySQL => "SELECT DATABASE() AS db, VERSION() AS version;",
            Self::Postgres => "SELECT current_database(), version();",
            Self::Redis => "PING",
        }
    }
}
pub(super) struct Request {
    pub kind: Engine,
    pub host: String,
    pub port: u16,
    pub db: String,
    pub user: String,
    pub password: String,
    pub query: String,
}
fn statement(input: &str) -> Result<&str> {
    check_statement(input, false)
}

// EXPLAIN ANALYZE executes the statement. Accept no options, procedures,
// multiple statements or writes, even in a model-generated suggestion.
pub(super) fn check_statement(input: &str, sqlite: bool) -> Result<&str> {
    let text = input.trim();
    let text = text.strip_suffix(';').unwrap_or(text).trim();
    ensure!(
        !text.contains(';') && !text.contains("/*") && !text.contains("--") && !text.contains('\0'),
        "只支持一条不含注释的查询"
    );
    let mut words = text.split_whitespace();
    let first = words.next().unwrap_or("").to_ascii_lowercase();
    match first.as_str() {
        "select" => {}
        "show" if !sqlite => {}
        "explain" => {
            let mut next = words.next().unwrap_or_default();
            if sqlite && next.eq_ignore_ascii_case("query") {
                ensure!(
                    words.next().is_some_and(|s| s.eq_ignore_ascii_case("plan")),
                    "仅允许 EXPLAIN QUERY PLAN SELECT"
                );
                next = words.next().unwrap_or_default();
            }
            ensure!(
                next.eq_ignore_ascii_case("select"),
                "仅可查看 SELECT 的执行计划，不支持 ANALYZE 或其他参数"
            );
        }
        _ => bail!("仅支持单条只读 SELECT、SHOW 或 EXPLAIN SELECT"),
    }
    let lower = text.to_ascii_lowercase();
    ensure!(
        !lower
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|s| matches!(
                s,
                "outfile" | "dumpfile" | "load_file" | "into" | "for" | "get_lock" | "release_lock"
            )),
        "不支持导出文件、读取文件、锁定或写入结果"
    );
    if first == "explain" {
        ensure!(
            !lower
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|w| matches!(
                    w,
                    "analyze"
                        | "analyse"
                        | "insert"
                        | "update"
                        | "delete"
                        | "drop"
                        | "alter"
                        | "create"
                        | "truncate"
                        | "call"
                        | "copy"
                        | "merge"
                        | "replace"
                        | "lock"
                        | "execute"
                        | "prepare"
                        | "nextval"
                        | "setval"
                )),
            "执行计划仅允许无写入操作的 SELECT"
        );
    }
    Ok(text)
}
pub(super) fn is_plan(input: &str) -> bool {
    input
        .split_whitespace()
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("explain"))
}
pub(super) fn explain(kind: Engine, input: &str) -> Result<String> {
    ensure!(kind != Engine::Redis, "Redis 不支持 SQL 执行计划");
    let query = check_statement(input, kind == Engine::SQLite)?;
    if is_plan(query) {
        return Ok(query.to_owned());
    }
    let prefix = if kind == Engine::SQLite {
        "EXPLAIN QUERY PLAN"
    } else {
        "EXPLAIN"
    };
    let sql = format!("{prefix} {query}");
    check_statement(&sql, kind == Engine::SQLite)?;
    Ok(sql)
}
fn redis_command(text: &str) -> Result<redis::Cmd> {
    let mut words = text.split_whitespace();
    let op = words.next().unwrap_or("").to_ascii_uppercase();
    let args = words.collect::<Vec<_>>();
    ensure!(
        match op.as_str() {
            "PING" | "DBSIZE" | "TIME" => args.is_empty(),
            "TYPE" | "TTL" | "PTTL" | "STRLEN" | "LLEN" | "HLEN" | "SCARD" | "ZCARD" | "EXISTS" =>
                args.len() == 1,
            "INFO" => args.len() <= 1,
            "SCAN" =>
                args.len() == 3
                    && args[0].parse::<u64>().is_ok()
                    && args[1].eq_ignore_ascii_case("COUNT")
                    && args[2] == "50",
            "GETRANGE" =>
                args.len() == 3 && args[1] == "0" && args[2].parse::<u16>().is_ok_and(|n| n <= 4095),
            _ => false,
        },
        "支持 PING、TIME、DBSIZE、INFO、TYPE、EXISTS、TTL、PTTL、长度命令和 GETRANGE key 0 4095"
    );
    let mut cmd = redis::cmd(&op);
    cmd.arg(args);
    Ok(cmd)
}
fn bounded(t: &mut Table, bytes: &mut usize, data: impl Iterator<Item = String>) -> bool {
    let mut row = vec![];
    for value in data {
        if row.len() >= 128 || *bytes >= 2_000_000 || t.rows.len() >= 500 {
            t.partial = true;
            return false;
        }
        let text = if value.len() > 4096 {
            t.partial = true;
            format!("{}…", value.chars().take(1024).collect::<String>())
        } else {
            value
        };
        *bytes += text.len() + 16;
        row.push(text);
    }
    t.rows.push(row);
    true
}
impl Request {
    pub fn validate_address(&self) -> Result<()> {
        ensure!(
            !self.host.is_empty()
                && !self.host.contains(['/', '@', '\\', '?', '#'])
                && self.port != 0,
            "请填写主机和端口"
        );
        ensure!(
            !self.host.chars().any(char::is_whitespace) && !self.host.chars().any(char::is_control),
            "请填写主机名或 IP"
        );
        Ok(())
    }
    pub async fn run(self) -> Result<Table> {
        self.validate_address()?;
        let tls = !self.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        let result = tokio::time::timeout(Duration::from_secs(20), async {
            match self.kind {
                Engine::MySQL => self.mysql(tls).await,
                Engine::Postgres => self.postgres(tls).await,
                Engine::Redis => self.redis(tls).await,
                Engine::SQLite => bail!("请使用本机文件入口"),
            }
        })
        .await
        .context("数据库连接或查询超时")?;
        result.map_err(|e| {
            let mut msg = format!("{e:#}");
            if !self.password.is_empty() {
                msg = msg.replace(&self.password, "••••");
            }
            anyhow::anyhow!("{}", rust_ops_common::redact::redact_str(&msg))
        })
    }
    async fn mysql(&self, tls: bool) -> Result<Table> {
        use mysql_async::{prelude::Queryable, Conn, OptsBuilder, SslOpts, Value};
        let sql = statement(&self.query)?;
        let opts = OptsBuilder::default()
            .ip_or_hostname(&self.host)
            .tcp_port(self.port)
            .prefer_socket(false)
            .user(Some(&self.user))
            .pass(Some(&self.password))
            .db_name((!self.db.is_empty()).then_some(&self.db))
            .ssl_opts(tls.then(SslOpts::default));
        let mut conn = Conn::new(opts).await.context("MySQL 连接失败")?;
        conn.query_drop("START TRANSACTION READ ONLY").await?;
        let mut cursor = conn.query_iter(sql).await?;
        let mut table = Table {
            plan: is_plan(sql),
            ..Default::default()
        };
        ensure!(cursor.columns_ref().len() <= 128, "请选择不超过 128 列");
        table.headers = cursor
            .columns_ref()
            .iter()
            .map(|c| c.name_str().into_owned())
            .collect();
        let mut bytes = 0;
        while let Some(row) = cursor.next().await? {
            let cells = row.unwrap().into_iter().map(|v| match v {
                Value::NULL => "NULL".to_owned(),
                Value::Bytes(b) => String::from_utf8(b).unwrap_or_else(|_| "〈二进制〉".into()),
                v => v.as_sql(false),
            });
            if !bounded(&mut table, &mut bytes, cells) {
                break;
            }
        }
        // Never commit an interactive query. Dropping this dedicated connection rolls back.
        Ok(table)
    }
    async fn postgres(&self, tls: bool) -> Result<Table> {
        use tokio_postgres::{config::SslMode, Config, SimpleQueryMessage};
        let sql = statement(&self.query)?;
        let mut cfg = Config::new();
        cfg.host(&self.host)
            .port(self.port)
            .user(&self.user)
            .password(&self.password)
            .ssl_mode(if tls {
                SslMode::Require
            } else {
                SslMode::Disable
            });
        if !self.db.is_empty() {
            cfg.dbname(&self.db);
        }
        let connector =
            postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new()?);
        let (conn, io) = cfg
            .connect(connector)
            .await
            .context("PostgreSQL 连接失败")?;
        tokio::spawn(async move {
            let _ = io.await;
        });
        conn.batch_execute("BEGIN READ ONLY; SET LOCAL statement_timeout = '15s'")
            .await?;
        let mut table = Table {
            plan: is_plan(sql),
            ..Default::default()
        };
        let mut bytes = 0;
        let mut cursor = Box::pin(conn.simple_query_raw(sql).await?);
        while let Some(msg) = cursor.try_next().await? {
            match msg {
                SimpleQueryMessage::RowDescription(cols) => {
                    ensure!(cols.len() <= 128, "请选择不超过 128 列");
                    table.headers = cols.iter().map(|c| c.name().to_owned()).collect();
                }
                SimpleQueryMessage::Row(row) => {
                    if !bounded(
                        &mut table,
                        &mut bytes,
                        (0..row.len()).map(|i| row.get(i).unwrap_or("NULL").to_owned()),
                    ) {
                        break;
                    }
                }
                _ => {}
            }
        }
        Ok(table)
    }
    async fn redis(&self, tls: bool) -> Result<Table> {
        use redis::{Client, ConnectionAddr, ConnectionInfo, RedisConnectionInfo};
        let cmd = redis_command(&self.query)?;
        let info = ConnectionInfo {
            addr: if tls {
                ConnectionAddr::TcpTls {
                    host: self.host.clone(),
                    port: self.port,
                    insecure: false,
                    tls_params: None,
                }
            } else {
                ConnectionAddr::Tcp(self.host.clone(), self.port)
            },
            redis: RedisConnectionInfo {
                db: if self.db.is_empty() {
                    0
                } else {
                    self.db
                        .parse::<u16>()
                        .context("请填写 Redis 库编号")?
                        .into()
                },
                username: (!self.user.is_empty()).then(|| self.user.clone()),
                password: (!self.password.is_empty()).then(|| self.password.clone()),
                ..Default::default()
            },
        };
        let mut conn = Client::open(info)?
            .get_multiplexed_async_connection()
            .await
            .context("Redis 连接失败")?;
        if self
            .query
            .split_whitespace()
            .next()
            .is_some_and(|op| op.eq_ignore_ascii_case("SCAN"))
        {
            let (cursor, keys): (u64, Vec<Vec<u8>>) = cmd.query_async(&mut conn).await?;
            let mut table = Table {
                headers: vec!["Key".into()],
                cursor: (cursor != 0).then_some(cursor),
                ..Default::default()
            };
            let mut bytes = 0;
            for key in keys {
                let Ok(key) = String::from_utf8(key) else {
                    table.partial = true;
                    continue;
                };
                if key.is_empty()
                    || key.len() > 4096
                    || key.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    table.partial = true;
                    continue;
                }
                if !bounded(&mut table, &mut bytes, std::iter::once(key)) {
                    break;
                }
            }
            return Ok(table);
        }
        let value: redis::Value = cmd.query_async(&mut conn).await?;
        let text = match value {
            redis::Value::BulkString(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            redis::Value::SimpleString(s) => s,
            redis::Value::Int(i) => i.to_string(),
            redis::Value::Okay => "OK".into(),
            redis::Value::Nil => "(nil)".into(),
            v => format!("{v:?}"),
        };
        let mut result = Table {
            headers: vec!["Redis".into()],
            ..Default::default()
        };
        let mut bytes = 0;
        for line in text.lines() {
            if !bounded(&mut result, &mut bytes, std::iter::once(line.to_owned())) {
                break;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statements_are_constrained() {
        for s in [
            "DELETE FROM x",
            "SELECT 1; DROP TABLE x",
            "SELECT 1 INTO OUTFILE 'test'",
            "SELECT 1 /*! table */",
        ] {
            assert!(statement(s).is_err())
        }
        assert_eq!(statement("select now();").unwrap(), "select now()");
        assert!(redis_command("DEL demo").is_err());
        assert!(redis_command("GETRANGE data 0 -1").is_err());
        assert!(redis_command("TTL demo").is_ok());
        assert!(redis_command("SCAN 82 COUNT 50").is_ok());
        assert!(redis_command("SCAN 0 COUNT 500000").is_err());
        assert!(redis_command("SCAN 0 MATCH *").is_err());
    }
    #[test]
    fn explain_is_plan_only_and_dialect_bound() {
        assert_eq!(
            explain(Engine::SQLite, " SELECT 1; ").unwrap(),
            "EXPLAIN QUERY PLAN SELECT 1"
        );
        assert_eq!(
            explain(Engine::Postgres, "select 1;").unwrap(),
            "EXPLAIN select 1"
        );
        assert!(statement("eXpLaIn\tSeLeCt 1").is_ok());
        assert!(statement("explain query plan select 1").is_err());
        assert!(explain(Engine::Redis, "select 1").is_err());
        for stmt in [
            "show tables",
            "explain analyze select 1",
            "explain (analyze false) select 1",
            "explain delete from x",
            "explain select * into x from y",
            "select 1; update t set v=1",
            "explain select /*test*/ 1",
            "select * from t for update",
            "explain select nextval('s')",
            "explain query plan analyze select 1",
        ] {
            for engine in [Engine::SQLite, Engine::MySQL, Engine::Postgres] {
                assert!(explain(engine, stmt).is_err(), "{stmt}");
            }
        }
    }
    #[test]
    fn result_bounds() {
        let mut r = Table::default();
        let mut size = 0;
        for _ in 0..502 {
            bounded(&mut r, &mut size, std::iter::once("x".to_owned()));
        }
        assert_eq!(r.rows.len(), 500);
        assert!(r.partial);
    }
}
