//! GPUI global shell for a space's billing read cache, delegating all cache,
//! fetch, and settlement rules to
//! `po_session::features::cloud::billing_store::BillingReads`.
use gpui::{App, Global};
#[allow(unused_imports)]
pub use po_session::features::cloud::billing_store::{
    BillingReads, Cached, Loaded, PlanSnapshot, fetch, namespace,
};
use std::time::Instant;

struct Reads(BillingReads);
impl Global for Reads {}

fn reads(cx: &mut App) -> &mut BillingReads {
    if !cx.has_global::<Reads>() {
        cx.set_global(Reads(BillingReads::new()));
    }
    &mut cx.global_mut::<Reads>().0
}

pub fn cached(namespace: &str, org: &str, cx: &mut App) -> Cached {
    reads(cx).cached(namespace, org, Instant::now())
}

pub fn settle(
    namespace: &str,
    org: &str,
    cached: Cached,
    loaded: Loaded,
    cx: &mut App,
) -> PlanSnapshot {
    reads(cx).settle(namespace, org, cached, loaded, Instant::now())
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use crate::cloud::auth::model::ApiRequest;
    use crate::workspace::cloud::{billing, services::Error};
    use core::prelude::v1::test;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    type Answer = Arc<dyn Fn(&str) -> Result<Value, Error> + Send + Sync>;

    struct Server(Mutex<Vec<String>>, Answer);
    impl crate::workspace::cloud::services::Transport for Server {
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

    #[gpui::test]
    fn fresh_readings_are_reused_until_forced(cx: &mut gpui::TestAppContext) {
        let (client, server) = client(answers);
        cx.update(|cx| {
            let first = cached("ns", "o1", cx);
            let loaded = fetch(&client, "o1", &first, false);
            let snapshot = settle("ns", "o1", first, loaded, cx);
            assert!(!snapshot.error && !snapshot.loading);
            assert_eq!(snapshot.can_manage_billing, Some(true));
            assert_eq!(server.0.lock().unwrap().len(), 4);
            let again = cached("ns", "o1", cx);
            assert!(fetch(&client, "o1", &again, false).summary.is_none());
            assert_eq!(server.0.lock().unwrap().len(), 4);
            fetch(&client, "o1", &again, true);
            assert_eq!(server.0.lock().unwrap().len(), 8);
            assert!(cached("other", "o1", cx).summary.is_none());
        });
    }

    #[gpui::test]
    fn a_failed_read_keeps_the_last_reading_and_switched_off_billing_is_a_state(
        cx: &mut gpui::TestAppContext,
    ) {
        let (good, _) = client(answers);
        let (down, _) = client(|path| match path {
            "/billing/catalog" => Err(Error::BillingDisabled),
            _ => Err(Error::Status(503)),
        });
        cx.update(|cx| {
            let first = cached("ns", "o1", cx);
            let loaded = fetch(&good, "o1", &first, false);
            settle("ns", "o1", first, loaded, cx);
            let held = cached("ns", "o1", cx);
            let loaded = fetch(&down, "o1", &held, true);
            let snapshot = settle("ns", "o1", held, loaded, cx);
            assert!(snapshot.error);
            assert!(snapshot.catalog_unavailable);
            assert_eq!(snapshot.catalog, None);
            assert_eq!(snapshot.summary.unwrap().plan_id, "free");
        });
    }

    #[gpui::test]
    fn usage_for_another_space_is_refused(cx: &mut gpui::TestAppContext) {
        let (client, _) = client(|path| match path {
            "/billing/organizations/o1/usage" => {
                Ok(json!({"runtime": {"org_id": "o2"}, "storage": {"logical_bytes": 1}}))
            }
            path => answers(path),
        });
        cx.update(|cx| {
            let first = cached("ns", "o1", cx);
            let loaded = fetch(&client, "o1", &first, false);
            let snapshot = settle("ns", "o1", first, loaded, cx);
            assert!(snapshot.error);
            assert_eq!(snapshot.usage, None);
        });
    }

    #[gpui::test]
    fn non_owner_member_skips_owner_reads_and_has_no_error(cx: &mut gpui::TestAppContext) {
        let (client, server) = client(|path| match path {
            "/organizations/o1/access" => Ok(
                json!({"org_id": "o1", "user_id": "u2", "role": "member", "can_manage_billing": false}),
            ),
            "/billing/organizations/o1/summary" | "/billing/organizations/o1/usage" => {
                Err(Error::Status(403))
            }
            path => answers(path),
        });
        cx.update(|cx| {
            let first = cached("ns", "o1", cx);
            let loaded = fetch(&client, "o1", &first, false);
            let snapshot = settle("ns", "o1", first, loaded, cx);
            assert!(!snapshot.error);
            assert_eq!(snapshot.can_manage_billing, Some(false));
            assert!(snapshot.summary.is_none());
            assert!(snapshot.catalog.is_some());
            assert_eq!(
                *server.0.lock().unwrap(),
                vec!["/organizations/o1/access", "/billing/catalog"]
            );
        });
    }
}
