//! Personal and Cloud Computer screens enter one playback loop. The shared
//! client chooses the transport. Reconnects retire both the old frame generation
//! and the input lease before binding the next connection.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use po_client::application::account::wake_policy::{
    ComputePlaneSnapshot, ComputeSurface, WakeReason, decide_wake,
};
use po_client::cloud_access::account::{Cancellation, LoginScope};
use po_client::cloud_access::computers::sandbox::{
    SandboxError, SandboxTarget, ScreenAvailability,
};
use po_client::server_access::screen::stream::{FrameSink, ScreenCommand, ScreenFrame, keys};

use po_client::application::screen::{ConnectedScreen, ScreenFailure, ScreenPort, ScreenTarget};

mod personal;
mod playback;
mod video;
use crate::files::{self, FilesState};
use crate::{MobileError, Shared};
pub use video::{VideoOutput, VideoSize};

/// The display size desktop asks for (`motion::DESKTOP`).
const DESKTOP: (u16, u16) = (1024, 768);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum ScreenState {
    /// The computer's files are opening (`stage`: desktop's line), or the
    /// stream is connecting (`stage` empty).
    Opening {
        stage: String,
    },
    Live {
        width: u32,
        height: u32,
    },
    Asleep,
    /// The plan does not include a screen.
    PlanRequired,
    /// The computer has no desktop installed (`pending`: it is being added).
    NoDesktop {
        pending: bool,
    },
    /// Its owner turned the screen off.
    Off,
    Unavailable,
    Failed {
        message: String,
    },
}

