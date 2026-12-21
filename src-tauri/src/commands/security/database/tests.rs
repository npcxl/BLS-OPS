use super::*;
use crate::database::EngineOptions;

#[test]
fn sql_activity_is_driver_scoped_and_waits_for_confirmation() {
    for family in [DriverFamily::MySql, DriverFamily::Postgres] {
        let metrics = catalog(family);
        for key in ["clientSessions", "runningSlow", "repeatRate"] {
            assert!(metrics.iter().any(|m| m.key == key));
        }
        let mut watch = History {
            profile_id: "p".into(),
            binding: "b".into(),
            name: "n".into(),
            engine: "e".into(),
            metrics,
            history: vec![],
            checked: 0,
            faults: 0,
            failed_at: 0,
        };
        for i in 1..=3 {
            let mut p = Point {
                at: i * 60000,
                ..Default::default()
            };
            p.fingerprint("template", i as u64 * 1500);
            let alerts = watch.update(p, true);
            assert_eq!(alerts.len(), usize::from(i == 3));
        }
    }
    for family in [DriverFamily::Redis, DriverFamily::Sqlite] {
        let mut rules = Rules::from([("latency".into(), None)]);
        rules.insert("clientSessions".into(), None);
        assert!(selected(catalog(family), &rules).is_err());
    }
}

#[test]
fn validates_driver_rules_and_preserves_unknowns() {
    for family in [
        DriverFamily::MySql,
        DriverFamily::Postgres,
        DriverFamily::Redis,
        DriverFamily::Sqlite,
    ] {
        let metrics = catalog(family);
        let mut rules = metrics
            .iter()
            .map(|m| (m.key.clone(), m.limit))
            .collect::<Rules>();
        assert_eq!(rules.len(), metrics.len());
        assert!(selected(metrics.clone(), &rules).is_ok());
        rules.insert("latency".into(), Some(0.0));
        assert!(selected(metrics.clone(), &rules).is_err());
        rules.insert("latency".into(), None);
        rules.insert("sql".into(), None);
        assert!(selected(metrics, &rules).is_err());
    }
    let mut v = Values::new();
    probe::redis_stats(&mut v,"db0:keys=8,expires=1\r\ndb3:keys=4,expires=0\r\nused_memory:1048576\r\nmaxmemory:0\r\nrdb_last_bgsave_status:err\r\nmaster_link_status:unknown\r\n",3);
    assert_eq!(v["keys"], 4.0);
    assert_eq!(v["memory"], 1.0);
    assert_eq!(v["rdb"], 1.0);
    assert!(!v.contains_key("memPct") && !v.contains_key("disconnected"));
}

#[test]
fn two_real_observations_required_for_breach_and_recovery() {
    let mut h = History {
        profile_id: "p".into(),
        binding: "b".into(),
        name: "n".into(),
        engine: "test".into(),
        metrics: catalog(DriverFamily::Sqlite),
        history: vec![],
        checked: 0,
        failed_at: 0,
        faults: 0,
    };
    let point = |n, x| Point {
        at: n * 60000i64,
        values: Values::from([("latency".into(), x)]),
        ..Default::default()
    };
    assert!(h.update(point(1, 1600.), true).is_empty());
    assert!(h.update(point(2, 1600.), false).is_empty());
    assert!(h.update(point(3, 1600.), true)[0].1.is_some());
    assert!(h
        .update(
            Point {
                at: 240000,
                ..Default::default()
            },
            true
        )
        .is_empty());
    assert!(h.update(point(5, 1.), true).is_empty());
    assert!(h.update(point(9, 1.), true).is_empty());
    assert!(h.update(point(10, 1.), true)[0].1.is_none());
    for i in 11..50 {
        h.update(point(i, 1.), true);
    }
    assert_eq!(h.history.len(), 20);
}

