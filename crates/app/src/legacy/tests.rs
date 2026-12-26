use super::*;
use crate::chat_state::ChatState;
use serde_json::json;

struct Setup {
    _dir: tempfile::TempDir,
    old: PathBuf,
    store: Store,
    cfg: ConfigStore,
    workspace: WorkspaceId,
    chat: SessionId,
    server: ServerId,
}
impl Setup {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let old = dir.path().join("ops-workbench.sqlite3");
        let fixture = Connection::open(&old)?;
        fixture.execute_batch("
        CREATE TABLE servers(id,name,host,port,username,credential_id,group_id,tags,favorite,proxy_jump_id,last_connected_at,created_at,updated_at);
        CREATE TABLE server_groups(id,name);
        CREATE TABLE credentials(id,type,secret_ref,passphrase_ref);
        CREATE TABLE known_hosts(host,port,fingerprint,fingerprint_type,status);
        CREATE TABLE ai_providers(id,name,base_url,model,api_key_ref,allow_insecure_http,enabled,is_default,created_at,updated_at,provider_kind);
        CREATE TABLE database_profiles(id,engine,host,port,default_database,username,secret_ref,name,ssh_server_id,tls_mode,redis_mode,engine_options,updated_at);
        CREATE TABLE extreme_workspaces(id,payload_json,updated_at);
        CREATE TABLE work_automations(id,enabled);
        INSERT INTO work_automations VALUES(1,1);")?;
        let server = ServerId::new();
        fixture.execute("INSERT INTO servers VALUES(?,'dev','dev.invalid',22,'ops',1,NULL,'[]',0,NULL,NULL,123,456)",[server.to_string()])?;
        fixture.execute(
            "INSERT INTO credentials VALUES(1,'private_key',?,?)",
            params![
                format!("cred-{}", Uuid::new_v4()),
                format!("cred-{}-pass", Uuid::new_v4())
            ],
        )?;
        fixture.execute(
            "INSERT INTO known_hosts VALUES('dev.invalid',22,?,'ssh-ed25519','confirmed')",
            [format!("SHA256:{}", "a".repeat(43))],
        )?;
        let provider = ProviderId::new();
        fixture.execute("INSERT INTO ai_providers VALUES(?,'test','https://model.invalid/v1','demo',?,0,1,1,123,456,'openai_compatible')",params![provider.to_string(),format!("ai-provider:{provider}")])?;
        let profile = Uuid::new_v4();
        fixture.execute("INSERT INTO database_profiles VALUES(?,'mariadb','sql.invalid',3306,'sample','user',?,'sql',NULL,'disabled',NULL,'{}',0)",params![profile.to_string(),format!("db-profile:{profile}")])?;
        let chat = SessionId::new();
        let msg = json!({
        "id":chat,"serverId":server,"messages":[
          {"role":"user","text":"核对服务 password=test_value","createdAt":1},
          {"role":"assistant","model":"demo","text":"","parts":[{"kind":"text","text":"已检查"},{"kind":"step","label":"never run"}],"createdAt":2}
        ]});
        fixture.execute(
            "INSERT INTO extreme_workspaces VALUES(?,?,90)",
            params![chat.to_string(), msg.to_string()],
        )?;
        let dbchat = SessionId::new();
        fixture.execute(
            "INSERT INTO extreme_workspaces VALUES(?,?,80)",
            params![
                dbchat.to_string(),
                json!({"databaseProfileId":profile,"title":"库查询","messages":[]}).to_string()
            ],
        )?;
        let store = Store::new(dir.path().join("native.db"));
        store.init()?;
        let workspace = store.default_workspace()?.id;
        let cfg = ConfigStore::new(dir.path().join("ui-state.json"));
        Ok(Self {
            _dir: dir,
            old,
            store,
            cfg,
            workspace,
            chat,
            server,
        })
    }
    fn launch(&self) -> Result<Option<Report>> {
        migrate(
            &self.old,
            &self.store,
            self.workspace,
            &self.cfg,
            &mut self.cfg.load(),
        )
    }
}

#[test]
fn restart_uses_import_once_and_never_replays_work() -> Result<()> {
    let s = Setup::new()?;
    let original = std::fs::read(&s.old)?;
    let r = s.launch()?.expect("first launch");
    assert_eq!(
        (
            r.servers,
            r.providers,
            r.databases,
            r.sessions,
            r.messages,
            r.skipped
        ),
        (1, 1, 1, 2, 2, 0)
    );
    let cfg = s.cfg.load();
    assert_eq!(cfg.ui.targets.get(&s.chat), Some(&s.server));
    assert_eq!(
        cfg.ui.database_targets.values().next(),
        Some(&cfg.ui.database_profiles[0].chat_label().0)
    );
    let chat = ChatState::load(&s.store, s.workspace);
    assert_eq!(chat.current_session, Some(s.chat));
    assert!(!chat.current_title.contains("test_value"));
    assert!(!chat.messages[0].content.contains("test_value"));
    assert!(chat.messages[1].content.contains("已检查"));
    assert!(!chat.messages[1].content.contains("never run"));
    assert!(!chat.active_in_current());
    assert!(!table(&s.store.open()?, "work_automations")?);
    assert!(s.store.get_host_key("dev.invalid", 22)?.is_some());
    assert!(s.launch()?.is_none());
    assert_eq!(s.store.list_messages(s.chat)?.len(), 2);
    s.store.delete_session(s.chat)?;
    assert!(s.launch()?.is_none());
    assert_eq!(s.store.list_sessions(s.workspace)?.len(), 1);
    assert_eq!(original, std::fs::read(&s.old)?);
    Ok(())
}

