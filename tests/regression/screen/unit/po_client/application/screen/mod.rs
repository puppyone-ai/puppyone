use super::*;
use serde_json::json;

fn monitors(count: usize) -> ScreenCapabilities {
    ScreenCapabilities {
        displays: (0..count)
            .map(|index| DisplayInfo {
                id: format!("screen-{index}"),
            })
            .collect(),
        control: true,
    }
}

#[test]
fn switching_is_independent_from_subscription_limits_and_never_falls_back() {
    let caps = monitors(7);
    let selection = caps
        .choose(Some("screen-6"), Some(u64::MAX), true, false)
        .unwrap();
    assert_eq!(selection.limit, 4);
    assert!(selection.control);
    assert!(!selection.confirm(&json!({"control":false})).unwrap());
    assert_eq!(
        selection.confirm(&json!({"display":"screen-0"})),
        Err(SelectionError::NoDesktop)
    );
    assert_eq!(
        caps.choose(Some("unplugged"), Some(1), true, false),
        Err(SelectionError::NoDesktop)
    );
    assert_eq!(caps.choose(None, None, true, false).unwrap().limit, 1);
    assert_eq!(
        monitors(2)
            .choose(None, Some(4), true, false)
            .unwrap()
            .limit,
        2
    );
}

#[test]
fn only_a_primary_with_both_grants_can_receive_input() {
    let caps = monitors(2);
    let preview = caps.choose(Some("screen-1"), Some(2), true, true).unwrap();
    assert_eq!(preview.limit, 1);
    assert!(!preview.control);
    for answer in [json!({}), json!({"control":true}), json!({"control":null})] {
        assert_eq!(preview.confirm(&answer), Err(SelectionError::Disabled));
    }
    assert!(!preview.confirm(&json!({"control":false})).unwrap());
    assert_eq!(
        caps.choose(None, Some(2), true, true),
        Err(SelectionError::Disabled)
    );
    assert_eq!(
        caps.choose(Some("screen-0"), None, true, true),
        Err(SelectionError::Disabled)
    );
    let readonly = caps.choose(None, Some(2), false, false).unwrap();
    assert!(!readonly.confirm(&json!({"control":true})).unwrap());
}

#[test]
fn reject_invalid_or_ambiguous_inventory_before_admission() {
    let mut duplicate = monitors(3);
    duplicate.displays[2] = duplicate.displays[1].clone();
    for caps in [monitors(0), monitors(65), duplicate] {
        assert_eq!(
            caps.choose(None, Some(3), true, false),
            Err(SelectionError::NoDesktop)
        );
    }
    for id in [" ".into(), "🤝".repeat(257)] {
        let mut caps = monitors(2);
        caps.displays[1].id = id;
        assert_eq!(
            caps.choose(None, None, false, false),
            Err(SelectionError::NoDesktop)
        );
    }
    assert!(monitors(64).validate().is_ok());
}

#[test]
fn one_receipt_plans_only_distinct_read_only_secondary_displays() {
    let id = "cf652e69-710c-41eb-855d-66551d6885c5";
    let caps = monitors(8);
    let primary = caps
        .choose(Some("screen-1"), Some(32), true, false)
        .unwrap();
    let grant = primary
        .admit(&json!({"display":"screen-1", "control":false, "subscription":id}))
        .unwrap();
    assert!(!grant.control);
    let group = grant.group.unwrap();
    assert_eq!(group.display, "screen-1");
    assert_eq!(group.previews, ["screen-0", "screen-2", "screen-3"]);
    for receipt in [
        json!({"display":"screen-1"}),
        json!({"subscription":id}),
        json!({"display":"screen-1","subscription":"not-a-stream"}),
        json!({"display":"screen-1","subscription":uuid::Uuid::nil()}),
    ] {
        assert!(primary.admit(&receipt).unwrap().group.is_none());
    }
    let preview = caps.choose(Some("screen-1"), Some(3), true, true).unwrap();
    let grant = preview
        .admit(&json!({"display":"screen-1", "control":false, "subscription":id}))
        .unwrap();
    assert!(!grant.control && grant.group.is_none());
}

#[test]
fn an_unpinned_request_never_retries_or_takes_over_an_occupied_seat() {
    assert_eq!(display_retry_delay_ms(false, 0), None);
    assert_eq!(display_retry_delay_ms(true, 0), Some(450));
    assert_eq!(display_retry_delay_ms(true, 1), Some(900));
    assert_eq!(display_retry_delay_ms(true, 2), None);
    assert_eq!(display_retry_delay_ms(true, u32::MAX), None);
}
