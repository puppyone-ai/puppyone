use super::*;

#[test]
fn a_detached_model_reaches_the_next_view_of_the_same_kind_once() {
    let owner = DocumentModels::default();
    let handle = owner.handle();
    let (lease, none) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    assert!(none.is_none());
    lease.detach(String::from("history"));
    assert!(owner.retains(ModelKind::Text));
    let (_, kept) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    assert_eq!(kept.as_deref(), Some("history"));
    assert!(
        !owner.retains(ModelKind::Text),
        "a model is taken, not shared"
    );
}

#[test]
fn mismatched_kinds_and_contents_discard_the_retained_model() {
    let owner = DocumentModels::default();
    let handle = owner.handle();
    let (lease, _) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    lease.detach(String::from("text"));
    let (lease, other) = handle.attach::<String>(ModelKind::Table, |_| true).unwrap();
    assert!(other.is_none());
    assert!(!owner.retains(ModelKind::Text));
    lease.detach(String::from("table"));
    let (_, stale) = handle
        .attach::<String>(ModelKind::Table, |model| model == "changed")
        .unwrap();
    assert!(stale.is_none());
    assert!(!owner.retains(ModelKind::Table));
}

#[test]
fn a_superseded_view_cannot_install_its_history_late() {
    let owner = DocumentModels::default();
    let handle = owner.handle();
    let (old, _) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    let (new, _) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    old.detach(String::from("obsolete"));
    assert!(!owner.retains(ModelKind::Text));
    new.detach(String::from("current"));
    let (_, kept) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    assert_eq!(kept.as_deref(), Some("current"));
}

#[test]
fn a_retired_owner_releases_models_and_refuses_later_views() {
    let owner = DocumentModels::default();
    let handle = owner.handle();
    let (lease, _) = handle.attach::<String>(ModelKind::Text, |_| true).unwrap();
    drop(owner);
    lease.detach(String::from("late"));
    assert!(handle.attach::<String>(ModelKind::Text, |_| true).is_none());
    assert!(
        ModelHandle::default()
            .attach::<String>(ModelKind::Text, |_| true)
            .is_none()
    );
}
