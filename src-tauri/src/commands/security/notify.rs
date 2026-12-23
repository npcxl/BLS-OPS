use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, Url};
use ring::hmac;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Deserialize, Serialize)]
pub struct ChannelInput {
    kind: String,
    name: String,
    endpoint: String,
    secret: String,
    recipient: String,
    sender: String,
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_documentation()
                || v.is_unspecified()
                || v.is_broadcast()
                || matches!(
                    v.octets(),
                    [0, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [198, 18..=19, ..]
                        | [224..=255, ..]
                ))
        }
        IpAddr::V6(v) => v
            .to_ipv4_mapped()
            .map(|x: Ipv4Addr| public(IpAddr::V4(x)))
            .unwrap_or_else(|| {
                let s = v.segments();
                (0x2000..0x4000).contains(&s[0])
                    && s[0] != 0x2002
                    && !(s[0] == 0x2001 && matches!(s[1], 0..=511 | 0xdb8))
            }),
    }
}

fn phone(v: &str) -> bool {
    v.starts_with('+') && (8..=16).contains(&v.len()) && v[1..].bytes().all(|b| b.is_ascii_digit())
}

fn endpoint(input: &ChannelInput, at: i64) -> Result<Url> {
    ensure!(
        !input.name.trim().is_empty()
            && input.name.len() <= 96
            && !input.name.contains("://")
            && !input.name.chars().any(char::is_control),
        "请填写渠道简称，不要包含地址或密钥"
    );
    ensure!(
        input.secret.len() <= 512 && !input.secret.chars().any(char::is_control),
        "凭据格式错误"
    );
    if input.kind == "twilio" {
        ensure!(
            input.endpoint.starts_with("AC")
                && input.endpoint.len() == 34
                && input.endpoint[2..].bytes().all(|b| b.is_ascii_hexdigit())
                && !input.secret.is_empty()
                && phone(&input.sender)
                && phone(&input.recipient),
            "请输入 Account SID、Auth Token 和带国际区号的手机号"
        );
        return Ok(Url::parse(&format!(
            "https://api.twilio.com/2010-04-01/Accounts/{}/Messages.json",
            input.endpoint
        ))?);
    }
    let mut url = Url::parse(input.endpoint.trim()).context("请输入 HTTPS 地址")?;
    ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.domain().is_some()
            && input.endpoint.len() <= 1400,
        "仅支持不含账号密码的 HTTPS 域名地址"
    );
    let has = |key: &str| url.query_pairs().any(|(k, v)| k == key && !v.is_empty());
    match input.kind.as_str() {
        "dingtalk" => {
            ensure!(
                url.domain() == Some("oapi.dingtalk.com")
                    && url.port().is_none()
                    && url.path() == "/robot/send"
                    && has("access_token")
                    && !has("sign")
                    && !has("timestamp"),
                "请粘贴完整的钉钉机器人 Webhook"
            );
            if !input.secret.is_empty() {
                let key = hmac::Key::new(hmac::HMAC_SHA256, input.secret.as_bytes());
                let tag = hmac::sign(&key, format!("{at}\n{}", input.secret).as_bytes());
                url.query_pairs_mut()
                    .append_pair("timestamp", &at.to_string())
                    .append_pair("sign", &STANDARD.encode(tag.as_ref()));
            }
        }
        "wecom" => ensure!(
            url.domain() == Some("qyapi.weixin.qq.com")
                && url.port().is_none()
                && url.path() == "/cgi-bin/webhook/send"
                && has("key"),
            "请粘贴完整的企业微信群机器人 Webhook"
        ),
        "webhook" => {}
        "sms" => ensure!(phone(&input.recipient), "请填写带国际区号的手机号"),
        _ => anyhow::bail!("不支持的渠道"),
    }
    Ok(url)
}

