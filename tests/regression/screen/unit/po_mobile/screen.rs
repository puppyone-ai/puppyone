use super::*;
use crate::Change;
use po_client::application::computers::cloud::Pace;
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
        personal_connections: std::sync::Mutex::default(),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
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
    let target = shared.places().admit_fixture("comp-1");
    let project = shared.places().project_lease("comp-1").unwrap();
    let inner = Arc::new(Inner {
        project,
        login: LoginScope::capture(&shared.broker).unwrap(),
        input_enabled: AtomicBool::new(false),
        personal: None,
        shared,
        target,
        rgba,
        events: events.clone(),
        state: Mutex::new(ScreenState::Opening {
            stage: String::new(),
        }),
        latest: Mutex::new(None),
        output: None,
        commands: Mutex::new(Some(tx)),
        cancel: Mutex::new(Cancellation::default()),
        run: Mutex::new(1),
        closed: AtomicBool::new(false),
    });
    (LiveScreen { inner }, events, rx)
}

#[test]
fn only_an_explicit_target_denial_reports_screen_off() {
    use super::personal::connection_failure;
    use po_client::application::screen::ScreenFailure;
    use po_client::cloud_access::account::Error;

    assert_eq!(
        connection_failure(ScreenFailure::Disabled),
        ScreenState::Off
    );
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
        personal_connections: std::sync::Mutex::default(),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker,
        events: Arc::new(NoopMobileEvents),
        places: Mutex::new(crate::places::State::default()),
        files: Mutex::default(),
        agents: crate::agents::AgentsCore::new(Pace::FAST),
    });
    let err = match open(
        &shared,
        crate::MachineTarget::cloud("comp-1".into(), "old"),
        true,
        RecordingScreenEvents::new(),
        None,
    ) {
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
    assert_eq!(screen.control_state(), ScreenControl::Available);
    assert!(screen.enable_input(true));
    assert_eq!(screen.control_state(), ScreenControl::Enabled);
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
        width: 1,
        height: 1,
        bgra: vec![1, 2, 3, 255],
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
fn withdrawing_one_project_retires_queued_frames_and_stops_input_until_a_new_takeover() {
    let (broker, _browser) = account_fixture();
    let (screen, _, rx) = make_screen(broker, false);
    let sink = Sink(screen.inner.clone(), 1);
    let frame = ScreenFrame { width: 1, height: 1, bgra: vec![0, 0, 0, 255] };
    sink.publish(frame.clone());
    assert_eq!(screen.control_state(), ScreenControl::Available);
    assert!(screen.enable_input(true));
    assert_eq!(screen.control_state(), ScreenControl::Enabled);
    crate::places::clear(&screen.inner.shared);
    screen.key(true, 65);
    assert!(rx.try_recv().is_err());
    assert!(!screen.accepts_frame(1));
    assert!(screen.take_frame().is_none());
    sink.publish(frame);
    assert!(screen.take_frame().is_none());
    assert_eq!(screen.control_state(), ScreenControl::Unavailable);
    assert_eq!(screen.state(), ScreenState::Unavailable);
    assert!(!screen.enable_input(true));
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
    assert_eq!(screen.control_state(), ScreenControl::Available);
    assert!(screen.enable_input(true));
    assert_eq!(screen.control_state(), ScreenControl::Enabled);
    po_client::cloud_access::account::sign_in_again(&broker, "alice");
    screen.key(true, 65);
    assert!(rx.try_recv().is_err());
    assert!(!screen.accepts_frame(1));
    assert!(screen.take_frame().is_none());
    sink.publish(frame);
    assert!(screen.take_frame().is_none());
    assert_eq!(screen.control_state(), ScreenControl::Unavailable);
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
    assert_eq!(screen.control_state(), ScreenControl::Available);
    assert!(screen.enable_input(true));
    assert_eq!(screen.control_state(), ScreenControl::Enabled);
    screen.key(true, 65);
    assert_eq!(
        rx.try_recv().unwrap(),
        ScreenCommand::Key {
            down: true,
            keysym: 65
        }
    );
    assert!(screen.enable_input(false));
    assert_eq!(screen.control_state(), ScreenControl::Available);
    screen.key(true, 66);
    assert!(rx.try_recv().is_err());
}

struct RecordingVideo(Mutex<Vec<u64>>);
impl VideoOutput for RecordingVideo {
    fn decode(&self, _data: Vec<u8>, generation: u64) -> Option<VideoSize> {
        self.0.lock().unwrap().push(generation);
        Some(VideoSize {
            width: 1024,
            height: 768,
        })
    }
}

#[test]
fn cloud_video_and_rfb_share_one_generation_and_reauthorize_input_after_fallback() {
    use po_client::server_access::screen::stream::H264Decoder;
    let (broker, _browser) = account_fixture();
    let (mut screen, events, rx) = make_screen(broker, true);
    let output = Arc::new(RecordingVideo(Mutex::new(Vec::new())));
    Arc::get_mut(&mut screen.inner).unwrap().output = Some(output.clone());
    let mut video = video::Video(screen.inner.clone(), 1);
    assert!(!screen.enable_input(true));
    assert!(video.decode_annex_b(&[0, 0, 0, 1, 0x65]));
    assert_eq!(
        screen.state(),
        ScreenState::Live {
            width: 1024,
            height: 768
        }
    );
    assert_eq!(
        events.frames.load(Ordering::SeqCst),
        0,
        "no duplicate raw callback"
    );
    assert_eq!(screen.control_state(), ScreenControl::Available);
    assert!(screen.enable_input(true));
    assert_eq!(screen.control_state(), ScreenControl::Enabled);
    screen.key(true, 65);
    assert!(matches!(rx.try_recv(), Ok(ScreenCommand::Key { .. })));
    assert_eq!(screen.inner.retire(1), Some((2, true)));
    assert!(!screen.accepts_frame(1));
    assert_eq!(screen.control_state(), ScreenControl::Unavailable);
    assert!(rx.is_closed());

    let (tx, next) = async_channel::bounded(4);
    screen.inner.set(
        2,
        ScreenState::Opening {
            stage: String::new(),
        },
    );
    *screen.inner.commands.lock().unwrap() = Some(tx);
    assert!(!video.decode_annex_b(&[0, 0, 0, 1, 0x41]));
    assert_eq!(&*output.0.lock().unwrap(), &[1]);
    assert!(
        screen.inner.retire(1).is_none(),
        "late failure cannot retire the new run"
    );
    Sink(screen.inner.clone(), 2).publish(ScreenFrame {
        width: 1,
        height: 1,
        bgra: vec![1, 2, 3, 255],
    });
    let frame = screen.take_frame().unwrap();
    assert_eq!(frame.generation, 2);
    assert_eq!(frame.pixels, [3, 2, 1, 255]);
    assert!(screen.accepts_frame(frame.generation));
    // UI may only observe this live state, skipping Opening entirely.
    assert_eq!(screen.control_state(), ScreenControl::Available);
    screen.key(true, 66);
    assert!(
        next.try_recv().is_err(),
        "retired input cannot cross the transport switch"
    );
    assert_eq!(screen.control_state(), ScreenControl::Available);
    assert!(screen.enable_input(true));
    assert_eq!(screen.control_state(), ScreenControl::Enabled);
    screen.key(true, 67);
    assert_eq!(
        next.try_recv().unwrap(),
        ScreenCommand::Key {
            down: true,
            keysym: 67
        }
    );
    assert_eq!(screen.inner.retire(2), Some((3, true)));
    assert!(!screen.accepts_frame(frame.generation));
}

#[test]
fn no_decoder_cannot_make_a_personal_screen_use_a_cloud_ticket() {
    let (broker, _browser) = account_fixture();
    let (screen, events, _rx) = make_screen(broker, true);
    let shared = &screen.inner.shared;
    assert!(matches!(
        open(
            shared,
            crate::MachineTarget::personal("registered", "old"),
            true,
            events.clone(),
            None
        ),
        Err(MobileError::Configuration)
    ));
    let mut flags = shared.capabilities();
    flags.cloud_screen = false;
    flags.screen_relay = false;
    shared.deployment.set_fixture(flags);
    for target in [
        crate::MachineTarget::cloud("project".into(), "example"),
        crate::MachineTarget::personal("registered", "example"),
    ] {
        let result = open(
            shared,
            target,
            true,
            events.clone(),
            Some(Arc::new(RecordingVideo(Mutex::default()))),
        );
        assert!(
            matches!(result, Err(MobileError::Failed { reason }) if reason.contains("disabled"))
        );
    }
}

#[test]
fn cloud_player_tries_video_first_and_falls_back_with_new_admission_only_if_supported() {
    use po_client::cloud_access::account::{self, ScreenSocket, responding_screen_account_fixture};
    use serde_json::json;

    for decoder in [true, false] {
        let issued = Arc::new(AtomicUsize::new(0));
        let issued_in_api = issued.clone();
        let (relay, remote) = async_channel::bounded(1);
        let (broker, _events) = responding_screen_account_fixture(
            Arc::new(move |req| {
                if req.path.ends_with("/workbench") {
                    return Ok(json!({"workspace":{"sandbox":{}}}));
                }
                assert_eq!(req.path, "/projects/proj-1/workbench/screen/session");
                let ticket = issued_in_api.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(json!({
                    "ticket": format!("admission-{ticket}"),
                    "protocol": "puppyone.screen.v1",
                    "ticket_protocol_prefix": "puppyone.screen.ticket.",
                    "transport": "vnc",
                    "transports": ["webrtc", "vnc"],
                    "signal_protocol": "puppyone.screen.signal.v1",
                    "ice_servers": [{"urls":"turn:relay.example.test"}],
                }))
            }),
            Arc::new(move |url, protocols| {
                if url.path().ends_with("/signal") {
                    assert!(decoder);
                    assert_eq!(protocols.1, "puppyone.screen.ticket.admission-1");
                    return Err(account::Error::Unavailable);
                }
                assert!(url.path().ends_with("/stream"));
                let expected = if decoder { 2 } else { 1 };
                assert_eq!(
                    protocols.1,
                    format!("puppyone.screen.ticket.admission-{expected}")
                );
                let (client, server) = ScreenSocket::pair();
                assert!(relay.try_send(server).is_ok());
                Ok(client)
            }),
        );
        let cancel = Cancellation::default();
        use po_client::application::computers::cloud::project::{CloudProject, ScreenLookup};
        let target = CloudProject::new(
            broker.clone(),
            broker.signed_in_binding().unwrap(),
            "proj-1".into(),
            cancel.clone(),
        )
        .screen(ScreenLookup::Inspect)
        .unwrap();
        let (mut screen, changed, _rx) = make_screen(broker, true);
        if decoder {
            Arc::get_mut(&mut screen.inner).unwrap().output =
                Some(Arc::new(RecordingVideo(Mutex::default())));
        }
        let active = screen.inner.clone();
        crate::runtime::get().block_on(async {
            let stop = cancel.clone();
            let player = tokio::spawn(async move {
                playback::stream(&active, 1, ScreenTarget::cloud(target), stop).await;
            });
            tokio::time::timeout(Duration::from_secs(5), async {
                let server = remote.recv().await.unwrap();
                let mut wire = b"RFB 003.008\n".to_vec();
                wire.extend([1, 1, 0, 0, 0, 0, 0, 1, 0, 1]);
                wire.extend([0; 20]);
                wire.extend([
                    0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 78, 80, 88, 0,
                ]);
                server.send(wire).await.unwrap();
                while changed.frames.load(Ordering::SeqCst) == 0 {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                let frame = screen.take_frame().unwrap();
                assert_eq!(frame.pixels, [88, 80, 78, 255]);
                assert_eq!(issued.load(Ordering::SeqCst), if decoder { 2 } else { 1 });
                assert!(screen.accepts_frame(frame.generation));
                screen.leave();
                cancel.cancel();
                player.await.unwrap();
                assert!(!screen.accepts_frame(frame.generation));
            })
            .await
            .expect("the admitted raw desktop should send one pixel");
        });
    }
}
