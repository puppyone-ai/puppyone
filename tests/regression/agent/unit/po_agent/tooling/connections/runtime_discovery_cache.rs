use super::*;
use crate::agent::application::tests_support::run_local;
use core::prelude::v1::test;
use serde_json::json;
use std::cell::Cell;
use tokio::sync::oneshot;

fn readiness(code: &str, status: &str, message: &str) -> Value {
    json!({ "code": code, "status": status, "message": message })
}

fn counted(value: Value) -> (DiscoveryLoad, Rc<Cell<usize>>) {
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let load: DiscoveryLoad = Rc::new(move |_| {
        count.set(count.get() + 1);
        let value = value.clone();
        Box::pin(async move { Ok(value) })
    });
    (load, calls)
}

fn clock(now: &Rc<Cell<i64>>, positive: i64, transient: i64) -> Option<CacheOptions> {
    let now = now.clone();
    Some(CacheOptions {
        now: Rc::new(move || now.get()),
        positive_ttl_ms: positive,
        transient_ttl_ms: transient,
    })
}

#[test]
fn deduplicates_concurrent_discovery_and_keeps_successful_evidence_for_the_positive_ttl() {
    run_local(async {
        let now = Rc::new(Cell::new(0));
        let (load, calls) = counted(readiness("READY", "ready", "READY"));
        let discovery = CachedRuntimeDiscovery::new(load, clock(&now, 100, 10));
        let signal = CancelSignal::default();
        let (first, second) = futures_util::future::join(
            discovery.discover(false, signal.clone()),
            discovery.discover(false, signal.clone()),
        )
        .await;
        assert_eq!(first.unwrap(), second.unwrap());
        assert_eq!(calls.get(), 1);
        now.set(99);
        discovery.discover(false, signal.clone()).await.unwrap();
        assert_eq!(calls.get(), 1);
        now.set(100);
        discovery.discover(false, signal).await.unwrap();
        assert_eq!(calls.get(), 2);
    });
}

#[test]
fn expires_transient_negative_evidence_sooner_than_successful_inventory() {
    run_local(async {
        let now = Rc::new(Cell::new(0));
        let (load, calls) = counted(readiness("AUTHENTICATION_PROBE_TIMED_OUT", "error", "x"));
        let discovery = CachedRuntimeDiscovery::new(load, clock(&now, 100, 10));
        let signal = CancelSignal::default();
        discovery.discover(false, signal.clone()).await.unwrap();
        now.set(9);
        discovery.discover(false, signal.clone()).await.unwrap();
        assert_eq!(calls.get(), 1);
        now.set(10);
        discovery.discover(false, signal).await.unwrap();
        assert_eq!(calls.get(), 2);
    });
}

#[test]
fn starts_a_new_generation_on_refresh_and_never_lets_the_older_flight_overwrite_it() {
    run_local(async {
        let (resolve, deferred) = oneshot::channel::<Value>();
        let deferred = Rc::new(RefCell::new(Some(deferred)));
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let load: DiscoveryLoad = Rc::new(move |_| {
            count.set(count.get() + 1);
            let pending = deferred.borrow_mut().take();
            Box::pin(async move {
                match pending {
                    Some(pending) => Ok(pending.await.unwrap()),
                    None => Ok(readiness("READY", "ready", "new")),
                }
            })
        });
        let discovery = Rc::new(CachedRuntimeDiscovery::new(load, None));
        let signal = CancelSignal::default();
        let old_flight = {
            let (discovery, signal) = (discovery.clone(), signal.clone());
            tokio::task::spawn_local(async move { discovery.discover(false, signal).await })
        };
        tokio::task::yield_now().await;
        let refreshed = discovery.discover(true, signal.clone()).await.unwrap();
        resolve
            .send(readiness("RUNTIME_DISCOVERY_FAILED", "error", "old"))
            .unwrap();
        old_flight.await.unwrap().unwrap();
        assert_eq!(refreshed["message"], "new");
        assert_eq!(
            discovery.discover(false, signal).await.unwrap()["message"],
            "new"
        );
        assert_eq!(calls.get(), 2);
    });
}
