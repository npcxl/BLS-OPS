use super::commit::Issue;
use super::*;
use rust_ops_common::{ids::ProviderId, secrets};
use rust_ops_storage::Store;

fn database() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("mock.db"));
    store.init().unwrap();
    (dir, store)
}
fn server(store: &Store, name: &str) -> ServerRecord {
    let mut s = ServerRecord::new(name, "local.invalid", "demo");
    s.credential_ref = Some(secrets::server_account(&s.id.to_string()));
    store.save_server(s).unwrap()
}

#[test]
fn selecting_server_includes_its_own_credentials_but_review_and_cancel_are_read_only() {
    let (_dir, store) = database();
    let s = server(&store, "One");
    let other = server(&store, "Two");
    let inventory = vec![
        Item::Server(s.clone()),
        Item::Ssh(s.clone()),
        Item::Ssh(other.clone()),
    ];
    let mut state = Deletion::default();
    state.toggle(&[inventory[0].key()]);
    let plan = Plan::from_selection(&inventory, &state.selected, None);
    assert_eq!(plan.items.len(), 2);
    assert!(inventory[1].included(&state.selected));
    assert!(!inventory[2].included(&state.selected));
    state.review = Some(plan.review(&store).unwrap());
    state.toggle(&[inventory[2].key()]);
    assert_eq!(state.selected.len(), 1);
    state.review = None;
    state.toggle(&[inventory[0].key()]);
    assert!(state.selected.is_empty());
    assert_eq!(store.list_servers().unwrap().len(), 2);
    assert_eq!(
        Plan::from_selection(&inventory, &state.selected, None).execute(&store, |_| panic!()),
        Err(Issue::Changed)
    );
}
#[test]
fn remove_only_selected_server_and_keep_chat_and_other_keys() {
    let (_dir, store) = database();
    let s = server(&store, "One");
    let other = server(&store, "Two");
    let w = store.default_workspace().unwrap();
    let chat = store.create_session(w.id, Some("keep")).unwrap();
    let items = vec![
        Item::Server(s.clone()),
        Item::Ssh(s.clone()),
        Item::Server(other.clone()),
        Item::Chat(chat.clone()),
    ];
    let plan = Plan::from_selection(&items, &HashSet::from([items[0].key()]), Some(chat.id));
    let mut erased = Vec::new();
    plan.review(&store)
        .unwrap()
        .confirmed
        .execute(&store, |id| {
            erased.push(id.to_owned());
            Ok(())
        })
        .unwrap();
    assert_eq!(erased, [s.credential_ref.unwrap()]);
    assert_eq!(store.list_servers().unwrap(), vec![other]);
    assert_eq!(store.list_sessions(w.id).unwrap(), vec![chat]);
}
#[test]
fn key_only_keeps_server_and_provider_and_skips_the_legacy_vault() {
    let (_dir, store) = database();
    let s = server(&store, "current");
    let mut linked = ServerRecord::new("linked", "linked.invalid", "demo");
    linked.credential_ref = Some(crate::legacy::IMPORTED.into());
    let linked = store.save_server(linked).unwrap();
    let id = ProviderId::new();
    let api = store
        .save_provider(&AiProviderRecord {
            id,
            name: "Demo".into(),
            base_url: "https://model.invalid/v1".into(),
            model: "model".into(),
            api_key_ref: Some(secrets::provider_account(&id.to_string())),
            allow_insecure_http: false,
            enabled: true,
            is_default: true,
            created_at: 0,
            updated_at: 0,
        })
        .unwrap();
    let plan = Plan {
        items: vec![
            Item::Ssh(s.clone()),
            Item::Ssh(linked.clone()),
            Item::Api(api.clone()),
        ],
        replace: None,
    };
    let mut called = vec![];
    plan.execute(&store, |id| {
        called.push(id.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(called, [s.credential_ref.unwrap(), api.keyring_account()]);
    for item in store.list_servers().unwrap() {
        assert!(item.credential_ref.is_none());
        assert_eq!(item.credential_type, "none");
    }
    assert_eq!(store.list_servers().unwrap().len(), 2);
    assert_eq!(store.get_provider(id).unwrap().unwrap().api_key_ref, None);
}
#[test]
fn keyring_error_rolls_back_local_records_and_unexpected_reference_is_never_used() {
    let (_dir, store) = database();
    let mut s = server(&store, "keep");
    let plan = Plan {
        items: vec![Item::Ssh(s.clone())],
        replace: None,
    };
    assert_eq!(
        plan.execute(&store, |_| Err("private details".to_owned())),
        Err(Issue::Secret)
    );
    assert_eq!(store.get_server(s.id).unwrap(), Some(s.clone()));
    s.credential_ref = Some("not-an-app-server-account".into());
    let s = store.save_server(s).unwrap();
    assert_eq!(
        Plan {
            items: vec![Item::Ssh(s)],
            replace: None
        }
        .execute(&store, |_| panic!()),
        Err(Issue::Changed)
    );
}
#[test]
fn selected_chat_cascades_to_messages_and_replaces_current_with_empty_chat() {
    let (_dir, store) = database();
    let w = store.default_workspace().unwrap();
    let a = store.create_session(w.id, Some("A")).unwrap();
    let b = store.create_session(w.id, Some("B")).unwrap();
    store.append_message(a.id, "user", "remove", "").unwrap();
    store.append_message(b.id, "user", "keep", "").unwrap();
    let review = Plan {
        items: vec![Item::Chat(a.clone())],
        replace: Some(a.id),
    }
    .review(&store)
    .unwrap();
    let fresh = review
        .confirmed
        .execute(&store, |_| panic!())
        .unwrap()
        .unwrap();
    assert_ne!(fresh.id, a.id);
    assert_eq!(store.list_sessions(w.id).unwrap().len(), 2);
    assert!(store.list_messages(fresh.id).unwrap().is_empty());
    assert!(store.list_messages(a.id).unwrap().is_empty());
    assert_eq!(store.list_messages(b.id).unwrap()[0].content, "keep");
}
#[test]
fn late_changes_cancel_the_entire_confirmation_before_vault_access() {
    let (_dir, store) = database();
    let s = server(&store, "sample");
    let w = store.default_workspace().unwrap();
    let a = store.create_session(w.id, Some("A")).unwrap();
    let plan = Plan {
        items: vec![
            Item::Server(s.clone()),
            Item::Ssh(s.clone()),
            Item::Chat(a.clone()),
        ],
        replace: None,
    };
    let review = plan.review(&store).unwrap();
    store.rename_session(a.id, "renamed").unwrap();
    assert_eq!(
        review.confirmed.execute(&store, |_| panic!()),
        Err(Issue::Changed)
    );
    assert_eq!(store.get_server(s.id).unwrap(), Some(s));
    assert_eq!(store.list_sessions(w.id).unwrap()[0].title, "renamed");
}
#[test]
fn database_profile_deletion_preserves_sqlite_files_and_legacy_passwords() {
    let (dir, store) = database();
    let path = dir.path().join("unrelated.sqlite");
    std::fs::write(&path, b"keep").unwrap();
    let profile = |engine: &str, protected: bool, linked: bool| -> Profile {
        serde_json::from_value(serde_json::json!({
            "id":Uuid::new_v4(),"engine":engine,"host":"local.invalid","user":"demo","port":3306,
            "database":"sample","protected":protected,"path":if engine=="SQLite"{Some(&path)}else{None},
            "work_name":if linked{Some("old")}else{None}
        })).unwrap()
    };
    let saved = profile("MySQL", true, false);
    let expected = saved.local_account().unwrap();
    let plan = Plan {
        items: vec![
            Item::Database(profile("SQLite", false, false)),
            Item::Database(profile("MySQL", true, true)),
            Item::Database(saved),
        ],
        replace: None,
    };
    let mut erased = Vec::new();
    plan.execute(&store, |id| {
        erased.push(id.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(erased, [expected]);
    assert_eq!(std::fs::read(path).unwrap(), b"keep");
}
