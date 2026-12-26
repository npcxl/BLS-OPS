//! Only the isolated read-only measurement may be retried. No writes, event
//! processing, notifications or user SQL run inside this loop.
use crate::database::DbErrorInfo;
use anyhow::Result;
use std::{fmt, future::Future, time::Duration};

const ATTEMPTS: u8 = 3;

#[derive(Debug)]
struct ConnectionFailure {
    message: &'static str,
    transient: bool,
    exhausted: bool,
}
impl fmt::Display for ConnectionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)?;
        if self.exhausted {
            f.write_str("（已尝试 3 次）")?;
        }
        Ok(())
    }
}
impl std::error::Error for ConnectionFailure {}

fn issue(message: &'static str, transient: bool) -> anyhow::Error {
    ConnectionFailure {
        message,
        transient,
        exhausted: false,
    }
    .into()
}

pub(super) fn timeout(network: bool) -> anyhow::Error {
    issue("数据库采集超时", network)
}

// Prefer server codes and driver stages. Some transports (notably Redis and
// SSH) wrap network and authentication failures in the same stage. Never
// return raw driver messages, which can contain addresses or credentials.
pub(super) fn failure(e: DbErrorInfo) -> anyhow::Error {
    let text = e.message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let stage = e.stage.as_str();
    let sql = e.sql_state.as_deref().unwrap_or_default();
    let permanent = |s| issue(s, false);
    let network = |s| issue(s, true);
    match e.code {
        Some(1044 | 1142 | 1143 | 1227 | 1792) => return permanent("数据库只读权限不足"),
        Some(1251 | 1524 | 2059) => return permanent("数据库认证插件不可用，请核对账号的认证方式"),
        Some(1045 | 1698) => return permanent("数据库认证失败，请核对已保存的凭据"),
        Some(1049) => return permanent("默认数据库不存在，请核对数据库名"),
        Some(1129 | 1130) => return permanent("数据库拒绝此来源，请核对访问白名单和账号授权"),
        Some(1040 | 1203) => return permanent("数据库连接数已达上限，请检查连接占用"),
        Some(3159 | 2026) => return permanent("数据库要求安全连接，请核对 TLS 设置和证书"),
        Some(2006 | 2013) => return network("数据库连接中断，请检查网络和服务状态"),
        _ => {}
    }
    match stage {
        "tls" => return permanent("数据库 TLS 校验失败，请核对证书和主机名"),
        "permission" => return permanent("数据库只读权限不足"),
        "database" => return permanent("无法访问默认数据库，请核对数据库名和权限"),
        "config" if has(&["钥匙串"]) => {
            return permanent("无法读取系统钥匙串，请重新保存数据库密码")
        }
        "config" | "unsupported" => return permanent("请核对数据库连接配置和引擎支持"),
        "ssh_tunnel" if has(&["指纹", "host key"]) => {
            return permanent("请先在服务器连接中核对 SSH 主机指纹")
        }
        "ssh_tunnel" if has(&["认证", "authentication", "permission denied", "密码"]) => {
            return permanent("SSH 认证失败，请核对隧道凭据")
        }
        _ => {}
    }
    if has(&["noperm"]) || sql == "42501" {
        return permanent("数据库只读权限不足");
    }
    if sql.starts_with("28")
        || has(&[
            "wrongpass",
            "noauth",
            "authentication failed",
            "invalid password",
            "access denied",
            "authentication error",
        ])
    {
        return permanent("数据库认证失败，请核对已保存的凭据");
    }
    if has(&["certificate", "tls", "ssl error"]) {
        return permanent("数据库要求安全连接，请核对 TLS 设置和证书");
    }
    if has(&[
        "端口拒绝",
        "connection refused",
        "actively refused",
        "os error 10061",
        "积极拒绝",
    ]) {
        return permanent("连接被拒绝，请检查地址、端口和数据库服务");
    }
    if has(&[
        "域名解析失败",
        "failed to lookup",
        "name or service not known",
        "no such host",
        "os error 11001",
    ]) {
        return permanent("域名解析失败，请检查主机名和 DNS 设置");
    }
    if stage == "auth" && !text.starts_with("ping 失败") {
        return permanent("数据库认证失败，请核对已保存的凭据");
    }
    if stage == "timeout" || has(&["超时", "timed out", "timeout", "os error 10060"]) {
        return network("数据库连接超时，请检查网络、端口和防火墙");
    }
    if has(&["握手阶段关闭"]) {
        return network("服务器在握手时关闭连接，请检查端口、TLS 设置和访问白名单");
    }
    if matches!(sql, "57P01" | "57P02" | "57P03")
        || sql == "08006"
        || sql == "08001"
        || has(&[
            "connection reset",
            "broken pipe",
            "connection closed",
            "unexpected eof",
            "连接已断开",
            "os error 10054",
            "network is unreachable",
            "network unreachable",
            "no route to host",
            "temporary failure",
            "连接被重置",
        ])
    {
        return network("数据库连接中断，请检查网络和服务状态");
    }
    if stage == "ssh_tunnel" {
        return permanent("数据库隧道未就绪，请核对 SSH 连接");
    }
    if stage == "auth" {
        return permanent("数据库认证失败，请核对已保存的凭据");
    }
    if matches!(stage, "tcp" | "connect" | "sentinel") {
        return issue(
            "无法连接数据库，请检查地址、端口和网络",
            e.code.is_none() && (e.retryable || has(&["error connecting to server", "io error"])),
        );
    }
    if stage == "query" {
        return permanent("已连接数据库，但只读会话初始化失败，请检查引擎兼容性和权限");
    }
    permanent("未能完成数据库检查，请核对连接和读取权限")
}

