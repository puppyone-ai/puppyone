use super::*;
use core::prelude::v1::test;

#[test]
fn render_broker_deduplicates_cancels_superseded_and_retries_unavailable() {
    let mut q: RenderQueueCore<&'static str> = RenderQueueCore::new(16);

    // Two slots requesting identical formula/diagram key 10 share a single queued job.
    assert_eq!(q.request((1, 0), 10), None);
    assert_eq!(q.request((2, 0), 10), None);
    assert_eq!(
        q.queued_len(),
        1,
        "identical keys must deduplicate in-flight"
    );

    // Slot (3, 100) types v1 (key 20), then v2 (key 21) before key 20 is popped:
    // key 20 is cancelled and skipped when queue advances!
    assert_eq!(q.request((3, 100), 20), None);
    assert_eq!(q.request((3, 100), 21), None);
    assert_eq!(q.queued_len(), 2, "superseded key 20 cancelled immediately");

    // Pop first job: key 10. Simulate transient `Unavailable` (`None`).
    assert_eq!(q.pop_next(), Some(10));
    q.complete(10, None);

    // Next job skips cancelled key 20 and advances straight to key 21!
    assert_eq!(q.pop_next(), Some(21));
    q.complete(21, Some(Ok("diagram-v2")));
    assert_eq!(q.request((3, 100), 21), Some(Ok("diagram-v2")));

    // Because `Unavailable` was NEVER cached, retrying key 10 enqueues afresh and succeeds!
    assert_eq!(q.request((1, 0), 10), None);
    assert_eq!(q.pop_next(), Some(10));
    q.complete(10, Some(Ok("formula-ready")));
    assert_eq!(q.request((1, 0), 10), Some(Ok("formula-ready")));
}

#[test]
fn last_good_cache_enforces_entry_and_byte_lru_bounds() {
    let mut cache: LastGoodCache<&'static str> = LastGoodCache::new(2, 200);
    cache.insert((1, 0), "svg-1", 90);
    cache.insert((1, 10), "svg-2", 90);
    assert_eq!(cache.get((1, 0)), Some("svg-1"));
    // Adding a 3rd entry evicts least-recently-used `(1, 10)`.
    cache.insert((1, 20), "svg-3", 90);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get((1, 10)), None);
    assert_eq!(cache.get((1, 0)), Some("svg-1"));
    assert_eq!(cache.get((1, 20)), Some("svg-3"));
}
