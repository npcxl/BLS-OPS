use super::*;
use evidence::{outcome, query};
use rust_ops_agent::rules::Policy;

#[test]
fn unfamiliar_commands_only_trigger_safe_location_queries() {
    use rust_ops_agent::rules::Policy;
    let p = Policy::default();
    assert_eq!(
        unfamiliar_program(&p, "vendorctl status web"),
        Some("vendorctl")
    );
    for bad in [
        "sudo vendorctl status",
        "git status",
        "/opt/vendorctl web",
        "vendorctl; reboot",
        "vendorctl $(id)",
        "vendorctl --arg=sk-xxx | cat",
        "-h test",
    ] {
        assert_eq!(unfamiliar_program(&p, bad), None, "{bad}");
    }
    let strict = Policy {
        ask: vec!["command -v".into()],
        ..p
    };
    assert!(unfamiliar_program(&strict, "vendorctl status").is_none());
}

fn output(exit: u32, stdout: &str, stderr: &str) -> ExecOutput {
    ExecOutput {
        exit_code: Some(exit),
        stdout: stdout.into(),
        stderr: stderr.into(),
        truncated: false,
    }
}

#[test]
fn recognizes_only_bare_tool_queries_in_default_environment() {
    assert_eq!(query("command -v foo3.1"), Some(Query::Locate("foo3.1")));
    assert_eq!(query("tool-x --version"), Some(Query::Version("tool-x")));
    for command in [
        "sudo tool --version",
        "/usr/bin/tool --version",
        "tool --version && deploy",
        "PATH=/opt/tool tool -v",
        "env tool -v",
        "tool -v >/tmp/a",
        "docker exec app foo --version",
        "sh -c 'cmd -v'",
        "foo;deploy --version",
        "foo\n--version",
        "command -v -a",
        "command -v foo bar",
        "cmd $(echo deploy)",
        "cmd --version --token=123",
        "sk-secret -V",
        "tool --version || true",
    ] {
        assert_eq!(query(command), None, "{command}");
    }
}

#[test]
fn discovery_has_independent_read_only_policy_gate() {
    let mut policy = Policy::default();
    assert!(lookup_allowed(&policy, "foo"));
    assert!(!lookup_allowed(&policy, "foo;date"));
    policy.ask.push("command -v".into());
    assert!(!lookup_allowed(&policy, "foo"));
    policy.ask.clear();
    policy.deny.push("command -v foo".into());
    assert!(!lookup_allowed(&policy, "foo"));
    assert!(lookup_allowed(&policy, "bar"));
    policy.deny.push("bar".into());
    assert!(!lookup_allowed(&policy, "bar"));
}

#[test]
fn hidden_shell_failure_is_not_success_and_original_receipt_is_preserved() {
    for stderr in [
        "bash: line 1: foo: command not found",
        "foo: command not found",
        "/bin/sh: 1: foo: not found",
        "zsh: command not found: foo",
    ] {
        let receipt = output(0, "last step", stderr);
        let result = outcome("foo --version | head; echo done", &receipt);
        assert!(!result.success, "{stderr}");
        assert!(result.content.starts_with(&format_exec_output(&receipt).1));
    }
    let merged = output(0, "foo: command not found\nend", "");
    assert!(!outcome("foo --version 2>&1; echo end", &merged).success);
    assert!(outcome("cat example.log", &merged).success);
    assert!(!outcome("foo --version", &output(127, "", "")).success);
    assert!(!outcome("foo --version || true", &output(127, "", "")).success);
}

#[test]
fn explicit_optional_probe_keeps_shell_status_and_reports_gap() {
    let receipt = output(0, "other", "sh: 1: foo: not found");
    for cmd in ["foo --version || true; echo other", "foo -V || :"] {
        let result = outcome(cmd, &receipt);
        assert!(result.success);
        assert!(result.content.contains("可选命令缺失"));
    }
    assert!(!outcome("foo -V || true; foo deploy; echo other", &receipt).success);
    assert!(
        !outcome(
            "foo -V || true; echo other",
            &output(1, "", &receipt.stderr)
        )
        .success
    );
}

