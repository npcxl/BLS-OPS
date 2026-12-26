//! Redis 驱动适配层 —— 与 MySQL 的 `session`/`query` 管线**完全平行**。
//!
//! 职责边界：
//! * 这里只做"把配置变成已认证的 Redis 连接"以及键空间操作
//!   （SCAN / 读写 / TTL / PUBLISH / 订阅推流）。
//! * 不碰 SQL 会话注册表 —— Redis 没有 session/query/事务语义。
//! * 密码来自 `EndpointPlan`（Keyring 已在 plan 层解析），**绝不落日志**。
//!
//! 连接模式：
//! * `standalone` —— 支持 SSH 隧道与 TLS（组合不支持，见 TLS 说明）。
//! * `sentinel`   —— 先向哨兵节点 `SENTINEL get-master-addr-by-name` 查询
//!   master 真实地址，再按 standalone 方式连接 master。**哨兵与 master
//!   均为直连**（不经过 SSH 隧道）——隧道只能映射单个目标端口，而
//!   哨兵拓扑的节点地址是运行期发现的，二者天然冲突。
//! * `cluster`    —— `ClusterClient` 直连全部启动节点，仅 db 0
//!   （Redis Cluster 本身不支持 SELECT）。
//!
//! TLS 边界：`verify_ca` / `verify_identity` 都映射为"校验证书链"
//! （redis-rs 的 rustls 后端没有自定义 CA 文件入口），因此 `tls_ca_path`
//! 非空、或"TLS + SSH 隧道"组合都会返回明确的 config 错误 —— 宁可拒绝，
//! 不做静默降级。
//!
//! db index 语义：standalone/sentinel 用**连接级 db**（连接串里的 db），
//! 不发 `SELECT` —— 这样连接断线重连后仍落在正确的 db 上；cluster 只有 db 0。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use redis::aio::ConnectionManager;
use redis::cluster_async::ClusterConnection;
use redis::{AsyncCommands, Cmd, FromRedisValue, RedisError, Value as RedisValue};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::driver::{self, EndpointPlan};
use super::model::{
    ConnectionTestResult, DatabaseProfile, DbErrorInfo, ProfileRuntimeStatus, REDIS_MODE_CLUSTER,
    REDIS_MODE_SENTINEL, REDIS_MODE_STANDALONE, TLS_DISABLED,
};
use super::tunnel::TunnelRegistry;

/// 单次 SCAN 的键数上限（前端翻页用 cursor 续扫）。
pub const SCAN_PAGE_MAX: usize = 500;
/// 单键读值的条目上限（list/set/zset/stream 共用）：防御全量拉取拖垮 UI。
pub const READ_ITEMS_MAX: usize = 5_000;
/// Stream 单次 XRANGE 的条目上限。
pub const STREAM_READ_MAX: usize = 1_000;
/// pub/sub 订阅数上限：防止订阅面板把连接数吃爆。
pub const PUBSUB_MAX: usize = 16;
/// Hash 单次 HSCAN 的条目上限：hash 一律走 HSCAN 分页，绝不 HGETALL。
pub const HASH_PAGE_MAX: usize = 200;
/// String 默认只取这么多字节做预览：超过就先 STRLEN、只 GETRANGE 前 N 字节，
/// 避免一个几百 MB 的 value 把内存和 Tauri IPC 一起打满。前端可显式要全量。
pub const STRING_PREVIEW_MAX: i64 = 256 * 1024;
/// String 全量读取的硬上限（即便前端显式请求也不越过）：再大就请用 redis-cli / 导出。
pub const STRING_FULL_MAX: i64 = 8 * 1024 * 1024;
/// Set 单次 SSCAN 的成员上限（SSET 一律游标分页，绝不 SMEMBERS 全量）。
pub const SET_PAGE_MAX: usize = 500;
/// 单次读值的**字节**预算（与条目数预算并行）：5000 个 1 MB 成员同样会打满内存。
pub const READ_BYTES_MAX: usize = 4 * 1024 * 1024;
/// 集合/列表里**单个成员**的预览上限。
///
/// 超过就只回前 64 KiB 并标记 `truncated`（前端据此禁止回写）。为什么不整页
/// 截断？SSCAN 的游标是服务端给的，砍掉尾部成员后游标已经推进 —— 被砍的成员
/// 永久看不到，这是数据丢失而不是"分页"。
pub const MEMBER_PREVIEW_MAX: usize = 64 * 1024;

