use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rustls::{pki_types::ServerName, ClientConfig, RootCertStore};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_rustls::{client::TlsStream, TlsConnector};

#[derive(Serialize, Deserialize, Clone)]
pub struct MailConfig {
    host: String,
    sender: String,
    recipient: String,
}

pub(super) fn config(c: &Connection) -> Result<Option<(MailConfig, String)>> {
    let row: Option<(String, String)> = c
        .query_row(
            "SELECT config,credential FROM security_mail WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((cfg, key)) => Ok(Some((serde_json::from_str(&cfg)?, key))),
    }
}

fn validate(cfg: &MailConfig) -> Result<()> {
    safe::validate_hostname(&cfg.host, "SMTP")?;
    safe::validate_email(&cfg.sender)?;
    safe::validate_email(&cfg.recipient)?;
    ensure!(
        !cfg.host.contains('*') && !cfg.sender.contains('*') && !cfg.recipient.contains('*'),
        "邮件地址无效"
    );
    Ok(())
}

type Stream = BufReader<TlsStream<TcpStream>>;
async fn reply(stream: &mut Stream, expected: u16) -> Result<String> {
    let mut caps = String::new();
    for _ in 0..32 {
        let mut data = Vec::new();
        (&mut *stream)
            .take(2048)
            .read_until(b'\n', &mut data)
            .await?;
        ensure!(data.len() >= 5 && data.ends_with(b"\r\n"), "SMTP 响应异常");
        let code = std::str::from_utf8(&data[..3])?.parse::<u16>()?;
        ensure!(code == expected, "SMTP 返回 {code}，请核对发件权限和授权码");
        caps.push_str(&String::from_utf8_lossy(&data[4..]));
        if data[3] == b' ' {
            return Ok(caps);
        }
        ensure!(data[3] == b'-', "SMTP 响应异常");
    }
    anyhow::bail!("SMTP 响应过长")
}

async fn command(s: &mut Stream, text: &str, code: u16) -> Result<String> {
    s.get_mut()
        .write_all(format!("{text}\r\n").as_bytes())
        .await?;
    s.get_mut().flush().await?;
    reply(s, code).await
}

pub(super) async fn send(
    cfg: &MailConfig,
    key: &str,
    subject: &str,
    body: &str,
    id: &str,
    submitted: &AtomicBool,
) -> Result<()> {
    validate(cfg)?;
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let remote = TcpStream::connect((cfg.host.as_str(), 465))
        .await
        .context("SMTP 连接失败")?;
    let tls = TlsConnector::from(Arc::new(tls))
        .connect(ServerName::try_from(cfg.host.clone())?, remote)
        .await
        .context("SMTP 证书或 TLS 握手失败")?;
    let mut s = BufReader::new(tls);
    reply(&mut s, 220).await?;
    let caps = command(&mut s, "EHLO [127.0.0.1]", 250)
        .await?
        .to_ascii_uppercase();
    let secret =
        crate::keyring::read_secret(key).map_err(|_| anyhow::anyhow!("请重新保存邮件授权码"))?;
    if caps
        .lines()
        .any(|l| l.starts_with("AUTH ") && l.split_whitespace().any(|s| s == "PLAIN"))
    {
        let auth = STANDARD.encode(format!("\0{}\0{}", cfg.sender, secret));
        command(&mut s, &format!("AUTH PLAIN {auth}"), 235).await?;
    } else if caps
        .lines()
        .any(|l| l.starts_with("AUTH ") && l.split_whitespace().any(|s| s == "LOGIN"))
    {
        command(&mut s, "AUTH LOGIN", 334).await?;
        command(&mut s, &STANDARD.encode(&cfg.sender), 334).await?;
        command(&mut s, &STANDARD.encode(secret), 235).await?;
    } else {
        anyhow::bail!("SMTP 不支持 PLAIN 或 LOGIN")
    }
    command(&mut s, &format!("MAIL FROM:<{}>", cfg.sender), 250).await?;
    command(&mut s, &format!("RCPT TO:<{}>", cfg.recipient), 250).await?;
    command(&mut s, "DATA", 354).await?;
    let encoded = STANDARD.encode(body);
    let content = encoded
        .as_bytes()
        .chunks(76)
        .map(|chunk| String::from_utf8_lossy(chunk).to_string())
        .collect::<Vec<_>>()
        .join("\r\n");
    let msg=format!("Date: {}\r\nFrom: {}\r\nTo: {}\r\nSubject: {}\r\nMessage-ID: <{}@{}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n.",
        chrono::Utc::now().to_rfc2822(),cfg.sender,cfg.recipient,subject,id,cfg.host,content);
    submitted.store(true, Ordering::SeqCst);
    command(&mut s, &msg, 250).await?;
    let _ = s.get_mut().write_all(b"QUIT\r\n").await;
    Ok(())
}

