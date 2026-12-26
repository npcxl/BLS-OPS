//! End-to-end monitoring tests against a real SSH server in-process.
//!
//! The servers here answer `exec` requests with fixed Linux fixtures — a
//! `/proc/stat` that really ticks forward, a `df` with a tmpfs to be filtered,
//! a `ps` with three processes — so the whole read path is exercised over a
//! genuine SSH connection, including through a ProxyJump tunnel.
//!
//! A second server profile never answers at all, which is how the timeout and
//! "disconnect cancels the collection" behaviours are proven.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ops_workbench_lib::dirsize::{
    DirectorySizeRegistry, DirectorySizeStatus, MAX_CONCURRENT_SCANS,
};
use ops_workbench_lib::monitor::{self, MonitorRegistry};
use ops_workbench_lib::ssh::{
    ConnectOutcome, ConnectTarget, CredentialSecrets, SshSessionManager, DEFAULT_COMMAND_TIMEOUT,
};
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Handler, Msg, Server, Session};
use russh::{Channel, ChannelId, Disconnect};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};

const USER: &str = "opsuser";
const PASSWORD: &str = "opspass";

// Must match the private command table in `src/monitor.rs`. A change there
// without a change here shows up as "command not found" from the fixtures.
const CMD_UNAME: &str = "uname -srm";
const CMD_HOSTNAME: &str = "cat /proc/sys/kernel/hostname";
const CMD_UPTIME: &str = "cat /proc/uptime";
const CMD_LOADAVG: &str = "cat /proc/loadavg";
const CMD_CPU: &str = "cat /proc/stat";
const CMD_MEMORY: &str = "cat /proc/meminfo";
const CMD_DISKS: &str = "df -B1 -P -T";
const CMD_NETWORK: &str = "cat /proc/net/dev";
const CMD_PROCESSES: &str = "ps -eo pid,user,pcpu,pmem,stat,lstart,comm";
const CMD_OS_RELEASE: &str = "cat /etc/os-release";

// ---------------------------------------------------------------------------
// Test SSH server
// ---------------------------------------------------------------------------

/// What a server pretends to be.
#[derive(Clone)]
enum Profile {
    /// Answers every monitoring command with a fixture.
    Linux { hostname: String },
    Limited {
        limit: usize,
        refusals: Arc<AtomicU64>,
    },
    /// Answers `uname` with a non-Linux system, nothing else.
    Darwin,
    /// Accepts exec channels and then never replies — for timeout tests.
    Silent,
    /// Like Linux, but `ps` answers with the old `args`-style listing whose
    /// command lines carry secrets. The client must strip everything after
    /// the executable name; this is the leak-prevention drill.
    LeakyPs,
}

#[derive(Clone)]
struct MonitorServer {
    user: String,
    password: String,
    profile: Profile,
    /// Relay `direct-tcpip` channels, i.e. act as a ProxyJump hop.
    allow_tunnels: bool,
    /// Shared so every `/proc/stat` read advances the counters: the usage
    /// percentage then comes out of a real delta instead of a constant.
    stat_step: Arc<AtomicU64>,
    net_step: Arc<AtomicU64>,
    /// When set, the server slams the door on the next exec request — a
    /// server-initiated disconnect, with the server itself staying up.
    kill_switch: Arc<AtomicBool>,
    /// When set, `du` answers "command not found" so the client exercises its
    /// SFTP recursive fallback instead of the preferred fast path.
    du_disabled: Arc<AtomicBool>,
    /// How long every `du` invocation stalls before answering. Zero in almost
    /// every test; the size-queue concurrency test needs a slow `du` to observe
    /// how many scans the backend runs at once.
    du_delay: Duration,
}

impl server::Server for MonitorServer {
    type Handler = MonitorHandler;

    fn new_client(&mut self, _peer: Option<SocketAddr>) -> MonitorHandler {
        MonitorHandler {
            user: self.user.clone(),
            password: self.password.clone(),
            profile: self.profile.clone(),
            allow_tunnels: self.allow_tunnels,
            tunnels: HashSet::new(),
            open: HashSet::new(),
            stat_step: self.stat_step.clone(),
            net_step: self.net_step.clone(),
            kill_switch: self.kill_switch.clone(),
            du_disabled: self.du_disabled.clone(),
            du_delay: self.du_delay,
        }
    }
}

struct MonitorHandler {
    user: String,
    password: String,
    profile: Profile,
    allow_tunnels: bool,
    /// Channels relayed as tunnels; their bytes belong to the inner SSH
    /// session and must never be interpreted here.
    tunnels: HashSet<ChannelId>,
    open: HashSet<ChannelId>,
    stat_step: Arc<AtomicU64>,
    net_step: Arc<AtomicU64>,
    kill_switch: Arc<AtomicBool>,
    du_disabled: Arc<AtomicBool>,
    /// See [`MonitorServer::du_delay`].
    du_delay: Duration,
}