#[test]
fn credential_links_require_original_destination_and_correct_namespace() -> Result<()> {
    let s = Setup::new()?;
    s.launch()?;
    {
        let db = source(&s.old)?;
        assert!(db.execute("DELETE FROM servers", []).is_err());
        let mut server = s.store.get_server(s.server)?.expect("imported");
        let (_, phrase) = links::ssh_accounts(&db, &server)?;
        assert!(phrase.is_some());
        server.host = "other.invalid".to_owned();
        assert!(links::ssh_accounts(&db, &server).is_err());
        let mut p = s.store.default_provider()?.expect("provider");
        assert!(links::ai_account(&db, &p).is_ok());
        p.base_url = "https://other.invalid".to_owned();
        assert!(links::ai_account(&db, &p).is_err());
        assert!(!links::valid_endpoint(
            "https://name:secret@example.invalid/",
            false
        ));
        assert!(!links::valid_endpoint(
            "https://example.invalid/?key=x",
            false
        ));
    }
    let fixture = Connection::open(&s.old)?;
    fixture.execute("UPDATE credentials SET secret_ref='git-grant:test'", [])?;
    let server = s.store.get_server(s.server)?.expect("imported");
    assert!(links::ssh_accounts(&source(&s.old)?, &server).is_err());
    Ok(())
}

#[test]
fn interrupted_import_can_resume_without_overwriting_native_rows() -> Result<()> {
    let s = Setup::new()?;
    let mut cfg = AppConfig::default();
    cfg.ui.hide_timestamps = true;
    s.cfg.save(&cfg)?;
    let existing = s.store.create_session(s.workspace, Some("native"))?;
    let blocked = s.cfg.path().with_file_name("ui-state.json.tmp");
    std::fs::create_dir(&blocked)?;
    assert!(s.launch().is_err());
    assert_eq!(s.store.list_sessions(s.workspace)?.len(), 3);
    std::fs::remove_dir(&blocked)?;
    std::fs::remove_file(&s.old)?;
    s.launch()?.expect("retry just bindings");
    let reloaded = s.cfg.load();
    assert!(reloaded.ui.hide_timestamps);
    assert_eq!(reloaded.ui.targets.get(&s.chat), Some(&s.server));
    let sessions = s.store.list_sessions(s.workspace)?;
    assert_eq!(sessions.len(), 3);
    assert!(sessions
        .iter()
        .any(|v| v.id == existing.id && v.title == "native"));
    assert!(s.launch()?.is_none());
    Ok(())
}

#[test]
fn never_downgrade_tunnels_or_trust_changed_keys() -> Result<()> {
    let s = Setup::new()?;
    let fixture = Connection::open(&s.old)?;
    fixture.execute(
        "UPDATE database_profiles SET ssh_server_id=?",
        [s.server.to_string()],
    )?;
    fixture.execute("UPDATE known_hosts SET status='changed'", [])?;
    fixture.execute("INSERT INTO extreme_workspaces VALUES('broken','{',2)", [])?;
    let r = s.launch()?.expect("partial");
    assert_eq!(r.skipped, 2);
    assert!(s.cfg.load().ui.database_profiles.is_empty());
    assert!(s.cfg.load().ui.database_targets.is_empty());
    assert!(s.store.get_host_key("dev.invalid", 22)?.is_none());
    Ok(())
}

#[test]
fn service_history_backfills_existing_chat_once_and_follows_message_deletion() -> Result<()> {
    let s = Setup::new()?;
    let src = Connection::open(&s.old)?;
    let list = json!({"kind":"service-list","list":{"type":"service-list.v1","serverId":s.server,"workspaceId":s.chat,
        "serverName":"dev","items":[{"serverId":s.server,"workspaceId":s.chat,"name":"custom-daemon","kind":"process","status":"running","identity":"discard"}]}});
    let msg = json!({"id":s.chat,"serverId":s.server,"messages":[
        {"role":"user","text":"list services","createdAt":1},
        {"role":"assistant","text":"already inspected","createdAt":2,"parts":[list]}
    ]});
    src.execute(
        "UPDATE extreme_workspaces SET payload_json=? WHERE id=?",
        params![msg.to_string(), s.chat.to_string()],
    )?;
    drop(src);
    s.launch()?;
    let before = ChatState::load(&s.store, s.workspace);
    let reply = &before.messages[1];
    assert!(reply.history_layout.cards.is_empty());
    for _ in 0..2 {
        cards::restore(&s.old, &s.store, s.workspace)?;
        let after = ChatState::load(&s.store, s.workspace);
        assert_eq!(after.messages.len(), 2);
        let view = &after.messages[1];
        assert_eq!(view.id, reply.id);
        assert_eq!(view.content, reply.content);
        assert_eq!(view.history_layout.cards.len(), 1);
        let item = &view.history_layout.cards[0].items[0];
        assert_eq!(item.name, "custom-daemon");
        assert!(item.identity.is_empty());
        assert!(!after.active_in_current());
    }
    let db = s.store.open()?;
    db.execute(
        "DELETE FROM chat_messages WHERE id=?",
        [reply.id.to_string()],
    )?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM work_service_history", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}