#[test]
fn observations_never_store_banners_or_ambiguous_misses() {
    assert_eq!(
        evidence::version("foo", &output(0, "foo version 4.10.3, build 12345", "")),
        Some("4.10.3".into())
    );
    assert_eq!(
        evidence::version("foo", &output(0, "", "v1.2.3")),
        Some("1.2.3".into())
    );
    assert!(evidence::version("foo", &output(0, "password=1234", "")).is_none());
    assert!(evidence::version("foo", &output(1, "foo 4.5", "")).is_none());
    assert!(evidence::version("foo", &output(0, "server 127.0.0.1", "")).is_none());
    assert!(evidence::tool_path("foo", "/home/app/.local/bin/foo"));
    for response in [
        output(0, "/usr/bin/foo\nTOKEN=example", ""),
        output(0, "/usr/bin/other", ""),
        output(0, "alias foo='echo example'", ""),
        output(0, "/home/.ssh/foo", ""),
        output(1, "", "permission denied"),
        output(127, "", "command: not found"),
    ] {
        assert!(Entry::lookup("foo", &response).is_none());
    }
    let mut truncated = output(1, "", "");
    truncated.truncated = true;
    assert!(Entry::lookup("foo", &truncated).is_none());
}

#[test]
fn profile_is_scoped_to_verified_target_and_connection_and_expires() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::new(dir.path().join("isolated.sqlite"));
    store.init()?;
    let mut server = ServerRecord::new("fixture", "example.invalid", "app");
    assert!(Scope::new(&server, "fingerprint").is_none());
    server.last_connected_at = Some(123);
    let server = store.save_server(server)?;
    let scope = Scope::new(&server, "fingerprint").unwrap();
    assert!(Scope::new(&server, "").is_none());
    let first = discovery_lock(&scope, "demo");
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &discovery_lock(&scope, "demo")
    ));
    assert!(!std::sync::Arc::ptr_eq(
        &first,
        &discovery_lock(&scope, "another")
    ));
    let miss = Entry::lookup("demo", &output(1, "", "")).unwrap();
    observations::save(&store, &scope, "demo", Some(&miss))?;
    let at = miss.observed_at;
    assert_eq!(observations::list(&store, &scope, at)?, vec![miss]);
    assert!(observations::list(&store, &scope, at - 1)?.is_empty());
    assert!(observations::list(&store, &scope, at + 30_000)?.is_empty());
    for mut changed in [
        ServerRecord {
            id: ServerId::new(),
            ..server.clone()
        },
        ServerRecord {
            port: 2222,
            ..server.clone()
        },
        ServerRecord {
            host: "another.invalid".into(),
            ..server.clone()
        },
        ServerRecord {
            username: "other".into(),
            ..server.clone()
        },
        ServerRecord {
            last_connected_at: Some(124),
            ..server.clone()
        },
        ServerRecord {
            proxy_jump_id: Some(ServerId::new()),
            ..server.clone()
        },
        server.clone(),
    ] {
        let key = if changed == server {
            "changed"
        } else {
            "fingerprint"
        };
        changed.updated_at = server.updated_at;
        let different = Scope::new(&changed, key).unwrap();
        assert_ne!(different.digest, scope.digest);
        assert!(observations::list(&store, &different, at)?.is_empty());
    }
    let mut found = Entry::lookup("demo", &output(0, "/usr/local/bin/demo\n", "")).unwrap();
    found.version = Some("1.3.2".into());
    observations::save(&store, &scope, "demo", Some(&found))?;
    assert_eq!(
        observations::list(&store, &scope, Store::now())?,
        vec![found]
    );
    assert!(observations::list(&store, &scope, Store::now() + 900_000)?.is_empty());
    store.delete_server(server.id)?;
    assert!(observations::list(&store, &scope, Store::now())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn saved_fingerprint_without_a_live_transport_never_grants_a_turn() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::new(dir.path().join("test.sqlite"));
    store.init()?;
    let server = store.save_server(ServerRecord::new("example", "example.invalid", "user"))?;
    store.save_host_key(&server.host, server.port, "test-only", "fixture")?;
    store.mark_server_connected(server.id)?;
    let mut service = ServerService::new(store, EventBus::new());
    assert!(!service.pin_for_turn(server.id).await);
    Ok(())
}

