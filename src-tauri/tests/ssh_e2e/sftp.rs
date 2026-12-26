async fn connect_trusted(
    manager: &SshSessionManager,
    session_id: &str,
    port: u16,
) -> russh::ChannelReadHalf {
    let probe = format!("probe-{session_id}");
    let (outcome, _) = manager
        .connect(probe.clone(), target("127.0.0.1", port, None, None), 80, 24)
        .await
        .expect("probe");
    let fingerprint = match outcome {
        ConnectOutcome::HostKeyUnknown { host_key, .. } => host_key.fingerprint,
        other => panic!("expected HostKeyUnknown, got {other:?}"),
    };
    manager.disconnect(&probe).await;

    let (outcome, reader) = manager
        .connect(
            session_id.to_string(),
            target("127.0.0.1", port, Some(fingerprint), None),
            80,
            24,
        )
        .await
        .expect("connect");
    assert!(
        matches!(outcome, ConnectOutcome::Connected { .. }),
        "expected Connected, got {outcome:?}"
    );
    reader.expect("shell channel")
}

/// A directory listing with everything the UI has to render correctly.
fn rich_fs() -> TestFs {
    let mut entries = HashMap::new();
    entries.insert("/home".to_string(), dir());
    entries.insert("/home/opsuser".to_string(), dir());
    entries.insert("/home/opsuser/TARGET_MARKER.txt".to_string(), file(14));
    entries.insert("/home/opsuser/.hidden".to_string(), file(7));
    entries.insert("/home/opsuser/link-to-marker".to_string(), link());
    entries.insert("/home/opsuser/1.txt".to_string(), file(1));
    entries.insert("/home/opsuser/2.txt".to_string(), file(2));
    entries.insert("/home/opsuser/10.txt".to_string(), file(10));
    entries.insert("/home/opsuser/docs".to_string(), dir());
    entries.insert("/home/opsuser/docs/readme.md".to_string(), file(256));
    entries.insert("/home/opsuser/中文 目录".to_string(), dir());
    entries.insert("/home/opsuser/中文 目录/文件.txt".to_string(), file(9));
    entries.insert("/home/opsuser/spaces dir".to_string(), dir());
    // Unreadable directory: opendir must answer "permission denied".
    entries.insert("/home/opsuser/_locked".to_string(), {
        let mut locked = dir();
        locked.perms = 0o000;
        locked
    });
    TestFs::with("/home/opsuser", entries)
}

fn jump_fs() -> TestFs {
    let mut entries = HashMap::new();
    entries.insert("/home".to_string(), dir());
    entries.insert("/home/opsuser".to_string(), dir());
    entries.insert("/home/opsuser/JUMP_MARKER.txt".to_string(), file(14));
    TestFs::with("/home/opsuser", entries)
}

