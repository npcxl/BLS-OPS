//! End-to-end tests against a real SSH server running in-process.
//!
//! These exercise the exact paths the desktop app uses — handshake, host key
//! trust, password auth, ProxyJump — without needing a machine to SSH into.
//! A regression in the host-key flow shows up here as a failing test.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use ops_workbench_lib::ssh::{ConnectOutcome, ConnectTarget, CredentialSecrets, SshSessionManager};
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Handler, Msg, Server, Session};
use russh::{Channel, ChannelId, Disconnect};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Status, StatusCode, Version,
};
use russh_sftp::server::Handler as SftpHandlerTrait;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

const USER: &str = "opsuser";
const PASSWORD: &str = "opspass";
/// Fixed mtime for every test entry, so `modified_at` assertions are exact.
const MTIME: u32 = 1_700_000_000;

// ---------------------------------------------------------------------------
// Test SSH server
// ---------------------------------------------------------------------------

/// One SSH endpoint. `banner` is written when the shell opens, which lets a
/// test prove it reached a specific hop rather than just "something connected".
#[derive(Clone)]
struct TestServer {
    user: String,
    password: String,
    banner: String,
    /// When true this hop relays `direct-tcpip` channels, i.e. acts as a
    /// jump host for ProxyJump.
    allow_tunnels: bool,
    /// When true the `sftp` subsystem is served with this hop's `TestFs`.
    allow_sftp: bool,
    fs: TestFs,
}

impl server::Server for TestServer {
    type Handler = TestHandler;

