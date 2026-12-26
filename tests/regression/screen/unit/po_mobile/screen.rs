use super::*;
use crate::Change;
use po_client::server_access::agent::cloud_computer::Pace;
use po_client::cloud_access::account::{account_fixture, sign_in_fixture};
use std::sync::atomic::AtomicUsize;

struct NoopMobileEvents;
impl crate::MobileEvents for NoopMobileEvents {
    fn changed(&self, _change: Change) {}
}

struct RecordingScreenEvents {
    changed: AtomicUsize,
    frames: AtomicUsize,
}

impl RecordingScreenEvents {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            changed: AtomicUsize::new(0),
            frames: AtomicUsize::new(0),
        })
    }
}

impl ScreenEvents for RecordingScreenEvents {
    fn changed(&self) {
        self.changed.fetch_add(1, Ordering::SeqCst);
    }
    fn frame(&self) {
        self.frames.fetch_add(1, Ordering::SeqCst);
    }
}

fn make_screen(
    broker: Arc<po_client::cloud_access::account::Broker>,
    rgba: bool,
) -> (
    LiveScreen,
    Arc<RecordingScreenEvents>,
    async_channel::Receiver<ScreenCommand>,
) {
    let shared = Arc::new(Shared {
        deployment: std::sync::Mutex::new(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker,
        events: Arc::new(NoopMobileEvents),
        places: Mutex::new(crate::places::State::default()),
        files: Mutex::default(),
        agents: crate::agents::AgentsCore::new(Pace::FAST),
    });
    let events = RecordingScreenEvents::new();
    let (tx, rx) = async_channel::bounded::<ScreenCommand>(64);
    let inner = Arc::new(Inner {
        login: LoginScope::capture(&shared.broker).unwrap(),
        input_enabled: AtomicBool::new(false),
        personal: None,
        shared,
        computer_id: "comp-1".into(),
        rgba,
        events: events.clone(),
        state: Mutex::new(ScreenState::Opening {
            stage: String::new(),
        }),
        latest: Mutex::new(None),
        pending: AtomicBool::new(false),
        commands: Mutex::new(Some(tx)),
        cancel: Mutex::new(Cancellation::default()),
        run: Mutex::new(1),
        closed: AtomicBool::new(false),
    });
    (LiveScreen { inner }, events, rx)
}

#[test]
fn only_an_explicit_target_denial_reports_screen_off() {
    use po_client::cloud_access::account::Error;
    use po_client::server_access::screen::ScreenFailure;
    use super::personal::connection_failure;

    assert_eq!(connection_failure(ScreenFailure::Disabled), ScreenState::Off);
    for (error, detail) in [
        (ScreenFailure::Caller(Error::SecureStorage), "identity"),
        (ScreenFailure::Caller(Error::Http(403)), "register"),
        (ScreenFailure::Signaling(Error::Timeout), "relay"),
        (ScreenFailure::Signaling(Error::Expired), "sign-in"),
        (ScreenFailure::Busy, "busy"),
    ] {
        let ScreenState::Failed { message } = connection_failure(error) else {
            panic!("unexpected state for {error:?}");
        };
        assert!(message.contains(detail), "{message}");
    }
}

#[test]
fn open_requires_signed_in_account() {
    let (broker, _browser, _control) = sign_in_fixture();
    let shared = Arc::new(Shared {
        deployment: std::sync::Mutex::new(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker,
        events: Arc::new(NoopMobileEvents),
        places: Mutex::new(crate::places::State::default()),
        files: Mutex::default(),
        agents: crate::agents::AgentsCore::new(Pace::FAST),
    });
    let err = match open(&shared, "comp-1".into(), true, RecordingScreenEvents::new()) {
        Ok(_) => panic!("expected signed-out error"),
        Err(err) => err,
    };
    assert_eq!(err.to_string(), "Signed out.");
}

#[test]
fn take_frame_respects_bgra_and_rgba_and_resets_frame_notification() {
    let (broker, _browser) = account_fixture();

    // BGRA mode preserves raw channel order.
    let (bgra_screen, bgra_events, _rx) = make_screen(broker.clone(), false);
    assert_eq!(
        bgra_screen.state(),
        ScreenState::Opening {
            stage: String::new()
        }
    );
    assert!(bgra_screen.take_frame().is_none());

    let sink = Sink(bgra_screen.inner.clone(), 1);
    sink.publish(ScreenFrame {
        width: 2,
        height: 1,
        bgra: vec![0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff],
    });
    // Second publish before take_frame does not double-notify frame().
    sink.publish(ScreenFrame {
        width: 2,
        height: 1,
        bgra: vec![0x11, 0x22, 0x33, 0xff, 0x44, 0x55, 0x66, 0xff],
    });
    assert_eq!(
        bgra_screen.state(),
        ScreenState::Live {
            width: 2,
            height: 1
        }
    );
    assert_eq!(bgra_events.changed.load(Ordering::SeqCst), 1);
    assert_eq!(bgra_events.frames.load(Ordering::SeqCst), 1);

    let img = bgra_screen.take_frame().expect("bgra frame");
    assert_eq!((img.width, img.height), (2, 1));
    assert_eq!(
        img.pixels,
        vec![0x11, 0x22, 0x33, 0xff, 0x44, 0x55, 0x66, 0xff]
    );
    assert!(bgra_screen.take_frame().is_none());

    // After take_frame clears pending, a new publish notifies frame() again.
    sink.publish(ScreenFrame {
        width: 1,
        height: 1,
        bgra: vec![1, 2, 3, 255],
    });
    assert_eq!(bgra_events.frames.load(Ordering::SeqCst), 2);
    bgra_screen.leave();

    // RGBA mode swaps B and R bytes for every pixel.
    let (rgba_screen, _rgba_events, _rx2) = make_screen(broker, true);
    Sink(rgba_screen.inner.clone(), 1).publish(ScreenFrame {
        width: 1,
        height: 1,
        bgra: vec![0x10, 0x20, 0x30, 0xff],
    });
    let img = rgba_screen.take_frame().expect("rgba frame");
    assert_eq!(img.pixels, vec![0x30, 0x20, 0x10, 0xff]);
    rgba_screen.leave();
}

#[test]
fn input_commands_enqueue_pointer_key_press_type_text_and_stop_after_leave() {
    let (broker, _browser) = account_fixture();
    let (screen, _events, rx) = make_screen(broker, false);

    screen.inner.set(
        1,
        ScreenState::Live {
            width: 640,
            height: 480,
        },
    );
    assert!(screen.enable_input(true));
    screen.pointer(320, 240, 1);
    screen.key(true, 0x0041);
    screen.key(false, 0x0041);
    screen.press("Enter".into());
    screen.press("not-a-real-key".into());
    screen.type_text("A\n\t".into());

    let mut cmds = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        cmds.push(cmd);
    }
    assert_eq!(
        cmds,
        vec![
            ScreenCommand::Pointer {
                mask: 1,
                x: 320,
                y: 240
            },
            ScreenCommand::Key {
                down: true,
                keysym: 0x0041
            },
            ScreenCommand::Key {
                down: false,
                keysym: 0x0041
            },
            ScreenCommand::Key {
                down: true,
                keysym: 0xff0d
            },
            ScreenCommand::Key {
                down: false,
                keysym: 0xff0d
            },
            ScreenCommand::Key {
                down: true,
                keysym: keys::unicode_to_keysym('A')
            },
            ScreenCommand::Key {
                down: false,
                keysym: keys::unicode_to_keysym('A')
            },
            ScreenCommand::Key {
                down: true,
                keysym: 0xff0d
            },
            ScreenCommand::Key {
                down: false,
                keysym: 0xff0d
            },
            ScreenCommand::Key {
                down: true,
                keysym: 0xff09
            },
            ScreenCommand::Key {
                down: false,
                keysym: 0xff09
            },
        ]
    );

    // retry() cancels previous attempt and increments run counter while open.
    let prev_cancel = screen.inner.cancel.lock().unwrap().clone();
    screen.retry(false);
    assert!(prev_cancel.is_cancelled());
    assert_eq!(*screen.inner.run.lock().unwrap(), 2);

    // leave() cancels active attempt, clears commands, and blocks retry().
    let active_cancel = screen.inner.cancel.lock().unwrap().clone();
    screen.leave();
    assert!(active_cancel.is_cancelled());
    assert!(screen.inner.commands.lock().unwrap().is_none());
    screen.retry(true);
    assert_eq!(*screen.inner.run.lock().unwrap(), 2);
    screen.pointer(10, 10, 1);
    assert!(rx.try_recv().is_err());
}

#[test]
fn superseded_renderer_cannot_publish_into_a_new_screen_run() {
    let (broker, _browser) = account_fixture();
    let (screen, _, _rx) = make_screen(broker, false);
    let old = Sink(screen.inner.clone(), 1);
    assert!(screen.accepts_frame(1));
    assert!(screen.display_choices().is_empty());
    assert!(!screen.select_display("unlisted".into()));
    *screen.inner.run.lock().unwrap() = 2;
    assert!(!screen.accepts_frame(1));
    assert!(screen.accepts_frame(2));
    old.publish(ScreenFrame {
        width: 1,
        height: 1,
        bgra: vec![1, 2, 3, 255],
    });
    assert!(screen.take_frame().is_none());
    screen.inner.set(1, ScreenState::Unavailable);
    assert!(matches!(screen.state(), ScreenState::Opening { .. }));
    Sink(screen.inner.clone(), 2).publish(ScreenFrame {
        width: 1, height: 1, bgra: vec![1, 2, 3, 255],
    });
    assert!(matches!(screen.state(), ScreenState::Live { .. }));
    screen.leave();
    assert!(!screen.accepts_frame(2));
    assert!(screen.take_frame().is_none());
}

#[test]
fn mobile_picker_keeps_a_single_alternative_after_unplug_and_numbers_the_active_display() {
    let ids = ["screen:one".to_owned(), "screen:two".to_owned()];
    assert!(choices(&ids[..1], Some("screen:one")).is_empty());
    let options = choices(&ids, Some("screen:two"));
    assert_eq!(options[0].number, 1);
    assert!(!options[0].selected);
    assert_eq!(options[1].number, 2);
    assert!(options[1].selected);
    assert_eq!(choices(&ids[..1], Some("screen:two")), &options[..1]);
}

#[test]
fn same_user_relogin_invalidates_the_cloud_screen_before_the_ui_notification() {
    let (broker, _browser) = account_fixture();
    let (screen, _, rx) = make_screen(broker.clone(), false);
    let sink = Sink(screen.inner.clone(), 1);
    let frame = ScreenFrame {
        width: 1,
        height: 1,
        bgra: vec![0, 0, 0, 255],
    };
    sink.publish(frame.clone());
    assert!(screen.enable_input(true));
    po_client::cloud_access::account::sign_in_again(&broker, "alice");
    screen.key(true, 65);
    assert!(rx.try_recv().is_err());
    assert!(!screen.accepts_frame(1));
    assert!(screen.take_frame().is_none());
    sink.publish(frame);
    assert!(screen.take_frame().is_none());
    assert!(!screen.can_control());
    assert_eq!(screen.state(), ScreenState::Unavailable);
    screen.retry(false);
    assert_eq!(*screen.inner.run.lock().unwrap(), 1);
}

#[test]
fn cloud_input_requires_an_explicit_live_takeover_and_stops_on_release() {
    let (broker, _browser) = account_fixture();
    let (screen, _, rx) = make_screen(broker, false);
    assert!(!screen.enable_input(true));
    screen.inner.set(
        1,
        ScreenState::Live {
            width: 2,
            height: 2,
        },
    );
    screen.key(true, 65);
    assert!(rx.try_recv().is_err());
    assert!(screen.enable_input(true));
    screen.key(true, 65);
    assert_eq!(
        rx.try_recv().unwrap(),
        ScreenCommand::Key {
            down: true,
            keysym: 65
        }
    );
    assert!(screen.enable_input(false));
    screen.key(true, 66);
    assert!(rx.try_recv().is_err());
}