#[tauri::command]
pub async fn security_mail(
    state: State<'_, AppState>,
    action: String,
    settings: Option<MailConfig>,
    password: Option<String>,
) -> Result<(), String> {
    ipc(async {
        if action == "test" {
            let (cfg, key) = config(&state.db.open()?)?.context("请先保存邮件配置")?;
            let sent = AtomicBool::new(false);
            tokio::time::timeout(
                Duration::from_secs(25),
                send(
                    &cfg,
                    &key,
                    "BLS-OPS security notification check",
                    "这是一封由用户主动发送的安全中心测试邮件。",
                    &uid(),
                    &sent,
                ),
            )
            .await
            .context("邮件请求超时，请核对收件箱")??;
            return Ok(());
        }
        let mut c = state.db.open()?;
        let old = config(&c)?.map(|v| v.1);
        let tx = c.transaction()?;
        if action == "save" {
            let cfg = settings.context("缺少邮件配置")?;
            validate(&cfg)?;
            let password = password
                .filter(|p| !p.is_empty() && p.len() < 1024)
                .context("请输入邮件授权码")?;
            let key = format!("security-smtp:{}", uid());
            crate::keyring::save_secret(&key, &password)
                .map_err(|_| anyhow::anyhow!("凭据管理器写入失败"))?;
            tx.execute(
                "INSERT OR REPLACE INTO security_mail(id,config,credential) VALUES(1,?1,?2)",
                params![serde_json::to_string(&cfg)?, key],
            )?;
            tx.execute(
                "INSERT INTO notify_channel(id,kind,name,created) VALUES(?1,'smtp','SMTP',?2)",
                params![key, AppDb::now()],
            )?;
        } else {
            ensure!(action == "remove", "未知操作");
            tx.execute("DELETE FROM security_mail", [])?;
        }
        if let Some(ref id) = old {
            tx.execute("DELETE FROM notify_channel WHERE id=?1", [id])?;
            notify::detach(&tx, id)?;
            tx.execute(
                "UPDATE security_outbox SET state='cancelled' WHERE state='queued'",
                [],
            )?;
        }
        audit(&tx, "", "mail", &action)?;
        tx.commit()?;
        if let Some(key) = old {
            let _ = crate::keyring::delete_secret(&key);
        }
        Ok(())
    }
    .await)
}

pub(super) fn cancel(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE notify_job SET status='cancelled' WHERE owner=?1 AND status='queued'",
        [id],
    )?;
    c.execute(
        "UPDATE security_outbox SET state='cancelled' WHERE state='queued' AND incident_id IN
        (SELECT id FROM security_incident WHERE watch_id=?1)",
        [id],
    )?;
    Ok(())
}

struct Letter {
    id: String,
    config: MailConfig,
    key: String,
    subject: String,
    body: String,
    attempts: i64,
}
fn next(c: &Connection) -> Result<Option<Letter>> {
    let Some((cfg, key)) = config(c)? else {
        return Ok(None);
    };
    let now = AppDb::now();
    let letter=c.query_row("SELECT o.id,o.attempts,o.phase,i.signal,i.count,i.id,i.server_id,i.last_seen
        FROM security_outbox o JOIN security_incident i ON i.id=o.incident_id JOIN security_watch w ON w.id=i.watch_id
        WHERE o.state='queued' AND o.next_at<=?1 AND o.destination=?2 AND w.enabled=1 AND w.mail>=i.severity
        AND i.muted_until<=?1 AND i.status NOT IN ('closed','false_positive')
        AND (o.phase='recovered' OR (i.status!='recovered' AND o.phase='P'||i.severity))
        ORDER BY i.severity,o.next_at LIMIT 1",params![now,key],|r|{
            let phase:String=r.get(2)?;
            let signal:String=r.get(3)?;
            let incident:String=r.get(5)?;
            let server:String=r.get(6)?;
            let count:i64=r.get(4)?;
            let time:i64=r.get(7)?;
            let when=chrono::DateTime::<chrono::Utc>::from_timestamp_millis(time).map(|t|t.to_rfc3339()).unwrap_or_default();
            Ok(Letter{id:r.get(0)?,attempts:r.get(1)?,config:cfg,key:key.clone(),
                subject:format!("[BLS-OPS] {phase} {signal}"),
                body:format!("安全中心 · {phase}\n服务器编号 {server}\n事件 {incident}\n信号 {signal}\n最近观测 {when}\n观测下界 {count} 次\n请打开 Work 安全中心核对。该信号本身不能证明入侵成功。")})
        }).optional()?;
    if let Some(ref l) = letter {
        if c.execute("UPDATE security_outbox SET state='sending',attempts=attempts+1 WHERE id=?1 AND state='queued'",[&l.id])?==0{return Ok(None)}
    }
    Ok(letter)
}

pub(super) async fn run(state: AppState) {
    if let Ok(c) = state.db.open() {
        let _ = c.execute(
            "UPDATE security_outbox SET state='unknown' WHERE state='sending'",
            [],
        );
    }
    loop {
        tokio::time::sleep(Duration::from_secs(4)).await;
        let Ok(Some(l)) = state.db.open().and_then(|c| next(&c)) else {
            continue;
        };
        let submitted = AtomicBool::new(false);
        let result = tokio::time::timeout(
            Duration::from_secs(25),
            send(&l.config, &l.key, &l.subject, &l.body, &l.id, &submitted),
        )
        .await
        .context("SMTP 超时")
        .and_then(|r| r);
        let (status, reason) = match result {
            Ok(()) => ("accepted", String::new()),
            Err(e) if submitted.load(Ordering::SeqCst) => ("unknown", e.to_string()),
            Err(e) if l.attempts < 2 => ("queued", e.to_string()),
            Err(e) => ("failed", e.to_string()),
        };
        if let Ok(c) = state.db.open() {
            let delay = if status != "queued" {
                0
            } else if l.attempts == 0 {
                30000
            } else {
                120000
            };
            let _ = c.execute(
                "UPDATE security_outbox SET state=?2,reason=?3,next_at=?4 WHERE id=?1",
                params![l.id, status, reason, AppDb::now() + delay],
            );
        }
    }
}
