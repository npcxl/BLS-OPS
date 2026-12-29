use super::*;

#[test]
fn cluster_numbers_belong_to_folders_and_survive_rename_fork_and_reload() {
    let members = vec![(ServerId::new(), "a".into()), (ServerId::new(), "b".into())];
    let (first, second, third) = (SessionId::new(), SessionId::new(), SessionId::new());
    let mut ui = crate::config::UiConfig::default();
    let mut original = Group::new(members.clone()).unwrap();
    original.name = "生产环境".into();
    let mut legacy = serde_json::to_value(&original).unwrap();
    legacy.as_object_mut().unwrap().remove("number");
    ui.clusters
        .insert(first, serde_json::from_value(legacy).unwrap());
    ui.clusters.insert(second, original.fork());
    ui = ui.sanitize();
    assert_eq!(ui.clusters[&first].number, 1);
    assert_eq!(ui.clusters[&second].number, 1);
    assert_eq!(ui.clusters[&first].name, "生产环境");
    ui.clusters.insert(third, Group::new(members).unwrap());
    ui.number_clusters();
    assert_eq!(ui.clusters[&third].number, 2);
    assert_eq!(ui.clusters[&third].fork().number, 2);
    ui.clusters.remove(&first);
    ui.clusters.remove(&second);
    let restored =
        serde_json::from_value::<crate::config::UiConfig>(serde_json::to_value(ui).unwrap())
            .unwrap()
            .sanitize();
    assert_eq!(restored.clusters[&third].number, 2);
}

#[test]
fn cluster_permission_belongs_to_the_chat() {
    let members = vec![(ServerId::new(), "a".into()), (ServerId::new(), "b".into())];
    let mut group = Group::new(members.clone()).unwrap();
    assert_eq!(group.access(), PermissionMode::ReadOnly);
    group.access = PermissionMode::Full.as_wire().into();
    let saved: Group = serde_json::from_str(&serde_json::to_string(&group).unwrap()).unwrap();
    assert!(saved.matches(&members));
    assert_eq!(saved.access(), PermissionMode::Full);
    let fork = saved.fork();
    assert_eq!(saved.folder, fork.folder);
    assert_ne!(Group::new(members.clone()).unwrap().folder, saved.folder);
    assert!(fork.matches(&members));
    assert_eq!(fork.access(), PermissionMode::ReadOnly);
    assert_eq!(saved.access(), PermissionMode::Full);
}

#[test]
fn selected_node_identity_and_order_must_survive_until_send() {
    let a = (ServerId::new(), "a".to_string());
    let b = (ServerId::new(), "b".to_string());
    let mut group = Group::new(vec![a.clone(), b.clone()]).unwrap();
    group.access = PermissionMode::Full.as_wire().into();
    assert!(Group::new(vec![a.clone(), a.clone()]).is_none());
    assert!(!group.matches(std::slice::from_ref(&a)));
    assert!(!group.matches(&[b.clone(), a.clone()]));
    assert!(!group.matches(&[a.clone(), (b.0, "replacement".into())]));
    group.invalidate(b.0);
    assert_eq!(group.access(), PermissionMode::ReadOnly);
    assert!(!group.matches(&[a, b]));
    assert!(!group.matches(&group.members));
}