impl MonitorHandler {
    fn hostname(&self) -> &str {
        match &self.profile {
            Profile::Linux { hostname } => hostname.as_str(),
            _ => "unknown",
        }
    }

    /// `du` is simulated unless `du_disabled` is set (the fallback drill).
    fn has_du(&self) -> bool {
        !self.du_disabled.load(Ordering::Relaxed)
    }

    /// `/proc/stat` at counter step `step`: 160 jiffies pass per step, 40 of
    /// them idle, so the computed usage is a stable 75%.
    fn stat(&self, step: u64) -> String {
        let user = 1000 + step * 120;
        let idle = 5000 + step * 40;
        let half = |value: u64| value / 2;
        format!(
            "cpu  {user} 20 300 {idle} 10 0 5 0 0 0\n\
             cpu0 {} 10 150 {} 5 0 2 0 0 0\n\
             cpu1 {} 10 150 {} 5 0 3 0 0 0\n\
             intr 123456 1 2 3\n\
             ctxt 987654\n\
             btime 1700000000\n\
             processes 4321\n\
             procs_running 2\n\
             procs_blocked 0\n",
            half(user),
            half(idle),
            half(user),
            half(idle)
        )
    }

    /// `/proc/net/dev`: 500 000 bytes received and 100 000 sent per step.
    fn net_dev(&self, step: u64) -> String {
        let received = 1_000_000 + step * 500_000;
        let transmitted = 2_000_000 + step * 100_000;
        format!(
            "Inter-|   Receive                                                |  Transmit\n\
             face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
             lo:    1000      10    0    0    0     0          0         0     2000      20    0    0    0     0       0          0\n\
             eth0: {received}    5000    0    0    0     0          0         0  {transmitted}    4000    0    0    0     0       0          0\n"
        )
    }

    /// The fixture for one command, or `None` for "command not found".
    ///
    /// `Silent` is handled before this, so it never reaches here.
    fn fixture(&self, command: &str) -> Option<String> {
        match command {
            CMD_UNAME => match &self.profile {
                Profile::Darwin => Some("Darwin 22.6.0 arm64\n".to_string()),
                _ => Some("Linux 5.15.0-91-generic x86_64\n".to_string()),
            },
            CMD_HOSTNAME => match &self.profile {
                Profile::Darwin => None,
                _ => Some(format!("{}\n", self.hostname())),
            },
            CMD_UPTIME => Some("12345.67 98765.43\n".to_string()),
            CMD_LOADAVG => Some("0.12 0.34 0.56 1/234 12345\n".to_string()),
            CMD_CPU => Some(self.stat(self.stat_step.fetch_add(1, Ordering::Relaxed))),
            CMD_MEMORY => Some(
                "MemTotal:        8000000 kB\n\
                 MemFree:         1000000 kB\n\
                 MemAvailable:    3000000 kB\n\
                 Buffers:          200000 kB\n\
                 Cached:          1500000 kB\n\
                 SwapTotal:       2000000 kB\n\
                 SwapFree:        1500000 kB\n"
                    .to_string(),
            ),
            CMD_DISKS => Some(
                "Filesystem     Type 1B-blocks         Used    Available Use% Mounted on\n\
                 /dev/sda1      ext4 107374182400 53687091200 48318385152  53% /\n\
                 tmpfs          tmpfs   1073741824           0  1073741824   0% /dev/shm\n\
                 /dev/sdb1      xfs  2199023255552 1099511627776 1099511627776  50% /data\n"
                    .to_string(),
            ),
            CMD_NETWORK => Some(self.net_dev(self.net_step.fetch_add(1, Ordering::Relaxed))),
            // `LeakyPs` simulates a server that ignores the `comm` request and
            // answers with an old `args`-style listing full of secrets — the
            // client must not let any of it through.
            CMD_PROCESSES if matches!(self.profile, Profile::LeakyPs) => Some(
                "  PID USER     %CPU %MEM STAT                  STARTED COMMAND\n\
                 42 www-data 12.5  3.2 S    Mon Sep  1 09:15:30 2026 /usr/sbin/nginx --password=hunter2 --token=tok_abc postgresql://ops:hunter2@db.internal/ops\n\
                 7 root      0.5  0.0 R    Tue Aug 31 10:00:05 2026 ps -eo pid,user,pcpu,pmem,stat,lstart,args\n"
                    .to_string(),
            ),
            CMD_PROCESSES => Some(
                "  PID USER     %CPU %MEM STAT                  STARTED COMMAND\n\
                 1 root      0.0  0.1 Ss   Tue Aug 31 10:00:00 2026 init\n\
                 42 www-data 12.5  3.2 S    Mon Sep  1 09:15:30 2026 nginx\n\
                 7 root      0.5  0.0 R    Tue Aug 31 10:00:05 2026 ps\n"
                    .to_string(),
            ),
            CMD_OS_RELEASE => Some(
                "NAME=\"Ubuntu\"\n\
                 VERSION=\"22.04.3 LTS (Jammy Jellyfish)\"\n\
                 ID=ubuntu\n\
                 VERSION_ID=\"22.04\"\n\
                 PRETTY_NAME=\"Ubuntu 22.04.3 LTS\"\n"
                    .to_string(),
            ),
            // `du` is simulated: a directory's size is a deterministic function
            // of its path so the test can assert the exact byte count without a
            // real filesystem. GNU form (`-sb`) yields bytes; BusyBox/BSD
            // (`-sk`) yields 1024-byte blocks (÷1024 to compare). `NoDu` answers
            // "command not found" so the SFTP fallback runs instead.
            command if self.has_du() && command.starts_with("du -sb") => {
                let path = du_path(command);
                Some(format!("{}\t{}\n", fake_dir_bytes(&path), path))
            }
            command if self.has_du() && command.starts_with("du -sk") => {
                let path = du_path(command);
                Some(format!("{}\t{}\n", fake_dir_bytes(&path) / 1024, path))
            }
            command if command.starts_with("du ") => Some("du: command not found\n".to_string()),
            _ => None,
        }
    }
}

