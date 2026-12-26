use super::*;

// ---------------------------------------------------------------------------
// 解析与工具
// ---------------------------------------------------------------------------

pub(super) fn stage_err(stage: &str) -> impl Fn(RedisError) -> DbErrorInfo + '_ {
    move |error| DbErrorInfo::new(stage, format!("{error}"))
}

/// 二进制名字前缀：非 UTF-8 的键名/字段名以 `b64:` + Base64 传输，字节无损。
pub const BINARY_PREFIX: &str = "b64:";

/// 原始字节 → 可传输字符串（非 UTF-8 才加 `b64:` 前缀，普通键保持原样）。
pub(super) fn encode_name(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => format!("{BINARY_PREFIX}{}", BASE64_STANDARD.encode(bytes)),
    }
}

/// 前端传来的键名/字段名 → 原始字节（`b64:` 前缀先解 Base64）。
///
/// 所有按名字操作的命令都必须过这一层，否则二进制键读得到、写不回。
pub(super) fn decode_name(name: &str) -> Result<Vec<u8>, DbErrorInfo> {
    match name.strip_prefix(BINARY_PREFIX) {
        Some(encoded) => BASE64_STANDARD
            .decode(encoded)
            .map_err(|error| DbErrorInfo::new("query", format!("二进制名字解码失败：{error}"))),
        None => Ok(name.as_bytes().to_vec()),
    }
}

/// SCAN 回复：[bulk(cursor), array(keys)]。
pub(super) fn parse_scan_reply(raw: &RedisValue) -> Result<(u64, Vec<String>), DbErrorInfo> {
    let items = match raw {
        RedisValue::Array(items) if items.len() == 2 => items,
        _ => return Err(DbErrorInfo::new("scan", "SCAN 返回了意外形状")),
    };
    let cursor_bytes = match &items[0] {
        RedisValue::BulkString(bytes) => bytes.clone(),
        _ => return Err(DbErrorInfo::new("scan", "SCAN cursor 形状异常")),
    };
    let cursor = String::from_utf8_lossy(&cursor_bytes)
        .parse::<u64>()
        .map_err(|error| DbErrorInfo::new("scan", format!("cursor 解析失败：{error}")))?;
    // 逐条按字节取，**不能**用 Vec<String>：redis-rs 关掉了 `bytes` feature，
    // 遇到非 UTF-8 键名会整页报错（一个二进制键就让 SCAN 完全不可用）。
    let raw_keys = match &items[1] {
        RedisValue::Array(values) => values,
        _ => return Err(DbErrorInfo::new("scan", "键列表形状异常")),
    };
    let keys = raw_keys
        .iter()
        .map(|value| match value {
            RedisValue::BulkString(bytes) => encode_name(bytes),
            RedisValue::SimpleString(text) => text.clone(),
            RedisValue::Nil => String::new(),
            _ => String::new(),
        })
        .collect::<Vec<_>>();
    Ok((cursor, keys))
}

/// HSCAN 命令：cursor 续扫 + COUNT 提示（服务端可能返回更多，解析时截断）。
pub(super) fn hscan_cmd(key: &str, cursor: u64, count: usize) -> Cmd {
    let mut cmd = Cmd::new();
    cmd.arg("HSCAN")
        .arg(key)
        .arg(cursor)
        .arg("COUNT")
        .arg(count);
    cmd
}

/// SSCAN 命令：与 HSCAN 同形状，响应是 [cursor, [member, ...]]。
pub(super) fn sscan_cmd(key: &str, cursor: u64, count: usize) -> Cmd {
    let mut cmd = Cmd::new();
    cmd.arg("SSCAN")
        .arg(key)
        .arg(cursor)
        .arg("COUNT")
        .arg(count);
    cmd
}

/// 字节预算：依次累加成员长度，超过 `READ_BYTES_MAX` 就截断并返回 true。
/// 至少保留 1 条，否则单个超大成员会让整页变成空白。
pub(super) fn trim_strings_by_bytes(values: &mut Vec<String>) -> bool {
    let mut used = 0usize;
    for index in 0..values.len() {
        used += values[index].len();
        if used > READ_BYTES_MAX {
            values.truncate(index.max(1));
            return true;
        }
    }
    false
}

