use super::*;
use core::prelude::v1::test;

fn auth(user: &str, epoch: u64) -> AuthorityKey {
    AuthorityKey {
        environment: "Production".into(),
        user: user.into(),
        instance: uuid::Uuid::nil(),
        epoch,
    }
}

#[test]
fn warm_lookup_hits_promotes_mru_and_evicts_lru_at_capacity() {
    let mut pool = WorkspacePool::with_capacity(2);
    let a = auth("alice", 1);
    assert!(pool.record(a.clone(), "p1".into(), "k1".into()).is_empty());
    assert!(pool.record(a.clone(), "p2".into(), "k2".into()).is_empty());
    // Touch p1 so p2 becomes least-recently-used.
    assert_eq!(pool.lookup(&a, "p1").as_deref(), Some("k1"));
    let evicted = pool.record(a.clone(), "p3".into(), "k3".into());
    assert_eq!(evicted, vec![("p2".into(), "k2".into())]);
    assert_eq!(pool.lookup(&a, "p2"), None);
    assert_eq!(pool.lookup(&a, "p1").as_deref(), Some("k1"));
    assert_eq!(pool.lookup(&a, "p3").as_deref(), Some("k3"));
}

#[test]
fn authority_change_clears_stale_entries_and_evict_host_cleans_index() {
    let mut pool = WorkspacePool::default();
    let alice = auth("alice", 1);
    let bob = auth("bob", 2);
    pool.record(alice.clone(), "p1".into(), "k1".into());
    pool.record(alice.clone(), "p2".into(), "k2".into());
    pool.evict_host("k1");
    assert_eq!(pool.lookup(&alice, "p1"), None);
    assert_eq!(pool.lookup(&alice, "p2").as_deref(), Some("k2"));

    // Different user/epoch must never hit Alice's pooled workspace.
    assert_eq!(pool.lookup(&bob, "p2"), None);
    assert!(pool.is_empty());
}