/// Extracts the quoted path argument from a `du … -- '<path>'` command.
fn du_path(command: &str) -> String {
    command
        .split_once("-- ")
        .map(|(_, rest)| rest.trim().trim_matches('\'').to_string())
        .unwrap_or_default()
}

/// Deterministic pseudo size for a directory path, so tests can assert it.
fn fake_dir_bytes(path: &str) -> u64 {
    // Spread the bytes by path length so different dirs differ; 1 GiB-ish.
    let base = 1_000_000_000u64;
    base + (path.len() as u64) * 7_000_000
}

impl Handler for MonitorHandler {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == self.user && password == self.password {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_close(
        &mut self,
        id: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.open.remove(&id);
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Profile::Limited { limit, refusals } = &self.profile {
            if self.open.len() >= *limit {
                refusals.fetch_add(1, Ordering::Relaxed);
                reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
                return Ok(());
            }
            self.open.insert(channel.id());
        }
        reply.accept().await;
        Ok(())
    }

    /// The whole point of this suite: commands arrive on their own exec
    /// channel, with no PTY and no shell anywhere in sight.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // The server ends the connection ITSELF — no client-side disconnect
        // involved, exactly what an unexpected remote shutdown looks like.
        if self.kill_switch.load(Ordering::Relaxed) {
            let _ = session.disconnect(Disconnect::ByApplication, "server closing", "en");
            return Ok(());
        }

        if matches!(self.profile, Profile::Silent) {
            // Accept the channel and stay quiet: the client must time out.
            return Ok(());
        }

        let command = String::from_utf8_lossy(data).trim().to_string();
        // A deliberately slow `du`: the size queue's concurrency limit is only
        // observable while scans are actually in flight.
        if command.starts_with("du -s") && !self.du_delay.is_zero() {
            tokio::time::sleep(self.du_delay).await;
        }
        let (stdout, code) = match self.fixture(&command) {
            Some(body) => (body, 0),
            None => (format!("sh: {command}: command not found\n"), 127),
        };

        let _ = session.data(channel, stdout.into_bytes());
        let _ = session.exit_status_request(channel, code);
        let _ = session.eof(channel);
        Ok(())
    }

    /// ProxyJump relay: pipe the tunnel to the requested host:port.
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
        let banner = format!("{}\r\n", self.hostname());
        let _ = session.data(channel, banner.into_bytes());
        Ok(())
    }

    /// Echoes shell input so a test can prove the interactive channel is still
    /// alive while monitoring commands are running.
    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.tunnels.contains(&channel) {
            return Ok(());
        }
        let echoed = format!("echo:{}", String::from_utf8_lossy(data).trim_end());
        let _ = session.data(channel, echoed.into_bytes());
        Ok(())
    }
}

async fn copy_bidirectional<A, B>(a: &mut A, b: &mut B) -> std::io::Result<()>
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    tokio::io::copy_bidirectional(a, b).await.map(|_| ())
}

async fn spawn_monitor_server(
    profile: Profile,
    allow_tunnels: bool,
) -> (
    SocketAddr,
    server::RunningServerHandle,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
) {
    spawn_monitor_server_with(profile, allow_tunnels, Duration::ZERO).await
}

