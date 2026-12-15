use super::{
    CloudScreen, PreferencesStore, StreamPhase,
    transport::{FramePayload, FrameSlot, ScreenFrame},
};
use gpui::{AppContext, TestAppContext};

#[gpui::test]
fn one_valid_frame_finishes_connecting_without_a_transport_callback(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        CloudScreen::new(preferences, window, cx)
    });
    view.update(cx, |screen, cx| {
        screen.phase = StreamPhase::Connecting;
        screen.present_payload(
            FramePayload::Cpu(ScreenFrame {
                width: 1,
                height: 1,
                bgra: Vec::new(),
            }),
            cx,
        );
        assert_eq!(screen.phase, StreamPhase::Connecting);
        assert!(screen.surface.is_none());

        let (slot, wake) = FrameSlot::pair();
        slot.publish(ScreenFrame {
            width: 1,
            height: 1,
            bgra: vec![0, 0, 0, 255],
        });
        wake.try_recv().unwrap();
        screen.present_payload(slot.take().unwrap(), cx);
        assert_eq!(screen.phase, StreamPhase::Connected);
        assert_eq!(screen.last_frame_dims, Some((1, 1)));
    });
}
