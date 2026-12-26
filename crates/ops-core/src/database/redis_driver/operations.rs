
impl RedisSession {

    /// HSCAN 续扫一页：前端在 `Hash.cursor != 0` 时用它翻页。
    pub async fn hash_scan(
        &self,
        db: i64,
        key: &str,
        cursor: u64,
        count: usize,
    ) -> Result<RedisHashPage, DbErrorInfo> {
        let count = count.clamp(1, HASH_PAGE_MAX);
        let mut conn = self.acquire(db).await?;
        let length: i64 = conn
            .query(Cmd::new().arg("HLEN").arg(key))
            .await
            .map_err(stage_err("read"))?;
        let raw: RedisValue = conn
            .query(&mut hscan_cmd(key, cursor, count))
            .await
            .map_err(stage_err("read"))?;
        let (next, fields) = parse_hash_scan_reply(&raw)?;
        Ok(RedisHashPage {
            cursor: next,
            fields,
            length,
        })
    }

    /// SSCAN 续扫一页：前端在 `Set.cursor != 0` 时用它翻页。
    pub async fn set_scan(
        &self,
        db: i64,
        key: &str,
        cursor: u64,
        count: usize,
    ) -> Result<RedisSetPage, DbErrorInfo> {
        let count = count.clamp(1, SET_PAGE_MAX);
        let mut conn = self.acquire(db).await?;
        let length: i64 = conn
            .query(Cmd::new().arg("SCARD").arg(key))
            .await
            .map_err(stage_err("read"))?;
        let raw: RedisValue = conn
            .query(&mut sscan_cmd(key, cursor, count))
            .await
            .map_err(stage_err("read"))?;
        let (next, members) = parse_scan_reply(&raw)?;
        // 与首屏同一策略：成员一条不丢，超长的压成预览并标记。
        let (members, capped) = preview_members(members);
        Ok(RedisSetPage {
            cursor: next,
            members,
            length,
            truncated: capped,
        })
    }

    /// list 按索引分页：`LRANGE start .. start+count-1`。
    ///
    /// 为什么按索引而不是游标：list 没有 SCAN 语义，但索引是稳定可续读的，
    /// 5000 条以后的部分终于能看到了（以前只返回前 READ_ITEMS_MAX 条）。
    pub async fn list_page(
        &self,
        db: i64,
        key: &str,
        start: i64,
        count: usize,
    ) -> Result<RedisListPage, DbErrorInfo> {
        let count = count.clamp(1, READ_ITEMS_MAX);
        let start = start.max(0);
        let mut conn = self.acquire(db).await?;
        let length: i64 = conn
            .query(Cmd::new().arg("LLEN").arg(key))
            .await
            .map_err(stage_err("read"))?;
        let raw: RedisValue = conn
            .query(
                Cmd::new()
                    .arg("LRANGE")
                    .arg(key)
                    .arg(start)
                    .arg(start + count as i64 - 1),
            )
            .await
            .map_err(stage_err("read"))?;
        let (items, capped) = preview_members(parse_string_array(&raw)?);
        let next_start = start + items.len() as i64;
        Ok(RedisListPage {
            start,
            items,
            next_start,
            length,
            truncated: capped || next_start < length,
        })
    }

    /// zset 按索引分页：`ZRANGE start .. start+count-1 WITHSCORES`。
    pub async fn zset_page(
        &self,
        db: i64,
        key: &str,
        start: i64,
        count: usize,
    ) -> Result<RedisZSetPage, DbErrorInfo> {
        let count = count.clamp(1, READ_ITEMS_MAX);
        let start = start.max(0);
        let mut conn = self.acquire(db).await?;
        let length: i64 = conn
            .query(Cmd::new().arg("ZCARD").arg(key))
            .await
            .map_err(stage_err("read"))?;
        let raw: RedisValue = conn
            .query(
                Cmd::new()
                    .arg("ZRANGE")
                    .arg(key)
                    .arg(start)
                    .arg(start + count as i64 - 1)
                    .arg("WITHSCORES"),
            )
            .await
            .map_err(stage_err("read"))?;
        let mut entries = parse_zset_reply(&raw)?;
        let capped = {
            let used: usize = entries.iter().map(|entry| entry.member.len()).sum();
            used > READ_BYTES_MAX
        };
        if capped {
            // 同一策略：不丢成员，超长的压预览。
            let members = preview_members(entries.iter().map(|e| e.member.clone()).collect());
            entries = entries
                .into_iter()
                .zip(members.0)
                .map(|(entry, member)| RedisZEntry {
                    member,
                    score: entry.score,
                })
                .collect();
        }
        let next_start = start + entries.len() as i64;
        Ok(RedisZSetPage {
            start,
            entries,
            next_start,
            length,
            truncated: capped || next_start < length,
        })
    }

