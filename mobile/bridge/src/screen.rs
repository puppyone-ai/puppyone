//! Live screens. Cloud computers use a sandbox ticket and RFB. Personal
//! computers use an admitted WebRTC display. Both replace the presentation
//! generation on reconnect and end their input lease when the viewer leaves.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use po_client::application::account::wake_policy::{
    ComputePlaneSnapshot, ComputeSurface, WakeReason, decide_wake,
};
use po_client::cloud_access::account::{Cancellation, LoginScope};
use po_client::cloud_access::computers::sandbox::{
    CLOUD_SCREEN_RECONNECTS, SandboxError, SandboxTarget, ScreenAvailability,
};
use po_client::server_access::screen::stream::{FrameSink, ScreenCommand, ScreenFrame, keys, rfb};

use po_client::application::screen::{ConnectedScreen, ScreenFailure, ScreenPort, ScreenTarget};

mod personal;
pub use personal::{VideoOutput, VideoSize};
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
    login: LoginScope,
    input_enabled: AtomicBool,
    personal: Option<personal::Personal>,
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
    // Check the generation inside the destination lock. An old connection
    // can still return an error or a frame after cancellation.
    fn set(&self, run: u64, next: ScreenState) {
        let mut state = self.state.lock().unwrap();
        if self.current(run) && *state != next {
            *state = next;
            drop(state);
            self.events.changed();
        }
    }
    fn clear_frame(&self) {
        let mut latest = self.latest.lock().unwrap();
        *latest = None;
        self.pending.store(false, Ordering::Release);
    }

    fn active(&self) -> bool {
        !self.closed.load(Ordering::Acquire) && self.login.is_current()
    }
    fn current(&self, run: u64) -> bool {
        self.active() && *self.run.lock().unwrap() == run
    }
    fn may_control(&self) -> bool {
        self.active()
            && matches!(*self.state.lock().unwrap(), ScreenState::Live { .. })
            && self.personal.as_ref().is_none_or(|peer| {
                peer.allowed.load(Ordering::Acquire) && peer.current(&self.shared)
            })
    }
    fn send(&self, command: ScreenCommand) {
        let commands = self.commands.lock().unwrap();
        if self.input_enabled.load(Ordering::Acquire)
            && self.may_control()
            && let Some(tx) = commands.as_ref()
        {
            let _ = tx.try_send(command);
        }
    }
    fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        self.cancel.lock().unwrap().cancel();
        self.input_enabled.store(false, Ordering::Release);
        *self.commands.lock().unwrap() = None;
        self.clear_frame();
    }
}

struct Sink(Arc<Inner>, u64);
impl FrameSink for Sink {
    fn publish(&self, frame: ScreenFrame) {
        let (width, height) = (frame.width, frame.height);
        let notify = {
            let mut latest = self.0.latest.lock().unwrap();
            if !self.0.current(self.1) { return; }
            *latest = Some(frame);
            !self.0.pending.swap(true, Ordering::AcqRel)
        };
        self.0.set(self.1, ScreenState::Live { width, height });
        if notify && self.0.current(self.1) {
            self.0.events.frame();
        }
    }
}

#[derive(uniffi::Object)]
pub struct LiveScreen {
    inner: Arc<Inner>,
}

pub(crate) fn open(shared: &Arc<Shared>, computer_id: String, rgba: bool, events: Arc<dyn ScreenEvents>) -> Result<Arc<LiveScreen>, MobileError> {
    if computer_id.starts_with("device:") { return Err(MobileError::Configuration); }
    create(shared, computer_id, rgba, events, None)
}

pub(crate) fn open_personal(shared: &Arc<Shared>, computer_id: String, events: Arc<dyn ScreenEvents>, output: Arc<dyn VideoOutput>) -> Result<Arc<LiveScreen>, MobileError> {
    let peer = personal::Personal::new(shared, &computer_id, output)?;
    create(shared, computer_id, false, events, Some(peer))
}

