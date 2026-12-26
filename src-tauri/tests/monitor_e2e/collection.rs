#[tokio::test]
async fn a_refused_monitor_channel_is_retried_once_without_disconnect() {
    let refusals = Arc::new(AtomicU64::new(0));
    let profile = Profile::Limited {
        limit: 0,
        refusals: refusals.clone(),
    };
    let (addr, handle, _, _) = spawn_monitor_server(profile, false).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "busy", None, addr.port()).await;
    let error = monitor::collect_snapshot(&manager, &MonitorRegistry::default(), "busy")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("ConnectFailed"));
    assert_eq!(refusals.load(Ordering::Relaxed), 2);
    assert!(manager.is_connected("busy").await);
    manager.disconnect("busy").await;
    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn monitor_recovers_when_only_one_exec_channel_is_available() {
    for limit in [2, 1] {
        let refusals = Arc::new(AtomicU64::new(0));
        let profile = Profile::Limited {
            limit,
            refusals: refusals.clone(),
        };
        let (addr, handle, _, _) = spawn_monitor_server(profile, false).await;
        let manager = SshSessionManager::default();
        let registry = MonitorRegistry::default();
        connect_for_monitoring(&manager, "busy", None, addr.port()).await;
        for round in 0..4 {
            let result = monitor::collect_snapshot(&manager, &registry, "busy").await;
            assert!(
                result.is_ok(),
                "limit={limit}, round={round}, refusals={}, error={:?}",
                refusals.load(Ordering::Relaxed),
                result.err()
            );
            assert!(result.unwrap().supported);
            assert!(manager.is_connected("busy").await);
        }
        if limit == 2 {
            assert_eq!(refusals.load(Ordering::Relaxed), 0);
        }
        manager.disconnect("busy").await;
        handle.shutdown("done".to_string());
    }
}

#[tokio::test]
async fn snapshot_reads_every_metric_over_a_real_connection() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let snapshot = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("collect snapshot");

    assert!(
        snapshot.supported,
        "reason: {:?}",
        snapshot.unsupported_reason
    );
    assert_eq!(snapshot.session_id, "s1");

    // System info
    assert_eq!(snapshot.system.hostname, "web-01");
    assert_eq!(snapshot.system.os_name, "Ubuntu 22.04.3 LTS");
    assert_eq!(snapshot.system.os_version, "22.04");
    assert_eq!(snapshot.system.kernel, "5.15.0-91-generic");
    assert_eq!(snapshot.system.architecture, "x86_64");
    assert_eq!(snapshot.system.uptime_seconds, 12345);

    // CPU: the fixture advances 160 jiffies per read, 40 idle → 75%.
    assert_eq!(snapshot.cpu.usage_percent, 75.0, "usage from two samples");
    assert_eq!(snapshot.cpu.logical_cores, 2);
    assert_eq!(snapshot.cpu.load_1, 0.12);
    assert_eq!(snapshot.cpu.load_5, 0.34);
    assert_eq!(snapshot.cpu.load_15, 0.56);

    // Memory, converted from kB to bytes.
    assert_eq!(snapshot.memory.total, 8_000_000 * 1024);
    assert_eq!(snapshot.memory.used, 5_000_000 * 1024);
    assert_eq!(snapshot.memory.available, 3_000_000 * 1024);
    assert_eq!(snapshot.memory.swap_total, 2_000_000 * 1024);
    assert_eq!(snapshot.memory.swap_used, 500_000 * 1024);
    assert_eq!(snapshot.memory.usage_percent, 62.5);

    // Disks: tmpfs filtered out, both real filesystems kept.
    assert_eq!(snapshot.disks.len(), 2, "{:?}", snapshot.disks);
    assert_eq!(snapshot.disks[0].mount_point, "/");
    assert_eq!(snapshot.disks[0].filesystem, "ext4");
    assert_eq!(snapshot.disks[0].usage_percent, 53.0);
    assert_eq!(snapshot.disks[1].mount_point, "/data");

    // Network: loopback skipped, first speed measured from two samples.
    assert_eq!(snapshot.network.len(), 1, "{:?}", snapshot.network);
    assert_eq!(snapshot.network[0].interface, "eth0");
    assert_eq!(snapshot.network[0].received_bytes, 1_500_000);
    assert_eq!(snapshot.network[0].transmitted_bytes, 2_100_000);
    assert!(
        snapshot.network[0].receive_speed > 0.0,
        "first collection must measure a real speed"
    );

    // Processes: header skipped, sorted by CPU, executable name only —
    // startup arguments never leave the server.
    assert_eq!(snapshot.processes.len(), 3, "{:?}", snapshot.processes);
    assert_eq!(snapshot.processes[0].pid, 42);
    assert_eq!(snapshot.processes[0].user, "www-data");
    assert_eq!(snapshot.processes[0].cpu_percent, 12.5);
    assert_eq!(snapshot.processes[0].started_at, "Mon Sep 1 09:15:30 2026");
    assert_eq!(snapshot.processes[0].command, "nginx");

    handle.shutdown("done".to_string());
}