/// 逐条把超长成员压成预览；只要有任何一条被压，整页标记 truncated。
fn preview_members(members: Vec<String>) -> (Vec<String>, bool) {
    let mut truncated = false;
    let out = members
        .into_iter()
        .map(|member| {
            if member.len() <= MEMBER_PREVIEW_MAX {
                return member;
            }
            truncated = true;
            let mut cut = MEMBER_PREVIEW_MAX;
            while cut > 0 && !member.is_char_boundary(cut) {
                cut -= 1;
            }
            member[..cut].to_string()
        })
        .collect();
    (out, truncated)
}

// ---------------------------------------------------------------------------
// 连接表示
// ---------------------------------------------------------------------------

/// 删除类命令返回 0 表示"没命中"：键/字段/成员不存在，或已被别的客户端删掉。
/// 静默成功会让界面显示"已删除"，而服务器上什么都没发生。
fn ensure_hit(affected: i64, what: &str, target: &str) -> Result<(), DbErrorInfo> {
    if affected > 0 {
        return Ok(());
    }
    Err(DbErrorInfo::new(
        "write",
        format!("{what} 未命中：{target} 不存在、已过期或内容已被改动"),
    ))
}

/// 统一的连接句柄：`ConnectionManager` 与 `ClusterConnection` 都是可克隆的
/// 共享句柄（内部自带自动重连），克隆出去用，不需要长时间持有锁。
#[derive(Clone)]
pub enum RedisConn {
    Single(ConnectionManager),
    Cluster(Box<ClusterConnection>),
}

/// 转发 `ConnectionLike`：让 `AsyncCommands`（set/hset/del/…）直接可用。
impl redis::aio::ConnectionLike for RedisConn {
    fn req_packed_command<'a>(&'a mut self, cmd: &'a Cmd) -> redis::RedisFuture<'a, RedisValue> {
        match self {
            RedisConn::Single(conn) => conn.req_packed_command(cmd),
            RedisConn::Cluster(conn) => conn.req_packed_command(cmd),
        }
    }

    fn req_packed_commands<'a>(
        &'a mut self,
        cmd: &'a redis::Pipeline,
        offset: usize,
        count: usize,
    ) -> redis::RedisFuture<'a, Vec<RedisValue>> {
        match self {
            RedisConn::Single(conn) => conn.req_packed_commands(cmd, offset, count),
            RedisConn::Cluster(conn) => conn.req_packed_commands(cmd, offset, count),
        }
    }

    fn get_db(&self) -> i64 {
        match self {
            RedisConn::Single(conn) => conn.get_db(),
            RedisConn::Cluster(conn) => conn.get_db(),
        }
    }
}

impl RedisConn {
    async fn query<T: FromRedisValue>(&mut self, cmd: &mut Cmd) -> Result<T, RedisError> {
        redis::aio::ConnectionLike::req_packed_command(self, cmd)
            .await
            .and_then(|value| T::from_owned_redis_value(value))
    }
}

// ---------------------------------------------------------------------------
// 值载荷（前端契约）
// ---------------------------------------------------------------------------

/// 键列表里的一行：SCAN 只拿名字，类型/TTL 用 pipeline 补齐。
#[derive(Debug, Clone, Serialize)]
pub struct RedisKeyBrief {
    pub key: String,
    pub kind: String,
    /// 剩余毫秒；-1 = 永久，-2 = 已过期/不存在。
    pub ttl_ms: i64,
}

/// hash 的一行。
///
/// 字段值按 UTF-8 传输；不是合法 UTF-8 的值以 Base64 前缀
/// `b64:` 标记（数据本体不损坏，前端可还原）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisFieldEntry {
    pub field: String,
    pub value: String,
}

impl RedisFieldEntry {
    /// 把原始字节安全地变成可传输的字符串：UTF-8 直传，二进制走 Base64。
    pub fn from_bytes(field: String, bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(value) => Self {
                field,
                value: value.to_string(),
            },
            Err(_) => Self {
                field,
                value: format!("b64:{}", BASE64_STANDARD.encode(bytes)),
            },
        }
    }
}