async fn deliver(
    channel: &str,
    subject: &str,
    summary: &str,
    id: &str,
    submitted: &AtomicBool,
    state: &AppState,
) -> Result<()> {
    if channel.starts_with("security-smtp:") {
        let (cfg, key) = mail::config(&state.db.open()?)?.context("邮件配置不可用")?;
        ensure!(channel == key, "邮件配置已改变");
        let notice = mail_view::queued(&state.db.open()?, id, cfg.include_ip)?;
        return mail::send(&cfg, &key, &notice, id, submitted).await;
    }
    let raw =
        crate::keyring::read_secret(channel).map_err(|_| anyhow::anyhow!("无法读取渠道凭据"))?;
    let cfg: ChannelInput = serde_json::from_str(&raw).context("请重新配置渠道")?;
    let url = endpoint(&cfg, AppDb::now())?;
    let domain = url.domain().context("无效域名")?.to_owned();
    let addrs =
        tokio::net::lookup_host((domain.as_str(), url.port_or_known_default().unwrap_or(443)))
            .await
            .context("域名解析失败")?
            .collect::<Vec<_>>();
    ensure!(
        !addrs.is_empty() && addrs.iter().all(|a| public(a.ip())),
        "通知地址必须指向公网 HTTPS 服务"
    );
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .resolve_to_addrs(&domain, &addrs)
        .timeout(Duration::from_secs(15))
        .build()?;
    let text = format!("{subject}\n{summary}");
    let req = client.post(url);
    let req = match cfg.kind.as_str() {
        "wecom" | "dingtalk" => req.json(&json!({"msgtype":"text","text":{"content":text}})),
        "twilio" => {
            let body = Url::parse("https://api.twilio.com/")?
                .query_pairs_mut()
                .append_pair("To", &cfg.recipient)
                .append_pair("From", &cfg.sender)
                .append_pair("Body", &text)
                .finish()
                .query()
                .unwrap_or_default()
                .to_string();
            req.basic_auth(&cfg.endpoint, Some(&cfg.secret))
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body)
        }
        _ => {
            let req = if cfg.secret.is_empty() {
                req
            } else {
                req.bearer_auth(&cfg.secret)
            };
            let body = if cfg.kind == "sms" {
                json!({"to":cfg.recipient,"message":text,"id":id})
            } else {
                json!({"id":id,"title":subject,"message":summary,"source":"BLS-OPS"})
            };
            req.header("Idempotency-Key", id).json(&body)
        }
    };
    let request = req
        .build()
        .map_err(|_| anyhow::anyhow!("通知请求格式错误"))?;
    submitted.store(true, Ordering::SeqCst);
    let mut response = client.execute(request).await.map_err(|e| {
        if e.is_connect() {
            submitted.store(false, Ordering::SeqCst);
        }
        anyhow::anyhow!("通知接口连接失败或响应中断")
    })?;
    let status = response.status();
    if !status.is_success() {
        if status.is_client_error() {
            submitted.store(false, Ordering::SeqCst);
        }
        anyhow::bail!("HTTP {}", status.as_u16())
    }
    if matches!(cfg.kind.as_str(), "wecom" | "dingtalk" | "twilio") {
        let mut bytes = vec![];
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!("响应中断"))?
        {
            ensure!(bytes.len() + chunk.len() <= 65536, "响应过大");
            bytes.extend_from_slice(&chunk);
        }
        let reply: Value = serde_json::from_slice(&bytes).context("通知接口未返回有效回执")?;
        if cfg.kind == "twilio" {
            ensure!(
                reply["sid"].is_string()
                    && !matches!(reply["status"].as_str(), Some("failed" | "undelivered")),
                "短信未确认受理"
            );
        } else if reply["errcode"].as_i64() != Some(0) {
            submitted.store(false, Ordering::SeqCst);
            anyhow::bail!(
                "机器人拒绝，错误码 {}",
                reply["errcode"].as_i64().unwrap_or(-1)
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub fn notification_channels(state: State<'_, AppState>) -> Result<Value, String> {
    ipc((|| {
        let c = state.db.open()?;
        let channels=rows(&c,"SELECT json_object('id',id,'kind',kind,'name',name,'enabled',enabled) FROM notify_channel ORDER BY created")?;
        let entries=rows(&c,"SELECT json_object('event',event,'channel',label,'phase',phase,'status',status,'time',updated,
            'attempts',attempts,'reason',reason) FROM notify_job ORDER BY updated DESC LIMIT 100")?;
        Ok(json!({"channels":channels,"entries":entries}))
    })())
}

#[tauri::command]
pub fn notification_create(state: State<'_, AppState>, input: ChannelInput) -> Result<(), String> {
    ipc((|| {
        endpoint(&input, AppDb::now())?;
        let data = serde_json::to_string(&input)?;
        ensure!(data.len() <= 2300, "配置过长");
        let c = state.db.open()?;
        let name = input.name.trim();
        let used: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM notify_channel WHERE name=?1)",
            [name],
            |r| r.get(0),
        )?;
        ensure!(!used, "请为渠道使用不同的名称");
        let id = format!("bls-notify:{}", uid());
        crate::keyring::save_secret(&id, &data)
            .map_err(|_| anyhow::anyhow!("无法写入本机凭据管理器"))?;
        if let Err(e) = c.execute(
            "INSERT INTO notify_channel(id,kind,name,created) VALUES(?1,?2,?3,?4)",
            params![id, input.kind, name, AppDb::now()],
        ) {
            let _ = crate::keyring::delete_secret(&id);
            return Err(e.into());
        }
        audit(&c, "", "channel", name)
    })())
}