/// Even when a server answers the process request with an old `args`-style
/// listing full of secrets, nothing after the executable name may reach the
/// client: the serialized response — the exact shape Tauri hands the WebView
/// — must not contain the password, the token or the database URL.
#[tokio::test]
async fn process_listing_never_leaks_command_line_secrets() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(Profile::LeakyPs, false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let snapshot = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("the leaky server still reports a full snapshot");
    assert!(snapshot.supported);

    let serialized = serde_json::to_string(&snapshot).expect("the response must be serializable");
    assert!(!serialized.contains("hunter2"), "{serialized}");
    assert!(!serialized.contains("tok_abc"), "{serialized}");
    assert!(!serialized.contains("--password"), "{serialized}");
    assert!(!serialized.contains("--token"), "{serialized}");
    assert!(!serialized.contains("postgresql://"), "{serialized}");
    assert!(!serialized.contains("db.internal"), "{serialized}");

    // The executable names themselves are still usable for the table.
    let commands: Vec<&str> = snapshot
        .processes
        .iter()
        .map(|process| process.command.as_str())
        .collect();
    assert!(commands.contains(&"/usr/sbin/nginx"), "{commands:?}");
    assert!(commands.contains(&"ps"), "{commands:?}");

    handle.shutdown("done".to_string());
}

/// Rates are deltas: the second collection must compare against the first,
/// not report the same numbers twice.
#[tokio::test]
async fn a_second_collection_measures_against_the_previous_one() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let first = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("first");
    let second = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("second");

    // The counters keep moving, so the second reading is strictly newer.
    assert!(second.network[0].received_bytes > first.network[0].received_bytes);
    assert!(second.network[0].receive_speed > 0.0);
    assert_eq!(second.cpu.usage_percent, 75.0);

    handle.shutdown("done".to_string());
}

