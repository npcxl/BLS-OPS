//! Per-run handles. No global process pool or cross-task session state.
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

pub(crate) async fn during_run<T>(job: impl std::future::Future<Output = T>) -> T {
    RUN.scope(RefCell::default(), job).await
}
pub(super) fn enabled() -> bool {
    RUN.try_with(|_| ()).is_ok()
}
pub(super) struct Local {
    pub child: Child,
    pub input: ChildStdin,
    pub lines: Lines<BufReader<ChildStdout>>,
    pub errors: JoinHandle<String>,
    pub init: Value,
    pub last_id: u64,
}
impl Drop for Local {
    fn drop(&mut self) {
        self.errors.abort();
        // kill_on_drop closes the direct child even when the runtime has stopped.
        if !matches!(self.child.try_wait(), Ok(None)) {
            return;
        }
        if let Some(pid) = self.child.id() {
            #[cfg(windows)]
            {
                let _ = std::process::Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .creation_flags(0x08000000)
                    .output();
            }
            #[cfg(unix)]
            {
                let _ = std::process::Command::new("kill")
                    .args(["-KILL", "--", &format!("-{pid}")])
                    .output();
            }
        }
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
    during_run(async {
        assert!(enabled());
        assert!(!tokio::spawn(async { enabled() }).await.unwrap());
    })
    .await;
    assert!(!enabled());
}

#[tokio::test]
async fn two_http_calls_share_one_handshake_then_release_the_session() {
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
    during_run(async {
        for _ in 0..2 {
            let out = http_session(
                &config,
                &|_| vec![("tools/call".into(), json!({}))],
                Duration::from_secs(4),
            )
            .await
            .unwrap();
            assert_eq!(out.results[0].1.as_ref().unwrap()["ok"], true);
        }
    })
    .await;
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
