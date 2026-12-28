use super::*;
use core::prelude::v1::test;

#[test]
fn the_cache_is_bounded_namespaced_and_serves_stale_snapshots() {
    let mut cache = Cache::new(2, TTL);
    let now = Instant::now();
    assert!(cache.activate("u1:1:api"));
    assert!(!cache.activate("u1:1:api"));
    cache.store("a".into(), 1, now);
    cache.store("b".into(), 2, now);
    assert_eq!(cache.read("a", now), Some((1, true)));
    cache.store("c".into(), 3, now);
    // `b` was least recently used.
    assert_eq!(cache.read("b", now), None);
    assert_eq!(cache.read("a", now + TTL), Some((1, false)));
    cache.discard("a");
    assert_eq!(cache.read("a", now), None);
    assert!(cache.activate("u1:2:api"));
    assert_eq!(cache.len(), 0);
}
