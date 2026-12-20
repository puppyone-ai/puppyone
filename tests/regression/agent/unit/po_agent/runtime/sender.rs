use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn owner_channel_access_requires_two_live_matching_endpoints() {
    let channel = |id, peer| Sender::channel(id, Rc::new(|_| {}), Some(peer));
    let local = channel(1, 2);
    let remote = channel(2, 1);
    assert!(local.is_owner_peer(&remote));
    assert!(remote.is_owner_peer(&local));
    assert!(!local.is_owner_peer(&Sender::new_typed(2, Rc::new(|_| {}))));
    assert!(!local.is_owner_peer(&channel(2, 3)));
    assert!(!channel(3, 1).is_owner_peer(&local));
    remote.destroy();
    assert!(!local.is_owner_peer(&remote));
    assert!(!remote.is_owner_peer(&local));
}

#[test]
fn typed_sender_delivers_validated_frames_directly_and_stops_after_destroy() {
    let delivered = Rc::new(RefCell::new(Vec::new()));
    let sink = delivered.clone();
    let sender = Sender::new_typed(7, Rc::new(move |frame| sink.borrow_mut().push(frame)));
    sender.send_validated_frame(
            json!({ "type": "resync-required", "subscriptionId": "sub-1", "streamId": "s-1", "revision": 3 }),
            |_| SessionFrame::ResyncRequired {
                subscription_id: "sub-1".into(),
                stream_id: "s-1".into(),
                revision: 3,
            },
        );
    assert_eq!(
        *delivered.borrow(),
        [SessionFrame::ResyncRequired {
            subscription_id: "sub-1".into(),
            stream_id: "s-1".into(),
            revision: 3,
        }]
    );
    sender.destroy();
    sender.send_validated_frame(json!({}), |_| SessionFrame::ResyncRequired {
        subscription_id: "sub-2".into(),
        stream_id: "s-1".into(),
        revision: 4,
    });
    assert_eq!(delivered.borrow().len(), 1);
}
