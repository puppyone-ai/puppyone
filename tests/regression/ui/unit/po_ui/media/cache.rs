use super::*;

#[test]
fn evicts_least_recently_used_under_byte_and_entry_budgets() {
    let mut cache: ByteBudgetLru<&'static str, u32> = ByteBudgetLru::new(3, 100);
    assert!(cache.insert("a", 1, 40).is_empty());
    assert!(cache.insert("b", 2, 40).is_empty());
    assert_eq!(cache.total_bytes(), 80);

    // Touch "a" so "b" becomes least-recently used.
    assert_eq!(cache.get(&"a"), Some(&1));

    // Adding 40B exceeds 100B budget -> evicts "b" (40B), keeps "a" + "c" (80B).
    let evicted = cache.insert("c", 3, 40);
    assert_eq!(evicted, vec![2]);
    assert_eq!(cache.total_bytes(), 80);
    assert_eq!(cache.get(&"b"), None);
    assert_eq!(cache.get(&"a"), Some(&1));

    // Replacing "a" updates byte accounting cleanly.
    let replaced = cache.insert("a", 10, 50);
    assert_eq!(replaced, vec![1]);
    assert_eq!(cache.total_bytes(), 90);
    assert_eq!(cache.get(&"a"), Some(&10));
}