    // -----------------------------------------------------------------
    // 写操作（read_only 闸门 + 阶段化错误）
    // -----------------------------------------------------------------

    /// SET string 值；`binary = true` 时 `value` 是 Base64，先解码成字节
    /// 再写入（保证二进制数据无损往返）。
    pub async fn write_string(
        &self,
        db: i64,
        key: &str,
        value: &str,
        binary: bool,
    ) -> Result<(), DbErrorInfo> {
        self.ensure_writable("SET")?;
        let mut conn = self.acquire(db).await?;
        if binary {
            let bytes = BASE64_STANDARD
                .decode(value.trim())
                .map_err(|error| DbErrorInfo::new("write", format!("Base64 解码失败：{error}")))?;
            let _: () = conn.set(key, bytes).await.map_err(stage_err("write"))?;
        } else {
            let _: () = conn.set(key, value).await.map_err(stage_err("write"))?;
        }
        Ok(())
    }

    /// hash：写入/更新一个字段；`value = None` 删除字段。
    pub async fn write_hash_field(
        &self,
        db: i64,
        key: &str,
        field: &str,
        value: Option<&str>,
    ) -> Result<(), DbErrorInfo> {
        let op = if value.is_some() { "HSET" } else { "HDEL" };
        self.ensure_writable(op)?;
        let mut conn = self.acquire(db).await?;
        match value {
            Some(value) => {
                let _: i64 = conn
                    .hset(key, field, value)
                    .await
                    .map_err(stage_err("write"))?;
            }
            None => {
                let removed: i64 = conn.hdel(key, field).await.map_err(stage_err("write"))?;
                ensure_hit(removed, "HDEL", field)?;
            }
        }
        Ok(())
    }

    /// list：头部/尾部插入；`index + value` 原位改写（LSET）；`None` 按值删除（LREM）。
    pub async fn write_list(
        &self,
        db: i64,
        key: &str,
        action: ListWrite,
    ) -> Result<(), DbErrorInfo> {
        let op = match action {
            ListWrite::Push { .. } => "LPUSH/RPUSH",
            ListWrite::Set { .. } => "LSET",
            ListWrite::Remove { .. } => "LREM",
        };
        self.ensure_writable(op)?;
        let mut conn = self.acquire(db).await?;
        match action {
            ListWrite::Push { front, value } => {
                let _: i64 = if front {
                    conn.lpush(key, value).await
                } else {
                    conn.rpush(key, value).await
                }
                .map_err(stage_err("write"))?;
            }
            ListWrite::Set { index, value } => {
                let _: () = conn
                    .lset(key, index as isize, value)
                    .await
                    .map_err(stage_err("write"))?;
            }
            ListWrite::Remove { value } => {
                let removed: i64 = conn
                    .lrem(key, 1, &value)
                    .await
                    .map_err(stage_err("write"))?;
                ensure_hit(removed, "LREM", &value)?;
            }
        }
        Ok(())
    }

    /// set：加入/移除成员。
    pub async fn write_set(
        &self,
        db: i64,
        key: &str,
        member: &str,
        add: bool,
    ) -> Result<(), DbErrorInfo> {
        self.ensure_writable(if add { "SADD" } else { "SREM" })?;
        let mut conn = self.acquire(db).await?;
        let affected: i64 = if add {
            conn.sadd(key, member).await
        } else {
            conn.srem(key, member).await
        }
        .map_err(stage_err("write"))?;
        // SREM 返回 0 = 成员不存在（必须报）；SADD 返回 0 = 已存在，属幂等成功。
        if !add {
            ensure_hit(affected, "SREM", member)?;
        }
        Ok(())
    }

