use super::{
    CloudScreenPlan::{self, Rfb, WebRtc},
    ScreenRecovery,
};
use serde_json::json;

#[test]
fn the_ticket_and_decoder_must_offer_the_same_transport() {
    let mut offer = json!({
        "ticket_protocol_prefix": "puppyone.screen.ticket.",
        "protocol": "puppyone.screen.v1",
        "transport": "vnc"
    });
    assert_eq!(CloudScreenPlan::choose(&offer, true), Some(Rfb));
    offer["transports"] = json!(["webrtc", "vnc"]);
    offer["signal_protocol"] = json!("puppyone.screen.signal.v1");
    assert_eq!(
        CloudScreenPlan::choose(&offer, true),
        Some(WebRtc { allow_rfb: true })
    );
    assert_eq!(CloudScreenPlan::choose(&offer, false), Some(Rfb));
    offer["transports"] = json!(["webrtc"]);
    assert_eq!(
        CloudScreenPlan::choose(&offer, true),
        Some(WebRtc { allow_rfb: false })
    );
    assert_eq!(CloudScreenPlan::choose(&offer, false), None);
    offer["transports"] = json!("vnc");
    assert_eq!(CloudScreenPlan::choose(&offer, true), None);
    offer["transports"] = json!(["vnc"]);
    offer["ticket_protocol_prefix"] = json!("bogus.");
    assert_eq!(CloudScreenPlan::choose(&offer, true), None);
}

#[test]
fn no_first_frame_has_one_immediate_fallback_then_three_bounded_retries() {
    let mut state = ScreenRecovery::default();
    let dual = Some(WebRtc { allow_rfb: true });
    assert!(state.prefer_webrtc());
    assert_eq!(state.after_loss(false, dual), Some(0));
    assert!(!state.prefer_webrtc());
    assert_eq!(state.after_loss(false, Some(Rfb)), Some(1));
    assert_eq!(state.after_loss(false, None), Some(2));
    assert_eq!(state.after_loss(false, Some(Rfb)), Some(3));
    assert_eq!(state.after_loss(false, Some(Rfb)), None);
    assert!(!state.prefer_webrtc());
    assert_eq!(state.after_loss(true, Some(Rfb)), Some(1));
    assert!(state.prefer_webrtc());
    assert_eq!(state.after_loss(true, dual), Some(1));
    assert!(state.prefer_webrtc());
}

#[test]
fn personal_local_and_video_only_sessions_cannot_fall_back_to_rfb() {
    for plan in [None, Some(WebRtc { allow_rfb: false })] {
        let mut state = ScreenRecovery::default();
        for attempt in 1..=3 {
            assert_eq!(state.after_loss(false, plan), Some(attempt));
            assert!(state.prefer_webrtc());
        }
        assert_eq!(state.after_loss(false, plan), None);
    }
}
