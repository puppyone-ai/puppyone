use super::*;
use crate::cloud_access::account::model::ApiRequest;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Answer = Arc<dyn Fn(&str) -> Result<Value, Error> + Send + Sync>;

struct Server(Mutex<Vec<String>>, Answer);

impl crate::cloud_access::services::Transport for Server {
    fn request(&self, request: ApiRequest) -> Result<Value, Error> {
        self.0.lock().unwrap().push(request.path.clone());
        (self.1)(&request.path)
    }
}

fn answers(path: &str) -> Result<Value, Error> {
    Ok(match path {
        "/billing/catalog" => {
            json!({"schema_version": "1.0", "plans": [{"id": "free", "name": "Free"}]})
        }
        "/billing/organizations/o1/summary" => {
            json!({"org_id": "o1", "plan_id": "free", "status": "free", "seat_quantity": 1})
        }
        "/billing/organizations/o1/usage" => {
            json!({"runtime": {"org_id": "o1"}, "storage": {"logical_bytes": 1}})
        }
        "/organizations/o1/access" => {
            json!({"org_id": "o1", "user_id": "u1", "role": "owner", "can_manage_billing": true})
        }
        _ => Value::Null,
    })
}

fn client(
    f: impl Fn(&str) -> Result<Value, Error> + Send + Sync + 'static,
) -> (billing::Client, Arc<Server>) {
    let server = Arc::new(Server(Default::default(), Arc::new(f)));
    (billing::Client::new(server.clone()), server)
}

#[test]
fn billing_reads_cache_reuse_isolation_failure_and_non_owner() {
    let mut reads = BillingReads::new();
    let now = Instant::now();
    let (good, server) = client(answers);

    let first = reads.cached("ns", "o1", now);
    let loaded = fetch(&good, "o1", &first, false);
    let snap = reads.settle("ns", "o1", first, loaded, now);
    assert!(!snap.error && !snap.loading && snap.can_manage_billing == Some(true));
    assert_eq!(server.0.lock().unwrap().len(), 4);

    // Fresh reading is reused without hitting the network.
    let again = reads.cached("ns", "o1", now);
    assert!(fetch(&good, "o1", &again, false).summary.is_none());
    assert_eq!(server.0.lock().unwrap().len(), 4);

    // Outage preserves last summary; BillingDisabled flips catalog_unavailable.
    let (down, _) = client(|path| match path {
        "/billing/catalog" => Err(Error::BillingDisabled),
        _ => Err(Error::Status(503)),
    });
    let held = reads.cached("ns", "o1", now);
    let loaded = fetch(&down, "o1", &held, true);
    let failed = reads.settle("ns", "o1", held, loaded, now);
    assert!(failed.error && failed.catalog_unavailable && failed.catalog.is_none());
    assert_eq!(failed.summary.unwrap().plan_id, "free");

    // Switching namespace drops prior readings.
    assert!(reads.cached("other", "o1", now).summary.is_none());

    // Non-owner skips owner-only summary/usage reads without error.
    let (member, member_server) = client(|path| match path {
        "/organizations/o1/access" => Ok(
            json!({"org_id": "o1", "user_id": "u2", "role": "member", "can_manage_billing": false}),
        ),
        "/billing/organizations/o1/summary" | "/billing/organizations/o1/usage" => {
            Err(Error::Status(403))
        }
        path => answers(path),
    });
    let cached = reads.cached("member-ns", "o1", now);
    let loaded = fetch(&member, "o1", &cached, false);
    let member_snap = reads.settle("member-ns", "o1", cached, loaded, now);
    assert!(!member_snap.error && member_snap.can_manage_billing == Some(false));
    assert_eq!(
        *member_server.0.lock().unwrap(),
        vec!["/organizations/o1/access", "/billing/catalog"]
    );
}

#[test]
fn login_instance_is_part_of_all_in_memory_account_and_project_keys() {
    use crate::application::account::{login_key, organizations_store::OrganizationStore, project_key};
    let (broker, _) = crate::cloud_access::account::account_fixture();
    let original = broker.signed_in_binding().unwrap();
    let mut fresh = original.clone();
    fresh.instance = uuid::Uuid::new_v4();
    assert_eq!(login_key(&original), OrganizationStore::authority_key(&original));
    assert_ne!(namespace(&original), namespace(&fresh));
    assert_ne!(project_key(&original, "p"), project_key(&fresh, "p"));
}

#[test]
fn denial_or_demotion_drops_owner_details_even_when_followed_by_an_outage() {
    for code in [200, 401, 403, 410] {
        let mut reads = BillingReads::new();
        let now = Instant::now();
        let (ok, _) = client(answers);
        let first = reads.cached("ns", "o1", now);
        let loaded = fetch(&ok, "o1", &first, false);
        assert!(reads.settle("ns", "o1", first, loaded, now).summary.is_some());
        let (denied, sent) = client(move |path| match path {
            "/organizations/o1/access" if code == 200 => Ok(json!({"org_id":"o1", "user_id":"u1", "role":"member", "can_manage_billing":false})),
            "/organizations/o1/access" => Err(Error::Status(code)),
            "/billing/catalog" => answers(path),
            _ => panic!("private endpoint requested after refusal"),
        });
        let before = reads.cached("ns", "o1", now);
        let loaded = fetch(&denied, "o1", &before, true);
        let after = reads.settle("ns", "o1", before, loaded, now);
        assert_eq!(sent.0.lock().unwrap().len(), 2);
        assert_eq!(after.can_manage_billing, Some(false));
        assert!(after.summary.is_none() && after.usage.is_none());
        let (outage, _) = client(|_| Err(Error::Status(503)));
        let held = reads.cached("ns", "o1", now);
        let loaded = fetch(&outage, "o1", &held, true);
        let retry = reads.settle("ns", "o1", held, loaded, now);
        assert!(retry.summary.is_none() && retry.usage.is_none());
        assert_ne!(retry.can_manage_billing, Some(true));
    }
}