#[tokio::test]
async fn sqlite_preview_save_duplicate_and_changed_binding() -> Result<()> {
    let dir = std::env::temp_dir();
    let app_path = dir.join(format!("watch-{}.sqlite", uid()));
    let file = dir.join(format!("target-{}.sqlite", uid()));
    let app = AppDb::new(app_path.clone());
    app.init()?;
    let state = AppState::new(app);
    let c = state.db.open()?;
    Connection::open(&file)?.execute_batch(
        "CREATE TABLE private_data(secret TEXT); INSERT INTO private_data VALUES('no-row-data');",
    )?;
    let before = std::fs::read(&file)?;
    let mut p = profiles::save_profile(
        &c,
        &DatabaseProfile {
            id: uid(),
            name: "local".into(),
            engine: "sqlite".into(),
            host: String::new(),
            port: 0,
            username: String::new(),
            default_database: None,
            has_password: false,
            ssh_server_id: None,
            tls_mode: "disabled".into(),
            tls_ca_path: None,
            tls_server_name: None,
            read_only: false,
            connect_timeout_ms: 5000,
            query_timeout_ms: 5000,
            created_at: 0,
            updated_at: 0,
            redis_mode: None,
            sentinel_master: None,
            nodes_json: None,
            engine_options: EngineOptions {
                path: Some(file.to_string_lossy().to_string()),
                ..Default::default()
            },
        },
        None,
    )?;
    let list = targets(&c)?;
    assert_eq!(list.len(), 1);
    let w = || DatabaseWatchInput {
        profile_id: p.id.clone(),
        binding: list[0]["binding"].as_str().unwrap().into(),
        rules: Rules::from([("latency".into(), None), ("tables".into(), Some(1.))]),
        watch_id: None,
        revision: None,
        ai: false,
        channels: vec![],
    };
    let preview = watch_database(&state, w(), true, None).await?;
    assert_eq!(preview["values"]["tables"], 1.0);
    assert_eq!(preview["values"].as_object().unwrap().len(), 2);
    assert!(!preview.to_string().contains("no-row-data"));
    assert_eq!(
        c.query_row("SELECT count(*) FROM security_watch", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    watch_database(&state, w(), false, None).await?;
    assert!(watch_database(&state, w(), false, None).await.is_err());
    let (server, b, cursor): (String, String, String) = c.query_row(
        "SELECT server_id,binding,cursor FROM security_watch",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (id, rev): (String, String) =
        c.query_row("SELECT id,revision FROM security_watch", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    assert!(poll(&state, &server, &b, &cursor, &id, "invalid-revision")
        .await
        .is_err());
    assert_eq!(
        poll(&state, &server, &b, &cursor, &id, &rev).await?["values"]["tables"],
        1.0
    );
    super::super::worker::verify_database_polls(&mut state.db.open()?)?;
    let rows = super::super::watch_rows(&c)?;
    assert_eq!(rows[0]["database"]["history"].as_array().unwrap().len(), 6);
    assert_eq!(rows[0]["faults"], 0);
    let edit = || DatabaseWatchInput {
        watch_id: Some(rows[0]["id"].as_str().unwrap().into()),
        revision: Some(rows[0]["revision"].as_str().unwrap().into()),
        ..w()
    };
    watch_database(&state, edit(), false, None).await?;
    assert!(watch_database(&state, edit(), false, None).await.is_err());
    let changed = super::super::watch_rows(&c)?;
    assert_eq!(
        changed[0]["database"]["history"].as_array().unwrap().len(),
        7
    );
    p.name = "renamed".into();
    profiles::save_profile(&c, &p, None)?;
    assert!(poll(
        &state,
        &server,
        &b,
        &cursor,
        &id,
        changed[0]["revision"].as_str().unwrap()
    )
    .await
    .is_err());
    let new_target = targets(&c)?;
    let rebinding = DatabaseWatchInput {
        watch_id: Some(changed[0]["id"].as_str().unwrap().into()),
        revision: Some(changed[0]["revision"].as_str().unwrap().into()),
        binding: new_target[0]["binding"].as_str().unwrap().into(),
        ..w()
    };
    let saved = watch_database(&state, rebinding, false, None).await?;
    assert_ne!(saved["id"], changed[0]["id"]);
    assert_eq!(
        super::super::watch_rows(&c)?[0]["database"]["history"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(before, std::fs::read(&file)?);
    drop(c);
    drop(state);
    std::fs::remove_file(file)?;
    std::fs::remove_file(app_path)?;
    Ok(())
}