    /// zset：新增/更新成员分数；`score = None` 移除成员。
    pub async fn write_zset(
        &self,
        db: i64,
        key: &str,
        member: &str,
        score: Option<f64>,
    ) -> Result<(), DbErrorInfo> {
        self.ensure_writable(if score.is_some() { "ZADD" } else { "ZREM" })?;
        let mut conn = self.acquire(db).await?;
        match score {
            Some(score) => {
                let _: i64 = conn
                    .zadd(key, member, score)
                    .await
                    .map_err(stage_err("write"))?;
            }
            None => {
                let removed: i64 = conn.zrem(key, member).await.map_err(stage_err("write"))?;
                ensure_hit(removed, "ZREM", member)?;
            }
        }
        Ok(())
    }

    /// 新键的统一入口：string 类型 + 初始值（编辑器"新建键"）。
    ///
    /// 用 SET NX 原子写入：键已存在时直接报错，**绝不静默覆盖**旧键
    /// （普通 SET 的覆盖语义留给编辑器里对已存在键的"保存修改"）。
    pub async fn create_string_key(
        &self,
        db: i64,
        key: &str,
        value: &str,
    ) -> Result<(), DbErrorInfo> {
        self.ensure_writable("SET NX(新建键)")?;
        if key.trim().is_empty() {
            return Err(DbErrorInfo::new("config", "键名不能为空"));
        }
        let mut conn = self.acquire(db).await?;
        let created: Option<()> = redis::cmd("SET")
            .arg(key)
            .arg(value)
            .arg("NX")
            .query_async(&mut conn)
            .await
            .map_err(stage_err("write"))?;
        if created.is_none() {
            // SET NX 命中已存在的键时返回 Nil。
            return Err(DbErrorInfo::new(
                "write",
                format!("键「{key}」已存在，未覆盖。如需修改请选中该键后在编辑器保存。"),
            ));
        }
        Ok(())
    }

    /// 删除键。
    pub async fn delete_key(&self, db: i64, key: &str) -> Result<(), DbErrorInfo> {
        self.ensure_writable("DEL")?;
        let mut conn = self.acquire(db).await?;
        let removed: i64 = conn.del(key).await.map_err(stage_err("write"))?;
        // 0 = 键已经不在了（别人删了/过期了）：不能假装删成功。
        ensure_hit(removed, "DEL", key)?;
        Ok(())
    }