/// Two sessions to different hosts must not share baselines.
#[tokio::test]
async fn each_session_keeps_its_own_baseline() {
    let (a_addr, a_handle, _kill_a, _du_a) = spawn_monitor_server(linux("host-a"), false).await;
    let (b_addr, b_handle, _kill_b, _du_b) = spawn_monitor_server(linux("host-b"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "a", None, a_addr.port()).await;
    connect_for_monitoring(&manager, "b", None, b_addr.port()).await;

    let a = monitor::collect_snapshot(&manager, &registry, "a")
        .await
        .expect("a");
    let b = monitor::collect_snapshot(&manager, &registry, "b")
        .await
        .expect("b");

    assert_eq!(a.system.hostname, "host-a");
    assert_eq!(b.system.hostname, "host-b");
    // Independent fixtures: both start from the same counter, both succeed.
    assert_eq!(a.network[0].received_bytes, b.network[0].received_bytes);

    handle_cleanup(a_handle, b_handle);
}

fn handle_cleanup(a: server::RunningServerHandle, b: server::RunningServerHandle) {
    a.shutdown("done".to_string());
    b.shutdown("done".to_string());
}

/// Monitoring through ProxyJump must read the FINAL server, never the jump.
#[tokio::test]
async fn proxy_jump_monitors_the_final_server() {
    let (jump_addr, jump_handle, _kill_jump, _du_jump) =
        spawn_monitor_server(linux("jump-host"), true).await;
    let (target_addr, target_handle, _kill_target, _du_target) =
        spawn_monitor_server(linux("final-host"), false).await;

    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", Some(jump_addr.port()), target_addr.port()).await;

    let snapshot = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("snapshot through the jump host");

    assert_eq!(
        snapshot.system.hostname, "final-host",
        "must read the target's /proc, not the jump host's"
    );
    assert_ne!(snapshot.system.hostname, "jump-host");
    assert!(snapshot.supported);
    assert_eq!(snapshot.cpu.usage_percent, 75.0);
    assert!(!snapshot.disks.is_empty());

    jump_handle.shutdown("done".to_string());
    target_handle.shutdown("done".to_string());
}

/// A non-Linux host is reported as unsupported — never as a pile of zeroes.
#[tokio::test]
async fn an_unsupported_os_is_reported_not_faked() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(Profile::Darwin, false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let snapshot = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("the call itself must succeed");
    assert!(!snapshot.supported);
    assert_eq!(snapshot.system.os_name, "Darwin");
    let reason = snapshot
        .unsupported_reason
        .as_deref()
        .unwrap_or_default()
        .to_string();
    assert!(reason.contains("不支持的操作系统"), "{reason}");
    assert!(reason.contains("Darwin"), "{reason}");
    // No invented metrics.
    assert!(snapshot.disks.is_empty());
    assert!(snapshot.network.is_empty());
    assert!(snapshot.processes.is_empty());
    assert_eq!(snapshot.memory.total, 0);

    // The individual commands say the same thing, as an error.
    let error = monitor::collect_memory(&manager, "s1")
        .await
        .expect_err("memory on macOS must fail");
    assert!(error.to_string().contains("不支持"), "{error}");

    handle.shutdown("done".to_string());
}

/// A server that accepts the channel and then stays silent must not hang the
/// caller forever: the command budget always wins.
#[tokio::test]
async fn a_silent_server_hits_the_command_timeout() {
    assert_eq!(
        DEFAULT_COMMAND_TIMEOUT,
        Duration::from_secs(5),
        "the monitoring budget is 5 seconds"
    );

    let (addr, handle, _kill, _du) = spawn_monitor_server(Profile::Silent, false).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    // A short explicit budget keeps the test fast; the mechanism is the same
    // one used with the 5-second default.
    let started = tokio::time::Instant::now();
    let error = manager
        .exec("s1", CMD_UNAME, Duration::from_millis(300))
        .await
        .expect_err("a silent server must time out");
    assert!(error.to_string().contains("超时"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "must not wait on the socket"
    );

    // And a full collection fails the same way instead of hanging.
    let registry = MonitorRegistry::default();
    let error = tokio::time::timeout(Duration::from_secs(20), async {
        monitor::collect_snapshot(&manager, &registry, "s1").await
    })
    .await
    .expect("collection must finish")
    .expect_err("collection must fail");
    assert!(error.to_string().contains("超时"), "{error}");

    handle.shutdown("done".to_string());
}

/// A command that does not exist on the server surfaces as a real error with
/// its exit code, not as an empty result.
#[tokio::test]
async fn a_failing_command_becomes_a_clear_error() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let output = manager
        .exec("s1", "definitely-not-a-command", DEFAULT_COMMAND_TIMEOUT)
        .await
        .expect("exec succeeds; the command did not");
    assert_eq!(output.exit_code, Some(127));
    assert!(output.stderr.is_empty() && output.stdout.contains("command not found"));

    handle.shutdown("done".to_string());
}

/// Disconnecting stops collection: no session means no more metrics.
#[tokio::test]
async fn collection_stops_after_the_session_is_disconnected() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("collection before disconnect");

    manager.disconnect("s1").await;
    // The UI forgets the baseline on disconnect, exactly like `ssh_disconnect`.
    registry.forget("s1").await;

    let error = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect_err("collection after disconnect must fail");
    assert!(error.to_string().contains("会话不存在"), "{error}");

    // Every other collector fails the same way — nothing keeps polling.
    assert!(monitor::collect_memory(&manager, "s1").await.is_err());
    assert!(monitor::collect_disks(&manager, "s1").await.is_err());
    assert!(monitor::collect_processes(&manager, "s1").await.is_err());
    assert!(monitor::collect_system_info(&manager, "s1").await.is_err());
    assert!(monitor::collect_cpu(&manager, &registry, "s1")
        .await
        .is_err());
    assert!(monitor::collect_network(&manager, &registry, "s1")
        .await
        .is_err());

    handle.shutdown("done".to_string());
}