/// HSCAN 的一页：cursor 为 0 表示已取完。
#[derive(Debug, Clone, Serialize)]
pub struct RedisHashPage {
    pub cursor: u64,
    pub fields: Vec<RedisFieldEntry>,
    pub length: i64,
}

/// SSCAN 的一页：cursor 为 0 表示已取完。
#[derive(Debug, Clone, Serialize)]
pub struct RedisSetPage {
    pub cursor: u64,
    pub members: Vec<String>,
    pub length: i64,
    /// 触发字节预算被截断（这页可能不完整，下一页仍然有效）。
    pub truncated: bool,
}

/// list 的一页（按索引续读）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisListPage {
    pub start: i64,
    pub items: Vec<String>,
    pub length: i64,
    /// 下一页的起始索引；等于 length 表示已经到底。
    pub next_start: i64,
    pub truncated: bool,
}

/// zset 的一页（按索引续读）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisZSetPage {
    pub start: i64,
    pub entries: Vec<RedisZEntry>,
    pub length: i64,
    pub next_start: i64,
    pub truncated: bool,
}

/// zset 的一行。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisZEntry {
    pub member: String,
    pub score: f64,
}

/// stream 的一行（XRANGE 展开）。
#[derive(Debug, Clone, Serialize)]
pub struct RedisStreamEntry {
    pub id: String,
    pub fields: Vec<RedisFieldEntry>,
}

/// 键值的类型化载荷：前端按 `kind` 分支渲染与编辑。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RedisValuePayload {
    String {
        value: String,
        /// true = `value` 是原始字节的 Base64 编码（二进制值），写回时需
        /// 先 Base64 解码。这样数据本体永不损坏（不做有损替换）。
        binary: bool,
        /// STRLEN 的真实字节数（不是 `value` 的长度）。
        bytes: i64,
        /// true = 只返回了前 `STRING_PREVIEW_MAX` 字节，值不完整。
        /// 这种载荷**不允许**回写，必须显式请求全量。
        truncated: bool,
    },
    Hash {
        fields: Vec<RedisFieldEntry>,
        length: i64,
        /// 下一页 HSCAN cursor；0 = 已取完（小 hash 一页就完）。
        cursor: u64,
    },
    List {
        items: Vec<String>,
        length: i64,
        /// 条目数超过 READ_ITEMS_MAX：列表被截断，编辑入口关闭。
        truncated: bool,
    },
    Set {
        members: Vec<String>,
        length: i64,
        truncated: bool,
        /// 下一页 SSCAN cursor；0 = 已取完。
        cursor: u64,
    },
    Zset {
        entries: Vec<RedisZEntry>,
        length: i64,
        truncated: bool,
    },
    Stream {
        entries: Vec<RedisStreamEntry>,
        /// XLEN 的真实长度（与 entries 长度不同即代表被截断）。
        length: i64,
    },
    /// 未知/模块类型：只报类型名，不假装能读。
    Other { type_name: String },
}

/// 键元信息（详情面板头部）。
#[derive(Debug, Clone, Serialize)]
pub struct RedisKeyInfo {
    pub key: String,
    pub kind: String,
    /// 剩余毫秒；-1 = 永久，-2 = 不存在。
    pub ttl_ms: i64,
    /// MEMORY USAGE 的字节数；None = 服务器不支持或键已不存在。
    pub memory_bytes: Option<i64>,
}

/// SCAN 的一页。
#[derive(Debug, Clone, Serialize)]
pub struct RedisScanPage {
    /// 下一页 cursor；0 表示已扫完。
    pub cursor: u64,
    pub keys: Vec<RedisKeyBrief>,
    /// 库里键总数：**只有首屏（cursor=0）才取**，翻页时为 None，前端沿用旧值。
    pub dbsize: Option<i64>,
}

// ---------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------