/// zset 的字节预算（member 字符串占绝大部分，score 忽略不计）。
pub(super) fn trim_zset_by_bytes(entries: &mut Vec<RedisZEntry>) -> bool {
    let mut used = 0usize;
    for index in 0..entries.len() {
        used += entries[index].member.len();
        if used > READ_BYTES_MAX {
            entries.truncate(index.max(1));
            return true;
        }
    }
    false
}

/// 纯字符串数组（LRANGE 等）：逐条按字节取，二进制元素编码成 `b64:`。
///
/// 不能用 `Vec<String>`：redis-rs 关了 `bytes` feature，一个非 UTF-8 元素
/// 会让整条键读失败。
pub(super) fn parse_string_array(raw: &RedisValue) -> Result<Vec<String>, DbErrorInfo> {
    match raw {
        RedisValue::Array(values) => Ok(values
            .iter()
            .map(|value| match value {
                RedisValue::BulkString(bytes) => encode_name(bytes),
                RedisValue::SimpleString(text) => text.clone(),
                RedisValue::Nil => String::new(),
                _ => String::new(),
            })
            .collect()),
        RedisValue::Nil => Ok(Vec::new()),
        _ => Err(DbErrorInfo::new("read", "返回值不是数组")),
    }
}

/// ZRANGE ... WITHSCORES 的回复：member, score, member, score, ...
pub(super) fn parse_zset_reply(raw: &RedisValue) -> Result<Vec<RedisZEntry>, DbErrorInfo> {
    let values = match raw {
        RedisValue::Array(values) => values,
        RedisValue::Nil => return Ok(Vec::new()),
        _ => return Err(DbErrorInfo::new("read", "ZRANGE 返回了意外形状")),
    };
    let mut entries = Vec::with_capacity(values.len() / 2);
    for chunk in values.chunks(2) {
        if chunk.len() < 2 {
            break;
        }
        let member = match &chunk[0] {
            RedisValue::BulkString(bytes) => encode_name(bytes),
            RedisValue::SimpleString(text) => text.clone(),
            _ => String::new(),
        };
        let score = f64::from_redis_value(&chunk[1]).unwrap_or(0.0);
        entries.push(RedisZEntry { member, score });
    }
    Ok(entries)
}

/// HSCAN 回复：[bulk(cursor), [field, value, field, value, ...]]。
/// 超出 HASH_PAGE_MAX 的部分截断（COUNT 只是提示，不强制上限）。
pub(super) fn parse_hash_scan_reply(
    raw: &RedisValue,
) -> Result<(u64, Vec<RedisFieldEntry>), DbErrorInfo> {
    let items = match raw {
        RedisValue::Array(items) if items.len() == 2 => items,
        _ => return Err(DbErrorInfo::new("read", "HSCAN 返回了意外形状")),
    };
    let cursor_bytes = match &items[0] {
        RedisValue::BulkString(bytes) => bytes.clone(),
        _ => return Err(DbErrorInfo::new("read", "HSCAN cursor 形状异常")),
    };
    let cursor = String::from_utf8_lossy(&cursor_bytes)
        .parse::<u64>()
        .map_err(|error| DbErrorInfo::new("read", format!("cursor 解析失败：{error}")))?;
    let flat = match &items[1] {
        RedisValue::Array(flat) => flat,
        RedisValue::Nil => return Ok((cursor, Vec::new())),
        _ => return Err(DbErrorInfo::new("read", "HSCAN 字段列表形状异常")),
    };
    let mut fields = Vec::with_capacity(flat.len() / 2);
    for chunk in flat.chunks(2) {
        let field = String::from_redis_value(&chunk[0]).unwrap_or_default();
        let entry = chunk
            .get(1)
            .and_then(|value| match value {
                RedisValue::BulkString(bytes) => {
                    Some(RedisFieldEntry::from_bytes(field.clone(), bytes))
                }
                _ => String::from_redis_value(value)
                    .ok()
                    .map(|text| RedisFieldEntry {
                        field: field.clone(),
                        value: text,
                    }),
            })
            .unwrap_or(RedisFieldEntry {
                field,
                value: String::new(),
            });
        fields.push(entry);
    }
    // 不在这里 truncate：HSCAN 的 COUNT 只是提示，砍掉尾部字段会让游标
    // 直接跳过它们（下一次翻阅再也看不到）。要控制体积就调小 count。
    Ok((cursor, fields))
}

