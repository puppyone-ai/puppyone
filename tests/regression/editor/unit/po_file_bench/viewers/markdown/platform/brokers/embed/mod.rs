use super::*;
use core::prelude::v1::test;

#[test]
fn window_host_pool_bounds_per_window_and_evicts_lru_invisible() {
    let mut pool: WindowHostPool<&'static str> = WindowHostPool::new(2);
    assert!(pool.acquire("a", 1, |_| true).is_empty());
    assert!(pool.acquire("b", 1, |_| true).is_empty());
    assert!(pool.acquire("w2-a", 2, |_| true).is_empty());
    assert_eq!(pool.count_in_window(1), 2);
    assert_eq!(pool.count_in_window(2), 1);

    assert!(pool.acquire("a", 1, |_| true).is_empty());
    assert_eq!(pool.acquire("c", 1, |_| true), vec!["b"]);
    assert_eq!(pool.count_in_window(1), 2);
}