pub struct RedisSession {
    pub profile: DatabaseProfile,
    pub generation: u64,
    /// standalone 模式下持有隧道租约，保证隧道不断（sentinel/cluster 直连）。
    pub tunnel: Option<super::tunnel::TunnelLease>,
    pub server_version: Option<String>,
    /// plan 层解析好的密码（Keyring），克隆进每个连接串。**不落日志。**
    password: Option<String>,
    /// 真实连接目标（隧道时是回环地址）。sentinel/cluster 模式为 None。
    connect_addr: Option<(String, u16)>,
    /// standalone：按 db index 缓存连接（SELECT 语义靠连接级 db 实现）。
    single_conns: Mutex<HashMap<i64, ConnectionManager>>,
    cluster_conn: Mutex<Option<ClusterConnection>>,
}

impl RedisSession {
    /// 建立会话：解析端点 → 建连 → PING。任何一步失败都按阶段报错。
    pub async fn open(
        tunnels: &TunnelRegistry,
        plan: EndpointPlan,
    ) -> Result<Arc<Self>, DbErrorInfo> {
        let profile = plan.profile.clone();
        let mode = profile
            .redis_mode
            .as_deref()
            .unwrap_or(REDIS_MODE_STANDALONE)
            .to_string();
        let timeout = Duration::from_millis(profile.connect_timeout_ms.max(1_000));

        let mut session = Self {
            profile,
            generation: plan.generation,
            tunnel: None,
            server_version: None,
            password: plan.password.clone(),
            connect_addr: None,
            single_conns: Mutex::new(HashMap::new()),
            cluster_conn: Mutex::new(None),
        };

        match mode.as_str() {
            REDIS_MODE_STANDALONE => {
                let endpoint = driver::resolve_plan(tunnels, plan).await?;
                session.tunnel = endpoint.tunnel;
                session.connect_addr = Some((endpoint.connect_host.clone(), endpoint.connect_port));
                let db = session.default_db()?;
                let conn = session
                    .build_single(&endpoint.connect_host, endpoint.connect_port, db, "connect")
                    .await?;
                session.single_conns.lock().await.insert(db, conn);
            }
            REDIS_MODE_SENTINEL => {
                let master = session.profile.sentinel_master.clone().unwrap_or_default();
                let nodes = session.topology_nodes();
                let (host, port) = discover_master_via_sentinel(
                    &nodes,
                    &master,
                    session.profile.username.trim(),
                    session.password.clone(),
                    timeout,
                )
                .await?;
                session.connect_addr = Some((host.clone(), port));
                let db = session.default_db()?;
                let conn = session.build_single(&host, port, db, "sentinel").await?;
                session.single_conns.lock().await.insert(db, conn);
            }
            REDIS_MODE_CLUSTER => {
                let nodes = session
                    .topology_nodes()
                    .into_iter()
                    .map(|(host, port)| {
                        node_url(&host, port, &session.profile, session.password.clone())
                    })
                    .collect::<Vec<_>>();
                let client = redis::cluster::ClusterClient::new(nodes).map_err(|error| {
                    DbErrorInfo::new("connect", format!("ClusterClient 初始化失败：{error}"))
                })?;
                let conn = tokio::time::timeout(timeout, client.get_async_connection())
                    .await
                    .map_err(|_| DbErrorInfo::new("connect", "连接超时"))?
                    .map_err(|error| DbErrorInfo::new("connect", format!("{error}")))?;
                *session.cluster_conn.lock().await = Some(conn);
            }
            other => {
                return Err(DbErrorInfo::new(
                    "config",
                    format!("未知的 Redis 连接模式：{other}"),
                ));
            }
        }

        // PING：任何模式下都要求成功才算"已连接"。
        let pong: String = {
            let mut conn = session.acquire(session.default_db()?).await?;
            conn.query(Cmd::new().arg("PING"))
                .await
                .map_err(|error| DbErrorInfo::new("auth", format!("PING 失败：{error}")))?
        };
        if pong != "PONG" {
            return Err(DbErrorInfo::new("auth", format!("PING 返回异常：{pong}")));
        }
        session.server_version =
            redis_version(&mut session.acquire(session.default_db()?).await?).await;

        Ok(Arc::new(session))
    }

