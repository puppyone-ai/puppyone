use super::*;
use crate::cloud_access::account::{responding_account_fixture, sign_in_again};
use serde_json::json;
use std::sync::Mutex;

struct Server {
    owner: bool,
    member: &'static str,
    writes: Vec<String>,
}

fn fixture() -> (Arc<Broker>, Arc<Mutex<Server>>, OrganizationStore) {
    let state = Arc::new(Mutex::new(Server {
        owner: true,
        member: "member",
        writes: vec![],
    }));
    let data = state.clone();
    let (broker, _) = responding_account_fixture(Arc::new(move |req| {
        let mut s = data.lock().unwrap();
        let role = if s.owner { "owner" } else { "viewer" };
        Ok(match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/organizations/") => json!({"data":[
                {"id":"one","name":"One","is_default":true,"role":role,
                "can_manage_space":s.owner,"can_create_projects":true},
                {"id":"two","name":"Two","role":"owner","can_manage_space":true,"can_create_projects":true}
            ]}),
            ("GET", "/organizations/one/members") => json!({"data":[
                {"user_id":"alice","role":role},{"user_id":"bob","role":s.member}
            ]}),
            ("GET", "/organizations/one/access") => json!({"data":{
                "org_id":"one","user_id":"alice","role":role,"can_manage_billing":s.owner
            }}),
            _ => {
                s.writes.push(format!("{} {}", req.method, req.path));
                json!({"data":null})
            }
        })
    }));
    let mut store = OrganizationStore::new(None);
    refresh(&mut store, &broker);
    (broker, state, store)
}

fn refresh(store: &mut OrganizationStore, broker: &Arc<Broker>) {
    let source = Some((broker.clone(), broker.signed_in_binding().unwrap()));
    let reply = store
        .ensure_for_binding(true, true, true, false, source)
        .job
        .unwrap()
        .run();
    store.apply(reply).unwrap();
}

fn roster(broker: &Arc<Broker>, store: &OrganizationStore) -> Roster {
    Space::selected(
        store,
        broker.clone(),
        broker.signed_in_binding().unwrap(),
        "one",
    )
    .unwrap()
    .read()
    .unwrap()
}

#[test]
fn only_an_unchanged_member_can_be_removed_from_the_reviewed_space() {
    let (broker, server, store) = fixture();
    let view = roster(&broker, &store);
    assert!(view.apply(Change::Remove("alice".into())).is_err());
    assert!(view.apply(Change::Transfer("unknown".into())).is_err());
    server.lock().unwrap().member = "viewer";
    assert!(view.apply(Change::Remove("bob".into())).is_err());
    assert!(server.lock().unwrap().writes.is_empty());
    roster(&broker, &store)
        .apply(Change::Remove("bob".into()))
        .unwrap();
    assert_eq!(
        server.lock().unwrap().writes,
        ["DELETE /organizations/one/members/bob"]
    );
}

#[test]
fn a_demotion_followed_by_promotion_never_reactivates_an_open_confirmation() {
    let (broker, server, mut store) = fixture();
    let view = roster(&broker, &store);
    server.lock().unwrap().owner = false;
    assert!(view.apply(Change::Rename("denied".into())).is_err());
    refresh(&mut store, &broker);
    server.lock().unwrap().owner = true;
    refresh(&mut store, &broker);
    assert!(!view.current());
    assert!(view.apply(Change::Remove("bob".into())).is_err());
    assert!(roster(&broker, &store).owner());
    assert!(server.lock().unwrap().writes.is_empty());
}

#[test]
fn selecting_another_space_or_signing_in_again_retires_all_existing_actions() {
    let (broker, server, mut store) = fixture();
    let view = roster(&broker, &store);
    let key = store.authority().unwrap().to_owned();
    assert!(store.select_organization(&key, "two"));
    assert!(store.select_organization(&key, "one"));
    assert!(view.apply(Change::Transfer("bob".into())).is_err());
    let next = roster(&broker, &store);
    let before = broker.signed_in_binding().unwrap();
    sign_in_again(&broker, "alice");
    assert!(Space::create(&broker, &before, "Late").is_err());
    assert!(next.apply(Change::Remove("bob".into())).is_err());
    assert!(server.lock().unwrap().writes.is_empty());
}

#[test]
fn plan_changes_require_a_live_owner_and_the_same_uninterrupted_selection() {
    let (broker, server, mut store) = fixture();
    let space = roster(&broker, &store).space;
    server.lock().unwrap().owner = false;
    assert!(space.renewal(false, "unused".into()).is_err());
    server.lock().unwrap().owner = true;
    let key = store.authority().unwrap().to_owned();
    assert!(store.select_organization(&key, "two"));
    assert!(store.select_organization(&key, "one"));
    assert!(space.billing_portal("unused".into()).is_err());
    assert!(space.plan_operations().is_err());
    assert!(server.lock().unwrap().writes.is_empty());
}