/// Same as [`spawn_monitor_server`], but every `du` invocation stalls for
/// `du_delay` — needed by the size-queue concurrency test.
async fn spawn_monitor_server_with(
    profile: Profile,
    allow_tunnels: bool,
    du_delay: Duration,
) -> (
    SocketAddr,
    server::RunningServerHandle,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
) {
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generate host key");

    let mut config = server::Config::default();
    config.auth_rejection_time = Duration::from_millis(1);
    config.auth_rejection_time_initial = Some(Duration::from_millis(1));
    config.keys = vec![key];
    config.window_size = 65536;
    config.maximum_packet_size = 32768;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");

    let mut server = MonitorServer {
        user: USER.to_string(),
        password: PASSWORD.to_string(),
        profile,
        allow_tunnels,
        stat_step: Arc::new(AtomicU64::new(0)),
        net_step: Arc::new(AtomicU64::new(0)),
        kill_switch: Arc::new(AtomicBool::new(false)),
        du_disabled: Arc::new(AtomicBool::new(false)),
        du_delay,
    };
    let kill_switch = server.kill_switch.clone();
    let du_disabled = server.du_disabled.clone();

    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let running = server.run_on_socket(Arc::new(config), &listener);
        let _ = tx.send(running.handle());
        let _ = running.await;
    });

    (
        addr,
        rx.await.expect("server handle"),
        kill_switch,
        du_disabled,
    )
}

fn linux(hostname: &str) -> Profile {
    Profile::Linux {
        hostname: hostname.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Connect helpers — mirror the UI's discover-then-trust flow
// ---------------------------------------------------------------------------

fn hop(port: u16, known: Option<String>, jump: Option<ConnectTarget>) -> ConnectTarget {
    ConnectTarget {
        host: "127.0.0.1".to_string(),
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

/// Rebuilds the chain, stamping in whatever fingerprints have been trusted
/// so far — keyed by port, so a jump host and its target never get swapped.
fn chain(
    trusted: &HashMap<u16, String>,
    jump_port: Option<u16>,
    target_port: u16,
) -> ConnectTarget {
    let jump = jump_port.map(|port| hop(port, trusted.get(&port).cloned(), None));
    hop(target_port, trusted.get(&target_port).cloned(), jump)
}

/// Opens a **non-interactive** session (no PTY, no shell), trusting each hop
/// in turn the way the host-key dialog does.
async fn connect_for_monitoring(
    manager: &SshSessionManager,
    session_id: &str,
    jump_port: Option<u16>,
    target_port: u16,
) {
    let mut trusted: HashMap<u16, String> = HashMap::new();
    for _ in 0..6 {
        let outcome = manager
            .connect_command(
                session_id.to_string(),
                chain(&trusted, jump_port, target_port),
            )
            .await
            .expect("connect attempt");
        match outcome {
            ConnectOutcome::Connected { .. } => return,
            ConnectOutcome::HostKeyUnknown {
                host_key,
                challenge_port,
                ..
            } => {
                trusted.insert(challenge_port, host_key.fingerprint);
            }
            ConnectOutcome::HostKeyChanged {
                host_key,
                challenge_port,
                ..
            } => {
                trusted.insert(challenge_port, host_key.fingerprint);
            }
        }
    }
    panic!("never reached a connected state through {jump_port:?} -> {target_port}");
}

/// Opens an interactive shell session, for the "exec and PTY together" test.
async fn connect_for_shell(
    manager: &SshSessionManager,
    session_id: &str,
    port: u16,
) -> russh::ChannelReadHalf {
    let mut trusted: HashMap<u16, String> = HashMap::new();
    for _ in 0..6 {
        let (outcome, reader) = manager
            .connect(session_id.to_string(), chain(&trusted, None, port), 80, 24)
            .await
            .expect("connect attempt");
        match outcome {
            ConnectOutcome::Connected { .. } => return reader.expect("shell channel"),
            ConnectOutcome::HostKeyUnknown {
                host_key,
                challenge_port,
                ..
            } => {
                trusted.insert(challenge_port, host_key.fingerprint);
            }
            ConnectOutcome::HostKeyChanged {
                host_key,
                challenge_port,
                ..
            } => {
                trusted.insert(challenge_port, host_key.fingerprint);
            }
        }
    }
    panic!("never reached a connected state on {port}");
}

/// Drains the shell reader until it sees `needle`.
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
            Ok(Some(russh::ChannelMsg::Eof)) | Ok(Some(russh::ChannelMsg::Close)) => {
                return collected
            }
            Ok(Some(_)) => continue,
            Ok(None) => return collected,
            Err(_) => return collected,
        }
    }
}

/// Polls until the manager stops reporting the session as connected.
///
/// The client learns about a server-initiated close asynchronously, so a
/// short grace period is expected; five seconds without noticing means the
/// detection is broken, not merely slow.
async fn wait_until_disconnected(manager: &SshSessionManager, session_id: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while manager.is_connected(session_id).await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the disconnect was never noticed by the client"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// A refusal must not cause an unbounded retry loop or terminate the parent SSH session.
include!("monitor_e2e/collection.rs");