/// XRANGE 回复：[[id, [field, value, ...]], ...]。
pub(super) fn parse_stream_reply(raw: &RedisValue) -> Result<Vec<RedisStreamEntry>, DbErrorInfo> {
    let items = match raw {
        RedisValue::Array(items) => items,
        RedisValue::Nil => return Ok(Vec::new()),
        _ => return Err(DbErrorInfo::new("read", "XRANGE 返回了意外形状")),
    };
    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        let pair = match item {
            RedisValue::Array(pair) if pair.len() == 2 => pair,
            _ => continue,
        };
        let id = String::from_redis_value(&pair[0]).unwrap_or_default();
        let mut fields = Vec::new();
        if let RedisValue::Array(flat) = &pair[1] {
            for chunk in flat.chunks(2) {
                let field = String::from_redis_value(&chunk[0]).unwrap_or_default();
                let entry = chunk
                    .get(1)
                    .and_then(|value| match value {
                        RedisValue::BulkString(bytes) => {
                            Some(RedisFieldEntry::from_bytes(field.clone(), bytes))
                        }
                        _ => String::from_redis_value(value)
                            .ok()
                            .map(|text| RedisFieldEntry {
                                field: field.clone(),
                                value: text,
                            }),
                    })
                    .unwrap_or(RedisFieldEntry {
                        field,
                        value: String::new(),
                    });
                fields.push(entry);
            }
        }
        entries.push(RedisStreamEntry { id, fields });
    }
    Ok(entries)
}

pub(super) fn node_url(
    host: &str,
    port: u16,
    profile: &DatabaseProfile,
    password: Option<String>,
) -> String {
    let scheme = if profile.tls_mode == TLS_DISABLED {
        "redis"
    } else {
        "rediss"
    };
    let auth = match (profile.username.trim(), password.as_deref()) {
        (user, Some(pass)) if !user.is_empty() => {
            format!("{}:{}@", uri_encode(user), uri_encode(pass))
        }
        (_, Some(pass)) => format!(":{}@", uri_encode(pass)),
        _ => String::new(),
    };
    format!("{scheme}://{auth}{host}:{port}")
}

pub(super) fn uri_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

pub(super) fn connection_info(
    host: &str,
    port: u16,
    db: i64,
    profile: &DatabaseProfile,
    password: Option<String>,
) -> Result<redis::ConnectionInfo, DbErrorInfo> {
    use redis::{ConnectionAddr, ConnectionInfo, ProtocolVersion, RedisConnectionInfo};

    let addr = if profile.tls_mode == TLS_DISABLED {
        ConnectionAddr::Tcp(host.to_string(), port)
    } else {
        if profile.tls_ca_path.is_some() {
            return Err(DbErrorInfo::new(
                "config",
                "Redis 的 TLS 暂不支持自定义 CA 证书文件：请清空 CA 路径（使用系统信任库），或改用 MySQL 引擎",
            ));
        }
        // verify_ca / verify_identity 统一映射为"校验证书链"；redis-rs 的
        // rustls 后端没有关闭校验的入口，因此这里也没有不安全开关。
        // tls_params = None：使用 rustls 默认配置（系统信任库，不支持自定义 CA）。
        ConnectionAddr::TcpTls {
            host: host.to_string(),
            port,
            insecure: false,
            tls_params: None,
        }
    };

    let username = profile
        .username
        .trim()
        .is_empty()
        .then(|| None)
        .unwrap_or_else(|| Some(profile.username.trim().to_string()));

    Ok(ConnectionInfo {
        addr,
        redis: RedisConnectionInfo {
            db,
            username,
            password,
            protocol: ProtocolVersion::RESP2,
            ..Default::default()
        },
    })
}

pub(super) async fn connect_manager(
    info: redis::ConnectionInfo,
    timeout: Duration,
    stage: &str,
) -> Result<ConnectionManager, DbErrorInfo> {
    let client =
        redis::Client::open(info).map_err(|error| DbErrorInfo::new(stage, format!("{error}")))?;
    tokio::time::timeout(timeout, client.get_connection_manager())
        .await
        .map_err(|_| DbErrorInfo::new(stage, "连接超时"))?
        .map_err(|error| DbErrorInfo::new(stage, format!("{error}")))
}

