//! Short-lived warm MCP transports scoped to an individual Work conversation.
use super::*;
use std::cell::RefCell;
use tokio::{
    io::Lines,
    process::{Child, ChildStdin, ChildStdout},
    task::JoinHandle,
};

#[derive(Default)]
struct Pool {
    local: HashMap<String, (u64, Local)>,
    remote: HashMap<String, (u64, Http)>,
}
tokio::task_local! {static RUN: RefCell<Pool>;}

use rust_ops_agent::PermissionMode;
use rust_ops_common::ids::{ServerId, SessionId};
use std::sync::{Arc, Mutex};
type Scope = (SessionId, ServerId, PermissionMode);
const IDLE: Duration = Duration::from_secs(180);
const MAX_SCOPES: usize = 4;
struct Slot {
    token: uuid::Uuid,
    since: Instant,
    parked: Option<Pool>,
}
#[derive(Clone, Default)]
pub(crate) struct SessionCache(Arc<Mutex<HashMap<Scope, Slot>>>);

impl SessionCache {
    pub(crate) fn forget(&self, target: ServerId) {
        self.0.lock().unwrap().retain(|(_, s, _), _| *s != target)
    }
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
    // A run owns its pool exclusively. Removing the slot invalidates even a
    // checked-out lease, so a late completion cannot repopulate a stale cache.
    fn checkout(&self, key: Scope) -> (Lease, Pool) {
        let mut slots = self.0.lock().unwrap();
        let prior = slots.remove(&key);
        slots.retain(|k, _| k.0 != key.0);
        if slots.len() >= MAX_SCOPES {
            if let Some(oldest) = slots.iter().min_by_key(|(_, s)| s.since).map(|(k, _)| *k) {
                slots.remove(&oldest);
            }
        }
        let pool = prior
            .filter(|p| p.since.elapsed() < IDLE)
            .and_then(|p| p.parked)
            .unwrap_or_default();
        let token = uuid::Uuid::new_v4();
        slots.insert(
            key,
            Slot {
                token,
                since: Instant::now(),
                parked: None,
            },
        );
        (
            Lease {
                cache: self.clone(),
                key,
                token,
            },
            pool,
        )
    }
}
struct Lease {
    cache: SessionCache,
    key: Scope,
    token: uuid::Uuid,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut slots = self.cache.0.lock().unwrap();
        if slots.get(&self.key).is_some_and(|s| s.token == self.token) {
            slots.remove(&self.key);
        }
    }
}
impl Lease {
    fn park(self, pool: Pool) {
        if pool.local.is_empty() && pool.remote.is_empty() {
            return;
        }
        {
            let mut slots = self.cache.0.lock().unwrap();
            let Some(s) = slots.get_mut(&self.key).filter(|s| s.token == self.token) else {
                return;
            };
            s.since = Instant::now();
            s.parked = Some(pool);
        }
        tokio::spawn(async move {
            tokio::time::sleep(IDLE).await;
            drop(self);
        });
    }
}
pub(crate) async fn during_run<T, E>(
    cache: &SessionCache,
    session: SessionId,
    server: ServerId,
    access: PermissionMode,
    cancel: &tokio_util::sync::CancellationToken,
    job: impl std::future::Future<Output = std::result::Result<T, E>>,
) -> std::result::Result<T, E> {
    let (lease, pool) = cache.checkout((session, server, access));
    RUN.scope(RefCell::new(pool), async move {
        let result = job.await;
        if result.is_ok() && !cancel.is_cancelled() {
            lease.park(RUN.with(RefCell::take));
        }
        result
    })
    .await
}
#[cfg(test)]
async fn ephemeral<T>(job: impl std::future::Future<Output = T>) -> T {
    RUN.scope(RefCell::default(), job).await
}
pub(super) fn enabled() -> bool {
    RUN.try_with(|_| ()).is_ok()
}
pub(super) struct Local {
    pub child: Process,
    pub input: ChildStdin,
    pub lines: Lines<BufReader<ChildStdout>>,
    pub errors: JoinHandle<String>,
    pub init: Value,
    pub last_id: u64,
}
impl Drop for Local {
    fn drop(&mut self) {
        self.errors.abort();
    }
}

/// Keep ownership until the cleanup worker has checked the PID. This also
/// covers cancelled handshakes and avoids blocking a GPUI or Tokio worker.
pub(super) struct Process(Option<Child>);
impl Process {
    pub fn new(child: Child) -> Self {
        Self(Some(child))
    }
    pub fn child(&mut self) -> &mut Child {
        self.0.as_mut().expect("live process guard")
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("mcp-close".into())
            .spawn(move || {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                if let Some(pid) = child.id() {
                    #[cfg(windows)]
                    if let Some(root) = std::env::var_os("SystemRoot") {
                        let _ = std::process::Command::new(
                            Path::new(&root).join("System32/taskkill.exe"),
                        )
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .creation_flags(0x08000000)
                        .output();
                    }
                    #[cfg(unix)]
                    let _ = std::process::Command::new("/bin/kill")
                        .args(["-KILL", "--", &format!("-{pid}")])
                        .output();
                }
                let _ = child.start_kill();
            });
    }
}
pub(super) struct Http {
    pub client: reqwest::Client,
    pub init: Value,
    pub protocol: String,
    pub session: Option<String>,
    pub last_id: u64,
    pub close: Option<reqwest::RequestBuilder>,
}
impl Drop for Http {
    fn drop(&mut self) {
        if let (Some(req), Ok(handle)) = (self.close.take(), tokio::runtime::Handle::try_current())
        {
            handle.spawn(async move {
                let _ = req.timeout(Duration::from_secs(4)).send().await;
            });
        }
    }
}
fn take<T>(map: &mut HashMap<String, (u64, T)>, id: &str, version: u64) -> Option<T> {
    map.remove(id)
        .and_then(|(v, value)| (v == version).then_some(value))
}
fn park<T>(map: &mut HashMap<String, (u64, T)>, key: String, version: u64, value: T) {
    // Bound native processes and HTTP sessions even for very long tasks.
    if map.len() >= 4 {
        if let Some(k) = map.keys().next().cloned() {
            map.remove(&k);
        }
    }
    map.insert(key, (version, value));
}
pub(super) fn take_local(c: &McpServerConfig) -> Option<Local> {
    RUN.try_with(|p| take(&mut p.borrow_mut().local, &c.id, c.updated_at))
        .ok()
        .flatten()
}
pub(super) fn keep_local(c: &McpServerConfig, v: Local) {
    let _ = RUN.try_with(|p| park(&mut p.borrow_mut().local, c.id.clone(), c.updated_at, v));
}
pub(super) fn take_http(c: &McpServerConfig) -> Option<Http> {
    RUN.try_with(|p| take(&mut p.borrow_mut().remote, &c.id, c.updated_at))
        .ok()
        .flatten()
}
pub(super) fn keep_http(c: &McpServerConfig, v: Http) {
    let _ = RUN.try_with(|p| park(&mut p.borrow_mut().remote, c.id.clone(), c.updated_at, v));
}

