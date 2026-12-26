//! Exercise the actual C ABI against a local SSH server and a scripted SSE
//! endpoint. No credentials, commands or network traffic leave the fixture.
use super::*;
use ops_ffi::*;
use serde_json::{json, Value};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::Path,
    sync::mpsc::{channel, Sender},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn work_round_trip() {
    // The local macOS vault is process-global. Use a child process with a
    // private HOME and verify the resolved path before saving a dummy API key.
    if let Some(home) = std::env::var_os("BLS_WORK_TEST_HOME") {
        let root = Path::new(&home);
        assert_eq!(
            dirs::data_local_dir().unwrap(),
            root.join("Library/Application Support")
        );
        assert!(root.join("fixture.marker").is_file());
        exercise(root);
        return;
    }
    let root = std::env::temp_dir().join(format!("work-native-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("fixture.marker"), b"").unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "native::work_round_trip", "--nocapture"])
        .env("HOME", &root)
        .env("BLS_WORK_TEST_HOME", &root)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .status()
        .unwrap();
    std::fs::remove_dir_all(root).unwrap();
    assert!(status.success());
}

type Packet = (String, Vec<u8>);
extern "C" fn bytes(ctx: *mut c_void, key: *const c_char, data: *const u8, n: usize) {
    unsafe {
        let key = CStr::from_ptr(key).to_string_lossy().into_owned();
        let _ = (*ctx.cast::<Sender<Packet>>())
            .send((key, std::slice::from_raw_parts(data, n).to_vec()));
    }
}
extern "C" fn event(ctx: *mut c_void, topic: *const c_char, data: *const c_char) {
    unsafe {
        bytes(
            ctx,
            topic,
            data.cast(),
            CStr::from_ptr(data).to_bytes().len(),
        )
    }
}
type Reply = (bool, Vec<u8>);
extern "C" fn done(ctx: *mut c_void, _: u64, ok: bool, p: *mut c_char) {
    unsafe {
        let data = CStr::from_ptr(p).to_bytes().to_vec();
        ops_free_string(p);
        let _ = Box::from_raw(ctx.cast::<Sender<Reply>>()).send((ok, data));
    }
}
struct Native(*mut RuntimeHandle);
impl Drop for Native {
    fn drop(&mut self) {
        unsafe { ops_runtime_shutdown(self.0) }
    }
}
impl Native {
    fn call(&self, method: &str, args: Value) -> Value {
        let (tx, rx) = channel::<Reply>();
        let name = CString::new(method).unwrap();
        let input = CString::new(args.to_string()).unwrap();
        unsafe {
            assert!(ops_invoke(
                self.0,
                name.as_ptr(),
                input.as_ptr(),
                1,
                Some(done),
                Box::into_raw(Box::new(tx)).cast()
            ));
        }
        let (ok, buf) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let value: Value = serde_json::from_slice(&buf).unwrap();
        assert!(ok, "{method}: {value}");
        value
    }
    fn wait(&self, status: &str) -> Value {
        for _ in 0..200 {
            let s = self.call("aiAgentSnapshot", json!({"taskId":"task"}));
            if s["status"] == status {
                return s;
            }
            assert!(
                !matches!(
                    s["status"].as_str(),
                    Some("failed" | "cancelled" | "success")
                ),
                "{s}"
            );
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!(
            "timed out waiting for {status}: {}",
            self.call("aiAgentSnapshot", json!({"taskId":"task"}))
        )
    }
}

fn exercise(root: &Path) {
    let server = tokio::runtime::Runtime::new().unwrap();
    let (addr, ssh) = server.block_on(spawn_server("native-pty", false));
    let (release, gate) = tokio::sync::oneshot::channel();
    let url = server.block_on(model(gate, "Only check development"));
    let (tx, rx) = channel::<Packet>();
    let ctx = std::ptr::from_ref(&tx).cast_mut().cast::<c_void>();
    let dir = CString::new(root.to_str().unwrap()).unwrap();
    let native = Native(unsafe { ops_runtime_init(dir.as_ptr(), Some(event), ctx) });
    assert!(!native.0.is_null());
    unsafe { ops_set_bytes_callback(native.0, Some(bytes), ctx) };
    let server=native.call("serverSave",json!({"server":{"id":"test","name":"Local","host":"127.0.0.1","username":USER,"port":addr.port(),"tags":[],"favorite":false,"status":"disconnected","created_at":1,"updated_at":1}}));
    let request = json!({"serverId":server["id"],"sessionId":"session","password":PASSWORD});
    let challenge = native.call("sshConnectMonitor", request.clone());
    assert_eq!(challenge["status"], "host_key_unknown");
    native.call("knownHostTrust",json!({"host":challenge["challenge_host"],"port":challenge["challenge_port"],"fingerprint":challenge["fingerprint"],"fingerprintType":challenge["fingerprint_type"],"trust":true}));
    assert_eq!(
        native.call("sshConnectMonitor", request)["status"],
        "connected"
    );
    native.call(
        "sshShellOpen",
        json!({"sessionId":"session","shellId":"tty","cols":80,"rows":24}),
    );
    let data = b"work\x00terminal";
    unsafe {
        assert!(ops_pty_resize(native.0, c"tty".as_ptr(), 100, 40));
        assert!(ops_pty_write(
            native.0,
            c"tty".as_ptr(),
            data.as_ptr(),
            data.len()
        ));
    }
    let mut output = Vec::new();
    while !output.ends_with(data) {
        let (name, frame) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if name == "tty" {
            output.extend(frame)
        }
    }
    assert!(output.starts_with(b"native-pty"));
    native.call("sshShellClose", json!({"shellId":"tty"}));
    let provider=native.call("aiProviderSave",json!({"request":{"name":"Local","provider_kind":"openai_compatible","model":"fixture","base_url":url,"enabled":true,"is_default":true,"timeout_seconds":10,"max_output_tokens":4096,"api_key":"fake-test-only"}}));
    let run = json!({"request":{"taskId":"task","serverId":server["id"],"server":"Local","sessionId":"session","workspaceId":"native-demo","cwd":".","providerId":provider["id"],"model":"fixture","permissionMode":"ask","messages":[{"role":"user","content":"Which environment?"}]}});
    native.call("aiAgentRun", run.clone());
    let steer = json!({"taskId":"task","text":"Only check development"});
    assert_eq!(native.call("aiAgentSteer", steer.clone()), true);
    release.send(()).unwrap();
    let waiting = native.wait("waiting");
    let question = &waiting["pendingQuestion"];
    assert_eq!(question["kind"], "single", "{waiting}");
    // A pending question must be answered before another instruction.
    assert_eq!(native.call("aiAgentSteer", steer), false);
    let answer = json!({"taskId":"task","questionId":question["questionId"],"selected":["dev"]});
    assert_eq!(native.call("aiAgentAnswer", answer), true);
    let result = native.wait("success");
    assert!(
        result["content"].as_str().unwrap().contains("development"),
        "{result}"
    );
    assert!(rx.try_iter().any(|(name, _)| name == "agent-event"));
    // The model proposes a write. Deny the first approval and cancel the
    // next run while waiting for approval. The fixture never executes a write.
    native.call("aiAgentRun", run.clone());
    let approval = native.wait("waiting")["pendingApproval"].clone();
    assert_eq!(
        native.call(
            "aiAgentApprove",
            json!({"taskId":"task","callId":approval["callId"],"allow":false})
        ),
        true
    );
    let rejected = native.wait("success");
    assert_eq!(rejected["steps"][0]["blocked"], "user_denied", "{rejected}");
    native.call("aiAgentRun", run.clone());
    let pending = native.wait("waiting");
    assert!(!pending["pendingApproval"].is_null());
    assert_eq!(native.call("aiAgentCancel", json!({"taskId":"task"})), true);
    let mut stopped = native.wait("cancelled");
    let step = &mut stopped["steps"][0];
    step["kind"] = json!("tool");
    step["sourceTool"] = step["tool"].clone();
    let record = json!({"id":"task","server":"Local","serverId":server["id"],"workspaceId":"native-demo","sessionId":"session","status":"cancelled","goal":"Check development","summary":"","planJson":stopped["steps"].to_string(),"cwd":".","createdAt":1});
    native.call("extremeTaskSave", json!({"task":record}));
    native.call("aiAgentResume", run);
    native.wait("success");
    native.call("sshDisconnect", json!({"sessionId":"session"}));
    ssh.shutdown("done".into());
}

async fn model(gate: tokio::sync::oneshot::Receiver<()>, steer: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        gate.await.unwrap();
        let mut round = 0;
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut req = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                req.extend_from_slice(&chunk[..n]);
                if let Some(i) = req.windows(4).position(|b| b == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&req[..i]).to_ascii_lowercase();
                    let n = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .unwrap_or("0")
                        .parse::<usize>()
                        .unwrap();
                    if req.len() >= i + 4 + n {
                        break;
                    }
                }
            }
            let arg = json!({"kind":"single","question":"Choose an environment","options":[{"id":"dev","label":"Development"},{"id":"prod","label":"Production"}],"allowCustom":false});
            // A steer accepted while the first response is in flight invalidates
            // its tool call. Repeat the question once the request includes it.
            if round != 0 || String::from_utf8_lossy(&req).contains(steer) {
                round += 1;
            }
            let content = String::from_utf8_lossy(&req);
            let (delta, reason) = if round <= 1 {
                (
                    json!({"tool_calls":[{"index":0,"id":"choice","type":"function","function":{"name":"ask_user","arguments":arg.to_string()}}]}),
                    "tool_calls",
                )
            } else if matches!(round, 3 | 5 | 7) {
                let args = json!({"command":"mkdir /tmp/work-approval-fixture","intent":"create test folder","effect":"write"});
                (
                    json!({"tool_calls":[{"index":0,"id":format!("confirmation{round}"),"type":"function","function":{"name":"run_shell","arguments":args.to_string()}}]}),
                    "tool_calls",
                )
            } else {
                let answer = if content.contains("Query example") {
                    if content.contains("DATABASE_RESULT: ")
                        && content.contains("123")
                        && content.contains("sample")
                    {
                        "SQL sample acknowledged."
                    } else {
                        r#"{"tool":"sql","sql":"SELECT 123 AS n"}"#
                    }
                } else {
                    "Selected development."
                };
                (json!({"content":answer}), "stop")
            };
            let body = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}]})
            );
            let response=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    url
}