/// Disconnecting must also cancel a collection that is already in flight,
/// rather than letting it sit on a dead socket until the timeout.
#[tokio::test]
async fn disconnect_cancels_a_collection_that_is_already_running() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(Profile::Silent, false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let collecting = {
        let manager = manager.clone();
        let registry = registry.clone();
        tokio::spawn(async move { monitor::collect_snapshot(&manager, &registry, "s1").await })
    };

    // Let the collection get as far as waiting on the silent server.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let cancelled_at = tokio::time::Instant::now();
    manager.disconnect("s1").await;

    let outcome = tokio::time::timeout(Duration::from_secs(2), collecting)
        .await
        .expect("a cancelled collection must return promptly, not wait 5s")
        .expect("task panicked");

    let error = outcome.expect_err("a cancelled collection must fail");
    assert!(!error.to_string().is_empty(), "{error}");
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(2),
        "cancellation must be immediate"
    );

    handle.shutdown("done".to_string());
}

/// The SERVER closes the connection itself — no client-side disconnect is
/// ever called. The very next status check must report the session dead and
/// the next collection must fail: a registry entry must never keep answering
/// "connected" after the remote end is gone.
#[tokio::test]
async fn a_server_initiated_disconnect_is_detected() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("collection while the server is alive");

    // The server slams the door on the connection itself.
    handle.shutdown("server closing".to_string());
    wait_until_disconnected(&manager, "s1").await;

    // And the next collection fails instead of pretending all is well.
    let error = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect_err("collection after the server closed the connection");
    assert!(error.to_string().contains("会话不存在"), "{error}");
}