fn create(
    shared: &Arc<Shared>,
    computer_id: String,
    rgba: bool,
    events: Arc<dyn ScreenEvents>,
    personal: Option<personal::Personal>,
) -> Result<Arc<LiveScreen>, MobileError> {
    let login = LoginScope::capture(&shared.broker)
        .filter(|_| personal.as_ref().is_none_or(|peer| peer.current(shared)))
        .ok_or_else(|| MobileError::Failed {
            reason: "Signed out.".into(),
        })?;
    let inner = Arc::new(Inner {
        login,
        input_enabled: AtomicBool::new(false),
        personal,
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
    let cancel = Cancellation::default();
    let run = {
        let mut commands = inner.commands.lock().unwrap();
        if !inner.active() {
            return;
        }
        let mut run = inner.run.lock().unwrap();
        *run += 1;
        std::mem::replace(&mut *inner.cancel.lock().unwrap(), cancel.clone()).cancel();
        *commands = None;
        inner.input_enabled.store(false, Ordering::Release);
        *run
    };
    inner.clear_frame();
    if let Some(peer) = &inner.personal {
        peer.allowed.store(false, Ordering::Release);
    }
    inner.set(run, ScreenState::Opening { stage: String::new() });
    let inner = inner.clone();
    crate::runtime::get().spawn(async move {
        let playback = async {
            if inner.personal.is_some() {
                return personal::stream(inner.clone(), run, cancel.clone()).await;
            }
            if let Some(target) = workspace_target(&inner, run, reason, reopen).await {
                stream(&inner, run, target, cancel.clone()).await;
            }
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {},
            _ = inner.login.ended() => {
                inner.disconnect();
                inner.events.changed();
            },
            _ = playback => {},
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
    files::open_for(
        &inner.shared,
        inner.login.binding(),
        id.clone(),
        reason,
        reopen,
    );
    loop {
        if !inner.current(run) {
            return None;
        }
        match files::state(&inner.shared, &id) {
            FilesState::Ready => break,
            FilesState::Failed { message } => {
                inner.set(run, ScreenState::Failed { message });
                return None;
            }
            FilesState::Opening { stage } => inner.set(run, ScreenState::Opening { stage }),
            FilesState::Closed => {
                if !decide_wake(reason, ComputePlaneSnapshot::default()).wakes_compute() {
                    inner.set(run, ScreenState::Asleep);
                    return None;
                }
                files::open_for(
                    &inner.shared,
                    inner.login.binding(),
                    id.clone(),
                    reason,
                    false,
                );
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let target = files::workspace_handle(&inner.shared, &id).and_then(|w| w.sandbox_target());
    if target.is_none() {
        inner.set(run, ScreenState::Unavailable);
    }
    target
}

async fn stream(inner: &Arc<Inner>, run: u64, target: SandboxTarget, cancel: Cancellation) {
    // What the computer offers, read fresh as desktop does on open.
    let check = target.clone();
    let check_cancel = cancel.clone();
    let sandbox = match blocking(move || check.refresh(&check_cancel)).await {
        Ok(sandbox) => sandbox,
        Err(SandboxError::PlanRequired) => return inner.set(run, ScreenState::PlanRequired),
        Err(_) => target.sandbox(),
    };
    match sandbox.availability() {
        ScreenAvailability::Stream { .. } | ScreenAvailability::Preview => {}
        ScreenAvailability::PlanRequired => return inner.set(run, ScreenState::PlanRequired),
        ScreenAvailability::Install { pending } => return inner.set(run, ScreenState::NoDesktop { pending }),
        ScreenAvailability::StreamOff => return inner.set(run, ScreenState::Off),
        ScreenAvailability::Unavailable => return inner.set(run, ScreenState::Unavailable),
    }
    let mut drops = 0;
    loop {
        if !inner.current(run) {
            return;
        }
        inner.set(
            run,
            ScreenState::Opening {
                stage: String::new(),
            },
        );
        let connect = ScreenTarget::cloud(target.clone());
        let connect_cancel = cancel.clone();
        // The mobile project renderer consumes raw frames. Negotiate RFB via
        // the common port until that surface supplies a video decoder.
        let socket = match blocking(move || connect.connect(false, &connect_cancel)).await {
            Ok(session) => match session.transport {
                ConnectedScreen::Vnc(socket) => socket,
                _ => return inner.set(run, ScreenState::Unavailable),
            },
            Err(ScreenFailure::Asleep) => return inner.set(run, ScreenState::Asleep),
            Err(ScreenFailure::PlanRequired) => return inner.set(run, ScreenState::PlanRequired),
            Err(ScreenFailure::HoursExhausted) => {
                return inner.set(run, ScreenState::Failed { message: "No cloud computer hours left for this organization.".into() });
            }
            Err(_) => {
                return inner.set(run, ScreenState::Failed { message: "The screen couldn’t connect.".into() });
            }
        };
        if !inner.current(run) {
            return;
        }
        let (tx, rx) = async_channel::bounded::<ScreenCommand>(256);
        let _ = tx.try_send(ScreenCommand::Resize { width: DESKTOP.0, height: DESKTOP.1 });
        {
            let mut commands = inner.commands.lock().unwrap();
            if !inner.current(run) { return; }
            *commands = Some(tx);
        }
        let connected = Arc::new(AtomicBool::new(false));
        let mark = connected.clone();
        let _ = rfb::run_session(socket, rx, move || mark.store(true, Ordering::Release), Sink(inner.clone(), run)).await;
        {
            let mut commands = inner.commands.lock().unwrap();
            if !inner.current(run) {
                return;
            }
            inner.input_enabled.store(false, Ordering::Release);
            *commands = None;
        }
        if !inner.current(run) {
            return;
        }
        if connected.load(Ordering::Acquire) {
            drops = 0;
        }
        if drops < CLOUD_SCREEN_RECONNECTS {
            drops += 1;
            inner.set(run, ScreenState::Opening { stage: String::new() });
            tokio::time::sleep(RECONNECT_DELAY).await;
            continue;
        }
        return inner.set(run, ScreenState::Failed { message: "The screen stopped.".into() });
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    crate::runtime::get().spawn_blocking(work).await.expect("screen worker")
}

#[derive(uniffi::Record, Debug, PartialEq, Eq)]
pub struct DisplayChoice {
    /// Only used for routing. Native menus show the local ordinal.
    pub id: String,
    pub number: u32,
    pub selected: bool,
}

fn choices(ids: &[String], pinned: Option<&str>) -> Vec<DisplayChoice> {
    // With one remaining display after unplug, selection is still explicit.
    if matches!(ids, [only] if Some(only.as_str()) == pinned) {
        return Vec::new();
    }
    ids.iter()
        .enumerate()
        .map(|(i, id)| DisplayChoice {
            id: id.clone(),
            number: i as u32 + 1,
            selected: Some(id.as_str()) == pinned,
        })
        .collect()
}

#[uniffi::export]
impl LiveScreen {
    pub fn display_choices(&self) -> Vec<DisplayChoice> {
        let Some(peer) = &self.inner.personal else {
            return Vec::new();
        };
        if self.inner.closed.load(Ordering::Acquire) || !peer.current(&self.inner.shared) {
            return Vec::new();
        }
        let pinned = peer.display.lock().unwrap();
        choices(&peer.displays.lock().unwrap(), pinned.as_deref())
    }

    pub fn select_display(&self, id: String) -> bool {
        let Some(peer) = &self.inner.personal else {
            return false;
        };
        if !self
            .display_choices()
            .iter()
            .any(|c| c.id == id && !c.selected)
        {
            return false;
        }
        // Revoke the old run's input before changing the target. A new primary
        // will not receive input until the user enables it again.
        self.enable_input(false);
        *peer.display.lock().unwrap() = Some(id);
        start(&self.inner, None, false);
        true
    }

    /// A decoded frame may still be queued on the UI thread after a display
    /// switch. Check the generation again immediately before presentation.
    pub fn accepts_frame(&self, generation: u64) -> bool {
        let active = self.inner.commands.lock().unwrap();
        active.is_some()
            && self.inner.current(generation)
            && self
                .inner
                .personal
                .as_ref()
                .is_none_or(|p| p.current(&self.inner.shared))
    }

    pub fn can_control(&self) -> bool {
        self.inner
            .commands
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|tx| !tx.is_closed())
            && self.inner.may_control()
    }

    pub fn enable_input(&self, enabled: bool) -> bool {
        let commands = self.inner.commands.lock().unwrap();
        self.inner.input_enabled.store(false, Ordering::Release);
        let Some(tx) = commands.as_ref() else {
            return !enabled;
        };
        if tx.is_closed() || (enabled && !self.inner.may_control()) {
            return false;
        }
        // Cloud RFB has no takeover command. Both transports still require
        // an explicit live takeover here, and both release it on reconnect.
        if self.inner.personal.is_some() && tx.try_send(ScreenCommand::Control(enabled)).is_err() {
            if !enabled {
                tx.close();
            }
            return false;
        }
        self.inner.input_enabled.store(enabled, Ordering::Release);
        true
    }

    pub fn state(&self) -> ScreenState {
        if !self.inner.active() {
            return ScreenState::Unavailable;
        }
        self.inner.state.lock().unwrap().clone()
    }

    /// The newest picture since the last one taken.
    pub fn take_frame(&self) -> Option<ScreenImage> {
        self.inner.pending.store(false, Ordering::Release);
        let frame = self.inner.latest.lock().unwrap().take()?;
        if !self.inner.active() {
            return None;
        }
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
        if self.inner.active() {
            start(&self.inner, ComputeSurface::Screen.wake_reason(), wake);
        }
    }

    /// The screen left the phone's view: the stream ends.
    pub fn leave(&self) {
        self.inner.disconnect();
    }
}

impl Drop for LiveScreen {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/screen/unit/po_mobile/screen.rs"]
mod unit_tests;