#[tauri::command]
pub async fn notification_action(
    state: State<'_, AppState>,
    id: String,
    action: String,
) -> Result<(), String> {
    ipc(async {
        let name: String = state.db.open()?.query_row(
            "SELECT name FROM notify_channel WHERE id=?1 AND kind!='smtp'",
            [&id],
            |r| r.get(0),
        )?;
        if action == "test" {
            let sent = AtomicBool::new(false);
            return tokio::time::timeout(
                Duration::from_secs(22),
                deliver(
                    &id,
                    "[BLS-OPS] Test",
                    "安全中心通知测试",
                    &uid(),
                    &sent,
                    &state,
                ),
            )
            .await
            .context("通知请求超时")?;
        }
        let mut conn = state.db.open()?;
        let tx = conn.transaction()?;
        match action.as_str() {
            "remove" => {
                tx.execute("DELETE FROM notify_channel WHERE id=?1", [&id])?;
            }
            "enable" | "disable" => {
                tx.execute(
                    "UPDATE notify_channel SET enabled=?2 WHERE id=?1",
                    params![id, action == "enable"],
                )?;
            }
            _ => anyhow::bail!("未知操作"),
        }
        if action != "enable" {
            detach(&tx, &id)?;
        }
        audit(&tx, "", &action, &name)?;
        tx.commit()?;
        if action == "remove" {
            crate::keyring::delete_secret(&id)
                .map_err(|_| anyhow::anyhow!("已移除渠道，清理凭据失败"))?;
        }
        Ok(())
    }
    .await)
}

pub(super) fn detach(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE notify_job SET status='cancelled' WHERE channel=?1 AND status='queued'",
        [id],
    )?;
    c.execute("UPDATE security_watch SET channels=(SELECT json_group_array(value) FROM json_each(channels) WHERE value!=?1),
        mail=CASE WHEN json_array_length(channels)=1 THEN 0 ELSE mail END, revision=?2
        WHERE EXISTS(SELECT 1 FROM json_each(channels) WHERE value=?1)",params![id,uid()])?;
    Ok(())
}

pub(crate) fn validate_routes(c: &Connection, ids: &[String]) -> Result<()> {
    ensure!(
        ids.len() <= 20 && ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len(),
        "渠道重复或过多"
    );
    for id in ids {
        let enabled: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM notify_channel WHERE id=?1 AND enabled=1)",
            [id],
            |r| r.get(0),
        )?;
        ensure!(enabled, "通知渠道已变化，请重新选择");
    }
    Ok(())
}