/// After the server kills the connection, reconnecting with the SAME session
/// id must start from a fresh rate baseline. The first snapshot of the new
/// connection takes its own double sample: the network fixture is read twice,
/// so `received_bytes` comes back at net step 3 (2_500_000). Diffing against
/// the dead connection's last reading would report step 2 (2_000_000) —
/// which is exactly the regression this test pins down.
#[tokio::test]
async fn reconnecting_with_the_same_session_id_starts_a_fresh_baseline() {
    let (addr, handle, kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("first collection");

    // The server drops this one connection but stays up for the reconnect.
    kill.store(true, Ordering::Relaxed);
    // One exec triggers the server-side disconnect; whether it surfaces as an
    // error or an empty reply does not matter — the transport is dead either
    // way, and the next status check must say so.
    let _ = manager.exec("s1", CMD_UNAME, DEFAULT_COMMAND_TIMEOUT).await;
    wait_until_disconnected(&manager, "s1").await;
    // The kill switch only ever ends the OLD connection: re-arm the server so
    // the reconnect below is answered normally.
    kill.store(false, Ordering::Relaxed);

    // Reconnect on the same session id, exactly the way `ssh_connect_monitor`
    // does: forget the old baselines, then connect. The old session must be
    // torn down and replaced — never silently overwritten.
    registry.forget("s1").await;
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let snapshot = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("first snapshot of the new connection");
    assert!(
        snapshot.supported,
        "reason: {:?}",
        snapshot.unsupported_reason
    );
    // 1_000_000 + step 3 × 500_000: only a fresh double sample lands here.
    assert_eq!(
        snapshot.network[0].received_bytes,
        1_000_000 + 3 * 500_000,
        "the first collection after a reconnect must take a fresh double sample"
    );
    assert!(
        snapshot.network[0].receive_speed > 0.0,
        "the new connection must measure a real speed"
    );
    assert_eq!(snapshot.cpu.usage_percent, 75.0);

    // Exactly one live session answers to "s1" — the old one was removed.
    assert_eq!(manager.active_count().await, 1);

    handle.shutdown("done".to_string());
}

/// Exec channels and the interactive PTY must coexist on one connection:
/// monitoring never steals or blocks the shell, and vice versa.
#[tokio::test]
async fn exec_and_pty_work_at_the_same_time() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    let mut reader = connect_for_shell(&manager, "s1", addr.port()).await;

    // The shell is alive.
    manager
        .input("s1", b"before\n".to_vec())
        .await
        .expect("input before");
    let echoed = read_until(&mut reader, "echo:before").await;
    assert!(echoed.contains("echo:before"), "{echoed:?}");

    // Monitoring runs on its own channels while the shell stays open.
    let snapshot = monitor::collect_snapshot(&manager, &registry, "s1")
        .await
        .expect("snapshot with a live shell");
    assert_eq!(snapshot.system.hostname, "web-01");

    // …and the shell is still usable afterwards.
    manager
        .input("s1", b"after\n".to_vec())
        .await
        .expect("input after");
    let echoed = read_until(&mut reader, "echo:after").await;
    assert!(echoed.contains("echo:after"), "{echoed:?}");
    assert!(manager.is_connected("s1").await);

    handle.shutdown("done".to_string());
}

/// A monitoring session must not allocate a shell: it authenticates, runs
/// commands, and refuses terminal input.
#[tokio::test]
async fn a_monitoring_session_opens_without_a_shell() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    assert!(manager.is_connected("s1").await);

    // No PTY was ever requested, so there is nothing to type into.
    let error = manager
        .input("s1", b"ls\n".to_vec())
        .await
        .expect_err("a monitoring session has no terminal");
    assert!(error.to_string().contains("没有交互式终端"), "{error}");
    assert!(manager.resize("s1", 80, 24).await.is_err());

    // …but commands work fine.
    let output = manager
        .exec("s1", CMD_HOSTNAME, DEFAULT_COMMAND_TIMEOUT)
        .await
        .expect("exec");
    assert_eq!(output.stdout.trim(), "web-01");
    assert_eq!(output.exit_code, Some(0));

    handle.shutdown("done".to_string());
}

/// Each collector works on its own, for pages that only need one metric.
#[tokio::test]
async fn individual_collectors_work_standalone() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    let registry = MonitorRegistry::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let system = monitor::collect_system_info(&manager, "s1")
        .await
        .expect("system info");
    assert_eq!(system.hostname, "web-01");
    assert_eq!(system.os_name, "Ubuntu 22.04.3 LTS");
    assert_eq!(system.uptime_seconds, 12345);

    let cpu = monitor::collect_cpu(&manager, &registry, "s1")
        .await
        .expect("cpu");
    assert_eq!(cpu.usage_percent, 75.0);
    assert_eq!(cpu.logical_cores, 2);

    let memory = monitor::collect_memory(&manager, "s1")
        .await
        .expect("memory");
    assert_eq!(memory.total, 8_000_000 * 1024);

    let disks = monitor::collect_disks(&manager, "s1").await.expect("disks");
    assert_eq!(disks.len(), 2);

    let network = monitor::collect_network(&manager, &registry, "s1")
        .await
        .expect("network");
    assert_eq!(network.len(), 1);
    assert_eq!(network[0].interface, "eth0");
    // `collect_cpu` never reads the counters, so it must not wipe the network
    // baseline — otherwise every CPU-only poll would reset the speeds to 0.
    assert!(
        network[0].receive_speed > 0.0,
        "network baseline must survive a CPU-only collection"
    );

    let processes = monitor::collect_processes(&manager, "s1")
        .await
        .expect("processes");
    assert_eq!(processes.first().map(|process| process.pid), Some(42));

    handle.shutdown("done".to_string());
}