#[tokio::test]
async fn sftp_opens_home_and_lists_entries() {
    let (addr, handle) = spawn_server_fs("target-host", false, true, rich_fs()).await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;

    // 1. Opening SFTP returns the canonical home directory.
    let home = manager.sftp_open("s1").await.expect("sftp open");
    assert_eq!(home, "/home/opsuser");

    // 2. Listing without a path uses the session's current directory (home).
    let (canonical, entries) = manager.sftp_list_dir("s1", None).await.expect("list home");
    assert_eq!(canonical, "/home/opsuser");
    assert!(!entries.is_empty());

    let find = |name: &str| entries.iter().find(|entry| entry.name == name).cloned();

    // Files: kind, size, mtime, path and hidden flag.
    let marker = find("TARGET_MARKER.txt").expect("marker listed");
    assert_eq!(marker.kind, "file");
    assert_eq!(marker.size, 14);
    assert_eq!(marker.modified_at, Some(MTIME as i64));
    assert_eq!(marker.path, "/home/opsuser/TARGET_MARKER.txt");
    assert!(!marker.hidden);

    let hidden = find(".hidden").expect("hidden file listed");
    assert!(hidden.hidden);

    // Symlinks are reported as symlinks, not as their target.
    let symlink = find("link-to-marker").expect("symlink listed");
    assert_eq!(symlink.kind, "symlink");

    // CJK and space-containing names survive the round trip.
    let cjk_dir = find("中文 目录").expect("cjk dir listed");
    assert_eq!(cjk_dir.kind, "directory");
    assert!(find("spaces dir").is_some(), "space-named dir listed");

    // Directories sort before everything else.
    let first_non_dir = entries
        .iter()
        .position(|entry| entry.kind != "directory")
        .expect("has non-directory entries");
    assert!(entries[..first_non_dir]
        .iter()
        .all(|entry| entry.kind == "directory"));

    // Natural order: numbers by value, so 1 < 2 < 10.
    let at = |name: &str| {
        entries
            .iter()
            .position(|entry| entry.name == name)
            .expect(name)
    };
    assert!(at("1.txt") < at("2.txt"));
    assert!(at("2.txt") < at("10.txt"));

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_enters_subdirs_and_tracks_cwd() {
    let (addr, handle) = spawn_server_fs("target-host", false, true, rich_fs()).await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;
    manager.sftp_open("s1").await.expect("sftp open");

    // Realpath canonicalizes relative paths against the home directory.
    let docs = manager.sftp_realpath("s1", "docs").await.expect("realpath");
    assert_eq!(docs, "/home/opsuser/docs");

    // Enter the subdirectory.
    let (canonical, entries) = manager
        .sftp_list_dir("s1", Some(docs.clone()))
        .await
        .expect("list docs");
    assert_eq!(canonical, "/home/opsuser/docs");
    assert!(entries.iter().any(|entry| entry.name == "readme.md"));
    assert!(!entries
        .iter()
        .any(|entry| entry.name == "TARGET_MARKER.txt"));

    // Helper listings of OTHER directories (the child-count feature) must not
    // disturb the current location: `None` still resolves to the home.
    let _ = manager
        .sftp_list_dir("s1", Some("/home/opsuser/docs".to_string()))
        .await;
    let (canonical, _) = manager.sftp_list_dir("s1", None).await.expect("list home");
    assert_eq!(canonical, "/home/opsuser");

    // Going up. Note: the server resolves `..` against ITS working directory
    // (the home), not against the directory the UI is currently viewing —
    // which is why the UI computes the parent path itself from the current
    // location instead of asking the server for `..`.
    let parent = manager
        .sftp_realpath("s1", "..")
        .await
        .expect("realpath ..");
    assert_eq!(parent, "/home");
    // The UI's parent-of-current-directory is an absolute path; listing it
    // lands back in the home directory.
    let (canonical, entries) = manager
        .sftp_list_dir("s1", Some("/home/opsuser".to_string()))
        .await
        .expect("list parent");
    assert_eq!(canonical, "/home/opsuser");
    assert!(entries
        .iter()
        .any(|entry| entry.name == "TARGET_MARKER.txt"));

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_stat_reports_details() {
    let (addr, handle) = spawn_server_fs("target-host", false, true, rich_fs()).await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;
    manager.sftp_open("s1").await.expect("sftp open");

    let marker = manager
        .sftp_stat("s1", "/home/opsuser/TARGET_MARKER.txt")
        .await
        .expect("stat file");
    assert_eq!(marker.kind, "file");
    assert_eq!(marker.size, 14);
    assert_eq!(marker.modified_at, Some(MTIME as i64));
    assert!(marker.permissions.is_some());
    assert!(!marker.hidden);

    let hidden = manager
        .sftp_stat("s1", "/home/opsuser/.hidden")
        .await
        .expect("stat hidden");
    assert!(hidden.hidden);

    // lstat semantics: the link itself, not its target.
    let symlink = manager
        .sftp_stat("s1", "/home/opsuser/link-to-marker")
        .await
        .expect("stat link");
    assert_eq!(symlink.kind, "symlink");

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_permission_denied_is_a_clear_error() {
    let (addr, handle) = spawn_server_fs("target-host", false, true, rich_fs()).await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;
    manager.sftp_open("s1").await.expect("sftp open");

    let error = manager
        .sftp_list_dir("s1", Some("/home/opsuser/_locked".to_string()))
        .await
        .expect_err("unreadable dir must fail");
    assert!(
        error.to_string().contains("权限不足"),
        "unexpected error: {error}"
    );

    // The session and the SFTP client survive the failed listing.
    let (canonical, _) = manager
        .sftp_list_dir("s1", None)
        .await
        .expect("list still works");
    assert_eq!(canonical, "/home/opsuser");

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_fails_after_ssh_disconnect() {
    let (addr, handle) = spawn_server_fs("target-host", false, true, rich_fs()).await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;

    manager.sftp_open("s1").await.expect("sftp open");
    manager
        .sftp_list_dir("s1", None)
        .await
        .expect("list before disconnect");

    manager.disconnect("s1").await;

    // Every SFTP operation must fail immediately afterwards — the client is
    // gone, not hanging on a dead socket.
    let list_error = manager
        .sftp_list_dir("s1", None)
        .await
        .expect_err("list after disconnect must fail");
    assert!(
        list_error.to_string().contains("会话不存在"),
        "unexpected: {list_error}"
    );
    assert!(manager.sftp_open("s1").await.is_err());
    assert!(manager.sftp_stat("s1", "/home/opsuser").await.is_err());
    // Closing an already-disconnected session is a clean no-op error, not a panic.
    assert!(manager.sftp_close("s1").await.is_err());

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_and_shell_work_simultaneously() {
    let (addr, handle) = spawn_server_fs("target-host", false, true, rich_fs()).await;
    let manager = SshSessionManager::default();
    let mut reader = connect_trusted(&manager, "s1", addr.port()).await;

    // Shell round trip.
    manager
        .input("s1", b"one\n".to_vec())
        .await
        .expect("input one");
    let echoed = read_until(&mut reader, "echo:one").await;
    assert!(echoed.contains("echo:one"), "first echo: {echoed:?}");

    // SFTP traffic on its own channel.
    manager.sftp_open("s1").await.expect("sftp open");
    let (_, entries) = manager.sftp_list_dir("s1", None).await.expect("list");
    assert!(entries
        .iter()
        .any(|entry| entry.name == "TARGET_MARKER.txt"));

    // The shell is still alive afterwards.
    manager
        .input("s1", b"two\n".to_vec())
        .await
        .expect("input two");
    let echoed = read_until(&mut reader, "echo:two").await;
    assert!(echoed.contains("echo:two"), "second echo: {echoed:?}");

    handle.shutdown("done".to_string());
}

/// SFTP must talk to the FINAL server through the tunnel, never to the jump
/// host — the file listings are the proof.
#[tokio::test]
async fn proxy_jump_browses_final_server_files() {
    // The jump host relays tunnels but serves its own (different) files.
    let (jump_addr, jump_handle) = spawn_server_fs("jump-host", true, false, jump_fs()).await;
    let (target_addr, target_handle) = spawn_server_fs("final-host", false, true, rich_fs()).await;

    let manager = SshSessionManager::default();
    let mut trusted: HashMap<String, String> = HashMap::new();

    let build = |trusted: &HashMap<String, String>| {
        let jump = target(
            "127.0.0.1",
            jump_addr.port(),
            trusted
                .get(&format!("127.0.0.1:{}", jump_addr.port()))
                .cloned(),
            None,
        );
        target(
            "127.0.0.1",
            target_addr.port(),
            trusted
                .get(&format!("127.0.0.1:{}", target_addr.port()))
                .cloned(),
            Some(jump),
        )
    };

    // Trust the jump host first, then the target (same flow as the shell test).
    let (outcome, _) = manager
        .connect("s1".to_string(), build(&trusted), 80, 24)
        .await
        .expect("hop 1");
    let (host, port, fingerprint) = match outcome {
        ConnectOutcome::HostKeyUnknown {
            host_key,
            challenge_host,
            challenge_port,
        } => (challenge_host, challenge_port, host_key.fingerprint),
        other => panic!("expected jump host challenge first, got {other:?}"),
    };
    assert_eq!(port, jump_addr.port());
    trusted.insert(format!("{host}:{port}"), fingerprint);

    let (outcome, _) = manager
        .connect("s1".to_string(), build(&trusted), 80, 24)
        .await
        .expect("hop 2");
    let (host, port, fingerprint) = match outcome {
        ConnectOutcome::HostKeyUnknown {
            host_key,
            challenge_host,
            challenge_port,
        } => (challenge_host, challenge_port, host_key.fingerprint),
        other => panic!("expected target challenge second, got {other:?}"),
    };
    assert_eq!(port, target_addr.port());
    trusted.insert(format!("{host}:{port}"), fingerprint);

    let (outcome, reader) = manager
        .connect("s1".to_string(), build(&trusted), 80, 24)
        .await
        .expect("hop 3");
    assert!(
        matches!(outcome, ConnectOutcome::Connected { .. }),
        "got {outcome:?}"
    );
    let mut reader = reader.expect("shell channel");
    let banner = read_until(&mut reader, "final-host").await;
    assert!(banner.contains("final-host"));

    // Now browse: the listing must be the TARGET's files.
    let home = manager.sftp_open("s1").await.expect("sftp open");
    assert_eq!(home, "/home/opsuser");
    let (_, entries) = manager
        .sftp_list_dir("s1", None)
        .await
        .expect("list through jump");
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "TARGET_MARKER.txt"),
        "must list the final server's files, got: {entries:?}"
    );
    assert!(
        !entries.iter().any(|entry| entry.name == "JUMP_MARKER.txt"),
        "must NOT list the jump host's files"
    );

    jump_handle.shutdown("done".to_string());
    target_handle.shutdown("done".to_string());
}

// ---------------------------------------------------------------------------
// SFTP: file management (remove / rename / copy / mkdir / upload)
// ---------------------------------------------------------------------------

/// A fs with one file whose bytes are known, so round-trips can be asserted.
fn content_fs() -> TestFs {
    let mut entries = HashMap::new();
    entries.insert("/home".to_string(), dir());
    entries.insert("/home/opsuser".to_string(), dir());
    entries.insert(
        "/home/opsuser/hello.txt".to_string(),
        file_with_content(b"hello sftp world"),
    );
    entries.insert("/home/opsuser/docs".to_string(), dir());
    entries.insert(
        "/home/opsuser/docs/a.txt".to_string(),
        file_with_content(b"AAA"),
    );
    entries.insert(
        "/home/opsuser/docs/b.txt".to_string(),
        file_with_content(b"BBB"),
    );
    TestFs::with("/home/opsuser", entries)
}

async fn open_session(fs: TestFs) -> (SocketAddr, server::RunningServerHandle, SshSessionManager) {
    let (addr, handle) = spawn_server_fs("target-host", false, true, fs).await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;
    manager.sftp_open("s1").await.expect("sftp open");
    (addr, handle, manager)
}

#[tokio::test]
async fn sftp_mkdir_creates_a_directory() {
    let (_addr, handle, manager) = open_session(content_fs()).await;

    let created = manager
        .sftp_mkdir("s1", "/home/opsuser/newdir")
        .await
        .expect("mkdir");
    assert_eq!(created, "/home/opsuser/newdir");

    // It shows up in the listing as a directory.
    let (_, entries) = manager.sftp_list_dir("s1", None).await.expect("list");
    let entry = entries
        .iter()
        .find(|entry| entry.name == "newdir")
        .expect("newdir listed");
    assert_eq!(entry.kind, "directory");

    // Creating it twice fails instead of silently succeeding.
    assert!(manager
        .sftp_mkdir("s1", "/home/opsuser/newdir")
        .await
        .is_err());

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_rename_moves_within_the_same_directory() {
    let (_addr, handle, manager) = open_session(content_fs()).await;

    let new_path = manager
        .sftp_rename("s1", "/home/opsuser/hello.txt", "renamed.txt")
        .await
        .expect("rename");
    assert_eq!(new_path, "/home/opsuser/renamed.txt");

    let (_, entries) = manager.sftp_list_dir("s1", None).await.expect("list");
    assert!(entries.iter().any(|entry| entry.name == "renamed.txt"));
    assert!(!entries.iter().any(|entry| entry.name == "hello.txt"));

    // Renaming onto an existing name must fail, not overwrite.
    assert!(manager
        .sftp_rename("s1", "/home/opsuser/renamed.txt", "renamed.txt")
        .await
        .is_err());

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_copy_duplicates_files_and_directories() {
    let (_addr, handle, manager) = open_session(content_fs()).await;

    // File copy keeps the content.
    manager
        .sftp_copy("s1", "/home/opsuser/hello.txt", "hello-copy.txt")
        .await
        .expect("copy file");
    let copied = manager
        .sftp_stat("s1", "/home/opsuser/hello-copy.txt")
        .await
        .expect("stat copy");
    assert_eq!(copied.kind, "file");
    assert_eq!(copied.size, 16);

    // Directory copy is recursive.
    manager
        .sftp_copy("s1", "/home/opsuser/docs", "docs-copy")
        .await
        .expect("copy dir");
    let (_, copies) = manager
        .sftp_list_dir("s1", Some("/home/opsuser/docs-copy".to_string()))
        .await
        .expect("list copy dir");
    assert!(copies.iter().any(|entry| entry.name == "a.txt"));
    assert!(copies.iter().any(|entry| entry.name == "b.txt"));

    // Copying onto an existing name must fail.
    assert!(manager
        .sftp_copy("s1", "/home/opsuser/hello.txt", "hello-copy.txt")
        .await
        .is_err());

    handle.shutdown("done".to_string());
}

#[tokio::test]
async fn sftp_remove_deletes_files_and_directories() {
    let (_addr, handle, manager) = open_session(content_fs()).await;

    // A file goes away.
    manager
        .sftp_remove("s1", "/home/opsuser/hello.txt")
        .await
        .expect("remove file");
    assert!(manager
        .sftp_stat("s1", "/home/opsuser/hello.txt")
        .await
        .is_err());

    // A directory tree goes away with everything in it.
    manager
        .sftp_remove("s1", "/home/opsuser/docs")
        .await
        .expect("remove dir tree");
    assert!(manager.sftp_stat("s1", "/home/opsuser/docs").await.is_err());
    assert!(manager
        .sftp_stat("s1", "/home/opsuser/docs/a.txt")
        .await
        .is_err());

    // Removing something that does not exist is an error, not a panic.
    assert!(manager
        .sftp_remove("s1", "/home/opsuser/ghost")
        .await
        .is_err());

    handle.shutdown("done".to_string());
}

/// A fs where symlinks point at real directories and files.
///
/// `link-to-docs` is absolute, `tree/inner-link` is relative — both must
/// resolve for the delete path to be exercised honestly.
fn symlink_fs() -> TestFs {
    let mut entries = HashMap::new();
    entries.insert("/home".to_string(), dir());
    entries.insert("/home/opsuser".to_string(), dir());
    entries.insert("/home/opsuser/docs".to_string(), dir());
    entries.insert(
        "/home/opsuser/docs/keep.txt".to_string(),
        file_with_content(b"KEEP ME"),
    );
    entries.insert("/home/opsuser/tree".to_string(), dir());
    entries.insert(
        "/home/opsuser/link-to-docs".to_string(),
        link_to("/home/opsuser/docs"),
    );
    entries.insert(
        "/home/opsuser/tree/inner-link".to_string(),
        link_to("../docs"),
    );
    TestFs::with("/home/opsuser", entries)
}

/// Regression: deleting a symlink must delete the *link*, never its target.
///
/// The old implementation canonicalized the path first, which turns
/// `link-to-docs` into `/home/opsuser/docs` — a recursive delete then wiped
/// the real directory tree. `sftp_remove` now lstats the path as given.
#[tokio::test]
async fn sftp_remove_unlinks_a_symlink_without_touching_its_target() {
    let (_addr, handle, manager) = open_session(symlink_fs()).await;

    // The server really does resolve the link — otherwise this test proves
    // nothing about the canonicalize-then-delete trap.
    let resolved = manager
        .sftp_realpath("s1", "/home/opsuser/link-to-docs")
        .await
        .expect("realpath");
    assert_eq!(resolved, "/home/opsuser/docs");

    // …while lstat sees the link itself. The gap between the two is the bug.
    let link_entry = manager
        .sftp_stat("s1", "/home/opsuser/link-to-docs")
        .await
        .expect("stat link");
    assert_eq!(link_entry.kind, "symlink");

    manager
        .sftp_remove("s1", "/home/opsuser/link-to-docs")
        .await
        .expect("remove symlink");

    // The link is gone …
    assert!(manager
        .sftp_stat("s1", "/home/opsuser/link-to-docs")
        .await
        .is_err());
    // … and the target directory is completely untouched.
    let (canonical, remaining) = manager
        .sftp_list_dir("s1", Some("/home/opsuser/docs".to_string()))
        .await
        .expect("list target dir");
    assert_eq!(canonical, "/home/opsuser/docs");
    assert!(
        remaining.iter().any(|entry| entry.name == "keep.txt"),
        "target dir must survive: {remaining:?}"
    );

    handle.shutdown("done".to_string());
}

/// The same rule one level down: a symlink *inside* a deleted tree is
/// unlinked, not followed, so the tree it points at survives.
#[tokio::test]
async fn sftp_remove_tree_unlinks_inner_symlinks_instead_of_their_targets() {
    let (_addr, handle, manager) = open_session(symlink_fs()).await;

    manager
        .sftp_remove("s1", "/home/opsuser/tree")
        .await
        .expect("remove tree");

    assert!(manager.sftp_stat("s1", "/home/opsuser/tree").await.is_err());
    // `../docs` from inside `tree` is the real docs dir — it must still be here.
    assert!(manager
        .sftp_stat("s1", "/home/opsuser/docs/keep.txt")
        .await
        .is_ok());

    handle.shutdown("done".to_string());
}

/// Upload writes the local bytes to the remote path and reports the entries.
#[tokio::test]
async fn sftp_upload_writes_local_files_to_the_remote_dir() {
    let (_addr, handle, manager) = open_session(content_fs()).await;

    // Two temp files, one of them in a subdirectory (recursive upload).
    let tmp = std::env::temp_dir().join(format!("bls-ops-e2e-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(tmp.join("nested"))
        .await
        .expect("mkdir tmp");
    tokio::fs::write(tmp.join("first.txt"), b"FIRST FILE")
        .await
        .expect("write");
    tokio::fs::write(tmp.join("nested").join("second.log"), b"SECOND LOG")
        .await
        .expect("write");

    let done_names: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let uploaded = manager
        .sftp_upload(
            "s1",
            &[tmp.join("first.txt").to_string_lossy().to_string()],
            "/home/opsuser",
            &|name| done_names.lock().unwrap().push(name.to_string()),
        )
        .await
        .expect("upload file");
    assert_eq!(uploaded.len(), 1);
    assert_eq!(uploaded[0].path, "/home/opsuser/first.txt");
    assert_eq!(uploaded[0].size, 10);

    // The bytes actually landed remotely.
    let stat = manager
        .sftp_stat("s1", "/home/opsuser/first.txt")
        .await
        .expect("stat");
    assert_eq!(stat.size, 10);

    // Directory upload mirrors the structure (the temp root itself is skipped,
    // its children land in the target dir). The same collector counts both.
    let uploaded = manager
        .sftp_upload(
            "s1",
            &[tmp.to_string_lossy().to_string()],
            "/home/opsuser",
            &|name| done_names.lock().unwrap().push(name.to_string()),
        )
        .await
        .expect("upload dir");
    assert_eq!(uploaded.len(), 2, "file + nested file: {uploaded:?}");

    let (_, nested) = manager
        .sftp_list_dir(
            "s1",
            Some(format!(
                "/home/opsuser/{}/nested",
                tmp.file_name().unwrap().to_string_lossy()
            )),
        )
        .await
        .expect("list nested");
    assert!(nested.iter().any(|entry| entry.name == "second.log"));

    // The completion callback fired once per file (1 + 2).
    let done = done_names.lock().unwrap();
    assert_eq!(done.len(), 3, "callback per file: {done:?}");
    assert!(done.contains(&"first.txt".to_string()));
    assert!(done.contains(&"second.log".to_string()));
    drop(done);

    tokio::fs::remove_dir_all(&tmp).await.ok();
    handle.shutdown("done".to_string());
}

/// The editor round trip: read back known bytes, save an edit, read it again.
#[tokio::test]
async fn sftp_read_and_write_files_round_trip() {
    let (_addr, handle, manager) = open_session(content_fs()).await;

    // 1. Read returns the exact stored content.
    let content = manager
        .sftp_read_file("s1", "/home/opsuser/hello.txt", 1024 * 1024)
        .await
        .expect("read file");
    assert_eq!(content.path, "/home/opsuser/hello.txt");
    assert!(!content.binary);
    assert_eq!(content.content.as_deref(), Some("hello sftp world"));

    // 2. Saving an edit overwrites the file.
    manager
        .sftp_write_file("s1", "/home/opsuser/hello.txt", "edited content\nline 2")
        .await
        .expect("write file");
    let reread = manager
        .sftp_read_file("s1", "/home/opsuser/hello.txt", 1024 * 1024)
        .await
        .expect("reread");
    assert_eq!(reread.content.as_deref(), Some("edited content\nline 2"));
    let stat = manager
        .sftp_stat("s1", "/home/opsuser/hello.txt")
        .await
        .expect("stat");
    assert_eq!(stat.size, "edited content\nline 2".len() as u64);

    // 3. Oversized reads are refused with a clear message, not truncated.
    let error = manager
        .sftp_read_file("s1", "/home/opsuser/hello.txt", 4)
        .await
        .expect_err("must refuse small cap");
    assert!(
        error.to_string().contains("文件过大"),
        "unexpected: {error}"
    );

    // 4. Directories cannot be opened as text.
    let error = manager
        .sftp_read_file("s1", "/home/opsuser/docs", 1024 * 1024)
        .await
        .expect_err("directory must be refused");
    assert!(error.to_string().contains("文件夹"), "unexpected: {error}");

    handle.shutdown("done".to_string());
}

/// Binary payloads must be flagged, not decoded into garbage text.
#[tokio::test]
async fn sftp_read_flags_binary_content() {
    // Build a file with a NUL byte — the classic binary marker.
    let (addr, handle) = spawn_server_fs("target-host", false, true, {
        let mut entries = HashMap::new();
        entries.insert("/home".to_string(), dir());
        entries.insert("/home/opsuser".to_string(), dir());
        entries.insert(
            "/home/opsuser/blob.bin".to_string(),
            file_with_content(&[0x50, 0x4B, 0x00, 0x03, 0xFF]),
        );
        TestFs::with("/home/opsuser", entries)
    })
    .await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;
    manager.sftp_open("s1").await.expect("sftp open");

    let content = manager
        .sftp_read_file("s1", "/home/opsuser/blob.bin", 1024 * 1024)
        .await
        .expect("read");
    assert!(content.binary, "NUL byte must mark the file as binary");
    assert!(content.content.is_none());

    handle.shutdown("done".to_string());
}

/// Servers that omit SIZE in readdir attrs must still yield real sizes: the
/// client lstats the affected entries instead of silently reporting 0.
#[tokio::test]
async fn sftp_list_recovers_missing_sizes_via_lstat() {
    let mut entries = HashMap::new();
    entries.insert("/home".to_string(), dir());
    entries.insert("/home/opsuser".to_string(), dir());
    entries.insert(
        "/home/opsuser/plain.txt".to_string(),
        file_with_content(b"normal attrs"),
    );
    // The server omits SIZE for this one in readdir only.
    let mut shy = file_with_content(b"shy size 12345");
    shy.omit_size = true;
    entries.insert("/home/opsuser/shy.txt".to_string(), shy);
    let (addr, handle) = spawn_server_fs(
        "target-host",
        false,
        true,
        TestFs::with("/home/opsuser", entries),
    )
    .await;
    let manager = SshSessionManager::default();
    connect_trusted(&manager, "s1", addr.port()).await;
    manager.sftp_open("s1").await.expect("sftp open");

    let (_, listed) = manager.sftp_list_dir("s1", None).await.expect("list");
    let shy = listed
        .iter()
        .find(|entry| entry.name == "shy.txt")
        .expect("shy.txt listed");
    assert_eq!(shy.size, 14, "recovered via lstat, not 0");
    let plain = listed
        .iter()
        .find(|entry| entry.name == "plain.txt")
        .expect("plain.txt listed");
    assert_eq!(plain.size, 12);

    handle.shutdown("done".to_string());
}