pub(crate) fn queue(
    c: &Connection,
    ids: &[String],
    owner: &str,
    event: &str,
    phase: &str,
    summary: &str,
    dedup: &str,
) -> Result<()> {
    let now = AppDb::now();
    for id in ids {
        let Some(name) = c
            .query_row(
                "SELECT name FROM notify_channel WHERE id=?1 AND enabled=1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            continue;
        };
        let merge: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM notify_job WHERE channel=?1 AND dedup=?2 AND updated>?3
            AND status IN ('queued','sending','accepted'))",
            params![id, dedup, now - 600000],
            |r| r.get(0),
        )?;
        c.execute("INSERT OR IGNORE INTO notify_job(id,owner,event,phase,channel,label,status,summary,due,updated,dedup)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10)",params![uid(),owner,event,phase,id,name,
            if merge{"merged"}else{"queued"},summary,now,dedup])?;
    }
    Ok(())
}

pub(super) fn incident(c: &Connection, id: &str, phase: &str) -> Result<()> {
    let (server,watch,signal,site,route,count,channels,source):(String,String,String,String,String,i64,String,String)=c.query_row(
        "SELECT i.server_id,i.watch_id,i.signal,i.site,i.route,i.count,w.channels,w.source FROM security_incident i JOIN security_watch w ON i.watch_id=w.id WHERE i.id=?1",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)))?;
    let ids: Vec<String> = serde_json::from_str(&channels)?;
    // Merge one fleet-wide failure into a single notification per watch and
    // signal, while retaining one incident per affected container or pod.
    let dedup = if service_source(&source) {
        format!("{watch}:{signal}:{phase}")
    } else {
        format!("{watch}:{site}:{route}:{signal}:{phase}")
    };
    let summary = if source == "database" {
        let reason = if signal == "database_collection" {
            "连续采集失败，状态未知"
        } else {
            "连续超限"
        };
        format!(
            "数据库值守 {server}\n事件 {id}\n{site} · {reason} · {phase} · 请在安全中心核对读数"
        )
    } else {
        format!(
        "服务器 {server}\n事件 {id}\n信号 {signal} · 至少 {count} 次\n{} · 请在安全中心核对证据",
        chrono::Utc::now().to_rfc3339()
    )
    };
    queue(c, &ids, &watch, id, phase, &summary, &dedup)
}