    fn new_client(&mut self, _peer: Option<SocketAddr>) -> TestHandler {
        TestHandler {
            user: self.user.clone(),
            password: self.password.clone(),
            banner: self.banner.clone(),
            allow_tunnels: self.allow_tunnels,
            allow_sftp: self.allow_sftp,
            fs: self.fs.clone(),
            tunnels: HashSet::new(),
            sftp_channels: HashSet::new(),
            channels: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

struct TestHandler {
    user: String,
    password: String,
    banner: String,
    allow_tunnels: bool,
    allow_sftp: bool,
    fs: TestFs,
    /// Channels being relayed as tunnels. Data on these belongs to whatever
    /// protocol is tunnelled (here: another SSH session), so it must be
    /// forwarded byte-for-byte — echoing it would corrupt the inner stream.
    tunnels: HashSet<ChannelId>,
    /// Channels owned by the SFTP subsystem. Their bytes are the SFTP wire
    /// protocol; echoing them would corrupt the stream just like for tunnels.
    sftp_channels: HashSet<ChannelId>,
    /// Session channels, kept so `subsystem_request` can hand one to the
    /// SFTP server (russh hands the callback only a channel id).
    channels: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
}

#[allow(clippy::too_many_arguments)]
impl Handler for TestHandler {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == self.user && password == self.password {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        public_key: &russh::keys::PublicKey,
    ) -> Result<Auth, Self::Error> {
        // The test server only accepts the fresh key belonging to this fixture.
        if self.banner == "native-work" && user == self.user {
            let expected = self.fs.get("/fixture/authorized").and_then(|e| e.content);
            if let (Some(key), Ok(offered)) = (expected, public_key.to_openssh()) {
                if key == offered.as_bytes() {
                    return Ok(Auth::Accept);
                }
            }
        }
        Ok(Auth::reject())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Remember it: the sftp subsystem request only receives an id.
        self.channels.lock().await.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" || !self.allow_sftp {
            let _ = session.channel_failure(channel_id);
            return Ok(());
        }
        let Some(channel) = self.channels.lock().await.remove(&channel_id) else {
            let _ = session.channel_failure(channel_id);
            return Ok(());
        };
        self.sftp_channels.insert(channel_id);
        // Detach the channel's data path BEFORE acknowledging the subsystem
        // request: the client starts the SFTP handshake as soon as it sees
        // success, and data arriving before `into_stream` registers the
        // channel would be dropped.
        let stream = channel.into_stream();
        let _ = session.channel_success(channel_id);

        let fs = self.fs.clone();
        tokio::spawn(async move {
            let handler = SftpState {
                fs,
                next_handle: 0,
                dir_handles: HashMap::new(),
                exhausted: HashSet::new(),
                file_handles: HashMap::new(),
            };
            russh_sftp::server::run(stream, handler).await;
        });
        Ok(())
    }

    /// ProxyJump relay: accept the tunnel and pipe it to the requested
    /// host:port, exactly like `ssh -W`.
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if !self.allow_tunnels {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        reply.accept().await;

        // Remember this channel so `data` forwards instead of echoing.
        self.tunnels.insert(channel.id());

        let host = host_to_connect.to_string();
        tokio::spawn(async move {
            let upstream = match TcpStream::connect((host.as_str(), port_to_connect as u16)).await {
                Ok(stream) => stream,
                Err(_) => return,
            };
            let mut channel_stream = channel.into_stream();
            let _ = copy_bidirectional(&mut channel_stream, &mut { upstream }).await;
        });
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let _ = session.channel_success(channel);
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let _ = session.channel_success(channel);
        let banner = format!("{}\r\n", self.banner);
        let _ = session.data(channel, banner.into_bytes());
        Ok(())
    }

    // Only the native integration fixture accepts the specific proposed
    // command. Mutate its virtual filesystem and never invoke a host shell.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data);
        let snapshot;
        let output = if self.banner == "native-work" && command == "uname -s" {
            "Linux\n"
        } else if self.banner == "native-work" && command.starts_with("systemctl list-units ") {
            "orbit-worker.service loaded active running Orbit worker\nidle.service loaded inactive dead Idle\n"
        } else if self.banner == "native-work" && command.starts_with("systemctl list-unit-files ") {
            "orbit-worker.service enabled\n"
        } else if self.banner == "native-work"
            && command.starts_with("echo __BLS_LOG_PID__$$; exec journalctl -u 'orbit-worker.service' ")
        {
            // Fixed journal data on the virtual SSH server, never a host process.
            "__BLS_LOG_PID__12345\nworker ready\nERROR 测试日志\n"
        } else if self.banner == "native-work"
            && command.starts_with("systemctl show ")
            && command.contains("orbit-worker.service")
        {
            self.fs.insert("/tmp/worker.service", file_with_content(b"[Service]\nWorkingDirectory=/tmp\n"));
            self.fs.insert("/tmp/current.service", link_to("/tmp/worker.service"));
            "Id=orbit-worker.service\nLoadState=loaded\nActiveState=active\nSubState=running\nWorkingDirectory=/tmp\nFragmentPath=/tmp/current.service\n"
        } else if self.banner == "native-work"
            && command == "systemctl restart -- 'orbit-worker.service'"
        {
            self.fs.insert("/tmp/work-service-restarted", dir());
            ""
        } else if self.banner == "native-work"
            && command.contains("mkdir /tmp/work-approval-fixture")
        {
            self.fs.insert("/tmp/work-approval-fixture", dir());
            "created virtual folder\n"
        } else if self.banner == "native-work"
            && self.fs.get("/tmp/work-approval-fixture").is_some()
            && command.contains("ls -ld /tmp/work-approval-fixture")
        {
            "drwxr-xr-x 2 opsuser opsuser 4096 Jan 1 00:00 /tmp/work-approval-fixture\n"
        } else if self.banner == "native-work"
            && self.fs.get("/tmp/work-approval-fixture").is_some()
            && command.contains("test -d /tmp/work-approval-fixture")
        {
            ""
        } else if self.banner == "native-work"
            && command.starts_with("docker compose -p 'bls-")
            && command.contains("/BLS-fixture/compose.yaml'")
        {
            if command.ends_with("config --services") {
                "web\n"
            } else if command.contains("ps --all --format") {
                "web running healthy\n"
            } else if command.ends_with("pull --ignore-buildable")
                || command.ends_with("up -d --no-build")
            {
                "done\n"
            } else {
                let _ = session.channel_failure(channel);
                let _ = session.close(channel);
                return Ok(());
            }
        } else if self.banner == "native-work"
            && command.starts_with("__bls_snap='/tmp/worker.service")
        {
            // Report actual virtual SFTP bytes before/after an editor save.
            use base64::{engine::general_purpose::STANDARD, Engine};
            let path = command.split('\'').nth(1).unwrap_or_default();
            if let Some(bytes) = self.fs.get(path).and_then(|entry| entry.content) {
                snapshot = format!(
                    "__BLS_SNAP_SIZE__{}\n__BLS_SNAP_PATH__{path}\n__BLS_SNAP_B64__\n{}\n",
                    bytes.len(),
                    STANDARD.encode(bytes)
                );
                snapshot.as_str()
            } else {
                "__BLS_SNAP_MISSING__\n"
            }
        } else if self.banner == "native-work"
            && command.starts_with("__bls_snap='/tmp/work-approval-fixture'")
        {
            if self.fs.get("/tmp/work-approval-fixture").is_some() {
                "__BLS_SNAP_DIR__\n"
            } else {
                "__BLS_SNAP_MISSING__\n"
            }
        } else {
            let _ = session.channel_failure(channel);
            let _ = session.close(channel);
            return Ok(());
        };
        let _ = session.channel_success(channel);
        let _ = session.data(channel, output.as_bytes().to_vec());
        let _ = session.exit_status_request(channel, 0);
        let _ = session.eof(channel);
        let _ = session.close(channel);
        Ok(())
    }

    /// Echoes input back with a marker, so a test can verify the round trip.
    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Tunnel and SFTP channels carry foreign protocols byte-for-byte; the
        // russh connection loop already delivers their data to the channel
        // stream these protocols read from.
        if self.tunnels.contains(&channel) || self.sftp_channels.contains(&channel) {
            return Ok(());
        }
        let echoed = format!("echo:{}", String::from_utf8_lossy(data).trim_end());
        let _ = session.data(channel, echoed.into_bytes());
        Ok(())
    }
}

