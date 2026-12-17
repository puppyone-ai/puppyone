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

#[gpui::test]
fn takeover_requires_a_live_authorized_target_and_respects_reduced_motion(cx: &mut TestAppContext) {
    use super::ScreenCommand;
    use crate::cloud::auth::model::{Binding, Environment};
    use crate::workspace::screen::ScreenCapabilities;
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        CloudScreen::new(preferences, window, cx)
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    view.update_in(cx, |s, window, cx| {
        s.bind_personal_account(
            Some((
                "test".into(),
                Binding {
                    environment: Environment::new(
                        "http://127.0.0.1:8000/api/v1",
                        "http://127.0.0.1:3000",
                    )
                    .unwrap(),
                    user: "test".into(),
                    instance: Default::default(),
                    epoch: 1,
                },
            )),
            cx,
        );
        s.shown = true;
        let (tx, rx) = async_channel::bounded(4);
        s.command_tx = Some(tx);
        s.phase = StreamPhase::Connecting;
        s.present_payload(
            FramePayload::Cpu(ScreenFrame {
                width: 1,
                height: 1,
                bgra: vec![0, 0, 0, 255],
            }),
            cx,
        );
        s.take_control(window, cx);
        assert!(!s.interactive && s.control_reveal.is_none() && rx.is_empty());
        s.capabilities = Some(ScreenCapabilities {
            control: true,
            ..Default::default()
        });
        s.display_sleeping = true;
        s.take_control(window, cx);
        assert!(!s.interactive && rx.is_empty());
        s.display_sleeping = false;
        s.take_control_at((0.15, 0.8), window, cx);
        assert!(s.interactive && s.control_reveal.is_none());
        assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(true))));
        s.take_control(window, cx);
        assert!(rx.is_empty());
        s.release_control(cx);
        assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(false))));
        rx.close();
        s.take_control(window, cx);
        assert!(!s.interactive && s.control_reveal.is_none());
    });
}

#[gpui::test]
fn machine_screen_preserves_same_machine_and_drops_old_frame_on_machine_or_account_change(
    cx: &mut TestAppContext,
) {
    use crate::cloud::auth::{
        Cancellation,
        model::{Binding, Environment},
    };
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        CloudScreen::new(preferences, window, cx)
    });
    view.update(cx, |s, cx| {
        let mut binding = Binding {
            environment: Environment::new("http://127.0.0.1:8000/api/v1", "http://127.0.0.1:3000")
                .unwrap(),
            user: "one".into(),
            instance: Default::default(),
            epoch: 4,
        };
        let machine = Some(("one".into(), binding.clone()));
        s.bind_personal_account(machine.clone(), cx);
        assert!(s.entry_available(cx) && !s.can_control());
        let generation = s.generation;
        let cancel = Cancellation::default();
        s.stream_cancel = Some(cancel.clone());
        s.shown = true;
        s.phase = StreamPhase::Connecting;
        s.present_payload(
            FramePayload::Cpu(ScreenFrame {
                width: 16,
                height: 16,
                bgra: vec![1; 16 * 16 * 4],
            }),
            cx,
        );
        assert!(s.surface.is_some());
        s.bind_personal_account(machine, cx);
        assert_eq!(generation, s.generation);
        assert!(s.surface.is_some() && cancel.check().is_ok());
        s.bind_personal_account(Some(("two".into(), binding.clone())), cx);
        assert_ne!(generation, s.generation);
        assert!(s.surface.is_none() && cancel.check().is_err());
        let next = s.generation;
        binding.epoch += 1;
        s.bind_personal_account(Some(("two".into(), binding)), cx);
        assert_ne!(next, s.generation);
        assert!(!s.interactive && !s.shown && s.capabilities.is_none());
    });
}