    /// 设置 TTL；`ttl_ms = None` 表示 PERSIST（永久）。
    ///
    /// 用 PEXPIRE 而不是 EXPIRE：前端预设里有 500ms / 5s，EXPIRE 会把
    /// 毫秒截断（500ms 甚至被抬成 1s），设置出来的过期时间和用户输入对不上。
    pub async fn expire_key(
        &self,
        db: i64,
        key: &str,
        ttl_ms: Option<i64>,
    ) -> Result<(), DbErrorInfo> {
        self.ensure_writable("PEXPIRE/PERSIST")?;
        let mut conn = self.acquire(db).await?;
        match ttl_ms {
            Some(ms) => {
                let changed: i64 = conn
                    .query(Cmd::new().arg("PEXPIRE").arg(key).arg(ms.max(1)))
                    .await
                    .map_err(stage_err("write"))?;
                if changed == 0 {
                    return Err(DbErrorInfo::new("write", "键不存在或已过期，TTL 未设置"));
                }
            }
            None => {
                let changed: bool = conn.persist(key).await.map_err(stage_err("write"))?;
                if !changed {
                    return Err(DbErrorInfo::new(
                        "write",
                        format!("PERSIST 未命中：{key} 不存在或本来就没有 TTL"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// 重命名键。
    ///
    /// 默认走 RENAMENX：目标键已存在时直接报错，绝不静默覆盖别人的数据。
    /// 只有调用方显式确认覆盖（`overwrite = true`）才退回 RENAME 语义。
    pub async fn rename_key(
        &self,
        db: i64,
        old: &str,
        new: &str,
        overwrite: bool,
    ) -> Result<(), DbErrorInfo> {
        self.ensure_writable(if overwrite { "RENAME" } else { "RENAMENX" })?;
        if new.trim().is_empty() {
            return Err(DbErrorInfo::new("config", "新键名不能为空"));
        }
        let mut conn = self.acquire(db).await?;
        if overwrite {
            let _: () = conn.rename(old, new).await.map_err(stage_err("write"))?;
            return Ok(());
        }
        let moved: i64 = conn
            .query(Cmd::new().arg("RENAMENX").arg(old).arg(new))
            .await
            .map_err(stage_err("write"))?;
        if moved == 0 {
            return Err(DbErrorInfo::new(
                "write",
                format!("目标键「{new}」已存在；确认覆盖后可重试"),
            ));
        }
        Ok(())
    }

    /// PUBLISH，返回收到的订阅者数量。
    pub async fn publish(&self, db: i64, channel: &str, message: &str) -> Result<i64, DbErrorInfo> {
        self.ensure_writable("PUBLISH")?;
        let mut conn = self.acquire(db).await?;
        let receivers: i64 = conn
            .publish(channel, message)
            .await
            .map_err(stage_err("publish"))?;
        Ok(receivers)
    }
}

/// list 写操作的三种形态。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListWrite {
    Push { front: bool, value: String },
    Set { index: i64, value: String },
    Remove { value: String },
}

// ---------------------------------------------------------------------------
// pub/sub
// ---------------------------------------------------------------------------

/// 一个订阅任务：取消位 + 后台任务句柄。
pub struct PubSubTask {
    pub profile_id: String,
    pub channel: String,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for PubSubTask {
    fn drop(&mut self) {
        // 发送失败 = 任务已经结束了，无所谓。
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        self.handle.abort();
    }
}
/// 运行时注册表：profile → 会话，sub_id → 订阅任务。
#[derive(Clone, Default)]
pub struct RedisManager {
    runtimes: Arc<Mutex<HashMap<String, Arc<RedisSession>>>>,
    pubsubs: Arc<Mutex<HashMap<String, PubSubTask>>>,
    /// 每个 profile 一把建连锁：并发首连只允许一次 `RedisSession::open`，
    /// 其余调用等锁后直接命中缓存，杜绝重复建连。
    open_locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
    /// 每个 profile 的"关闭代数"：`close_profile` 自增。
    ///
    /// 建连前记下代数，建连后若已变化，说明这次建连期间用户点了断开/改了配置
    /// —— 刚建好的会话必须丢弃，否则会出现"用户已经断开，后台又挂上一条连接"
    /// 的复活。这把锁只增不减，保证同一 profile 的锁身份稳定（不会被
    /// close 期间重建，导致 singleflight 失效）。
    epochs: Arc<Mutex<HashMap<String, u64>>>,
}

impl RedisManager {
    /// 取得（或建立）一个 profile 的会话。并发首次连接只建一次。
    pub async fn runtime(
        &self,
        tunnels: &TunnelRegistry,
        plan: EndpointPlan,
    ) -> Result<Arc<RedisSession>, DbErrorInfo> {
        let profile_id = plan.profile.id.clone();
        // 单飞：同一 profile 的并发请求在这里串行化。
        let guard = {
            let mut locks = self.open_locks.lock().await;
            locks.entry(profile_id.clone()).or_default().clone()
        };
        let _permit = guard.lock().await;
        if let Some(existing) = self.runtimes.lock().await.get(&profile_id).cloned() {
            return Ok(existing);
        }
        // 记下建连前的代数：建连期间发生 close_profile 就作废这次结果。
        let epoch = self
            .epochs
            .lock()
            .await
            .get(&profile_id)
            .copied()
            .unwrap_or(0);
        let session = RedisSession::open(tunnels, plan).await?;
        {
            let epochs = self.epochs.lock().await;
            let current = epochs.get(&profile_id).copied().unwrap_or(0);
            if current != epoch {
                drop(epochs);
                // 用户已经断开：丢掉刚建好的会话（Drop 会关闭连接与隧道）。
                drop(session);
                return Err(DbErrorInfo::new(
                    "cancelled",
                    "连接在建连过程中被关闭，请重新连接",
                ));
            }
        }
        self.runtimes
            .lock()
            .await
            .insert(profile_id.clone(), session.clone());
        Ok(session)
    }

    pub async fn session(&self, profile_id: &str) -> Result<Arc<RedisSession>, DbErrorInfo> {
        self.runtimes
            .lock()
            .await
            .get(profile_id)
            .cloned()
            .ok_or_else(|| DbErrorInfo::new("config", "Redis 连接尚未建立或已断开"))
    }

    /// 只读测试：用**表单里的**配置建连 + PING + 立即丢弃（不留运行时）。
    pub async fn test_connection(
        &self,
        tunnels: &TunnelRegistry,
        plan: EndpointPlan,
    ) -> ConnectionTestResult {
        let started = std::time::Instant::now();
        let read_only = plan.profile.read_only;
        match RedisSession::open(tunnels, plan).await {
            Ok(session) => ConnectionTestResult {
                ok: true,
                stage: "ready".to_string(),
                error: None,
                latency_ms: started.elapsed().as_millis() as u64,
                server_version: session.server_version.clone(),
                connection: None,
                tls: None,
                tunnel_local_port: session.tunnel.as_ref().map(|lease| lease.local_port()),
                read_only,
            },
            Err(error) => ConnectionTestResult {
                ok: false,
                stage: error.stage.clone(),
                error: Some(error),
                latency_ms: started.elapsed().as_millis() as u64,
                server_version: None,
                connection: None,
                tls: None,
                tunnel_local_port: None,
                read_only,
            },
        }
    }

    /// 关闭 profile：会话 + 该 profile 的全部订阅。
    ///
    /// 注意**不删** `open_locks`：锁身份一旦重建，正在建连的那次请求就会和
    /// 后面的请求各用一把锁，singleflight 直接失效。代数自增足以让 in-flight
    /// 的建连作废（见 `runtime`）。
    pub async fn close_profile(&self, profile_id: &str) {
        {
            let mut epochs = self.epochs.lock().await;
            let next = epochs.get(profile_id).copied().unwrap_or(0) + 1;
            epochs.insert(profile_id.to_string(), next);
        }
        self.runtimes.lock().await.remove(profile_id);
        let mut pubsubs = self.pubsubs.lock().await;
        let ids: Vec<String> = pubsubs
            .iter()
            .filter(|(_, task)| task.profile_id == profile_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(task) = pubsubs.remove(&id) {
                drop(task); // Drop 会取消任务
            }
        }
    }

    pub async fn status(&self, profile_id: &str) -> ProfileRuntimeStatus {
        let session = self.runtimes.lock().await.get(profile_id).cloned();
        match session {
            Some(session) => session.status(0).await,
            None => ProfileRuntimeStatus {
                profile_id: profile_id.to_string(),
                generation: 0,
                connected: false,
                tunnel_active: false,
                tunnel_local_port: None,
                open_sessions: 0,
                active_queries: 0,
                server_version: None,
            },
        }
    }

    /// 订阅频道：后台长任务把消息经 Tauri Channel 推给前端。
    /// 返回 sub_id，用于 `unsubscribe`。
    pub async fn subscribe(
        &self,
        session: Arc<RedisSession>,
        db: i64,
        channel: String,
        sink: crate::host::Channel<serde_json::Value>,
    ) -> Result<String, DbErrorInfo> {
        let mut pubsubs = self.pubsubs.lock().await;
        if pubsubs.len() >= PUBSUB_MAX {
            return Err(DbErrorInfo::new(
                "query",
                format!("订阅数已达上限（{PUBSUB_MAX}）：请先取消不需要的订阅"),
            ));
        }
        if pubsubs
            .values()
            .any(|task| task.profile_id == session.profile.id && task.channel == channel)
        {
            return Err(DbErrorInfo::new(
                "query",
                format!("频道 {channel} 已在订阅中"),
            ));
        }
        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel::<()>();
        let sub_id = uuid::Uuid::new_v4().to_string();
        let profile_id = session.profile.id.clone();
        let profile_id_for_task = profile_id.clone();
        let channel_for_task = channel.clone();
        let sub_id_for_task = sub_id.clone();

        // cluster 模式的 pub/sub 需要按节点广播，MVP 不支持。
        // 订阅用**独立的物理连接**（同一连接上的订阅会污染普通命令流）。
        let pubsub = build_pubsub_connection(&session, db).await?;

        let handle = tokio::spawn(async move {
            run_pubsub_loop(
                pubsub,
                channel_for_task,
                sink,
                cancel_rx,
                sub_id_for_task,
                profile_id_for_task,
            )
            .await;
        });
        pubsubs.insert(
            sub_id.clone(),
            PubSubTask {
                profile_id,
                channel,
                cancel: Some(cancel_tx),
                handle,
            },
        );
        Ok(sub_id)
    }

    pub async fn unsubscribe(&self, sub_id: &str) {
        if let Some(task) = self.pubsubs.lock().await.remove(sub_id) {
            drop(task);
        }
    }
}

/// 为订阅建一条专用连接（standalone/sentinel；cluster 不支持，见上）。
async fn build_pubsub_connection(
    session: &RedisSession,
    db: i64,
) -> Result<redis::aio::PubSub, DbErrorInfo> {
    let (host, port) = session.connect_addr.clone().ok_or_else(|| {
        DbErrorInfo::new(
            "query",
            "cluster 模式的订阅暂不支持：请改用 standalone/sentinel 连接",
        )
    })?;
    if session.profile.tls_mode != TLS_DISABLED && session.tunnel.is_some() {
        return Err(DbErrorInfo::new(
            "config",
            "Redis 的 TLS 与 SSH 隧道暂不支持同时使用",
        ));
    }
    let info = connection_info(&host, port, db, &session.profile, session.password.clone())?;
    let client =
        redis::Client::open(info).map_err(|error| DbErrorInfo::new("query", format!("{error}")))?;
    let pubsub = tokio::time::timeout(
        Duration::from_millis(session.profile.connect_timeout_ms.max(1_000)),
        client.get_async_pubsub(),
    )
    .await
    .map_err(|_| DbErrorInfo::new("query", "订阅连接超时"))?
    .map_err(|error| DbErrorInfo::new("query", format!("订阅连接失败：{error}")))?;
    Ok(pubsub)
}

/// 订阅循环：PUSH 消息逐条经 Channel 推给前端，取消位触发时退出。
async fn run_pubsub_loop(
    mut pubsub: redis::aio::PubSub,
    channel: String,
    sink: crate::host::Channel<serde_json::Value>,
    mut cancel_rx: tokio::sync::oneshot::Receiver<()>,
    sub_id: String,
    profile_id: String,
) {
    use futures_util::StreamExt;
    if let Err(error) = pubsub.subscribe(&channel).await {
        let _ = sink.send(serde_json::json!({
            "event": "error",
            "subId": sub_id,
            "message": format!("订阅失败：{error}"),
        }));
        return;
    }
    let _ = sink.send(serde_json::json!({
        "event": "subscribed",
        "subId": sub_id,
        "channel": channel,
    }));
    let mut stream = pubsub.on_message();
    loop {
        tokio::select! {
            _ = &mut cancel_rx => break,
            message = stream.next() => {
                match message {
                    Some(message) => {
                        // 消息字节一律 Base64 编码推送：不做有损 UTF-8 转换，
                        // 二进制消息原样到达，前端自行尝试解码显示。
                        let payload = BASE64_STANDARD.encode(message.get_payload_bytes());
                        let _ = sink.send(serde_json::json!({
                            "event": "message",
                            "subId": sub_id,
                            "profileId": profile_id,
                            "channel": message.get_channel_name(),
                            "messageBase64": payload,
                        }));
                    }
                    None => {
                        let _ = sink.send(serde_json::json!({
                            "event": "closed",
                            "subId": sub_id,
                            "message": "订阅连接已断开",
                        }));
                        break;
                    }
                }
            }
        }
    }
    let _ = sink.send(serde_json::json!({ "event": "unsubscribed", "subId": sub_id }));
}
