//! SMTP over TLS, with the same LOGIN/PLAIN policy as existing Work.
use super::ChannelInput;
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rustls::{pki_types::ServerName, ClientConfig, RootCertStore};
use std::sync::Arc;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_rustls::{client::TlsStream, TlsConnector};

fn email(s: &str) -> bool {
    s.len() <= 254
        && s.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty()
                && user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
                && domain(host)
        })
}
fn domain(s: &str) -> bool {
    s.contains('.')
        && s.len() <= 253
        && s.split('.').all(|x| {
            !x.is_empty()
                && x.len() <= 63
                && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
pub(super) fn validate(cfg: &ChannelInput) -> Result<()> {
    ensure!(
        domain(&cfg.endpoint) && email(&cfg.sender) && email(&cfg.recipient),
        "请填写 SMTP 域名、发件人和收件人邮箱"
    );
    ensure!(
        !cfg.secret.is_empty()
            && cfg.secret.len() <= 512
            && !cfg.secret.chars().any(char::is_control),
        "请填写有效授权码"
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

pub(super) async fn send(cfg: &ChannelInput, subject: &str, summary: &str, id: &str) -> Result<()> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let remote = TcpStream::connect((cfg.endpoint.as_str(), 465))
        .await
        .context("SMTP 连接失败")?;
    let tls = TlsConnector::from(Arc::new(tls))
        .connect(ServerName::try_from(cfg.endpoint.clone())?, remote)
        .await
        .context("SMTP 证书或 TLS 握手失败")?;
    let mut s = BufReader::new(tls);
    reply(&mut s, 220).await?;
    let caps = command(&mut s, "EHLO [127.0.0.1]", 250)
        .await?
        .to_ascii_uppercase();
    let secret = &cfg.secret;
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
    let message = STANDARD.encode(summary);
    let msg=format!("Date: {}\r\nFrom: <{}>\r\nTo: <{}>\r\nMessage-ID: <{id}@{}>\r\nSubject: =?UTF-8?B?{}?=\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{message}\r\n",chrono::Utc::now().to_rfc2822(),cfg.sender,cfg.recipient,cfg.endpoint,STANDARD.encode(subject));
    command(&mut s, &format!("{msg}."), 250).await?;
    let _ = s.get_mut().write_all(b"QUIT\r\n").await;
    Ok(())
}