/// A view can miss an intermediate reconnect notification. Report the current
/// run's input lease as well as the ability to acquire one.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenControl {
    Unavailable,
    Available,
    Enabled,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ScreenImage {
    pub generation: u64,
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
    project: Cancellation,
    input_enabled: AtomicBool,
    personal: Option<personal::Personal>,
    target: crate::MachineTarget,
    rgba: bool,
    events: Arc<dyn ScreenEvents>,
    state: Mutex<ScreenState>,
    output: Option<Arc<dyn VideoOutput>>,
    latest: Mutex<Option<(u64, ScreenFrame)>>,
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
        *self.latest.lock().unwrap() = None;
    }

    fn accepts_frame(&self, run: u64) -> bool {
        let commands = self.commands.lock().unwrap();
        commands.as_ref().is_some_and(|tx| !tx.is_closed())
            && self.current(run)
            && self
                .personal
                .as_ref()
                .is_none_or(|p| p.current(&self.shared))
    }

    /// Invalidate delayed decoder callbacks and anything queued on the UI
    /// before waiting for a new ticket. A manual restart wins every race.
    fn retire(&self, run: u64) -> Option<(u64, bool)> {
        let mut commands = self.commands.lock().unwrap();
        let state = self.state.lock().unwrap();
        let mut generation = self.run.lock().unwrap();
        if *generation != run || !self.active() {
            return None;
        }
        let presented = matches!(*state, ScreenState::Live { .. });
        self.input_enabled.store(false, Ordering::Release);
        if let Some(peer) = &self.personal {
            peer.allowed.store(false, Ordering::Release);
        }
        *commands = None;
        *generation = generation.wrapping_add(1);
        let next = *generation;
        drop(generation);
        drop(state);
        self.clear_frame();
        Some((next, presented))
    }

    fn offered(&self) -> bool {
        let flags = self.shared.capabilities();
        if self.personal.is_some() {
            flags.personal_computers && flags.screen_relay
        } else {
            flags.cloud_computers && flags.cloud_screen
        }
    }
    fn active(&self) -> bool {
        !self.closed.load(Ordering::Acquire) && !self.project.is_cancelled()
            && self.login.is_current() && self.offered()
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
            if !self.0.current(self.1) {
                return;
            }
            latest.replace((self.1, frame)).is_none()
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

pub(crate) fn open(
    shared: &Arc<Shared>,
    target: crate::MachineTarget,
    rgba: bool,
    events: Arc<dyn ScreenEvents>,
    output: Option<Arc<dyn VideoOutput>>,
) -> Result<Arc<LiveScreen>, MobileError> {
    let flags = shared.capabilities();
    let personal = if target.kind == crate::ComputerKind::Device {
        if !flags.personal_computers || !flags.screen_relay {
            return Err(MobileError::Failed {
                reason: "Personal screen relay is disabled.".into(),
            });
        }
        if output.is_none() {
            return Err(MobileError::Configuration);
        }
        Some(personal::Personal::new(shared, &target)?)
    } else {
        if !flags.cloud_screen {
            return Err(MobileError::Failed {
                reason: "Cloud screens are disabled.".into(),
            });
        }
        None
    };
    let login = LoginScope::capture(&shared.broker)
        .filter(|_| personal.as_ref().is_none_or(|peer| peer.current(shared)))
        .ok_or_else(|| MobileError::Failed {
            reason: "Signed out.".into(),
        })?;
    let project = if personal.is_some() {
        Cancellation::default()
    } else {
        shared.selected_project(login.binding(), &target).ok_or_else(|| MobileError::Failed {
            reason: "Cloud computer access was withdrawn.".into(),
        })?
    };
    let inner = Arc::new(Inner {
        login, project,
        input_enabled: AtomicBool::new(false),
        personal,
        shared: shared.clone(),
        target,
        rgba,
        events,
        state: Mutex::new(ScreenState::Opening {
            stage: String::new(),
        }),
        latest: Mutex::new(None),
        output,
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
    inner.set(
        run,
        ScreenState::Opening {
            stage: String::new(),
        },
    );
    let inner = inner.clone();
    crate::runtime::get().spawn(async move {
        let playback = async {
            let target = if let Some(peer) = &inner.personal {
                peer.target(&inner.shared)
            } else {
                let Some(target) = workspace_target(&inner, run, reason, reopen).await else {
                    return;
                };
                match cloud_target(target, cancel.clone()).await {
                    Ok(target) => target,
                    Err(state) => return inner.set(run, state),
                }
            };
            playback::stream(&inner, run, target, cancel.clone()).await;
        };
        let mut deployment = inner.shared.deployment.subscribe();
        let withdrawn = async {
            while inner.offered() && deployment.changed().await.is_ok() {}
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {},
            _ = inner.project.cancelled() => {
                inner.disconnect();
                inner.events.changed();
            },
            _ = withdrawn => {
                inner.disconnect();
                inner.events.changed();
            },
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
    files::open_for(
        &inner.shared,
        inner.login.binding(),
        inner.target.clone(),
        reason,
        reopen,
    );
    loop {
        if !inner.current(run) {
            return None;
        }
        match files::state(&inner.shared, &inner.target) {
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
                    inner.target.clone(),
                    reason,
                    false,
                );
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let target = files::workspace_handle(&inner.shared, &inner.target)
        .and_then(|w| w.sandbox_target())
        .filter(|target| target.binding() == inner.login.binding());
    if target.is_none() {
        inner.set(run, ScreenState::Unavailable);
    }
    target
}

async fn cloud_target(
    target: SandboxTarget,
    cancel: Cancellation,
) -> Result<ScreenTarget, ScreenState> {
    let check = target.clone();
    let sandbox = match blocking(move || check.refresh(&cancel)).await {
        Ok(sandbox) => sandbox,
        Err(SandboxError::PlanRequired) => return Err(ScreenState::PlanRequired),
        Err(_) => target.sandbox(),
    };
    match sandbox.availability() {
        ScreenAvailability::Stream { .. } | ScreenAvailability::Preview => {
            Ok(ScreenTarget::cloud(target))
        }
        ScreenAvailability::PlanRequired => Err(ScreenState::PlanRequired),
        ScreenAvailability::Install { pending } => Err(ScreenState::NoDesktop { pending }),
        ScreenAvailability::StreamOff => Err(ScreenState::Off),
        ScreenAvailability::Unavailable => Err(ScreenState::Unavailable),
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    crate::runtime::get()
        .spawn_blocking(work)
        .await
        .expect("screen worker")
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
        self.inner.accepts_frame(generation)
    }

    pub fn control_state(&self) -> ScreenControl {
        // Retiring a run and enabling control also hold this lock. A caller
        // must never see the old lease paired with a new command channel.
        let commands = self.inner.commands.lock().unwrap();
        if commands.as_ref().is_none_or(|tx| tx.is_closed()) || !self.inner.may_control() {
            ScreenControl::Unavailable
        } else if self.inner.input_enabled.load(Ordering::Acquire) {
            ScreenControl::Enabled
        } else {
            ScreenControl::Available
        }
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
        // Personal displays use an explicit Server takeover command. Virtual
        // desktops gate input locally and release it on every reconnect.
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
        let (generation, frame) = self.inner.latest.lock().unwrap().take()?;
        if !self.inner.accepts_frame(generation) {
            return None;
        }
        let mut pixels = frame.bgra;
        if self.inner.rgba {
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        Some(ScreenImage {
            generation,
            width: frame.width,
            height: frame.height,
            pixels,
        })
    }

    /// Pointer at `(x, y)` in the screen's pixels; `buttons`: bit 0 left,
    /// bit 1 middle, bit 2 right, bits 3/4 wheel up/down (RFB button mask).
    pub fn pointer(&self, x: u16, y: u16, buttons: u8) {
        self.inner.send(ScreenCommand::Pointer {
            mask: buttons,
            x,
            y,
        });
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