pub(super) async fn retry<T, F: Future<Output = Result<T>>>(
    delay: Duration,
    mut read: impl FnMut(u8) -> F,
) -> Result<T> {
    let mut attempt = 1;
    loop {
        match read(attempt).await {
            Ok(value) => return Ok(value),
            Err(mut error) => {
                let Some(cause) = error.downcast_mut::<ConnectionFailure>() else {
                    return Err(error);
                };
                if !cause.transient {
                    return Err(error);
                }
                if attempt == ATTEMPTS {
                    cause.exhausted = true;
                    return Err(error);
                }
                tokio::time::sleep(delay * u32::from(attempt)).await;
                attempt += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::ready;

    #[tokio::test]
    async fn transient_network_reconnects_and_returns_one_result() {
        let mut attempts = vec![];
        let value = retry(Duration::ZERO, |n| {
            attempts.push(n);
            ready(if n < 3 {
                Err(failure(DbErrorInfo::new("tcp", "连接超时")))
            } else {
                Ok(42)
            })
        })
        .await
        .unwrap();
        assert_eq!(value, 42);
        assert_eq!(attempts, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn exhausted_retry_reports_reason_without_driver_text() {
        for (stage, text) in [
            ("tcp", "connection reset by peer"),
            ("connect", "连接超时"),
            ("ssh_tunnel", "operation timed out"),
            ("tcp", "error connecting to server"),
        ] {
            let mut count = 0;
            let err = retry(Duration::ZERO, |_| {
                count += 1;
                ready(Err::<(), _>(failure(DbErrorInfo::new(
                    stage,
                    format!("{text} private-context"),
                ))))
            })
            .await
            .unwrap_err()
            .to_string();
            assert_eq!(count, 3);
            assert!(err.contains("3 次"));
            assert!(!err.contains("private-context"));
        }
    }

    #[tokio::test]
    async fn permanent_failures_stop_even_if_driver_suggests_retry() {
        for (stage, code, msg, expected) in [
            ("query", 0, "session init failed", "只读会话"),
            ("tcp", 1251, "plugin", "认证方式"),
            ("auth", 1045, "access denied", "认证"),
            ("database", 1044, "access denied", "权限"),
            ("database", 1049, "unknown database", "数据库名"),
            ("permission", 1227, "denied", "权限"),
            ("tcp", 1130, "host", "白名单"),
            ("tls", 0, "handshake", "TLS"),
            ("tcp", 0, "域名解析失败", "域名"),
            ("tcp", 0, "端口拒绝连接（没有服务在监听）", "端口"),
            ("connect", 0, "WRONGPASS", "认证"),
            ("ssh_tunnel", 0, "SSH 主机指纹发生变化", "指纹"),
            ("config", 0, "无法从系统钥匙串读取数据库密码", "钥匙串"),
        ] {
            let mut count = 0;
            let err = retry(Duration::ZERO, |_| {
                count += 1;
                let mut e =
                    DbErrorInfo::new(stage, format!("{msg} private-context")).retryable(true);
                if code != 0 {
                    e.code = Some(code);
                }
                ready(Err::<(), _>(failure(e)))
            })
            .await
            .unwrap_err()
            .to_string();
            assert_eq!(count, 1, "{stage} {code}");
            assert!(err.contains(expected), "{err}");
            assert!(!err.contains("private-context"));
        }
    }

    #[tokio::test]
    async fn stale_target_during_backoff_stops_the_next_connection() {
        let mut n = 0;
        let err = retry(Duration::ZERO, |_| {
            n += 1;
            ready(Err::<(), _>(if n == 1 {
                failure(DbErrorInfo::new("tcp", "连接超时"))
            } else {
                anyhow::anyhow!("目标已变更")
            }))
        })
        .await
        .unwrap_err();
        assert_eq!(n, 2);
        assert_eq!(err.to_string(), "目标已变更");
    }
}
