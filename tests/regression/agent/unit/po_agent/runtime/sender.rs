use super::*;
use core::prelude::v1::test;
use serde_json::json;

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
