use super::*;
use crate::cloud_access::account::responding_account_fixture;
use serde_json::{Value, json};
use std::sync::Mutex;

#[derive(Default)]
struct Server {
    org: String,
    listed: bool,
    delete: bool,
    admin: bool,
    organization_wide: bool,
    writes: Vec<String>,
}

struct Fixture {
    server: Arc<Mutex<Server>>,
    list: ProjectList,
    orgs: OrganizationStore,
    permissions: ProjectPermissions,
}

impl Fixture {
    fn new() -> Self {
        let server = Arc::new(Mutex::new(Server {
            org: "one".into(),
            listed: true,
            delete: true,
            ..Default::default()
        }));
        let s = server.clone();
        let (broker, _) = responding_account_fixture(Arc::new(move |req| {
            let mut s = s.lock().unwrap();
            if req.method != http::Method::GET {
                s.writes.push(format!("{} {}", req.method, req.path));
            }
            Ok(match (req.method.as_str(), req.path.as_str()) {
                ("GET", "/organizations/") => json!({"data":[
                    {"id":"one","name":"One","is_default":true,"can_create_projects":false},
                    {"id":"two","name":"Two","can_create_projects":true}]}),
                ("GET", "/projects/") if !s.listed => json!({"data":[]}),
                ("GET", "/projects/") => {
                    let mut rights = vec!["project.settings.manage", "project.member.manage"];
                    if s.delete {
                        rights.push("project.delete");
                    }
                    json!({"data":[{"id":"p","org_id":"one","name":"Computer","capabilities":rights}]})
                }
                ("GET" | "PUT", "/projects/p") => json!({"data":{
                    "id":"p","org_id":s.org,"name":"Saved",
                    "visibility":if s.organization_wide {"org"} else {"private"},
                    "capabilities":["project.member.manage"]}}),
                ("GET", "/projects/p/members") => json!({"data":[
                    {"user_id":"other","role":if s.admin {"admin"} else {"viewer"}}]}),
                ("GET", "/organizations/one/members") => json!({"data":[
                    {"user_id":"other","role":"member"},{"user_id":"new","role":"member"}]}),
                ("DELETE", "/projects/p" | "/projects/p/members/other") => Value::Null,
                ("POST", "/projects/p/members") => {
                    assert_eq!(req.body, Some(json!({"user_id":"new","role":"editor"})));
                    Value::Null
                }
                _ => panic!("unexpected request {} {}", req.method, req.path),
            })
        }));
        let login = broker.signed_in_binding().unwrap();
        let mut instance = Self {
            server,
            list: ProjectList::new(broker, login),
            orgs: OrganizationStore::new(None),
            permissions: ProjectPermissions::default(),
        };
        instance.organizations();
        instance.refresh();
        instance
    }

    fn organizations(&mut self) {
        let source = Some((self.list.broker.clone(), self.list.binding.clone()));
        let done = self
            .orgs
            .ensure_for_binding(true, true, true, false, source)
            .job
            .unwrap()
            .run();
        self.orgs.apply(done).unwrap();
    }

    fn refresh(&mut self) {
        self.permissions
            .apply(self.list.read_for_management().unwrap());
    }

    fn manage(&self) -> Management {
        self.permissions.for_project("p", &self.orgs).unwrap()
    }
}

#[test]
fn a_positive_refresh_preserves_confirmations_but_a_cache_cannot_start_them() {
    let mut f = Fixture::new();
    assert!(f.orgs.active_for_creation().is_none());
    let first = f.manage();
    f.organizations();
    f.refresh();
    assert_eq!(first, f.manage());
    assert_eq!(first.rename("Saved".into()).unwrap(), "Saved");
    first.delete().unwrap();
    let mut cache = ProjectPermissions::default();
    cache.retain(&[CloudEntry {
        id: "p".into(),
        can_delete: true,
        ..Default::default()
    }]);
    assert!(cache.for_project("p", &f.orgs).is_none());
    let entries = f.list.read().unwrap();
    let row = &cache.visible(&entries, &f.orgs)[0];
    assert!(!row.can_rename && !row.can_delete && !row.can_manage_members);
    assert!(f.permissions.visible(&entries, &f.orgs)[0].can_delete);
    assert_eq!(
        f.server.lock().unwrap().writes,
        ["PUT /projects/p", "DELETE /projects/p"]
    );
}

#[test]
fn losing_a_capability_or_an_entry_expires_open_actions_even_after_restoration() {
    let mut f = Fixture::new();
    let first = f.manage();
    f.server.lock().unwrap().delete = false;
    f.refresh();
    assert!(!first.current());
    let limited = f.manage();
    assert!(limited.can_rename());
    assert!(limited.delete().is_err());
    f.server.lock().unwrap().listed = false;
    f.refresh();
    assert!(!limited.current());
    f.server.lock().unwrap().listed = true;
    f.server.lock().unwrap().delete = true;
    f.refresh();
    assert!(f.manage().can_delete());
    assert!(first.delete().is_err());
    assert!(limited.rename("stale".into()).is_err());
    assert!(f.server.lock().unwrap().writes.is_empty());
}

