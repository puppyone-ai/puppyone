use super::*;
use crate::cloud_access::account::{account_fixture, sign_in_again};
use std::time::Duration;

#[tokio::test]
async fn relogin_before_or_during_wait_ends_only_the_original_scope() {
    let (broker, _browser) = account_fixture();
    let first = LoginScope::capture(&broker).unwrap();
    let wait = first.ended();
    tokio::pin!(wait);
    assert!(futures_util::poll!(&mut wait).is_pending());
    sign_in_again(&broker, "alice");
    tokio::time::timeout(Duration::from_secs(1), wait)
        .await
        .unwrap();
    let late = LoginScope::pinned(&broker, first.binding());
    assert!(!first.is_current() && !late.is_current());
    tokio::time::timeout(Duration::from_secs(1), late.ended())
        .await
        .unwrap();
    let second = LoginScope::capture(&broker).unwrap();
    assert!(second.is_current());
    assert_eq!(first.binding().user, second.binding().user);
    assert_ne!(first.binding(), second.binding());
    broker.sign_out();
    assert!(!second.is_current());
    assert!(LoginScope::capture(&broker).is_none());
}
