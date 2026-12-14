use super::*;
use core::prelude::v1::test;

fn file_key(name: &str, len: u64, modified_ns: u128) -> AssetKey {
    AssetKey {
        workspace_id: "ws-1".into(),
        target: name.into(),
        stamp: ContentStamp::File { len, modified_ns },
    }
}

#[test]
fn lru_evicts_oldest_by_entry_cap_and_decoded_byte_budget() {
    // Entry cap eviction (`max_entries = 3`).
    let mut by_count: BrokerCore<&'static str> = BrokerCore::new(3, 1024);
    for (i, label) in [(1, "a"), (2, "b"), (3, "c")] {
        let k = file_key(label, i, 1);
        let (g, _) = by_count.get_or_begin(k.clone()).err().unwrap();
        assert!(by_count.settle(k, g, Ok((label, 10., 10., 100))));
    }
    // Touch "a" so "b" becomes least recently used.
    assert!(matches!(
        by_count.get_or_begin(file_key("a", 1, 1)),
        Ok(AssetState::Ready { image: "a", .. })
    ));
    let k_d = file_key("d", 4, 1);
    let (gen_d, _) = by_count.get_or_begin(k_d.clone()).err().unwrap();
    by_count.settle(k_d, gen_d, Ok(("d", 10., 10., 100)));
    assert_eq!(by_count.len(), 3);
    assert!(
        by_count.get_or_begin(file_key("b", 2, 1)).is_err(),
        "b evicted"
    );
    assert!(matches!(
        by_count.get_or_begin(file_key("a", 1, 1)),
        Ok(AssetState::Ready { image: "a", .. })
    ));

    // Byte budget eviction (`max_bytes = 250`).
    let mut by_bytes: BrokerCore<&'static str> = BrokerCore::new(16, 250);
    for (name, bytes) in [("img1", 120usize), ("img2", 120), ("img3", 120)] {
        let k = file_key(name, bytes as u64, 1);
        let (g, _) = by_bytes.get_or_begin(k.clone()).err().unwrap();
        by_bytes.settle(k, g, Ok((name, 10., 10., bytes)));
    }
    assert!(by_bytes.total_bytes() <= 250);
    assert_eq!(by_bytes.len(), 2);
    assert!(by_bytes.get_or_begin(file_key("img1", 120, 1)).is_err());
}

#[test]
fn transient_failure_is_retryable_and_in_flight_cancels_cleanly() {
    let mut broker: BrokerCore<&'static str> = BrokerCore::new(16, 4096);
    let key = AssetKey {
        workspace_id: String::new(),
        target: "https://cdn.example.com/pic.png".into(),
        stamp: ContentStamp::Immutable,
    };
    let (gen1, token1) = broker.get_or_begin(key.clone()).err().unwrap();
    // Concurrent request for the same key deduplicates onto `Loading`.
    assert!(matches!(
        broker.get_or_begin(key.clone()),
        Ok(AssetState::Loading)
    ));
    assert!(!token1.is_cancelled());

    // Settle transient failure.
    broker.settle(
        key.clone(),
        gen1,
        Err(AssetFailure::Network("timeout".into())),
    );
    assert!(matches!(
        broker.get_or_begin(key.clone()),
        Ok(AssetState::Failed(AssetFailure::Network(_)))
    ));

    // Explicit retry clears the failed entry so the next request succeeds!
    broker.retry("", "https://cdn.example.com/pic.png");
    let (gen2, token2) = broker
        .get_or_begin(key.clone())
        .err()
        .expect("retry must allow re-fetching");

    // If cancelled mid-flight, stale settle is ignored.
    broker.cancel(&key);
    assert!(token2.is_cancelled());
    assert!(!broker.settle(key.clone(), gen2, Ok(("late", 10., 10., 40))));

    // Subsequent attempt settles Ready cleanly.
    let (gen3, _) = broker.get_or_begin(key.clone()).err().unwrap();
    assert!(broker.settle(key.clone(), gen3, Ok(("recovered", 20., 20., 80))));
    assert!(matches!(
        broker.get_or_begin(key),
        Ok(AssetState::Ready {
            image: "recovered",
            ..
        })
    ));
}