/// `tokio::io::copy_bidirectional` needs both halves to be `Unpin`; the channel
/// stream is, we just spell the bound out here.
async fn copy_bidirectional<A, B>(a: &mut A, b: &mut B) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    tokio::io::copy_bidirectional(a, b).await.map(|_| ())
}

/// Starts a test SSH server on an ephemeral port. Returns its address and a
/// shutdown handle.
async fn spawn_server(
    banner: &str,
    allow_tunnels: bool,
) -> (SocketAddr, server::RunningServerHandle) {
    spawn_server_fs(banner, allow_tunnels, false, TestFs::empty()).await
}

/// Same, but with SFTP enabled and backed by the given virtual filesystem.
async fn spawn_server_fs(
    banner: &str,
    allow_tunnels: bool,
    allow_sftp: bool,
    fs: TestFs,
) -> (SocketAddr, server::RunningServerHandle) {
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key");

    let mut config = server::Config::default();
    // Keep the suite fast: rejections normally sleep to stay constant-time.
    config.auth_rejection_time = Duration::from_millis(1);
    config.auth_rejection_time_initial = Some(Duration::from_millis(1));
    config.keys = vec![key];
    config.window_size = 65536;
    config.maximum_packet_size = 32768;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");

    let mut server = TestServer {
        user: USER.to_string(),
        password: PASSWORD.to_string(),
        banner: banner.to_string(),
        allow_tunnels,
        allow_sftp,
        fs,
    };

    // `run_on_socket` borrows the server and the listener, so the task that
    // drives it has to own both.
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let running = server.run_on_socket(Arc::new(config), &listener);
        let _ = tx.send(running.handle());
        let _ = running.await;
    });

    (addr, rx.await.expect("server handle"))
}

// ---------------------------------------------------------------------------
// In-memory filesystem served over SFTP
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct TestEntry {
    is_dir: bool,
    is_link: bool,
    size: u64,
    mtime: u32,
    /// Unix permission bits; a directory without any read bit refuses opendir.
    perms: u32,
    /// File payload for reads/writes through the test SFTP server.
    content: Option<Vec<u8>>,
    /// When true, readdir omits the SIZE attr — simulating servers that do.
    omit_size: bool,
    /// Where a symlink points. `None` for a "dangling" link and for every
    /// non-link entry; relative targets resolve against the link's directory.
    link_target: Option<String>,
}

fn file(size: u64) -> TestEntry {
    TestEntry {
        is_dir: false,
        is_link: false,
        size,
        mtime: MTIME,
        perms: 0o644,
        content: Some(vec![0u8; size as usize]),
        omit_size: false,
        link_target: None,
    }
}

/// A file with known text content, for read/write round-trip assertions.
fn file_with_content(content: &[u8]) -> TestEntry {
    TestEntry {
        is_dir: false,
        is_link: false,
        size: content.len() as u64,
        mtime: MTIME,
        perms: 0o644,
        content: Some(content.to_vec()),
        omit_size: false,
        link_target: None,
    }
}

fn dir() -> TestEntry {
    TestEntry {
        is_dir: true,
        is_link: false,
        size: 4096,
        mtime: MTIME,
        perms: 0o755,
        content: None,
        omit_size: false,
        link_target: None,
    }
}

/// A dangling symlink (`lstat` reports a link, `stat` reports "no such file").
fn link() -> TestEntry {
    link_to("/nowhere")
}