#[test]
fn failed_lookup_is_not_a_negative_tool_observation() {
    for receipt in [
        output(127, "", ""),
        output(0, "", ""),
        output(1, "", "permission denied"),
        output(0, "/opt/bin/foo", "environment changed"),
    ] {
        assert!(Entry::lookup("foo", &receipt).is_none());
    }
    let ambiguous = outcome("command -v foo", &output(127, "", ""));
    assert!(!ambiguous.success);
    assert!(ambiguous.content.contains("位置查询本身"));
    assert!(!outcome("command -v foo", &output(0, "", "")).success);
    let guarded = outcome("command -v foo || true", &output(0, "", ""));
    assert!(guarded.success && guarded.content.contains("不能证明"));
    let absent = Entry::lookup("foo", &output(1, "", "")).unwrap();
    assert!(absent.missing);
}

#[test]
fn diagnostics_with_redirects_preserve_required_and_optional_boundaries() {
    let errors = "zsh:1: command not found: foo";
    let receipt = output(0, errors, "");
    for command in [
        "foo -V 2>&1 || true",
        "pwd && foo --version 2>&1 || :",
        "foo --version 2>&1 || true # optional",
    ] {
        let got = outcome(command, &receipt);
        assert!(got.success && got.content.contains("可选"), "{command}");
    }
    assert!(!outcome("foo --version 2>&1 | head; echo end", &receipt).success);
    assert!(!outcome("foo && pwd || true", &receipt).success);
    let logs = "HTTP 404 not found\n".repeat(80) + errors;
    assert!(!outcome("foo -V; echo end", &output(0, "", &logs)).success);
    assert!(outcome("cat deployment.log", &output(0, &logs, "")).success);
}

#[test]
fn mask_both_streams_and_keep_exit_code_and_state() {
    let receipt = output(0, "unchanged\npassword=dummy-123", "token=example-abc");
    let got = outcome("example", &receipt);
    assert!(got.success && got.content.contains("exit_code: 0"));
    assert!(got.content.contains("unchanged"));
    assert!(!got.content.contains("dummy-123") && !got.content.contains("example-abc"));
    assert!(
        !evidence::safe("-----BEGIN PRIVATE KEY-----\ntruncated-test").contains("truncated-test")
    );
    assert!(Entry::lookup("ghp_abcdefghijk", &output(1, "", "")).is_none());
    assert!(Entry::lookup("foo", &output(0, "/opt/sk-abcdefghijklmn/foo", "")).is_none());
}

#[tokio::test]
async fn concurrent_refresh_cannot_restore_old_rows_after_invalidation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::new(dir.path().join("stale.sqlite"));
    store.init()?;
    let mut server = ServerRecord::new("fixture", "example.invalid", "app");
    server.last_connected_at = Some(123);
    let server = store.save_server(server)?;
    let old = Scope::new(&server, "fixture-host").unwrap();
    let hold = discovery_lock(&old, "demo").lock_owned().await;
    assert!(discovery_lock(&old, "demo").try_lock().is_err());
    let missing = Entry::lookup("demo", &output(1, "", "")).unwrap();
    observations::save(&store, &old, "demo", Some(&missing))?;
    // Simulate cancellation at the start of a write, before SQL cleanup.
    observations::forget(server.id);
    assert!(observations::list(&store, &old, Store::now())?.is_empty());
    let current = Scope::new(&server, "fixture-host").unwrap();
    assert!(discovery_lock(&current, "demo").try_lock().is_ok());
    let found = Entry::lookup("demo", &output(0, "/usr/local/bin/demo", "")).unwrap();
    observations::save(&store, &current, "demo", Some(&found))?;
    observations::save(&store, &old, "demo", Some(&missing))?;
    observations::save(&store, &old, "demo", None)?;
    drop(hold);
    assert_eq!(
        observations::list(&store, &current, Store::now())?,
        vec![found]
    );
    Ok(())
}
