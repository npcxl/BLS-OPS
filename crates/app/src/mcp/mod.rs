//! MCP（Model Context Protocol）服务管理 + 最小客户端。
//!
//! 只实现客户端需要的三件事：
//! * stdio / Streamable HTTP 的 JSON-RPC 2.0 会话（initialize → 请求）；
//! * `tools/list` / `resources/list` / `prompts/list` 能力刷新与缓存；
//! * `tools/call` 执行，供超能 Agent 把启用的 MCP 工具当成普通工具调用。
//!
//! 设计取舍：
//! * 仅在同一对话、服务器、权限和连接版本内短时复用。取消、断开、变更或超时即失效。
//! * 每次调用前重新核验本地工具和作用范围，不将整个工具目录发送给模型。
//! * env / headers 里的值写进系统钥匙串（`mcp:<id>:header|env:<name>`），
//!   SQLite 只存名字与是否已设置；连接/调用前再从钥匙串取出。

use std::collections::HashMap;
#[cfg(windows)]
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

use rust_ops_common::secrets as keyring;
use rust_ops_storage::Store as AppDb;
use rust_ops_ui::theme::Language as Lang;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
/// 首次启动（`initialize`）单独给的预算。
///
/// 实测（Windows + nvm4w + Docker Desktop 的 k8s）：`npx -y
/// kubernetes-mcp-server@latest` 冷启动要下载 27 MB 的平台二进制包（约 6 秒，
/// 取决于网络），之后服务自己连集群目标还要 ~16 秒，合计 22–25 秒 —— 和 25 秒
/// 预算几乎重合。网络稍慢就必然超时，而超时会把连接打成 `error` 并**清空工具
/// 列表**，任务侧 `bindings_for` 只认 `connected` 的连接，于是这个 MCP 在任务里
/// 「消失」（JSON 导入的纯 JS 服务 1 秒内就握手完，所以看起来只有它不能用）。
///
/// 所以只放宽握手阶段；`tools/list` 与逐次调用仍是原预算。
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);
const TOOL_TIMEOUT: Duration = Duration::from_secs(120);
const OUTPUT_LIMIT: usize = 256 * 1024;
/// 客户端声明的 MCP 协议版本。Streamable HTTP 从 2025-03-26 开始支持。
const CLIENT_PROTOCOL_VERSION: &str = "2025-06-18";
const HTTP_MIN_PROTOCOL: &str = "2025-03-26";

// Preserve the shared desktop protocol, persistence and identity checks together in one namespace.
include!("types.rs");
include!("catalog.rs");
include!("transport.rs");
mod privacy;
mod reuse;
pub(crate) use reuse::{during_run, SessionCache};
