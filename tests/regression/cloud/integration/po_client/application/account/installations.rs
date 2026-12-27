use super::*;
use crate::cloud_access::account::{responding_account_fixture, sign_in_again};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn a_queued_read_and_an_open_confirmation_cannot_adopt_a_later_login() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (broker, _) = responding_account_fixture(Arc::new(move |req| {
        assert_eq!(req.method, http::Method::GET);
        assert_eq!(req.path, "/hosts/clients");
        count.fetch_add(1, Ordering::SeqCst);
        Ok(
            json!({"clients":[{"client_id":"11111111-1111-4111-8111-111111111111","name":"Phone","platform":"ios"}]}),
        )
    }));
    let pending = Installations::capture(&broker).unwrap();
    let row = Installations::capture(&broker)
        .unwrap()
        .read()
        .unwrap()
        .remove(0);
    assert_eq!(row.name(), "Phone");
    sign_in_again(&broker, "alice");
    assert!(matches!(pending.read(), Err(Error::SessionChanged)));
    assert_eq!(row.revoke(), Err(Error::SessionChanged));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