/// Run the Swift UI's actual Workspace against the same isolated services.
/// Invoke after building WorkTests.xctest with SwiftPM. No external host,
/// application data or provider is used.
#[test]
#[ignore = "requires a SwiftPM WorkTests.xctest build on macOS"]
fn swift_workspace() {
    let bundle = std::env::var_os("BLS_WORK_XCTEST").expect("BLS_WORK_XCTEST");
    let bundle = std::fs::canonicalize(bundle).unwrap();
    let root = std::env::temp_dir().join(format!("work-swift-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("fixture.marker"), b"").unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let fs = TestFs::with(
        "/home/opsuser",
        HashMap::from([
            ("/home/opsuser".to_string(), dir()),
            ("/home/opsuser/welcome.txt".to_string(), file(4)),
            ("/tmp".to_string(), dir()),
        ]),
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let serialized = key
            .to_openssh(russh::keys::ssh_key::LineEnding::LF)
            .unwrap();
        std::fs::write(root.join("session-key"), serialized.as_bytes()).unwrap();
        fs.insert(
            "/fixture/authorized",
            file_with_content(key.public_key().to_openssh().unwrap().as_bytes()),
        );
    }
    let (addr, ssh) = rt.block_on(spawn_server_fs("native-work", false, true, fs.clone()));
    let (release, gate) = tokio::sync::oneshot::channel();
    let url = rt.block_on(model(gate, "Only development"));
    let ready = root.join("release");
    rt.spawn(async move {
        while !ready.is_file() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = release.send(());
    });
    let status = std::process::Command::new("xcrun")
        .args([
            "xctest",
            "-XCTest",
            "WorkTests.LiveWorkTests/testNativeSession",
        ])
        .arg(bundle)
        .env("HOME", &root)
        .env("CFFIXED_USER_HOME", &root)
        .env("BLS_WORK_TEST_HOME", &root)
        .env("BLS_WORK_TEST_PORT", addr.port().to_string())
        .env("BLS_WORK_TEST_MODEL", url)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .output()
        .unwrap();
    ssh.shutdown("done".into());
    std::fs::remove_dir_all(root).unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );
    println!("{report}");
    assert!(fs.get("/tmp/work-approval-fixture").is_some());
    assert!(status.status.success() && report.contains("Executed 1 test, with 0 failures"));
}

/// Host an in-memory SSH target for the opt-in provider test. No OS shell
/// or real filesystem is exposed, even if the model requests other tools.
#[test]
#[ignore = "started by macos/Scripts/test-connections.sh work"]
fn serve_work_fixture() {
    let home = std::env::var_os("WORK_TEST_DIR").expect("private test directory");
    let root = Path::new(&home);
    assert!(root.join("work-test.marker").is_file());
    let fs = TestFs::with(
        "/home/opsuser",
        HashMap::from([
            ("/home/opsuser".to_string(), dir()),
            ("/tmp".to_string(), dir()),
        ]),
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (addr, ssh) = rt.block_on(spawn_server_fs("native-work", false, true, fs));
    std::fs::write(root.join("port.tmp"), addr.port().to_string()).unwrap();
    std::fs::rename(root.join("port.tmp"), root.join("port")).unwrap();
    for _ in 0..3000 {
        if !root.join("work-test.marker").is_file() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    ssh.shutdown("done".into());
}