#[tokio::test]
async fn per_run_versions_are_consumed_and_never_shared() {
    let mut sessions = HashMap::new();
    park(&mut sessions, "x".into(), 1, 42);
    assert_eq!(take(&mut sessions, "x", 2), None);
    assert_eq!(take(&mut sessions, "x", 1), None);
    ephemeral(async {
        assert!(enabled());
        assert!(!tokio::spawn(async { enabled() }).await.unwrap());
    })
    .await;
    assert!(!enabled());
}

#[tokio::test]
async fn separate_turns_share_one_handshake_then_disconnect_closes_the_session() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = McpServerConfig {
        id: "fixture".into(),
        transport: "http".into(),
        url: format!("http://{}/mcp", listener.local_addr().unwrap()),
        ..Default::default()
    };
    let mock = tokio::spawn(async move {
        let mut methods = Vec::new();
        for _ in 0..5 {
            let (socket, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(socket);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert_ne!(stream.read_line(&mut head).await.unwrap(), 0);
            }
            let headers = head.to_ascii_lowercase();
            let size = headers
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .map(|s| s.parse().unwrap())
                .unwrap_or(0);
            let mut body = vec![0; size];
            stream.read_exact(&mut body).await.unwrap();
            if !methods.is_empty() {
                assert!(headers.contains("mcp-session-id: fixture"))
            }
            let message: Value = serde_json::from_slice(&body).unwrap_or_default();
            let method = message["method"].as_str().unwrap_or("DELETE");
            methods.push(method.to_string());
            let result = if method == "initialize" {
                json!({"protocolVersion":CLIENT_PROTOCOL_VERSION})
            } else {
                json!({"ok":true})
            };
            let response = json!({"id":message["id"],"jsonrpc":"2.0","result":result}).to_string();
            stream.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: fixture\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
        }
        methods
    });
    let cache = SessionCache::default();
    let session = SessionId::new();
    let server = ServerId::new();
    let cancel = tokio_util::sync::CancellationToken::new();
    for _ in 0..2 {
        during_run(
            &cache,
            session,
            server,
            PermissionMode::Ask,
            &cancel,
            async {
                let out = http_session(
                    &config,
                    &|_| vec![("tools/call".into(), json!({}))],
                    Duration::from_secs(4),
                )
                .await
                .unwrap();
                assert_eq!(out.results[0].1.as_ref().unwrap()["ok"], true);
                Ok::<_, ()>(())
            },
        )
        .await
        .unwrap();
    }
    cache.forget(server);
    assert_eq!(
        timeout(Duration::from_secs(5), mock)
            .await
            .unwrap()
            .unwrap(),
        [
            "initialize",
            "notifications/initialized",
            "tools/call",
            "tools/call",
            "DELETE"
        ]
    );
}

#[tokio::test]
async fn cache_is_exclusive_and_bound_to_conversation_host_and_permission() {
    let cache = SessionCache::default();
    let session = SessionId::new();
    let server = ServerId::new();
    let key = (session, server, PermissionMode::Ask);
    let fake = || {
        let mut pool = Pool::default();
        pool.remote.insert(
            "fixture".into(),
            (
                1,
                Http {
                    client: reqwest::Client::new(),
                    init: Value::Null,
                    protocol: String::new(),
                    session: None,
                    last_id: 0,
                    close: None,
                },
            ),
        );
        pool
    };
    for other in [
        (session, server, PermissionMode::ReadOnly),
        (session, ServerId::new(), PermissionMode::Ask),
        (SessionId::new(), server, PermissionMode::Ask),
    ] {
        cache.checkout(key).0.park(fake());
        assert!(cache.checkout(other).1.remote.is_empty());
        cache.clear();
    }
    let lease = cache.checkout(key).0;
    cache.forget(server);
    lease.park(fake());
    assert!(cache.checkout(key).1.remote.is_empty());
    cache.checkout(key).0.park(fake());
    let cancel = tokio_util::sync::CancellationToken::new();
    cancel.cancel();
    during_run(
        &cache,
        session,
        server,
        PermissionMode::Ask,
        &cancel,
        async { Ok::<_, ()>(()) },
    )
    .await
    .unwrap();
    assert!(cache.checkout(key).1.remote.is_empty());
}