/// 逐个哨兵节点 `SENTINEL get-master-addr-by-name`，返回 master 地址。
pub(super) async fn discover_master_via_sentinel(
    nodes: &[(String, u16)],
    master: &str,
    username: &str,
    password: Option<String>,
    timeout: Duration,
) -> Result<(String, u16), DbErrorInfo> {
    if nodes.is_empty() {
        return Err(DbErrorInfo::new("config", "没有可用的哨兵节点"));
    }
    let mut last_error = String::new();
    for (host, port) in nodes {
        let info = redis::ConnectionInfo {
            addr: redis::ConnectionAddr::Tcp(host.clone(), *port),
            redis: redis::RedisConnectionInfo {
                username: username
                    .is_empty()
                    .then(|| None)
                    .unwrap_or_else(|| Some(username.to_string())),
                password: password.clone(),
                ..Default::default()
            },
        };
        let client = match redis::Client::open(info) {
            Ok(client) => client,
            Err(error) => {
                last_error = format!("{host}:{port}: {error}");
                continue;
            }
        };
        let query = async {
            let mut conn = client.get_multiplexed_async_connection().await?;
            let reply: RedisValue = redis::cmd("SENTINEL")
                .arg("get-master-addr-by-name")
                .arg(master)
                .query_async(&mut conn)
                .await?;
            Ok::<_, RedisError>(reply)
        };
        match tokio::time::timeout(timeout, query).await {
            Ok(Ok(RedisValue::Array(items))) if items.len() == 2 => {
                let ip = String::from_redis_value(&items[0]).unwrap_or_default();
                let port = i64::from_redis_value(&items[1]).unwrap_or(6379) as u16;
                if !ip.is_empty() {
                    return Ok((ip, port));
                }
                last_error = format!("{host}:{port}: 哨兵返回了空地址");
            }
            Ok(Ok(_)) => last_error = format!("{host}:{port}: master 不存在或哨兵返回异常"),
            Ok(Err(error)) => last_error = format!("{host}:{port}: {error}"),
            Err(_) => last_error = format!("{host}:{port}: 连接超时"),
        }
    }
    Err(DbErrorInfo::new(
        "connect",
        format!("所有哨兵节点都未能解析 master「{master}」：{last_error}"),
    ))
}

pub(super) async fn redis_version(conn: &mut RedisConn) -> Option<String> {
    let mut info_cmd = Cmd::new();
    info_cmd.arg("INFO").arg("server");
    let raw: Option<String> = conn.query(&mut info_cmd).await.ok();
    raw.and_then(|text| {
        text.lines()
            .find_map(|line| line.strip_prefix("redis_version:"))
            .map(|version| version.trim().to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::super::*;

    /// 二进制键名必须能原样往返：SCAN 不再因为一个非 UTF-8 键整页失败。
    #[test]
    fn binary_key_names_roundtrip() {
        let raw = vec![0xff, 0x00, 0x41];
        let encoded = encode_name(&raw);
        assert!(encoded.starts_with(BINARY_PREFIX));
        assert_eq!(decode_name(&encoded).expect("decode"), raw);
        // 普通 UTF-8 键名保持原样，不加前缀。
        assert_eq!(encode_name(b"user:1"), "user:1");
        assert_eq!(decode_name("user:1").expect("decode"), b"user:1".to_vec());
    }

    /// SCAN 回复里混入二进制键：整页仍要解析成功，二进制键带 `b64:` 标记。
    #[test]
    fn scan_reply_keeps_binary_keys() {
        let raw = RedisValue::Array(vec![
            RedisValue::BulkString(b"0".to_vec()),
            RedisValue::Array(vec![
                RedisValue::BulkString(b"plain".to_vec()),
                RedisValue::BulkString(vec![0xff, 0xfe]),
            ]),
        ]);
        let (cursor, keys) = parse_scan_reply(&raw).expect("parse");
        assert_eq!(cursor, 0);
        assert_eq!(keys[0], "plain");
        assert!(keys[1].starts_with(BINARY_PREFIX));
    }
}