/// A symlink pointing at `target`, which may be absolute or relative.
///
/// This is what makes the delete-a-link regression reproducible: a real server
/// resolves links while canonicalizing, and only `lstat` sees the link itself.
fn link_to(target: &str) -> TestEntry {
    TestEntry {
        is_dir: false,
        is_link: true,
        size: 0,
        mtime: MTIME,
        perms: 0o777,
        content: None,
        omit_size: false,
        link_target: Some(target.to_string()),
    }
}

/// A tiny in-memory filesystem: canonical absolute path -> entry.
#[derive(Clone)]
struct TestFs {
    home: String,
    entries: Arc<StdMutex<HashMap<String, TestEntry>>>,
}

impl TestFs {
    fn empty() -> Self {
        Self {
            home: "/home/opsuser".to_string(),
            entries: Arc::new(StdMutex::new(HashMap::new())),
        }
    }

    fn with(home: &str, entries: HashMap<String, TestEntry>) -> Self {
        Self {
            home: home.to_string(),
            entries: Arc::new(StdMutex::new(entries)),
        }
    }

    fn get(&self, path: &str) -> Option<TestEntry> {
        self.entries.lock().unwrap().get(path).cloned()
    }

    fn insert(&self, path: &str, entry: TestEntry) {
        self.entries.lock().unwrap().insert(path.to_string(), entry);
    }

    fn remove(&self, path: &str) {
        self.entries.lock().unwrap().remove(path);
    }

    fn exists(&self, path: &str) -> bool {
        self.entries.lock().unwrap().contains_key(path)
    }

    /// Resolves a client-supplied path: relative paths land in the home
    /// directory, `.` / `..` are folded lexically (POSIX rules only).
    fn resolve(&self, path: &str) -> String {
        let raw = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("{}/{}", self.home.trim_end_matches('/'), path)
        };
        let mut parts: Vec<&str> = Vec::new();
        for component in raw.split('/') {
            match component {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                component => parts.push(component),
            }
        }
        if parts.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", parts.join("/"))
        }
    }

    /// `resolve` plus symlink resolution, the way a real kernel does it:
    /// intermediate links are always followed, the final component only when
    /// `follow_final` is set (`stat` follows, `lstat` / `unlink` / `rmdir` do
    /// not). This gap is exactly what the delete-a-symlink bug lived in.
    fn resolve_links(&self, path: &str, follow_final: bool) -> String {
        const MAX_LINKS: usize = 8;

        let lexical = self.resolve(path);
        let components: Vec<&str> = lexical.split('/').filter(|part| !part.is_empty()).collect();
        let mut resolved: Vec<String> = Vec::new();
        let mut followed = 0;

        for (index, component) in components.iter().enumerate() {
            resolved.push(component.to_string());
            let is_last = index + 1 == components.len();
            if is_last && !follow_final {
                break;
            }
            let current = format!("/{}", resolved.join("/"));
            let Some(entry) = self.get(&current) else {
                continue; // dangling component: report the path as-is
            };
            let Some(target) = entry.link_target.clone() else {
                continue;
            };
            followed += 1;
            if followed > MAX_LINKS {
                return current; // link loop — tests never hit this
            }
            // Replace the link component with its target.
            if target.starts_with('/') {
                resolved.clear();
            } else {
                resolved.pop();
            }
            for part in target.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        resolved.pop();
                    }
                    part => resolved.push(part.to_string()),
                }
            }
        }

        if resolved.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", resolved.join("/"))
        }
    }
}

fn sftp_attrs(entry: &TestEntry) -> FileAttributes {
    // SFTP encodes the type in the top bits of the permission word.
    let type_bits: u32 = if entry.is_link {
        0xA000
    } else if entry.is_dir {
        0x4000
    } else {
        0x8000
    };
    let mut attrs = FileAttributes::empty();
    attrs.size = Some(entry.size);
    attrs.permissions = Some(type_bits | entry.perms);
    attrs.atime = Some(entry.mtime);
    attrs.mtime = Some(entry.mtime);
    attrs
}

/// State for one SFTP session on the server side.
struct SftpState {
    fs: TestFs,
    next_handle: u32,
    /// Open directory handles: handle id -> canonical path.
    dir_handles: HashMap<String, String>,
    /// Handles whose entries have already been returned once.
    exhausted: HashSet<String>,
    /// Open file handles (reads + pending writes).
    file_handles: HashMap<String, OpenedFile>,
}