#[test]
fn a_round_trip_to_another_space_and_a_new_login_both_end_old_intents() {
    let mut f = Fixture::new();
    let first = f.manage();
    let key = f.orgs.authority().unwrap().to_owned();
    assert!(f.orgs.select_organization(&key, "two"));
    assert!(f.permissions.for_project("p", &f.orgs).is_none());
    assert!(f.orgs.select_organization(&key, "one"));
    assert!(first.delete().is_err());
    let second = f.manage();
    let next = Fixture::new();
    assert!(f.permissions.for_project("p", &next.orgs).is_none());
    f.permissions
        .apply(next.list.read_for_management().unwrap());
    assert!(second.delete().is_err());
    assert!(f.server.lock().unwrap().writes.is_empty());
    assert!(next.server.lock().unwrap().writes.is_empty());
}

#[test]
fn sharing_rechecks_the_owner_visibility_and_role_before_writing() {
    let f = Fixture::new();
    let access = f.manage();
    let list = access.access(None).unwrap();
    let remove = list.members.first().unwrap().clone();
    assert!(list.may_remove(&remove));
    let grant = list.candidates.as_ref().unwrap().first().unwrap().clone();
    assert_eq!(grant.user_id, "new");
    assert!(!list.may_grant(&remove));
    f.server.lock().unwrap().admin = true;
    assert!(access.access(Some(Change::Remove(remove.clone()))).is_err());
    f.server.lock().unwrap().organization_wide = true;
    assert!(access.access(Some(Change::Grant(grant.clone()))).is_err());
    f.server.lock().unwrap().org = "two".into();
    assert!(access.access(None).is_err());
    {
        let mut s = f.server.lock().unwrap();
        assert!(s.writes.is_empty());
        s.org = "one".into();
        s.admin = false;
        s.organization_wide = false;
    }
    access.access(Some(Change::Grant(grant))).unwrap();
    access.access(Some(Change::Remove(remove))).unwrap();
    assert_eq!(
        f.server.lock().unwrap().writes,
        [
            "POST /projects/p/members",
            "DELETE /projects/p/members/other"
        ]
    );
}

#[test]
fn sharing_does_not_choose_between_duplicate_roles_or_remove_the_caller() {
    let row = |id: &str, role: &str| Member {
        user_id: id.into(),
        role: role.into(),
        display_name: None,
        email: None,
    };
    let list = AccessList {
        me: "self".into(),
        organization_wide: false,
        members: vec![
            row("me", "admin"),
            row("self", "editor"),
            row("ambiguous", "viewer"),
            row("ambiguous", "editor"),
        ],
        candidates: Some(vec![row("ambiguous", "member"), row("ambiguous", "member")]),
    };
    assert!(!list.members.iter().any(|m| list.may_remove(m)));
    assert!(!list.may_grant(&row("ambiguous", "member")));
}

#[test]
fn a_late_success_after_switching_organizations_is_not_published() {
    use std::{sync::mpsc, time::Duration};
    let (sent, seen) = mpsc::channel();
    let (resume, waiting) = mpsc::channel();
    let waiting = Mutex::new(waiting);
    let (broker, _) = responding_account_fixture(Arc::new(move |req| {
        Ok(match req.path.as_str() {
            "/organizations/" => json!({"data":[
                {"id":"one","name":"One","is_default":true,"can_create_projects":false},
                {"id":"two","name":"Two","can_create_projects":false}]}),
            "/projects/" => json!({"data":[{
                "id":"p","org_id":"one","name":"Initial","capabilities":["project.settings.manage"]
            }]}),
            "/projects/p" => {
                assert_eq!(req.method, http::Method::PUT);
                sent.send(()).unwrap();
                waiting
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                json!({"data":{"id":"p","org_id":"one","name":"Old reply"}})
            }
            _ => panic!("unexpected request {} {}", req.method, req.path),
        })
    }));
    let login = broker.signed_in_binding().unwrap();
    let mut orgs = OrganizationStore::new(None);
    let step = orgs.ensure_for_binding(
        true,
        true,
        true,
        false,
        Some((broker.clone(), login.clone())),
    );
    orgs.apply(step.job.unwrap().run()).unwrap();
    let mut permissions = ProjectPermissions::default();
    permissions.apply(
        ProjectList::new(broker, login)
            .read_for_management()
            .unwrap(),
    );
    let action = permissions.for_project("p", &orgs).unwrap();
    let worker = std::thread::spawn(move || action.rename("Old reply".into()));
    seen.recv_timeout(Duration::from_secs(5)).unwrap();
    let key = orgs.authority().unwrap().to_owned();
    assert!(orgs.select_organization(&key, "two"));
    assert!(orgs.select_organization(&key, "one"));
    resume.send(()).unwrap();
    assert!(worker.join().unwrap().is_err());
    assert!(permissions.for_project("p", &orgs).unwrap().can_rename());
}