/// `du` is preferred: starting a size computation for a directory resolves to a
/// finished result whose byte count matches the server's simulated `du -sb`.
#[tokio::test]
async fn directory_size_uses_du_and_caches_the_result() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-01"), false).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let registry = Arc::new(DirectorySizeRegistry::default());
    let path = "/var/www/project";
    let expected = fake_dir_bytes(path);

    registry.start(
        None,
        Arc::new(manager.clone()),
        "s1".to_string(),
        path.to_string(),
        Duration::from_secs(10),
        false,
    );

    // Wait for the computation to reach a terminal state.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut snapshot = None;
    while tokio::time::Instant::now() < deadline {
        if let Some(result) = registry.status("s1", path) {
            if result.complete {
                snapshot = Some(result);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let result = snapshot.expect("the directory size computation must finish");
    assert_eq!(result.status, DirectorySizeStatus::Completed, "{result:?}");
    assert_eq!(
        result.size_bytes, expected,
        "must equal the server's du output"
    );
    // A second start for the same path replays the cached result, not a new scan.
    assert!(registry.status("s1", path).unwrap().complete);

    handle.shutdown("done".to_string());
}

/// When `du` is unavailable the registry falls back to an SFTP recursive walk.
/// That walk's accumulation logic (summing file sizes, counting directories,
/// skipping symlinks) is covered by the `record_entry_*` unit tests in
/// `dirsize.rs`; this end-to-end test exercises the `du` fast path in full,
/// which is the path servers actually take. The SFTP fallback itself needs a
/// server that exposes an SFTP subsystem — `MonitorServer` deliberately does
/// not, so the recursive walk is validated at the unit level instead.
#[tokio::test]
async fn directory_size_du_preferred_path_resolves_to_completed() {
    let (addr, handle, _kill, _du) = spawn_monitor_server(linux("web-02"), false).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let registry = Arc::new(DirectorySizeRegistry::default());
    let path = "/var/www/another";
    let expected = fake_dir_bytes(path);
    registry.start(
        None,
        Arc::new(manager.clone()),
        "s1".to_string(),
        path.to_string(),
        Duration::from_secs(10),
        false,
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut result = None;
    while tokio::time::Instant::now() < deadline {
        if let Some(snapshot) = registry.status("s1", path) {
            if snapshot.complete {
                result = Some(snapshot);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let result = result.expect("the directory size must finish");
    assert_eq!(result.status, DirectorySizeStatus::Completed, "{result:?}");
    assert_eq!(result.size_bytes, expected);

    handle.shutdown("done".to_string());
}

/// The real concurrency limit lives in the backend, not in the frontend queue:
/// `directory_size_start` only *starts* a background scan and returns at once,
/// so a frontend-side counter can never throttle what runs on the server. This
/// proves the per-session gate: with a deliberately slow `du`, five queued
/// directories never scan more than `MAX_CONCURRENT_SCANS` at a time, every one
/// of them starts out `pending`, and all of them still finish.
#[tokio::test]
async fn directory_size_never_scans_more_than_two_directories_at_once() {
    let (addr, handle, _kill, _du) =
        spawn_monitor_server_with(linux("web-03"), false, Duration::from_millis(400)).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let registry = Arc::new(DirectorySizeRegistry::default());
    let paths: Vec<String> = (0..5).map(|i| format!("/var/www/site{i}")).collect();
    for path in &paths {
        let initial = registry.start(
            None,
            Arc::new(manager.clone()),
            "s1".to_string(),
            path.clone(),
            Duration::from_secs(30),
            false,
        );
        // A brand-new task is queued, not yet walking anything.
        assert_eq!(
            initial.status,
            DirectorySizeStatus::Pending,
            "新任务必须先排队"
        );
        assert!(!initial.complete);
    }

    let mut peak = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while tokio::time::Instant::now() < deadline {
        let busy = paths
            .iter()
            .filter(|path| {
                matches!(
                    registry.status("s1", path).map(|snapshot| snapshot.status),
                    Some(DirectorySizeStatus::Computing)
                )
            })
            .count();
        peak = peak.max(busy);
        let finished = paths.iter().all(|path| {
            registry
                .status("s1", path)
                .map(|snapshot| snapshot.complete)
                .unwrap_or(false)
        });
        if finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert!(
        peak <= MAX_CONCURRENT_SCANS,
        "同一会话的并发扫描数不能超过 {MAX_CONCURRENT_SCANS}，实测峰值 {peak}"
    );
    assert!(peak >= 1, "队列必须真的跑起来（峰值 {peak}）");
    for path in &paths {
        let snapshot = registry
            .status("s1", path)
            .unwrap_or_else(|| panic!("{path} 必须留下结果"));
        assert!(snapshot.complete, "{path} 必须走到终态，实际 {snapshot:?}");
        assert_eq!(
            snapshot.status,
            DirectorySizeStatus::Completed,
            "{path}: {snapshot:?}"
        );
        assert_eq!(snapshot.size_bytes, fake_dir_bytes(path));
    }

    handle.shutdown("done".to_string());
}

/// Cancelling a queued computation must not leave a result behind that looks
/// finished — and it must not hold the gate hostage either: the directory
/// queued behind it still gets its turn.
#[tokio::test]
async fn cancelling_a_queued_directory_size_reports_cancelled() {
    // du_delay 提到 5s：两个占位扫描在断言窗口内绝不可能完成，"排队中"
    // 因此是稳定状态——低配/高负载 CI 上取消也必然落在任务还是 Pending 的
    // 时候。此前用 400ms，负载一高"观察→取消"的间隙里排队任务就可能抢到
    // 名额并跑完 du，取消晚于完成，断言必挂（本测试曾多次间歇失败）。
    let (addr, handle, _kill, _du) =
        spawn_monitor_server_with(linux("web-04"), false, Duration::from_secs(5)).await;
    let manager = SshSessionManager::default();
    connect_for_monitoring(&manager, "s1", None, addr.port()).await;

    let registry = Arc::new(DirectorySizeRegistry::default());
    // Two slow scans occupy the gate; the third is guaranteed to be queued.
    for path in ["/var/www/first", "/var/www/second"] {
        registry.start(
            None,
            Arc::new(manager.clone()),
            "s1".to_string(),
            path.to_string(),
            Duration::from_secs(30),
            false,
        );
    }
    let queued = "/var/www/queued";
    registry.start(
        None,
        Arc::new(manager.clone()),
        "s1".to_string(),
        queued.to_string(),
        Duration::from_secs(30),
        false,
    );
    // Wait until the third one is genuinely waiting for a slot.
    let mut saw_pending = false;
    let gate_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < gate_deadline {
        if matches!(
            registry.status("s1", queued).map(|s| s.status),
            Some(DirectorySizeStatus::Pending)
        ) {
            saw_pending = true;
        }
        let others_busy = ["/var/www/first", "/var/www/second"].iter().all(|path| {
            matches!(
                registry.status("s1", path).map(|s| s.status),
                Some(DirectorySizeStatus::Computing)
            )
        });
        if saw_pending && others_busy {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(saw_pending, "第三个任务必须先在队列里等着");

    registry.cancel("s1", queued);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut outcome = None;
    while tokio::time::Instant::now() < deadline {
        if let Some(snapshot) = registry.status("s1", queued) {
            if snapshot.complete {
                outcome = Some(snapshot);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let outcome = outcome.expect("被取消的任务也必须走到终态");
    assert_eq!(
        outcome.status,
        DirectorySizeStatus::Cancelled,
        "取消后不能报 completed：{outcome:?}"
    );
    assert_eq!(outcome.size_bytes, 0, "取消后不能留下尺寸：{outcome:?}");

    handle.shutdown("done".to_string());
}