/// One open file: read mode exposes `content`, write mode buffers until close.
struct OpenedFile {
    path: String,
    pos: u64,
    write: bool,
    buffer: Vec<u8>,
}

impl SftpHandlerTrait for SftpState {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        Ok(Name {
            id,
            files: vec![File::dummy(self.fs.resolve_links(&path, true))],
        })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        let canonical = self.fs.resolve_links(&path, true);
        let entry = self.fs.get(&canonical).ok_or(StatusCode::NoSuchFile)?;
        if !entry.is_dir {
            return Err(StatusCode::NoSuchFile);
        }
        if entry.perms & 0o444 == 0 {
            return Err(StatusCode::PermissionDenied);
        }
        self.next_handle += 1;
        let handle = format!("dh{}", self.next_handle);
        self.dir_handles.insert(handle.clone(), canonical);
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, Self::Error> {
        let path = self
            .dir_handles
            .get(&handle)
            .ok_or(StatusCode::Failure)?
            .clone();
        if self.exhausted.contains(&handle) {
            return Err(StatusCode::Eof);
        }
        self.exhausted.insert(handle);

        let prefix = if path == "/" {
            "/".to_string()
        } else {
            format!("{path}/")
        };
        let entries = self.fs.entries.lock().unwrap().clone();
        let mut files = Vec::new();
        for (child, entry) in entries.iter() {
            let Some(name) = child.strip_prefix(&prefix) else {
                continue;
            };
            if name.contains('/') {
                continue; // grandchild, not this directory's entry
            }
            let mut attrs = sftp_attrs(entry);
            if entry.omit_size {
                attrs.size = None; // simulates servers that omit SIZE
            }
            files.push(File::new(name.to_string(), attrs));
        }
        Ok(Name { id, files })
    }

