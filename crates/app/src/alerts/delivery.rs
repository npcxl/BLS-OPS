//! Native adapter for the existing Work notification protocol.
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
#[path = "smtp.rs"]
mod smtp;
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, Url};
use ring::hmac;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Deserialize, Serialize)]
pub(super) struct ChannelInput {
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) endpoint: String,
    pub(super) secret: String,
    pub(super) recipient: String,
    pub(super) sender: String,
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

pub(super) fn validate(cfg: &ChannelInput) -> Result<()> {
    if cfg.kind == "smtp" {
        return smtp::validate(cfg);
    }
    endpoint(cfg, chrono::Utc::now().timestamp_millis()).map(drop)
}
pub(super) async fn send(cfg: ChannelInput, subject: &str, summary: &str, id: &str) -> Result<()> {
    validate(&cfg)?;
    if cfg.kind == "smtp" {
        return smtp::send(&cfg, subject, summary, id).await;
    }

    let url = endpoint(&cfg, chrono::Utc::now().timestamp_millis())?;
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
    let client = rust_ops_common::network::apply(Client::builder().no_proxy())
        .redirect(reqwest::redirect::Policy::none())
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
                json!({"id":id,"title":subject,"message":summary,"source":"Airlock"})
            };
            req.header("Idempotency-Key", id).json(&body)
        }
    };
    let request = req
        .build()
        .map_err(|_| anyhow::anyhow!("通知请求格式错误"))?;
    let mut response = client
        .execute(request)
        .await
        .map_err(|_| anyhow::anyhow!("通知请求结果未知，请核对接收记录"))?;
    ensure!(
        response.status().is_success(),
        "通知接口返回 HTTP {}",
        response.status().as_u16()
    );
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
            anyhow::bail!(
                "机器人拒绝，错误码 {}",
                reply["errcode"].as_i64().unwrap_or(-1)
            );
        }
    }
    Ok(())
}
