//! One computer's live screen, as desktop's Cloud Computer Screen streams it:
//! the computer's files open first (its workspace carries the screen), the
//! sandbox says whether a screen exists, then a ticketed VNC stream runs
//! core's RFB client with desktop's three reconnects. The phone draws the
//! frames it is handed and sends input only while the user has taken over.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use po_client::features::cloud::wake_policy::{
    ComputePlaneSnapshot, ComputeSurface, WakeReason, decide_wake,
};
use po_workspace::cloud::auth::Cancellation;
use po_workspace::workspace::cloud::sandbox::{
    CLOUD_SCREEN_RECONNECTS, SandboxError, SandboxTarget, ScreenAvailability, ScreenConnectError,
};
use po_workspace::workspace::cloud::screen::{FrameSink, ScreenCommand, ScreenFrame, keys, rfb};

use crate::files::{self, FilesState};
use crate::{MobileError, Shared};

/// The display size desktop asks for (`motion::DESKTOP`).
const DESKTOP: (u16, u16) = (1024, 768);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum ScreenState {
    /// The computer's files are opening (`stage`: desktop's line), or the
    /// stream is connecting (`stage` empty).
    Opening { stage: String },
    Live { width: u32, height: u32 },
    Asleep,
    /// The plan does not include a screen.
    PlanRequired,
    /// The computer has no desktop installed (`pending`: it is being added).
    NoDesktop { pending: bool },
    /// Its owner turned the screen off.
    Off,
    Unavailable,
    Failed { message: String },
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ScreenImage {
    pub width: u32,
    pub height: u32,
    /// Four bytes per pixel, rows top to bottom: `[R, G, B, 0xff]` when the
    /// screen was opened with `rgba`, else `[B, G, R, 0xff]`.
    pub pixels: Vec<u8>,
}

/// The app's listener; called on a background thread.
#[uniffi::export(with_foreign)]
pub trait ScreenEvents: Send + Sync {
    /// The state changed: read [`LiveScreen::state`].
    fn changed(&self);
    /// A new picture is waiting: take it with [`LiveScreen::take_frame`].
    /// Not called again until it is taken.
    fn frame(&self);
}

struct Inner {
    shared: Arc<Shared>,
    computer_id: String,
    rgba: bool,
    events: Arc<dyn ScreenEvents>,
    state: Mutex<ScreenState>,
    latest: Mutex<Option<ScreenFrame>>,
    pending: AtomicBool,
    commands: Mutex<Option<async_channel::Sender<ScreenCommand>>>,
    cancel: Mutex<Cancellation>,
    run: Mutex<u64>,
    closed: AtomicBool,
}

impl Inner {
    fn set(&self, next: ScreenState) {
        let mut state = self.state.lock().unwrap();
        if *state != next {
            *state = next;
            drop(state);
            self.events.changed();
        }
    }
    fn send(&self, command: ScreenCommand) {
        if let Some(tx) = self.commands.lock().unwrap().as_ref() {
            let _ = tx.try_send(command);
        }
    }
    fn current(&self, run: u64) -> bool {
        !self.closed.load(Ordering::Acquire) && *self.run.lock().unwrap() == run
    }
}

struct Sink(Arc<Inner>);
impl FrameSink for Sink {
    fn publish(&self, frame: ScreenFrame) {
        let (width, height) = (frame.width, frame.height);
        *self.0.latest.lock().unwrap() = Some(frame);
        self.0.set(ScreenState::Live { width, height });
        if !self.0.pending.swap(true, Ordering::AcqRel) {
            self.0.events.frame();
        }
    }
}

#[derive(uniffi::Object)]
pub struct LiveScreen {
    inner: Arc<Inner>,
}

pub(crate) fn open(shared: &Arc<Shared>, computer_id: String, rgba: bool, events: Arc<dyn ScreenEvents>) -> Result<Arc<LiveScreen>, MobileError> {
    if shared.broker.signed_in_binding().is_none() {
        return Err(MobileError::Failed { reason: "Signed out.".into() });
    }
    let inner = Arc::new(Inner {
        shared: shared.clone(),
        computer_id,
        rgba,
        events,
        state: Mutex::new(ScreenState::Opening { stage: String::new() }),
        latest: Mutex::new(None),
        pending: AtomicBool::new(false),
        commands: Mutex::new(None),
        cancel: Mutex::new(Cancellation::default()),
        run: Mutex::new(0),
        closed: AtomicBool::new(false),
    });
    start(&inner, ComputeSurface::Screen.wake_reason(), false);
    Ok(Arc::new(LiveScreen { inner }))
}

/// (Re)starts the stream; `reopen` reopens the computer's files when its
/// sandbox went to sleep while the workspace handle stayed cached.
fn start(inner: &Arc<Inner>, reason: Option<WakeReason>, reopen: bool) {
    let run = {
        let mut run = inner.run.lock().unwrap();
        *run += 1;
        *run
    };
    let cancel = Cancellation::default();
    std::mem::replace(&mut *inner.cancel.lock().unwrap(), cancel.clone()).cancel();
    *inner.commands.lock().unwrap() = None;
    inner.set(ScreenState::Opening { stage: String::new() });
    let inner = inner.clone();
    crate::runtime::get().spawn(async move {
        if let Some(target) = workspace_target(&inner, run, reason, reopen).await {
            stream(&inner, run, target, cancel).await;
        }
    });
}

/// Waits for the computer's files to open and returns its screen target.
async fn workspace_target(
    inner: &Arc<Inner>,
    run: u64,
    reason: Option<WakeReason>,
    reopen: bool,
) -> Option<SandboxTarget> {
    let id = inner.computer_id.clone();
    files::open(&inner.shared, id.clone(), reason, reopen);
    loop {
        if !inner.current(run) {
            return None;
        }
        match files::state(&inner.shared, &id) {
            FilesState::Ready => break,
            FilesState::Failed { message } => {
                inner.set(ScreenState::Failed { message });
                return None;
            }
            FilesState::Opening { stage } => inner.set(ScreenState::Opening { stage }),
            FilesState::Closed => {
                if !decide_wake(reason, ComputePlaneSnapshot::default()).wakes_compute() {
                    inner.set(ScreenState::Asleep);
                    return None;
                }
                files::open(&inner.shared, id.clone(), reason, false);
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let target = files::workspace_handle(&inner.shared, &id).and_then(|w| w.sandbox_target());
    if target.is_none() {
        inner.set(ScreenState::Unavailable);
    }
    target
}

async fn stream(inner: &Arc<Inner>, run: u64, target: SandboxTarget, cancel: Cancellation) {
    // What the computer offers, read fresh as desktop does on open.
    let check = target.clone();
    let check_cancel = cancel.clone();
    let sandbox = match blocking(move || check.refresh(&check_cancel)).await {
        Ok(sandbox) => sandbox,
        Err(SandboxError::PlanRequired) => return inner.set(ScreenState::PlanRequired),
        Err(_) => target.sandbox(),
    };
    match sandbox.availability() {
        ScreenAvailability::Stream { .. } | ScreenAvailability::Preview => {}
        ScreenAvailability::PlanRequired => return inner.set(ScreenState::PlanRequired),
        ScreenAvailability::Install { pending } => return inner.set(ScreenState::NoDesktop { pending }),
        ScreenAvailability::StreamOff => return inner.set(ScreenState::Off),
        ScreenAvailability::Unavailable => return inner.set(ScreenState::Unavailable),
    }
    let mut drops = 0;
    loop {
        if !inner.current(run) {
            return;
        }
        inner.set(ScreenState::Opening { stage: String::new() });
        let connect = target.clone();
        let connect_cancel = cancel.clone();
        let socket = match blocking(move || connect.connect_screen(&connect_cancel)).await {
            Ok(socket) => socket,
            Err(ScreenConnectError::Asleep) => return inner.set(ScreenState::Asleep),
            Err(ScreenConnectError::PlanRequired) => return inner.set(ScreenState::PlanRequired),
            Err(ScreenConnectError::Failed) => {
                return inner.set(ScreenState::Failed { message: "The screen couldn’t connect.".into() });
            }
        };
        if !inner.current(run) {
            return;
        }
        let (tx, rx) = async_channel::bounded::<ScreenCommand>(256);
        let _ = tx.try_send(ScreenCommand::Resize { width: DESKTOP.0, height: DESKTOP.1 });
        *inner.commands.lock().unwrap() = Some(tx);
        let connected = Arc::new(AtomicBool::new(false));
        let mark = connected.clone();
        let _ = rfb::run_session(socket, rx, move || mark.store(true, Ordering::Release), Sink(inner.clone())).await;
        *inner.commands.lock().unwrap() = None;
        if !inner.current(run) {
            return;
        }
        if connected.load(Ordering::Acquire) {
            drops = 0;
        }
        if drops < CLOUD_SCREEN_RECONNECTS {
            drops += 1;
            inner.set(ScreenState::Opening { stage: String::new() });
            tokio::time::sleep(RECONNECT_DELAY).await;
            continue;
        }
        return inner.set(ScreenState::Failed { message: "The screen stopped.".into() });
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    crate::runtime::get().spawn_blocking(work).await.expect("screen worker")
}

#[uniffi::export]
impl LiveScreen {
    pub fn state(&self) -> ScreenState {
        self.inner.state.lock().unwrap().clone()
    }

    /// The newest picture since the last one taken.
    pub fn take_frame(&self) -> Option<ScreenImage> {
        self.inner.pending.store(false, Ordering::Release);
        let frame = self.inner.latest.lock().unwrap().take()?;
        let mut pixels = frame.bgra;
        if self.inner.rgba {
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        Some(ScreenImage { width: frame.width, height: frame.height, pixels })
    }

    /// Pointer at `(x, y)` in the screen's pixels; `buttons`: bit 0 left,
    /// bit 1 middle, bit 2 right, bits 3/4 wheel up/down (RFB button mask).
    pub fn pointer(&self, x: u16, y: u16, buttons: u8) {
        self.inner.send(ScreenCommand::Pointer { mask: buttons, x, y });
    }

    /// A raw X11 keysym going down or up.
    pub fn key(&self, down: bool, keysym: u32) {
        self.inner.send(ScreenCommand::Key { down, keysym });
    }

    /// Presses and releases a named key (`enter`, `backspace`, `tab`,
    /// `escape`, `left`, …).
    pub fn press(&self, name: String) {
        if let Some(keysym) = keys::named_keysym(&name.to_lowercase()) {
            self.key(true, keysym);
            self.key(false, keysym);
        }
    }

    /// Types text, one key press per character.
    pub fn type_text(&self, text: String) {
        for ch in text.chars() {
            let keysym = match ch {
                '\n' => 0xff0d,
                '\t' => 0xff09,
                ch => keys::unicode_to_keysym(ch),
            };
            self.key(true, keysym);
            self.key(false, keysym);
        }
    }

    /// Connects again; `wake` reopens an asleep computer's files first.
    pub fn retry(&self, wake: bool) {
        if !self.inner.closed.load(Ordering::Acquire) {
            start(&self.inner, ComputeSurface::Screen.wake_reason(), wake);
        }
    }

    /// The screen left the phone's view: the stream ends.
    pub fn leave(&self) {
        self.inner.closed.store(true, Ordering::Release);
        self.inner.cancel.lock().unwrap().cancel();
        *self.inner.commands.lock().unwrap() = None;
    }
}

impl Drop for LiveScreen {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::Change;
    use po_client::features::session_ports::cloud_computer::Pace;
    use po_workspace::cloud::auth::{account_fixture, sign_in_fixture};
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
        broker: Arc<po_workspace::cloud::auth::Broker>,
        rgba: bool,
    ) -> (LiveScreen, Arc<RecordingScreenEvents>, async_channel::Receiver<ScreenCommand>) {
        let shared = Arc::new(Shared {
            broker,
            events: Arc::new(NoopMobileEvents),
            places: Mutex::new(crate::places::State::default()),
            files: Mutex::default(),
            agents: crate::agents::AgentsCore::new(Pace::FAST),
        });
        let events = RecordingScreenEvents::new();
        let (tx, rx) = async_channel::bounded::<ScreenCommand>(64);
        let inner = Arc::new(Inner {
            shared,
            computer_id: "comp-1".into(),
            rgba,
            events: events.clone(),
            state: Mutex::new(ScreenState::Opening { stage: String::new() }),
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
    fn open_requires_signed_in_account() {
        let (broker, _browser, _control) = sign_in_fixture();
        let shared = Arc::new(Shared {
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
        assert_eq!(bgra_screen.state(), ScreenState::Opening { stage: String::new() });
        assert!(bgra_screen.take_frame().is_none());

        let sink = Sink(bgra_screen.inner.clone());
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
        assert_eq!(bgra_screen.state(), ScreenState::Live { width: 2, height: 1 });
        assert_eq!(bgra_events.changed.load(Ordering::SeqCst), 1);
        assert_eq!(bgra_events.frames.load(Ordering::SeqCst), 1);

        let img = bgra_screen.take_frame().expect("bgra frame");
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(img.pixels, vec![0x11, 0x22, 0x33, 0xff, 0x44, 0x55, 0x66, 0xff]);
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
        Sink(rgba_screen.inner.clone()).publish(ScreenFrame {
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
                ScreenCommand::Pointer { mask: 1, x: 320, y: 240 },
                ScreenCommand::Key { down: true, keysym: 0x0041 },
                ScreenCommand::Key { down: false, keysym: 0x0041 },
                ScreenCommand::Key { down: true, keysym: 0xff0d },
                ScreenCommand::Key { down: false, keysym: 0xff0d },
                ScreenCommand::Key { down: true, keysym: keys::unicode_to_keysym('A') },
                ScreenCommand::Key { down: false, keysym: keys::unicode_to_keysym('A') },
                ScreenCommand::Key { down: true, keysym: 0xff0d },
                ScreenCommand::Key { down: false, keysym: 0xff0d },
                ScreenCommand::Key { down: true, keysym: 0xff09 },
                ScreenCommand::Key { down: false, keysym: 0xff09 },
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
}