    /// Follows symlinks: the reported type is the *target's* type.
    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        self.attrs_at(id, &path, true).await
    }

    /// Does not follow the final symlink: reports the link itself.
    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        self.attrs_at(id, &path, false).await
    }

    /// Handles both reads (shell side) and writes (upload/copy side). A write
    /// buffer is flushed into the virtual fs when the handle is closed.
    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let canonical = self.fs.resolve_links(&filename, true);
        let writing = pflags.contains(OpenFlags::WRITE);

        if writing {
            // The parent directory must exist; the file itself is truncated.
            let parent = match canonical.rfind('/') {
                Some(0) => "/".to_string(),
                Some(pos) => canonical[..pos].to_string(),
                None => return Err(StatusCode::NoSuchFile),
            };
            let parent_entry = self.fs.get(&parent).ok_or(StatusCode::NoSuchFile)?;
            if !parent_entry.is_dir {
                return Err(StatusCode::NoSuchFile);
            }
            self.next_handle += 1;
            let handle = format!("fh{}", self.next_handle);
            self.file_handles.insert(
                handle.clone(),
                OpenedFile {
                    path: canonical,
                    pos: 0,
                    write: true,
                    buffer: Vec::new(),
                },
            );
            Ok(Handle { id, handle })
        } else {
            let entry = self.fs.get(&canonical).ok_or(StatusCode::NoSuchFile)?;
            if entry.is_dir {
                return Err(StatusCode::NoSuchFile);
            }
            self.next_handle += 1;
            let handle = format!("fh{}", self.next_handle);
            self.file_handles.insert(
                handle.clone(),
                OpenedFile {
                    path: canonical,
                    pos: 0,
                    write: false,
                    buffer: entry.content.clone().unwrap_or_default(),
                },
            );
            Ok(Handle { id, handle })
        }
    }

    async fn read(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let file = self.file_handles.get(&handle).ok_or(StatusCode::Failure)?;
        if file.write {
            return Err(StatusCode::Failure);
        }
        let start = usize::try_from(offset).map_err(|_| StatusCode::BadMessage)?;
        if start >= file.buffer.len() {
            return Err(StatusCode::Eof);
        }
        let end = (start + len as usize).min(file.buffer.len());
        Ok(Data {
            id,
            data: file.buffer[start..end].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let file = self
            .file_handles
            .get_mut(&handle)
            .ok_or(StatusCode::Failure)?;
        if !file.write {
            return Err(StatusCode::Failure);
        }
        let start = usize::try_from(offset).map_err(|_| StatusCode::BadMessage)?;
        if start > file.buffer.len() {
            return Err(StatusCode::BadMessage);
        }
        if start == file.buffer.len() {
            file.buffer.extend_from_slice(&data);
        } else {
            // Sequential writes from the client; a rewrite would need splicing.
            file.buffer.truncate(start);
            file.buffer.extend_from_slice(&data);
        }
        file.pos = (start + data.len()) as u64;
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".to_string(),
            language_tag: "en-US".to_string(),
        })
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let canonical = self.fs.resolve_links(&path, false);
        if self.fs.exists(&canonical) {
            return Err(StatusCode::Failure);
        }
        self.fs.insert(&canonical, dir());
        Ok(self.ok_status(id))
    }

    /// `unlink`: the final component is never followed, so a symlink is removed
    /// as a link — exactly like the kernel. Directories need `rmdir`.
    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        let canonical = self.fs.resolve_links(&filename, false);
        let entry = self.fs.get(&canonical).ok_or(StatusCode::NoSuchFile)?;
        if entry.is_dir {
            return Err(StatusCode::Failure);
        }
        self.fs.remove(&canonical);
        Ok(self.ok_status(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        let canonical = self.fs.resolve_links(&path, false);
        let prefix = format!("{canonical}/");
        let has_children = self
            .fs
            .entries
            .lock()
            .unwrap()
            .keys()
            .any(|child| child.starts_with(&prefix));
        if has_children {
            return Err(StatusCode::Failure);
        }
        if !self.fs.exists(&canonical) {
            return Err(StatusCode::NoSuchFile);
        }
        self.fs.remove(&canonical);
        Ok(self.ok_status(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: String,
        newpath: String,
    ) -> Result<Status, Self::Error> {
        let from = self.fs.resolve_links(&oldpath, false);
        let to = self.fs.resolve_links(&newpath, false);
        if !self.fs.exists(&from) || self.fs.exists(&to) {
            return Err(StatusCode::Failure);
        }
        let entry = self.fs.get(&from).expect("checked above");
        self.fs.remove(&from);
        self.fs.insert(&to, entry);
        Ok(self.ok_status(id))
    }

    async fn close(&mut self, id: u32, handle: String) -> Result<Status, Self::Error> {
        // A file handle being closed commits its write buffer to the fs.
        if let Some(opened) = self.file_handles.remove(&handle) {
            if opened.write {
                self.fs.insert(
                    &opened.path,
                    TestEntry {
                        is_dir: false,
                        is_link: false,
                        size: opened.buffer.len() as u64,
                        mtime: MTIME,
                        perms: 0o644,
                        content: Some(opened.buffer),
                        omit_size: false,
                        link_target: None,
                    },
                );
            }
        }
        self.dir_handles.remove(&handle);
        self.exhausted.remove(&handle);
        Ok(self.ok_status(id))
    }
}

impl SftpState {
    /// Shared body of `stat` / `lstat`; `follow` is the only difference.
    async fn attrs_at(&mut self, id: u32, path: &str, follow: bool) -> Result<Attrs, StatusCode> {
        let canonical = self.fs.resolve_links(path, follow);
        let entry = self.fs.get(&canonical).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: sftp_attrs(&entry),
        })
    }

    fn ok_status(&self, id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".to_string(),
            language_tag: "en-US".to_string(),
        }
    }
}

fn target(
    host: &str,
    port: u16,
    known: Option<String>,
    jump: Option<ConnectTarget>,
) -> ConnectTarget {
    ConnectTarget {
        host: host.to_string(),
        port,
        username: USER.to_string(),
        secrets: CredentialSecrets {
            credential_type: "password".to_string(),
            secret: PASSWORD.to_string(),
            passphrase: None,
        },
        known_fingerprint: known,
        proxy_jump: jump.map(Box::new),
    }
}

/// Drains the reader until it sees `needle` or the timeout expires.
async fn read_until(reader: &mut russh::ChannelReadHalf, needle: &str) -> String {
    let mut collected = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        match tokio::time::timeout_at(deadline, reader.wait()).await {
            Ok(Some(russh::ChannelMsg::Data { data })) => {
                collected.push_str(&String::from_utf8_lossy(&data));
                if collected.contains(needle) {
                    return collected;
                }
            }
            Ok(Some(russh::ChannelMsg::Eof)) | Ok(Some(russh::ChannelMsg::Close { .. })) => {
                return collected;
            }
            Ok(Some(_)) => continue,
            Ok(None) => return collected,
            Err(_) => return collected,
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

include!("ssh_e2e/connections.rs");

#[cfg(target_os = "macos")]
#[path = "ssh_e2e/native.rs"]
mod native;
