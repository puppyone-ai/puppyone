use super::BoundedMap;
use core::prelude::v1::test;

#[test]
fn bounded_map_evicts_least_recently_used_entry() {
    let mut map = BoundedMap::new(3);
    map.insert(1u64, 10.0f32);
    map.insert(2, 20.0);
    map.insert(3, 30.0);
    assert_eq!(map.get(&1), Some(10.0));
    map.insert(4, 40.0);
    assert_eq!(map.len(), 3);
    assert_eq!(map.get(&2), None, "key 2 was least recently used");
    assert_eq!(map.get(&1), Some(10.0));
    assert_eq!(map.get(&4), Some(40.0));
}
