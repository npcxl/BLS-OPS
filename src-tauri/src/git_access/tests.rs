use super::*;
use crate::{
    agent::{Lang, ToolRisk},
    db,
};
use serde_json::json;

pub(crate) const URL: &str = "https://git.example.org/team/app.git";

#[test]
fn git_access_ssh_reference_is_scoped_and_never_accepts_a_token() {
    let repo = "git@git.example.org:team/app.git";
    let path = "/home/ops/.ssh/id_ed25519";
    let mut draft: Draft = serde_json::from_value(json!({
        "serverId":"a", "repository":repo, "username":"git", "sshKeyPath":path, "allowPush":false
    }))
    .unwrap();
    assert!(draft.validate().is_ok());
    draft.token = "not-a-credential".into();
    assert!(draft.validate().is_err());
    draft.token.clear();
    for invalid in [
        "/home/ops/.ssh/id.pub",
        "/home/ops/.ssh/../file",
        "/etc/passwd",
        "/root/.ssh/id;cmd",
        "/root/.ssh/id\n",
        "/root/.ssh/%h",
        "/root/.ssh/known_hosts",
    ] {
        draft.ssh_key_path = Some(invalid.into());
        assert!(draft.validate().is_err(), "{invalid}");
    }
    for invalid in [
        "git@-o:team/app.git",
        "git@host:team/../a",
        "git@host:team/a;cmd",
        "git@host:team/a\n",
        "git@host:team/a?token=x",
    ] {
        assert!(!operation::valid_repository(invalid));
    }
    let conn = db::test_db();
    let mut grant = seed(&conn);
    assert!(!serde_json::to_string(&grant)
        .unwrap()
        .contains("sshKeyPath"));
    grant.repository = repo.into();
    assert!(!grant.valid(&conn));
    grant.username = "git".into();
    grant.ssh_key_path = Some(path.into());
    assert!(grant.matches_session(&conn, "ssh-1"));
    assert!(!grant.matches_session(&conn, "other"));
    let op = Operation::parse(&json!({"action":"branches","repository":repo}), Lang::Zh).unwrap();
    assert!(op.authorized(&grant));
    assert!(!op.script().contains(path));
    assert!(op.script().contains("StrictHostKeyChecking=yes"));
    assert!(!schema(&[grant], false).to_string().contains(path));
}

pub(crate) fn seed(conn: &Connection) -> Grant {
    conn.execute_batch("INSERT INTO servers(id,name,host,port,username,tags,favorite,status,created_at,updated_at)
        VALUES('a','prod','host',22,'ops','[]',0,'connected',1,1);
        INSERT INTO ssh_sessions(id,server_id,server_name,server_host,server_port,username,status,keep_alive_interval,reconnect_policy,sftp_enabled)
        VALUES('ssh-1','a','prod','host',22,'ops','connected',1,'none',1);").unwrap();
    assert!(endpoint(conn, "a").is_err());
    db::trust_known_host(conn, "host", 22, "fp", "ssh-ed25519").unwrap();
    let grant = Grant {
        id: uuid::Uuid::new_v4().to_string(),
        server_id: "a".into(),
        repository: URL.into(),
        username: "demo".into(),
        ssh_key_path: None,
        allow_push: false,
        endpoint: endpoint(conn, "a").unwrap(),
    };
    conn.execute(
        "INSERT INTO git_grants VALUES(?,'a',?,?)",
        [&grant.id, URL, &serde_json::to_string(&grant).unwrap()],
    )
    .unwrap();
    grant
}

#[test]
fn git_access_upgrades_and_binds_only_the_current_account() {
    let conn = db::test_db();
    conn.execute_batch("DROP TABLE git_grants; PRAGMA user_version=36;")
        .unwrap();
    db::migrate(&conn).unwrap();
    let grant = seed(&conn);
    db::migrate(&conn).unwrap();
    assert!(grant.matches_session(&conn, "ssh-1"));
    assert!(!grant.matches_session(&conn, "other"));
    assert!(list(&conn, Some("b")).unwrap().is_empty());
    assert_eq!(list(&conn, Some("a")).unwrap().len(), 1);
    conn.execute_batch("UPDATE ssh_sessions SET username='other'")
        .unwrap();
    assert!(!grant.matches_session(&conn, "ssh-1"));
    conn.execute_batch(
        "UPDATE ssh_sessions SET username='ops'; UPDATE known_hosts SET fingerprint='changed'",
    )
    .unwrap();
    assert!(!grant.matches_session(&conn, "ssh-1"));
    assert!(keyring::read_secret("GIT-grant:any").is_err());
    assert!(keyring::save_secret("git-grant:any", "x").is_err());
    assert!(keyring::delete_secret("git-grant:any").is_err());
}

#[test]
fn git_access_rejects_urls_with_credentials_and_unstructured_calls() {
    for url in [
        "http://host/a",
        "https://user:pw@host/a",
        "https://host/a?q=x",
        "https://host/a#frag",
        "https://host/../b",
        "https://host/a%2fb",
        "https://host/a\n",
        "file:///repo",
    ] {
        assert!(!operation::valid_repository(url), "{url}");
    }
    assert!(operation::valid_repository(
        "https://host:8443/one/two/app.git"
    ));
    for args in [
        json!({"action":"push","path":"/app","branch":"main"}),
        json!({"action":"pull","path":"/app","branch":"--force"}),
        json!({"action":"clone","path":"/app/../etc"}),
        json!({"action":"branches","command":"other"}),
        json!({"action":"branches","token":"hidden"}),
    ] {
        let mut args = args;
        args["repository"] = json!(URL);
        assert!(Operation::parse(&args, Lang::En).is_err());
    }
}

#[test]
fn git_access_push_requires_opt_in_and_an_exact_target() {
    let mut g = seed(&db::test_db());
    let desc = schema(std::slice::from_ref(&g), true).to_string();
    assert!(!desc.contains(&g.id) && !desc.contains(&g.username));
    let op=Operation::parse(&json!({"action":"push","repository":URL,"branch":"main","path":"/srv/app","commit":"a".repeat(40)}),Lang::Zh).unwrap();
    assert!(!op.authorized(&g));
    assert_eq!(op.risk(), ToolRisk::Danger);
    g.allow_push = true;
    assert!(op.authorized(&g));
    let probe = format!("Git branches {URL}");
    let head = format!("{}\trefs/heads/main", "a".repeat(40));
    assert!(push_verified(&op.display(), &probe, &head));
    assert!(!push_verified(
        &op.display(),
        &probe,
        &head.replace("main", "old")
    ));
    assert!(!push_verified(
        &op.display(),
        &probe,
        &head.replace('a', "b")
    ));
    assert!(!push_verified(
        &op.display(),
        "Git branches https://host/other",
        &head
    ));
    assert!(!op.script().contains('\r'));
    g.repository = "https://git.example.org/another.git".into();
    assert!(!op.authorized(&g));
}