    /// 默认 db index：`default_database` 存 "0".."15"，缺失/非法按 0。
    fn default_db(&self) -> Result<i64, DbErrorInfo> {
        let parsed = self
            .profile
            .default_database
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::parse::<i64>);
        match parsed {
            None => Ok(0),
            Some(Ok(value)) if (0..=15).contains(&value) => Ok(value),
            Some(Ok(other)) => Err(DbErrorInfo::new(
                "config",
                format!("Redis db index 必须在 0 到 15 之间（当前 {other}）"),
            )),
            Some(Err(_)) => Err(DbErrorInfo::new(
                "config",
                "默认数据库必须是 0 到 15 的数字",
            )),
        }
    }

    /// 拓扑节点：profile 的 host:port 永远是第一个，`nodes_json` 追加其余。
    fn topology_nodes(&self) -> Vec<(String, u16)> {
        let mut nodes = vec![(self.profile.host.trim().to_string(), self.profile.port)];
        if let Some(raw) = self.profile.nodes_json.as_deref() {
            if let Ok(list) = serde_json::from_str::<Vec<String>>(raw) {
                for entry in list {
                    let entry = entry.trim().to_string();
                    if entry.is_empty() {
                        continue;
                    }
                    let (host, port) = match entry.rsplit_once(':') {
                        Some((host, port)) => (
                            host.trim().trim_start_matches('[').to_string(),
                            port.trim().parse::<u16>().unwrap_or(6379),
                        ),
                        None => (entry, 6379),
                    };
                    if !nodes.iter().any(|(h, p)| h == &host && p == &port) {
                        nodes.push((host, port));
                    }
                }
            }
        }
        nodes
    }

    /// standalone：建一条指向 (host, port) 的 ConnectionManager。
    async fn build_single(
        &self,
        host: &str,
        port: u16,
        db: i64,
        stage: &str,
    ) -> Result<ConnectionManager, DbErrorInfo> {
        if self.profile.tls_mode != TLS_DISABLED && self.tunnel.is_some() {
            return Err(DbErrorInfo::new(
                "config",
                "Redis 的 TLS 与 SSH 隧道暂不支持同时使用：请二选一（隧道场景大多数是内网明文）",
            ));
        }
        let info = connection_info(host, port, db, &self.profile, self.password.clone())?;
        connect_manager(
            info,
            Duration::from_millis(self.profile.connect_timeout_ms),
            stage,
        )
        .await
    }

    /// 取指定 db 的连接句柄（克隆共享句柄，不长时间持锁）。
    pub async fn acquire(&self, db: i64) -> Result<RedisConn, DbErrorInfo> {
        {
            let cluster = self.cluster_conn.lock().await;
            if let Some(conn) = cluster.as_ref() {
                if db != 0 {
                    return Err(DbErrorInfo::new(
                        "query",
                        "Redis Cluster 只有 db 0：cluster 模式不支持切换数据库",
                    ));
                }
                return Ok(RedisConn::Cluster(Box::new(conn.clone())));
            }
        }
        {
            let conns = self.single_conns.lock().await;
            if let Some(conn) = conns.get(&db) {
                return Ok(RedisConn::Single(conn.clone()));
            }
        }
        // 该 db 还没建过连接：新建并缓存（连接级 db，重连不跑偏）。
        let (host, port) = self
            .connect_addr
            .clone()
            .ok_or_else(|| DbErrorInfo::new("connect", "会话尚未建立连接"))?;
        let conn = self.build_single(&host, port, db, "connect").await?;
        self.single_conns.lock().await.insert(db, conn.clone());
        Ok(RedisConn::Single(conn))
    }

    /// 只读闸门：`read_only` 的连接拒绝一切写命令。
    fn ensure_writable(&self, op: &str) -> Result<(), DbErrorInfo> {
        if self.profile.read_only {
            return Err(DbErrorInfo::new(
                "query",
                format!("连接配置为只读，已拒绝 {op}"),
            ));
        }
        Ok(())
    }

    pub async fn status(&self, open_sessions: usize) -> ProfileRuntimeStatus {
        ProfileRuntimeStatus {
            profile_id: self.profile.id.clone(),
            generation: self.generation,
            connected: true,
            tunnel_active: self.tunnel.is_some(),
            tunnel_local_port: self.tunnel.as_ref().map(|lease| lease.local_port()),
            open_sessions,
            active_queries: 0,
            server_version: self.server_version.clone(),
        }
    }

    // -----------------------------------------------------------------
    // 读操作
    // -----------------------------------------------------------------

    /// SCAN 一页：cursor 续扫，`pattern` 支持 `user:*` 通配。
    pub async fn scan(
        &self,
        db: i64,
        pattern: &str,
        cursor: u64,
        count: usize,
    ) -> Result<RedisScanPage, DbErrorInfo> {
        let count = count.clamp(1, SCAN_PAGE_MAX);
        let mut conn = self.acquire(db).await?;
        let mut cmd = Cmd::new();
        cmd.arg("SCAN").arg(cursor);
        if !pattern.trim().is_empty() {
            cmd.arg("MATCH").arg(pattern.trim());
        }
        cmd.arg("COUNT").arg(count);
        // SCAN 返回 [下一页 cursor 的 bulk string, [key, ...]]。
        let raw: RedisValue = conn.query(&mut cmd).await.map_err(stage_err("scan"))?;
        let (next, keys) = parse_scan_reply(&raw)?;
        let keys = self.fill_briefs(db, keys).await?;
        // DBSIZE 只在首屏取一次。每页都打一遍纯属浪费往返；cluster 下 DBSIZE
        // 返回的是全集群总和，翻页时也不会变，重复取反而误导。
        let dbsize: Option<i64> = if cursor == 0 {
            conn.query(Cmd::new().arg("DBSIZE")).await.ok()
        } else {
            None
        };
        Ok(RedisScanPage {
            cursor: next,
            keys,
            dbsize,
        })
    }

    /// 为键名批量补 type / pttl（pipeline：N 个键 2N 条命令一次性发）。
    ///
    /// 两条硬约束：
    /// - **回复条数必须等于 2N**，否则直接报错：以前是 `replies[index*2]`
    ///   裸索引，服务端少回一条就 panic 掉整个命令线程。
    /// - Cluster 下跨 slot 的 pipeline 必然被服务器拒（CROSSSLOT），退回
    ///   逐键查询；单机/Sentinel 仍走 pipeline。
    async fn fill_briefs(
        &self,
        db: i64,
        keys: Vec<String>,
    ) -> Result<Vec<RedisKeyBrief>, DbErrorInfo> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = self.acquire(db).await?;
        let cluster = matches!(conn, RedisConn::Cluster(_));
        let mut pipe = redis::pipe();
        for key in &keys {
            let bytes = decode_name(key)?;
            pipe.cmd("TYPE").arg(&bytes).cmd("PTTL").arg(&bytes);
        }
        let pipelined = match &mut conn {
            RedisConn::Single(single) => pipe.query_async(single).await,
            RedisConn::Cluster(cluster_conn) => pipe.query_async(cluster_conn.as_mut()).await,
        };
        let replies: Vec<RedisValue> = match pipelined {
            Ok(values) => values,
            // Cluster：一页键散落在不同 slot，pipeline 会被 CROSSSLOT 拒掉。
            Err(_) if cluster => return self.fill_briefs_key_by_key(db, keys).await,
            Err(error) => return Err(stage_err("scan")(error)),
        };
        if replies.len() != keys.len() * 2 {
            return Err(DbErrorInfo::new(
                "scan",
                format!(
                    "TYPE/PTTL 流水线回复条数不匹配：期望 {} 条，实际 {} 条",
                    keys.len() * 2,
                    replies.len()
                ),
            ));
        }
        let mut briefs = Vec::with_capacity(keys.len());
        for (index, key) in keys.into_iter().enumerate() {
            let kind =
                String::from_redis_value(&replies[index * 2]).unwrap_or_else(|_| "none".into());
            let ttl_ms = i64::from_redis_value(&replies[index * 2 + 1]).unwrap_or(-2);
            briefs.push(RedisKeyBrief { key, kind, ttl_ms });
        }
        Ok(briefs)
    }

    /// Cluster 兜底：逐键 TYPE/PTTL。键数受 SCAN 单页上限约束（≤500）。
    async fn fill_briefs_key_by_key(
        &self,
        db: i64,
        keys: Vec<String>,
    ) -> Result<Vec<RedisKeyBrief>, DbErrorInfo> {
        let mut conn = self.acquire(db).await?;
        let mut briefs = Vec::with_capacity(keys.len());
        for key in keys {
            let bytes = decode_name(&key)?;
            let kind: String = conn
                .query(Cmd::new().arg("TYPE").arg(&bytes))
                .await
                .map_err(stage_err("scan"))?;
            let ttl_ms: i64 = conn
                .query(Cmd::new().arg("PTTL").arg(&bytes))
                .await
                .unwrap_or(-2);
            briefs.push(RedisKeyBrief { key, kind, ttl_ms });
        }
        Ok(briefs)
    }

    /// 键元信息：type / pttl / memory usage。
    pub async fn key_info(&self, db: i64, key: &str) -> Result<RedisKeyInfo, DbErrorInfo> {
        let mut conn = self.acquire(db).await?;
        let kind: String = conn
            .query(Cmd::new().arg("TYPE").arg(key))
            .await
            .map_err(stage_err("key_info"))?;
        let ttl_ms: i64 = conn
            .query(Cmd::new().arg("PTTL").arg(key))
            .await
            .unwrap_or(-2);
        let mut usage = Cmd::new();
        usage.arg("MEMORY").arg("USAGE").arg(key);
        let memory_bytes: Option<i64> = conn.query(&mut usage).await.ok();
        Ok(RedisKeyInfo {
            key: key.to_string(),
            kind,
            ttl_ms,
            memory_bytes,
        })
    }

    /// 读取键值（按类型分支）。未知类型返回 `Other`，绝不假装能读。
    ///
    /// `full = true` 才允许 string 读到 `STRING_FULL_MAX`；默认只给
    /// `STRING_PREVIEW_MAX` 字节的预览（先 STRLEN 再决定 GET 还是 GETRANGE），
    /// 既不会为看一眼就把整值搬过 IPC，也不会把截断内容当成完整值回写。
    pub async fn read_value(
        &self,
        db: i64,
        key: &str,
        full: bool,
    ) -> Result<RedisValuePayload, DbErrorInfo> {
        let mut conn = self.acquire(db).await?;
        let kind: String = conn
            .query(Cmd::new().arg("TYPE").arg(key))
            .await
            .map_err(stage_err("read"))?;
        match kind.as_str() {
            "string" => {
                let bytes: i64 = conn
                    .query(Cmd::new().arg("STRLEN").arg(key))
                    .await
                    .map_err(stage_err("read"))?;
                if full && bytes > STRING_FULL_MAX {
                    return Err(DbErrorInfo::new(
                        "config",
                        format!(
                            "值有 {bytes} 字节，超过单次读取上限 {STRING_FULL_MAX} 字节；请在 redis-cli 或导出工具中查看"
                        ),
                    ));
                }
                let truncated = !full && bytes > STRING_PREVIEW_MAX;
                let raw: RedisValue = if truncated {
                    conn.query(
                        Cmd::new()
                            .arg("GETRANGE")
                            .arg(key)
                            .arg(0)
                            .arg(STRING_PREVIEW_MAX - 1),
                    )
                    .await
                    .map_err(stage_err("read"))?
                } else {
                    conn.query(Cmd::new().arg("GET").arg(key))
                        .await
                        .map_err(stage_err("read"))?
                };
                match raw {
                    RedisValue::Nil => Ok(RedisValuePayload::String {
                        value: String::new(),
                        binary: false,
                        bytes,
                        truncated: false,
                    }),
                    RedisValue::BulkString(raw_bytes) => match String::from_utf8(raw_bytes.clone())
                    {
                        Ok(value) => Ok(RedisValuePayload::String {
                            value,
                            binary: false,
                            bytes,
                            truncated,
                        }),
                        // 二进制值：Base64 编码传输，字节本体无损（前端写回时解码）。
                        Err(_) => Ok(RedisValuePayload::String {
                            value: BASE64_STANDARD.encode(&raw_bytes),
                            binary: true,
                            bytes,
                            truncated,
                        }),
                    },
                    _ => Err(DbErrorInfo::new("read", "GET 返回了意外形状")),
                }
            }
            // hash 一律 HSCAN 分页：大 hash 绝不执行 HGETALL（O(N) 全量
            // 拉取会长时间阻塞连接与 UI）。cursor 交给前端续扫。
            "hash" => {
                let length: i64 = conn
                    .query(Cmd::new().arg("HLEN").arg(key))
                    .await
                    .map_err(stage_err("read"))?;
                let raw: RedisValue = conn
                    .query(&mut hscan_cmd(key, 0, HASH_PAGE_MAX))
                    .await
                    .map_err(stage_err("read"))?;
                let (cursor, fields) = parse_hash_scan_reply(&raw)?;
                Ok(RedisValuePayload::Hash {
                    fields,
                    length,
                    cursor,
                })
            }
            "list" => {
                let length: i64 = conn
                    .query(Cmd::new().arg("LLEN").arg(key))
                    .await
                    .map_err(stage_err("read"))?;
                let raw: RedisValue = conn
                    .query(
                        Cmd::new()
                            .arg("LRANGE")
                            .arg(key)
                            .arg(0)
                            .arg(READ_ITEMS_MAX as i64 - 1),
                    )
                    .await
                    .map_err(stage_err("read"))?;
                // 成员一条不丢，超长的压预览（与 set 同一策略）。
                let (items, trimmed) = preview_members(parse_string_array(&raw)?);
                let truncated = length as usize > READ_ITEMS_MAX || trimmed;
                Ok(RedisValuePayload::List {
                    items,
                    length,
                    truncated,
                })
            }
            // set 走 SSCAN 游标分页：SRANDMEMBER 是随机采样，同一个键每次
            // 打开看到的成员都不一样，既不能翻页也无法"看全"。
            "set" => {
                let length: i64 = conn
                    .query(Cmd::new().arg("SCARD").arg(key))
                    .await
                    .map_err(stage_err("read"))?;
                let raw: RedisValue = conn
                    .query(&mut sscan_cmd(key, 0, SET_PAGE_MAX))
                    .await
                    .map_err(stage_err("read"))?;
                let (cursor, members) = parse_scan_reply(&raw)?;
                // 不整页截断（会丢成员），改成逐条压预览：成员一条不少，
                // 超长的只回前 64 KiB 并标记，前端禁止把预览写回。
                let (members, capped) = preview_members(members);
                Ok(RedisValuePayload::Set {
                    members,
                    length,
                    // truncated 的语义是"这不是完整数据"：还有下一页或有成员被压。
                    truncated: cursor != 0 || capped,
                    cursor,
                })
            }
            "zset" => {
                let length: i64 = conn
                    .query(Cmd::new().arg("ZCARD").arg(key))
                    .await
                    .map_err(stage_err("read"))?;
                let raw: RedisValue = conn
                    .query(
                        Cmd::new()
                            .arg("ZRANGE")
                            .arg(key)
                            .arg(0)
                            .arg(READ_ITEMS_MAX as i64 - 1)
                            .arg("WITHSCORES"),
                    )
                    .await
                    .map_err(stage_err("read"))?;
                let entries = parse_zset_reply(&raw)?;
                let trimmed = entries
                    .iter()
                    .map(|entry| entry.member.len())
                    .sum::<usize>()
                    > READ_BYTES_MAX;
                let truncated = length as usize > READ_ITEMS_MAX || trimmed;
                Ok(RedisValuePayload::Zset {
                    entries,
                    length,
                    truncated,
                })
            }
            "stream" => {
                let length: i64 = conn
                    .query(Cmd::new().arg("XLEN").arg(key))
                    .await
                    .map_err(stage_err("read"))?;
                let raw: RedisValue = conn
                    .query(
                        Cmd::new()
                            .arg("XRANGE")
                            .arg(key)
                            .arg("-")
                            .arg("+")
                            .arg("COUNT")
                            .arg(STREAM_READ_MAX),
                    )
                    .await
                    .map_err(stage_err("read"))?;
                Ok(RedisValuePayload::Stream {
                    entries: parse_stream_reply(&raw)?,
                    length,
                })
            }
            "none" => Err(DbErrorInfo::new("read", "键不存在或已过期")),
            other => Ok(RedisValuePayload::Other {
                type_name: other.to_string(),
            }),
        }
    }
}

include!("redis_driver/operations.rs");

mod protocol;
pub use protocol::*;