struct Pending {
    id: String,
    channel: String,
    phase: String,
    summary: String,
    attempts: i64,
}
fn next(c: &Connection) -> Result<Option<Pending>> {
    let row=c.query_row("SELECT n.id,n.channel,n.phase,n.summary,n.attempts FROM notify_job n JOIN notify_channel h ON h.id=n.channel
        LEFT JOIN security_incident i ON i.id=n.event LEFT JOIN security_watch w ON w.id=i.watch_id
        WHERE n.status='queued' AND n.due<=?1 AND h.enabled=1 AND
        (n.owner='automation' OR (i.signal!='collection_disconnected' AND w.enabled=1 AND i.muted_until<=?1 AND i.status NOT IN ('closed','false_positive')
        AND w.mail>=i.severity AND (n.phase='recovered' OR (i.status!='recovered' AND n.phase='P'||i.severity))))
        ORDER BY n.due LIMIT 1",[AppDb::now()],|r|Ok(Pending{id:r.get(0)?,channel:r.get(1)?,phase:r.get(2)?,summary:r.get(3)?,attempts:r.get(4)?})).optional()?;
    if let Some(ref r) = row {
        if c.execute("UPDATE notify_job SET status='sending',attempts=attempts+1 WHERE id=?1 AND status='queued'",[&r.id])?!=1{return Ok(None)}
    }
    Ok(row)
}
pub(super) async fn dispatch(state: AppState) {
    if let Ok(c) = state.db.open() {
        let _ = c.execute(
            "UPDATE notify_job SET status='unknown' WHERE status='sending'",
            [],
        );
    }
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let Ok(Some(row)) = state.db.open().and_then(|c| next(&c)) else {
            continue;
        };
        let sent = AtomicBool::new(false);
        let title = format!("[BLS-OPS] {}", row.phase);
        let result = tokio::time::timeout(
            Duration::from_secs(25),
            deliver(&row.channel, &title, &row.summary, &row.id, &sent, &state),
        )
        .await
        .context("请求超时")
        .and_then(|r| r);
        let (status, reason) = match result {
            Ok(()) => ("accepted", String::new()),
            Err(e) if sent.load(Ordering::SeqCst) => ("unknown", e.to_string()),
            Err(e) if row.attempts < 2 && !e.to_string().starts_with("机器人拒绝") => {
                ("queued", e.to_string())
            }
            Err(e) => ("failed", e.to_string()),
        };
        let now = AppDb::now();
        if let Ok(c) = state.db.open() {
            let _ = c.execute(
                "UPDATE notify_job SET status=?2,reason=?3,updated=?4,due=?5 WHERE id=?1",
                params![
                    row.id,
                    status,
                    reason,
                    now,
                    now + if row.attempts == 0 { 30000 } else { 120000 }
                ],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channel_fanout_dedup_and_disable_are_isolated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../db/security.sql"))
            .unwrap();
        db.execute_batch(
            "ALTER TABLE security_watch ADD COLUMN channels TEXT NOT NULL DEFAULT '[]'",
        )
        .unwrap();
        db.execute_batch(include_str!("../../db/notification_channels.sql"))
            .unwrap();
        db.execute_batch("INSERT INTO notify_channel(id,name,kind,created) VALUES('a','one','wecom',0),('b','two','sms',0);
            INSERT INTO security_watch(id,server_id,binding,source,path,enabled,threshold,ai,mail,revision,channels)
            VALUES('w','s','{}','access','/var/log/access.log',1,20,'',2,'1',json_array('a','b'))").unwrap();
        let ids = vec!["a".to_string(), "b".to_string()];
        for event in ["e1", "e1", "e2"] {
            queue(&db, &ids, "w", event, "P2", "summary", "bucket").unwrap();
        }
        let count = |state: &str| {
            db.query_row(
                "SELECT count(*) FROM notify_job WHERE status=?1",
                [state],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
        };
        assert_eq!(count("queued"), 2);
        assert_eq!(count("merged"), 2);
        detach(&db, "a").unwrap();
        assert_eq!(count("queued"), 1);
        assert_eq!(count("cancelled"), 1);
        assert_eq!(
            db.query_row(
                "SELECT json_extract(channels,'$[0]') FROM security_watch",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "b"
        );
    }
    #[test]
    fn private_destinations_are_rejected() {
        for ip in [
            "127.0.0.1",
            "10.1.1.1",
            "169.254.169.254",
            "::1",
            "::ffff:192.168.1.2",
            "fc00::1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("1.1.1.1".parse().unwrap()));
    }
    #[test]
    fn robot_signature_and_host_binding() {
        let mut req = ChannelInput {
            kind: "dingtalk".into(),
            name: "test".into(),
            endpoint: "https://oapi.dingtalk.com/robot/send?access_token=demo".into(),
            secret: "demo".into(),
            recipient: String::new(),
            sender: String::new(),
        };
        let url = endpoint(&req, 123).unwrap();
        assert!(url
            .query_pairs()
            .any(|(k, v)| k == "timestamp" && v == "123"));
        assert!(url.query_pairs().any(|(k, v)| k == "sign" && v.len() == 44));
        req.endpoint = "https://oapi.dingtalk.com.invalid/robot/send?access_token=demo".into();
        assert!(endpoint(&req, 123).is_err());
    }
}
