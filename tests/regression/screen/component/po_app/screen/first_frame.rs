use super::{MachineScreen, PreferencesStore, StreamPhase};
use crate::platform::screen::{FramePayload, FrameSlot};
use po_client::server_access::screen::stream::ScreenFrame;
use po_client::cloud_access::account::{Broker, Status, model::Binding};
use crate::features::cloud::account;
use gpui::{AppContext, TestAppContext};
use std::sync::Arc;

pub(super) async fn wait_for_account(cx: &mut TestAppContext, expected: Status) {
    let account = cx.read(account::account).expect("screen account installed");
    cx.condition(&account, |state, _| {
        state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.status == expected)
    })
    .await;
}

pub(super) async fn install_screen_account(cx: &mut TestAppContext) -> (Arc<Broker>, Binding) {
    // Restore and sign-out publish from OS threads. Let GPUI process each
    // transition on this test's executor before the window or test goes away.
    cx.executor().allow_parking();
    let (broker, browser) = po_client::cloud_access::account::account_fixture();
    cx.update(|cx| account::install_fixture(broker, browser, cx));
    wait_for_account(cx, Status::Authenticated).await;
    cx.read(account::broker_and_binding)
        .expect("signed-in screen account")
}

#[gpui::test]
fn one_valid_frame_finishes_connecting_without_a_transport_callback(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        MachineScreen::new(preferences, window, cx)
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
async fn takeover_requires_a_live_authorized_target_and_respects_reduced_motion(
    cx: &mut TestAppContext,
) {
    use super::ScreenCommand;
    use po_client::application::screen::ScreenCapabilities;
    let (_, binding) = install_screen_account(cx).await;
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        MachineScreen::new(preferences, window, cx)
    });
    view.update_in(cx, |s, window, cx| {
        s.bind_personal_account(Some(("test".into(), binding)), cx);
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
        assert!(!s.interactive && rx.is_empty());
        s.capabilities = Some(ScreenCapabilities {
            control: true,
            ..Default::default()
        });
        s.display_sleeping = true;
        s.take_control(window, cx);
        assert!(!s.interactive && rx.is_empty());
        s.display_sleeping = false;
        let generation = s.generation;
        let image = frame_id(s);
        for reduced in [false, true] {
            cx.set_reduce_motion(reduced);
            s.take_control(window, cx);
            assert!(s.is_interactive(cx));
            assert_eq!(frame_id(s), image);
            assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(true))));
            s.take_control(window, cx);
            assert!(rx.is_empty());
            s.release_control(cx);
            assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(false))));
            assert_eq!(s.generation, generation);
            assert_eq!(frame_id(s), image);
        }
        rx.close();
        s.take_control(window, cx);
        assert!(!s.interactive);
    });
}

fn frame_id(s: &MachineScreen) -> *const gpui::RenderImage {
    match s.surface.as_ref().unwrap() {
        super::ScreenSurface::Cpu { image, .. } => std::sync::Arc::as_ptr(image),
        #[cfg(target_os = "macos")]
        _ => panic!("expected a CPU fixture"),
    }
}

#[gpui::test]
async fn reconnect_holds_one_read_only_picture_until_a_valid_frame_and_never_transfers_control(
    cx: &mut TestAppContext,
) {
    use super::{Glance, ScreenCommand};
    use po_client::application::screen::{DisplayInfo, ScreenCapabilities};
    let (broker, binding) = install_screen_account(cx).await;
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        MachineScreen::new(preferences, window, cx)
    });
    view.update_in(cx, |s, window, cx| {
        let frame = |bgra| {
            FramePayload::Cpu(ScreenFrame {
                width: 1,
                height: 1,
                bgra,
            })
        };
        let caps = ScreenCapabilities {
            control: true,
            displays: ["internal", "external"]
                .map(|id| DisplayInfo { id: id.into() })
                .to_vec(),
        };
        s.bind_personal_account(Some(("test".into(), binding)), cx);
        let key = s.bound_machine().unwrap();
        s.shown = true;
        s.display_id = Some("internal".into());
        s.capabilities = Some(caps.clone());
        s.phase = StreamPhase::Connecting;
        let (tx, rx) = async_channel::bounded(8);
        s.command_tx = Some(tx);
        s.present_payload(frame(vec![1, 2, 3, 255]), cx);
        let image = frame_id(s);
        s.take_control(window, cx);
        assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(true))));
        s.input.buttons = 1;
        s.input.held_keys.push(("a".into(), 97));
        s.begin_reconnect(cx);
        assert!(matches!(
            rx.try_recv(),
            Ok(ScreenCommand::Key { down: false, .. })
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(ScreenCommand::Pointer { mask: 0, .. })
        ));
        assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Control(false))));
        assert!(rx.is_closed() && s.capabilities.is_none() && !s.interactive);
        assert!(!s.live(cx) && !s.has_live_frame());
        assert!(matches!(s.glance(&key, 0., cx), Glance::Connecting(_)));
        assert!(s.preview_picture(0., cx).is_none());
        assert_eq!(frame_id(s), image);
        s.copy_screenshot(cx);
        assert!(!s.screenshot_copied);
        let (tx, rx) = async_channel::bounded(8);
        s.command_tx = Some(tx);
        s.capabilities = Some(caps.clone());
        s.present_payload(frame(Vec::new()), cx);
        s.take_control(window, cx);
        assert!(!s.interactive && rx.is_empty() && !s.live(cx));
        assert_eq!(frame_id(s), image);
        s.present_payload(frame(vec![0, 0, 0, 255]), cx);
        assert_ne!(frame_id(s), image);
        assert!(s.live(cx) && !s.interactive && rx.is_empty());
        s.close(cx);
        assert!(matches!(s.glance(&key, 0., cx), Glance::Last(..)));
        s.phase = StreamPhase::Connecting;
        assert!(s.display_surface(cx).is_some() && !s.live(cx));
        s.capabilities = Some(caps);
        s.select_display("external", cx);
        assert!(s.surface.is_none() && !s.seen.contains_key(&key));
        s.phase = StreamPhase::Connecting;
        assert!(s.display_surface(cx).is_none());
        s.present_payload(frame(vec![1, 2, 3, 255]), cx);
        s.begin_reconnect(cx);
        broker.sign_out();
        assert!(s.display_surface(cx).is_none());
        s.forget_home_account(cx);
        assert!(s.surface.is_none() && s.seen.is_empty());
    });
    wait_for_account(cx, Status::SignedOut).await;
    assert!(cx.read(account::broker_and_binding).is_none());
}

#[gpui::test]
fn machine_screen_preserves_same_machine_and_drops_old_frame_on_machine_or_account_change(
    cx: &mut TestAppContext,
) {
    use po_client::cloud_access::account::{Cancellation, model::Environment};
    let (view, cx) = cx.add_window_view(|window, cx| {
        let preferences = cx.new(|cx| PreferencesStore::controlled(cx).0);
        MachineScreen::new(preferences, window, cx)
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
