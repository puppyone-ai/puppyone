//! Screen is bound to a machine, independently of its active Path.
//! Personal devices use WebRTC. VMs can also use the legacy RFB transport.
//! It opens over the main area from the Header's Computer button, which
//! previews its live picture on hover while it is closed, with explicit
//! `Take control` input gating.
//!
//! In Computer Mode the same screen shows a computer on this computer
//! (`DesktopLocalComputerWorkspace`): its desktop's display over loopback
//! VNC, or what keeps it from showing — asleep, starting, or no desktop yet.
#[cfg(test)]
#[path = "../../../../../tests/regression/screen/component/po_app/screen/first_frame.rs"]
mod component_tests;
mod input;
mod previews;
mod session;
mod stills;
mod ui;

use crate::platform::{screen::WEBRTC_LABEL, views::screen::ScreenSurface};
use crate::{
    features::{
        computer_mode, flags,
        settings::{PreferencesChanged, PreferencesStore},
    },
    geometry::Rect,
    localization::t as tr,
    platform::local_computers::Record,
    theme::{self, metric},
    ui::appearance::ActiveAppearance,
};
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use input::{InputState, map_pointer};
use po_client::cloud_access::{
    account::{Cancellation, model::Binding},
    computers::sandbox::{
        CloudSandbox, SandboxError, SandboxSettings, SandboxTarget, ScreenAvailability,
    },
};
use po_client::server_access::screen::stream::{ScreenCommand, StreamStats};
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};
pub(crate) use stills::Stills;
pub use ui::ScreenState;
use ui::{
    glyph,
    motion::{self, Place, Pose, ScreenMotion, Shown},
};

/// Test windows can share a temporary root for their saved screen and phone frames.
#[cfg(test)]
pub(crate) struct KeepIn(pub(crate) std::path::PathBuf);
#[cfg(test)]
impl gpui::Global for KeepIn {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEvent {
    Billing,
    /// User clicked `Wake it` on a sleeping Cloud Computer.
    WakeWorkspace,
    /// Screen visibility changed (`open` / `close` / experiment toggled).
    VisibilityChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StreamPhase {
    Idle,
    Connecting,
    Connected,
    Asleep,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActiveTransport {
    WebRtc,
    Rfb,
    LocalVnc,
}

/// The screen's place in one frame of the window.
pub struct ScreenLayout {
    /// The main area.
    stage: Rect,
    /// The live screen (or powered-off sleeping monitor), while a surface shows.
    shown: Option<Shown>,
    /// Short-lived visual effects (shutter flash, display power fade, breathing LED).
    effects_active: bool,
}
impl ScreenLayout {
    /// The screen is moving or running a live effect: the window draws the next frame.
    pub fn moving(&self) -> bool {
        self.shown.is_some_and(|s| s.moving) || self.effects_active
    }
    /// The screen moves to or from the main area: native web content there
    /// hides until it lands.
    pub fn crossing(&self) -> bool {
        self.shown.is_some_and(|s| s.moving && s.crosses)
    }
}

/// Only a mounted monitor owns input. Thumbnails are always read-only `Glance`s.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Presentation {
    Workspace,
    Home,
}

pub struct MachineScreen {
    presentation: Presentation,
    pub(crate) drawer_skin: Option<std::sync::Arc<crate::features::ui_templates::Skin>>,
    preferences: Entity<PreferencesStore>,
    focus: FocusHandle,
    #[cfg(feature = "dev-capture")]
    lab_screens: std::collections::HashMap<
        po_client::application::computers::ConnectionTarget,
        ScreenSurface,
    >,
    personal: Option<(String, Binding)>,
    /// What this window last saw of other machines: a small still (never This
    /// Mac's, never after the person switched it off) or that it has no screen.
    /// The overview never connects to refresh it.
    seen: std::collections::HashMap<po_client::application::computers::ConnectionTarget, Seen>,
    /// The same stills on disk, for the next launch.
    stills: stills::Stills,
    display_id: Option<String>,
    previews: previews::Previews,
    capabilities: Option<po_client::application::screen::ScreenCapabilities>,
    failure: Option<po_client::application::screen::ScreenFailure>,
    target: Option<SandboxTarget>,
    /// Computer Mode: the window's workspace folder, and the computer it is
    /// on this computer, when it is one.
    local_path: Option<std::path::PathBuf>,
    local: Option<Record>,
    sandbox: CloudSandbox,
    /// True while the ADE Screen tab is active on a Cloud Computer whose
    /// `SandboxTarget` has not finished connecting yet — keeps the physical
    /// monitor bezel + dark glass + toolbar mounted from Frame 0.
    pending_cloud_project: Option<String>,
    shown: bool,
    // A single explicit request, never a hover preview or a restored tab.
    billing_requested: bool,
    /// Full-window lightbox modal state (enlarged screen with top-right `×`).
    expanded: bool,
    interactive: bool,
    /// Active transport and rolling FPS / bitrate / loss telemetry for diagnostics.
    transport: Option<ActiveTransport>,
    fallback_note: Option<&'static str>,
    stream_stats: StreamStats,
    screen_trace: Option<crate::platform::screen::trace::Trace>,
    fps_window_start: Instant,
    fps_frames: u32,
    fps: u32,
    /// Exact last painted display viewport in window coordinates (docked or modal).
    live_display_rect: Cell<Option<Rect>>,
    /// The Agent at work in this computer now, by name.
    operator: Option<SharedString>,
    /// Sampled once per painted frame by the window (`ScreenMotion`).
    motion: RefCell<ScreenMotion>,
    saving: bool,
    open_after_install: bool,
    last_error: Option<SandboxError>,
    phase: StreamPhase,
    generation: u64,
    reconnect_delay: Duration,
    session_task: Option<Task<()>>,
    stream_cancel: Option<Cancellation>,
    command_tx: Option<async_channel::Sender<ScreenCommand>>,
    /// Latest decoded frame of this stream. Frozen and display-only while reconnecting.
    surface: Option<ScreenSurface>,
    /// Remembers the remote desktop aspect while the display is asleep (stream paused).
    last_frame_dims: Option<(u32, u32)>,
    /// User-selected desktop resolution sent via XRandR / RFB `SetDesktopSize`.
    requested_resolution: (u16, u16),
    /// Whether the low-frequency `⋯` display options menu below the screen is open.
    resolution_menu_open: bool,
    /// Local display power sleep: pauses VNC streaming while the cloud computer
    /// keeps running in the background.
    display_sleeping: bool,
    /// Smooth display power-off (`true`) / wake-up (`false`) transition timer.
    display_transition: Option<(bool, Instant)>,
    sleep_teardown_task: Option<Task<()>>,
    /// Brief inline confirmation + shutter flash after copying a screenshot.
    screenshot_copied: bool,
    shutter_flash: Option<Instant>,
    screenshot_feedback_task: Option<Task<()>>,
    /// Phase origin for the monitor's breathing status LED.
    led_epoch: Instant,
    viewport_bounds: Option<Bounds<Pixels>>,
    input: InputState,
}

impl EventEmitter<ScreenEvent> for MachineScreen {}

enum Seen {
    Frame {
        surface: ScreenSurface,
        at_ms: i64,
        binding: Binding,
        display_id: Option<String>,
    },
    NoScreen,
}

/// The overview's view of one machine. Only `Live` is a stream.
pub enum Glance {
    /// The physical computer at the user's keyboard, never a stream or still.
    Here,
    Live(AnyElement),
    /// A read-only frame held while reconnecting to this exact display.
    Connecting(AnyElement),
    /// A still this window saw, and when (Unix ms).
    Last(AnyElement, i64),
    Off,
    Asleep,
    Starting,
    NoScreen,
}

impl MachineScreen {
    pub fn new(
        preferences: Entity<PreferencesStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.on_blur(&focus, window, |s, _, cx| {
            s.release_control(cx);
        })
        .detach();
        cx.subscribe(&preferences, |s, _, _: &PreferencesChanged, cx| {
            s.on_preferences_changed(cx);
        })
        .detach();
        cx.on_release(|s, cx| {
            s.previews.detach(cx);
            if let Some(stop) = s.stream_cancel.take() {
                stop.cancel();
            }
            if let Some(old) = s.surface.take() {
                s.remember_frame(&old, cx);
                old.drop_gpu_resources(cx);
            }
            for (_, seen) in s.seen.drain() {
                if let Seen::Frame { surface, .. } = seen {
                    surface.drop_gpu_resources(cx);
                }
            }
        })
        .detach();
        cx.on_app_quit(|s, cx| {
            if let Some(live) = s.surface.clone() {
                s.remember_frame(&live, cx);
            }
            s.stills.finish();
            async {}
        })
        .detach();
        let computers = computer_mode::global(&preferences, cx);
        cx.observe(&computers, |s, _, cx| s.refresh_local(cx))
            .detach();
        let stills = stills::Stills::new("screen-stills", cx);

        let mut screen = Self {
            presentation: Presentation::Workspace,
            drawer_skin: None,
            preferences,
            focus,
            #[cfg(feature = "dev-capture")]
            lab_screens: Default::default(),
            personal: None,
            seen: Default::default(),
            stills,
            display_id: None,
            previews: Default::default(),
            capabilities: None,
            failure: None,
            target: None,
            local_path: None,
            local: None,
            sandbox: CloudSandbox::default(),
            pending_cloud_project: None,
            shown: false,
            billing_requested: false,
            expanded: false,
            interactive: false,
            transport: None,
            fallback_note: None,
            stream_stats: StreamStats::default(),
            screen_trace: None,
            fps_window_start: Instant::now(),
            fps_frames: 0,
            fps: 0,
            live_display_rect: Cell::new(None),
            operator: None,
            motion: RefCell::default(),
            saving: false,
            open_after_install: false,
            last_error: None,
            phase: StreamPhase::Idle,
            generation: 0,
            reconnect_delay: Duration::from_secs(1),
            session_task: None,
            stream_cancel: None,
            command_tx: None,
            surface: None,
            last_frame_dims: None,
            requested_resolution: motion::DESKTOP,
            resolution_menu_open: false,
            display_sleeping: false,
            display_transition: None,
            sleep_teardown_task: None,
            screenshot_copied: false,
            shutter_flash: None,
            screenshot_feedback_task: None,
            led_epoch: Instant::now(),
            viewport_bounds: None,
            input: InputState::default(),
        };
        screen.restore_stills(cx);
        screen
    }

    pub fn is_shown(&self, cx: &App) -> bool {
        self.shown && (self.entry_available(cx) || self.is_connecting_cloud(cx))
    }

    pub fn is_interactive(&self, cx: &App) -> bool {
        self.interactive
            && self.is_shown(cx)
            && self.phase == StreamPhase::Connected
            && self.authorized(cx)
            && self.command_tx.as_ref().is_some_and(|tx| !tx.is_closed())
    }

    /// True while the ADE Screen tab is open for a Cloud Computer whose
    /// `SandboxTarget` has not attached yet so the physical monitor stage stays
    /// mounted from Frame 0 with "Connecting to this computer" on the glass.
    pub fn is_connecting_cloud(&self, cx: &App) -> bool {
        self.local.is_none()
            && self.target.is_none()
            && self.pending_cloud_project.is_some()
            && flags::cloud_screen_enabled(&self.preferences, cx)
    }

    pub fn set_pending_cloud_project(&mut self, pending: Option<String>, cx: &mut Context<Self>) {
        if self.pending_cloud_project == pending {
            return;
        }
        let was_shown = self.is_shown(cx);
        if self.target.is_none() {
            self.billing_requested = false;
        }
        self.pending_cloud_project = pending;
        self.settle_visibility(was_shown, cx);
        cx.notify();
    }

    /// There is a computer screen to offer here (the Header shows its
    /// Computer button).
    pub fn entry_available(&self, cx: &App) -> bool {
        if self.personal.is_some() {
            return true;
        }
        if self.local.is_some() {
            return flags::computer_mode_enabled(&self.preferences, cx);
        }
        self.target.is_some()
            && self.sandbox.screen_present()
            && flags::cloud_screen_enabled(&self.preferences, cx)
    }

    /// True once a Cloud Computer sandbox target has been attached.
    pub fn has_target(&self) -> bool {
        self.personal.is_some() || self.target.is_some()
    }

    /// A Cloud Computer screen needs a paid seat in its Space, independently of credit.
    pub fn screen_plan_required(&self) -> bool {
        self.personal.is_none()
            && self.local.is_none()
            && (self.sandbox.availability() == ScreenAvailability::PlanRequired
                || self.sandbox.desktop_entitled == Some(false))
    }

    /// True when on a legacy non-unified Cloud Computer whose sandbox does not
    /// have Screen installed yet and the Cloud Screen experiment is enabled.
    pub fn can_install_screen(&self, cx: &App) -> bool {
        self.local.is_none()
            && self.target.is_some()
            && !self.screen_plan_required()
            && !self.sandbox.screen_present()
            && flags::cloud_screen_enabled(&self.preferences, cx)
    }

    pub fn is_installing_screen(&self) -> bool {
        self.saving && !self.sandbox.screen_present()
    }

    pub fn last_install_error(&self) -> Option<SandboxError> {
        self.last_error
    }

    /// Triggers an immediate disk-preserving Cloud Computer upgrade to the
    /// `desktop` profile (`PUT /workbench/sandbox { desktop: true, apply_now: true }`).
    pub fn install_screen_now(&mut self, cx: &mut Context<Self>) {
        if !self.can_install_screen(cx) || self.saving {
            return;
        }
        self.open_after_install = true;
        self.apply_setting(
            SandboxSettings {
                desktop: Some(true),
                apply_now: Some(true),
                ..Default::default()
            },
            cx,
        );
    }

    /// What the computer on this computer can show now.
    pub(super) fn local_screen(&self, cx: &App) -> Option<computer_mode::Screen> {
        let record = self.local.as_ref()?;
        Some(computer_mode::read(cx)?.screen(record))
    }

    /// There is a display to stream: the Cloud Computer's, or the desktop of
    /// the computer on this computer.
    fn streams(&self, cx: &App) -> bool {
        if self.personal.is_some() {
            return true;
        }
        match self.local_screen(cx) {
            Some(screen) => matches!(screen, computer_mode::Screen::Desktop { .. }),
            None => {
                self.local.is_none()
                    && matches!(
                        self.sandbox.availability(),
                        ScreenAvailability::Stream { .. }
                    )
            }
        }
    }

    /// Computer Mode: the window shows the workspace at `path` (or none).
    pub fn set_local_workspace(
        &mut self,
        path: Option<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.personal.is_some() {
            return;
        }
        if self.local_path != path {
            self.local_path = path;
            self.refresh_local(cx);
        }
    }

    /// The computer of the window's workspace, as the registry has it now.
    fn refresh_local(&mut self, cx: &mut Context<Self>) {
        let record = self
            .local_path
            .as_deref()
            .and_then(|path| computer_mode::read(cx)?.for_path(path));
        if record == self.local {
            return;
        }
        let was_shown = self.is_shown(cx);
        let same = record.as_ref().map(|r| &r.id) == self.local.as_ref().map(|r| &r.id);
        if !same {
            self.teardown_session(cx);
            self.shown = false;
            self.expanded = false;
            self.interactive = false;
        }
        let port = |r: &Option<Record>| {
            r.as_ref()
                .and_then(|r| r.vnc_port.filter(|_| r.desktop_ready))
        };
        let restream = same && port(&record) != port(&self.local);
        self.local = record;
        if restream {
            self.teardown_session(cx);
        }
        self.settle_visibility(was_shown, cx);
        cx.notify();
    }

    fn settle_visibility(&mut self, was_shown: bool, cx: &mut Context<Self>) {
        if !self.entry_available(cx) && !self.is_connecting_cloud(cx) {
            self.shown = false;
            self.expanded = false;
            self.interactive = false;
        }
        self.reconcile_stream(cx);
        if was_shown != self.is_shown(cx) {
            cx.emit(ScreenEvent::VisibilityChanged);
        }
    }

    /// Only a machine change invalidates the display. Switching a path on
    /// the same device does not replace the decoder or video track.
    pub fn bind_personal(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        let next = device.and_then(|id| {
            crate::features::cloud::account::broker_and_binding(cx)
                .map(|(_, binding)| (id, binding))
        });
        self.bind_personal_account(next, cx);
    }
    fn bind_personal_account(&mut self, next: Option<(String, Binding)>, cx: &mut Context<Self>) {
        if self.personal == next {
            return;
        }
        self.teardown_session(cx);
        self.personal = next;
        self.billing_requested = false;
        self.last_error = None;
        self.operator = None;
        self.interactive = false;
        self.screenshot_feedback_task = None;
        self.screenshot_copied = false;
        self.shutter_flash = None;
        // Reopen the monitor pictured on the wall, never another display
        // selected by enumeration order. Admission still rechecks the id.
        self.display_id = self.personal.as_ref().and_then(|(device, expected)| {
            let key = po_client::application::computers::ConnectionTarget::Remote(device.clone());
            match self.seen.get(&key)? {
                Seen::Frame {
                    binding,
                    display_id,
                    ..
                } if binding == expected => display_id.clone(),
                _ => None,
            }
        });
        self.capabilities = None;
        self.failure = None;
        self.shown = false;
        self.expanded = false;
        self.pending_cloud_project = None;
        self.display_sleeping = false;
        self.sleep_teardown_task = None;
        self.display_transition = None;
        self.last_frame_dims = None;
        self.viewport_bounds = None;
        self.live_display_rect.set(None);
        self.resolution_menu_open = false;
        if self.personal.is_some() {
            self.target = None;
            self.sandbox = Default::default();
            self.local = None;
            self.local_path = None;
        }
        cx.notify();
    }

    fn can_control(&self) -> bool {
        self.personal.is_none() || self.capabilities.as_ref().is_some_and(|c| c.control)
    }

    pub fn set_target(&mut self, target: Option<SandboxTarget>, cx: &mut Context<Self>) {
        if self.personal.is_some() {
            return;
        }
        match (&self.target, &target) {
            (None, None) => return,
            (Some(prev), Some(next)) if prev.same_instance(next) => {
                let latest = next.sandbox();
                if self.sandbox != latest {
                    let was_shown = self.is_shown(cx);
                    self.sandbox = latest;
                    self.note_sandbox(cx);
                    self.settle_visibility(was_shown, cx);
                    cx.notify();
                }
                return;
            }
            _ => {}
        }
        let same_project = match (&self.target, &target) {
            (Some(prev), Some(next)) => {
                prev.project_id() == next.project_id() && prev.binding() == next.binding()
            }
            _ => false,
        };
        let was_shown = self.is_shown(cx);
        let handoff_from_connecting = self.target.is_none()
            && self.shown
            && target
                .as_ref()
                .is_some_and(|t| self.pending_cloud_project.as_deref() == Some(t.project_id()));
        // Home's read-only descriptor and an opened workspace are separate
        // handles to the same screen. Swapping descriptors is not a reconnect.
        if !same_project || !matches!(self.phase, StreamPhase::Connecting | StreamPhase::Connected)
        {
            self.teardown_session(cx);
        }
        self.saving = false;
        self.billing_requested &= handoff_from_connecting;
        self.failure = None;
        self.open_after_install = false;
        self.last_error = None;
        self.sandbox = target
            .as_ref()
            .map(SandboxTarget::sandbox)
            .unwrap_or_default();
        self.target = target;
        if !same_project {
            self.live_display_rect.set(None);
            self.shown = handoff_from_connecting;
            self.expanded = false;
            self.interactive = false;
            self.resolution_menu_open = false;
            self.display_sleeping = false;
            self.display_transition = None;
            self.sleep_teardown_task = None;
            self.last_frame_dims = None;
            self.screenshot_copied = false;
            self.shutter_flash = None;
            self.screenshot_feedback_task = None;
            self.requested_resolution = motion::DESKTOP;
        }
        self.note_sandbox(cx);
        self.settle_visibility(was_shown, cx);
        if handoff_from_connecting {
            self.check_requested_billing(cx);
        }
        cx.notify();
    }

    pub fn sync_sandbox(
        &mut self,
        project_id: &str,
        sandbox: CloudSandbox,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = &self.target else {
            return;
        };
        if target.project_id() != project_id {
            return;
        }
        target.set_cached(sandbox.clone());
        let was_shown = self.is_shown(cx);
        self.sandbox = sandbox;
        self.note_sandbox(cx);
        self.settle_visibility(was_shown, cx);
        cx.notify();
    }

    pub fn open(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.show(cx);
        self.request_screen_access(cx);
    }

    pub(crate) fn request_screen_access(&mut self, cx: &mut Context<Self>) {
        self.billing_requested =
            self.local.is_none() && (self.has_target() || self.is_connecting_cloud(cx));
        self.check_requested_billing(cx);
    }

    fn check_requested_billing(&mut self, cx: &mut Context<Self>) {
        if !self.billing_requested || !self.has_target() {
            return;
        }
        let blocked = self.screen_plan_required()
            || self.needs_hours()
            || self.last_error == Some(SandboxError::PlanRequired)
            || self.failure == Some(po_client::application::screen::ScreenFailure::PlanRequired);
        if blocked {
            self.billing_requested = false;
            if flags::payments_enabled(&self.preferences, cx) {
                cx.emit(ScreenEvent::Billing);
            }
        } else if !matches!(self.phase, StreamPhase::Connecting) {
            self.billing_requested = false;
        }
    }

    pub fn show(&mut self, cx: &mut Context<Self>) {
        if !self.entry_available(cx) && !self.is_connecting_cloud(cx) {
            return;
        }
        let changed = !self.shown;
        self.shown = true;
        if changed {
            self.interactive = false;
        }
        if matches!(self.phase, StreamPhase::Failed) {
            self.retry(cx);
        } else {
            self.reconcile_stream(cx);
        }
        if changed {
            cx.emit(ScreenEvent::VisibilityChanged);
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.billing_requested = false;
        if !self.shown {
            return;
        }
        self.shown = false;
        self.expanded = false;
        self.live_display_rect.set(None);
        self.resolution_menu_open = false;
        self.screenshot_copied = false;
        self.shutter_flash = None;
        self.screenshot_feedback_task = None;
        self.release_control(cx);
        self.reconcile_stream(cx);
        cx.emit(ScreenEvent::VisibilityChanged);
        cx.notify();
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded && self.shown
    }

    pub fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        let next = expanded && self.shown;
        if self.expanded == next {
            return;
        }
        self.expanded = next;
        self.live_display_rect.set(None);
        self.resolution_menu_open = false;
        // Fullscreen changes presentation only. Resizing the remote desktop
        // here would reset capture and reflow the other computer's windows.
        cx.notify();
    }

    pub fn toggle_expanded(&mut self, cx: &mut Context<Self>) {
        self.set_expanded(!self.expanded, cx);
    }

    pub(super) fn transport_status_line(&self) -> String {
        let label = match self.transport {
            Some(ActiveTransport::WebRtc) => WEBRTC_LABEL,
            Some(ActiveTransport::Rfb) => "RFB · Tight/JPEG",
            Some(ActiveTransport::LocalVnc) => "Local VNC",
            None => match self.phase {
                StreamPhase::Connecting => "Connecting…",
                StreamPhase::Asleep => "Asleep",
                StreamPhase::Failed => "Disconnected",
                StreamPhase::Idle | StreamPhase::Connected => "Idle",
            },
        };
        if self.phase != StreamPhase::Connected {
            return label.to_owned();
        }
        let mut parts = vec![label.to_owned()];
        if self.fps > 0 {
            parts.push(format!("{} fps", self.fps));
        }
        if self.transport == Some(ActiveTransport::WebRtc) {
            if self.stream_stats.received_kbps > 0 {
                parts.push(format!(
                    "{:.1} Mbps",
                    f64::from(self.stream_stats.received_kbps) / 1000.0
                ));
            }
            if let Some(rtt) = self.stream_stats.input_rtt_us {
                parts.push(format!("{:.1} ms RTT", f64::from(rtt) / 1000.));
            }
            if self.stream_stats.loss_permille > 0 {
                parts.push(format!(
                    "{:.1}% loss",
                    f64::from(self.stream_stats.loss_permille) / 10.0
                ));
            }
        }
        parts.join(" · ")
    }

    /// Input ownership changes independently of the decoded picture and connection.
    pub fn take_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.interactive
            || !self.can_control()
            || !self.is_shown(cx)
            || !self.live(cx)
            || self.command_tx.as_ref().is_none_or(|tx| tx.is_closed())
        {
            return;
        }
        if self.personal.is_some() {
            self.send_cmd(ScreenCommand::Control(true));
            if self.command_tx.as_ref().is_none_or(|tx| tx.is_closed()) {
                return;
            }
        }
        self.resolution_menu_open = false;
        self.interactive = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Manually changes the remote desktop resolution via RFB `SetDesktopSize`.
    /// Never called automatically on window or sidebar resize.
    pub fn set_resolution(&mut self, width: u16, height: u16, cx: &mut Context<Self>) {
        let width = (width & !1).clamp(320, 4096);
        let height = (height & !1).clamp(240, 4096);
        self.requested_resolution = (width, height);
        self.resolution_menu_open = false;
        if self.display_sleeping {
            self.wake_display(cx);
        }
        self.send_cmd(ScreenCommand::Resize { width, height });
        cx.notify();
    }

    /// Puts the virtual monitor display to sleep (pausing VNC streaming to save
    /// bandwidth/GPU while the cloud computer & Agent keep running in background).
    pub fn sleep_display(&mut self, cx: &mut Context<Self>) {
        if self.display_sleeping {
            return;
        }
        if let Some(key) = self.bound_machine() {
            self.forget(&key, cx);
        }
        self.display_sleeping = true;
        self.previews.stop(cx);
        self.previews.enabled = false;
        self.resolution_menu_open = false;
        self.shutter_flash = None;
        self.release_control(cx);
        if cfg!(test) || cx.reduce_motion() {
            self.display_transition = None;
            self.sleep_teardown_task = None;
            self.teardown_session(cx);
        } else {
            self.display_transition = Some((true, Instant::now()));
            self.sleep_teardown_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(230))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.display_sleeping {
                        s.teardown_session(cx);
                        s.display_transition = None;
                    }
                    s.sleep_teardown_task = None;
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    /// Wakes the virtual monitor display and immediately resumes the live VNC stream.
    pub fn wake_display(&mut self, cx: &mut Context<Self>) {
        if !self.display_sleeping {
            return;
        }
        self.display_sleeping = false;
        self.sleep_teardown_task = None;
        self.display_transition = if cfg!(test) || cx.reduce_motion() {
            None
        } else {
            Some((false, Instant::now()))
        };
        self.reconcile_stream(cx);
        cx.notify();
    }

    pub fn toggle_display_sleep(&mut self, cx: &mut Context<Self>) {
        if self.display_sleeping {
            self.wake_display(cx);
        } else {
            self.sleep_display(cx);
        }
    }

    /// Unified hardware monitor power button: sleeps/wakes the display, wakes a
    /// sleeping computer, turns screen streaming back on, or retries a dropped stream.
    pub fn press_power(&mut self, cx: &mut Context<Self>) {
        if self.personal.is_none() && self.local.is_none() && self.target.is_none() {
            return;
        }
        if let Some(local) = self.local_screen(cx) {
            match local {
                computer_mode::Screen::Asleep => {
                    self.wake(cx);
                    return;
                }
                computer_mode::Screen::Starting => return,
                _ => {}
            }
        }
        if self.local.is_none() && self.sandbox.availability() == ScreenAvailability::StreamOff {
            self.apply_setting(
                SandboxSettings {
                    screen_stream: Some(true),
                    ..Default::default()
                },
                cx,
            );
            return;
        }
        match self.phase {
            StreamPhase::Asleep => self.wake(cx),
            StreamPhase::Failed => self.retry(cx),
            _ => self.toggle_display_sleep(cx),
        }
    }

    #[cfg(test)]
    pub fn is_display_sleeping(&self) -> bool {
        self.display_sleeping
    }

    pub(super) fn set_resolution_menu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.resolution_menu_open != open {
            self.resolution_menu_open = open;
            cx.notify();
        }
    }

    pub(super) fn frame_dims(&self) -> Option<(u32, u32)> {
        self.surface.as_ref().map(ScreenSurface::dims)
    }

    pub fn current_resolution(&self) -> (u16, u16) {
        self.frame_dims()
            .or(self.last_frame_dims)
            .map(|(w, h)| {
                (
                    w.min(u32::from(u16::MAX)) as u16,
                    h.min(u32::from(u16::MAX)) as u16,
                )
            })
            .unwrap_or(self.requested_resolution)
    }

    pub fn release_control(&mut self, cx: &mut Context<Self>) {
        self.release_inputs();
        if self.interactive {
            if self.personal.is_some() {
                self.send_cmd(ScreenCommand::Control(false));
            }
            self.interactive = false;
            cx.notify();
        }
    }

    /// The Agent at work in this computer (`WorkspaceAgent::active`): the
    /// Header's Computer button marks it and its preview names it.
    pub fn set_operator(&mut self, operator: Option<SharedString>, cx: &mut Context<Self>) {
        if self.operator == operator {
            return;
        }
        self.operator = operator;
        cx.notify();
    }

    /// A picture of the screen to show: streaming, with a frame.
    pub(super) fn live(&self, cx: &App) -> bool {
        self.entry_available(cx)
            && self.authorized(cx)
            && self.streams(cx)
            && !self.display_sleeping
            && self.phase == StreamPhase::Connected
            && self.surface.is_some()
    }

    /// True whenever the physical monitor chassis (pure-black bezel + viewport +
    /// persistent hardware control bar below it) should stay mounted.
    /// The chassis and its buttons never vanish across connecting, waking,
    /// display-sleep, machine-asleep, stream-off, or disconnected states —
    /// inactive controls simply appear dimmed and non-clickable.
    pub(super) fn surface_ready(&self, cx: &App) -> bool {
        if self.personal.is_some() {
            return true;
        }
        if self.is_connecting_cloud(cx) {
            return true;
        }
        if !self.entry_available(cx) {
            return false;
        }
        if let Some(local) = self.local_screen(cx) {
            return matches!(
                local,
                computer_mode::Screen::Desktop { .. }
                    | computer_mode::Screen::Asleep
                    | computer_mode::Screen::Starting
            );
        }
        matches!(
            self.sandbox.availability(),
            ScreenAvailability::Stream { .. } | ScreenAvailability::StreamOff
        )
    }

    pub(super) fn shutter_opacity(&self, now: Instant) -> f32 {
        let Some(started) = self.shutter_flash else {
            return 0.;
        };
        let t = now.saturating_duration_since(started).as_secs_f32() / 0.14;
        if t >= 1. {
            0.
        } else {
            let inv = 1. - t;
            0.38 * inv * inv
        }
    }

    /// `(veil_alpha, scanline_alpha)` for the smooth display power-off / wake animation.
    pub(super) fn display_transition_visual(&self, now: Instant) -> (f32, f32) {
        let Some((going_asleep, started)) = self.display_transition else {
            return (0., 0.);
        };
        if going_asleep {
            let t = (now.saturating_duration_since(started).as_secs_f32() / 0.22).clamp(0., 1.);
            let eased = 1. - (1. - t).powi(3);
            let scanline = if (0.30..0.88).contains(&t) {
                let mid = (t - 0.30) / 0.58;
                (1. - (2. * mid - 1.).abs()).clamp(0., 1.) * 0.28
            } else {
                0.
            };
            (eased, scanline)
        } else {
            let t = (now.saturating_duration_since(started).as_secs_f32() / 0.26).clamp(0., 1.);
            let eased = 1. - (1. - t).powi(3);
            ((1. - eased).max(0.), 0.)
        }
    }

    /// Home borrows the same input handlers, transport and decoder as the drawer.
    /// It supplies its own measured viewport, irrespective of the drawer template.
    pub(crate) fn present_in_home(&mut self, home: bool, cx: &mut Context<Self>) {
        self.presentation = if home {
            Presentation::Home
        } else {
            Presentation::Workspace
        };
        self.release_control(cx);
        self.set_expanded(false, cx);
        self.resolution_menu_open = false;
        self.live_display_rect.set(None);
        self.viewport_bounds = None;
        self.motion.borrow_mut().forget();
        cx.notify();
    }

    pub(crate) fn retire_home_monitor(
        &mut self,
        target: &po_client::application::computers::ConnectionTarget,
        cx: &mut Context<Self>,
    ) {
        if self.in_home() && self.bound_machine().as_ref() == Some(target) {
            self.close(cx);
            self.bind_personal(None, cx);
            self.set_pending_cloud_project(None, cx);
            self.set_target(None, cx);
        }
        self.forget(target, cx);
    }

    pub(crate) fn forget_home_account(&mut self, cx: &mut Context<Self>) {
        if self.bound_machine().is_some() && !self.authorized(cx) {
            self.close(cx);
            self.bind_personal(None, cx);
            self.set_pending_cloud_project(None, cx);
            self.set_target(None, cx);
        }
        for (_, seen) in self.seen.drain() {
            if let Seen::Frame { surface, .. } = seen {
                surface.drop_gpu_resources(cx);
            }
        }
        self.restore_stills(cx);
        cx.notify();
    }

    pub(crate) fn in_home(&self) -> bool {
        self.presentation == Presentation::Home
    }

    fn inline(&self) -> bool {
        self.in_home() || self.drawer_skin.is_some()
    }

    pub(crate) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub(crate) fn home_monitor_ready(&self, cx: &App) -> bool {
        self.in_home() && self.is_shown(cx) && self.surface_ready(cx)
    }

    fn template_controls(&self) -> bool {
        // The official template also declares the individual button slots.
        // Only an actual override should lay those slots out independently.
        !self.in_home()
            && self
                .drawer_skin
                .as_ref()
                .is_some_and(|skin| skin.custom_screen_controls())
    }

    /// Space outside the rounded ADE monitor, distinct from its black bezel.
    /// Home allocates it around the whole stage; the default drawer pads its viewport.
    pub(crate) fn monitor_padding() -> f32 {
        theme::visuals::spacing().panel
    }

    /// Reserve the same space before a stream attaches so the monitor stays put.
    pub(crate) fn monitor_controls_height() -> f32 {
        motion::toolbar_height()
    }

    /// The zoom ends on the actual picture, not twelve pixels outside it.
    pub(crate) fn monitor_picture(&self, stage: Rect) -> Rect {
        let aspect = motion::aspect(self.frame_dims().or(self.last_frame_dims));
        Pose::in_drawer(self.primary_stage(stage), aspect, false).rect
    }

    fn render_inline(&self, entity: &Entity<Self>, stage: Rect, cx: &App) -> Option<AnyElement> {
        if !self.shown || stage.w <= 2. * motion::STAGE_BEZEL || stage.h <= 2. * motion::STAGE_BEZEL
        {
            return None;
        }
        let aspect = motion::aspect(self.frame_dims().or(self.last_frame_dims));
        let pose = Pose::in_drawer(self.primary_stage(stage), aspect, self.template_controls());
        let layout = ScreenLayout {
            stage,
            shown: Some(Shown {
                pose,
                place: Place::Stage,
                moving: false,
                crosses: false,
            }),
            effects_active: false,
        };
        self.render_live(entity, &layout, cx)
    }

    /// A template can move the viewport below the controls. Prefer its exact
    /// painted bounds; use the standard fit until the first drawer prepaint.
    pub(crate) fn drawer_display(&self, stage: Rect) -> Rect {
        if self.shown
            && !self.expanded
            && self.drawer_skin.is_some()
            && let Some(rect) = self.live_display_rect.get()
        {
            return rect;
        }
        // Match the drawer's padded viewport even before its first prepaint.
        let separate = self.template_controls();
        let pad = if separate {
            0.
        } else {
            Self::monitor_padding()
        };
        let stage = Rect::new(
            stage.x + pad,
            stage.y + pad,
            stage.w - 2. * pad,
            stage.h - 2. * pad,
        );
        let aspect = motion::aspect(self.frame_dims().or(self.last_frame_dims));
        Pose::in_drawer(self.primary_stage(stage), aspect, separate).rect
    }

    /// The machine this screen is bound to now, as the overview names it.
    pub(crate) fn bound_machine(
        &self,
    ) -> Option<po_client::application::computers::ConnectionTarget> {
        use po_client::application::computers::ConnectionTarget;
        if let Some((device, _)) = &self.personal {
            return Some(ConnectionTarget::Remote(device.clone()));
        }
        if self.local.is_some() {
            return None;
        }
        self.target
            .as_ref()
            .map(|target| ConnectionTarget::Cloud(target.project_id().to_owned()))
    }

    fn screen_binding(&self) -> Option<&Binding> {
        if let Some((_, binding)) = &self.personal {
            return Some(binding);
        }
        self.target.as_ref().map(SandboxTarget::binding)
    }

    fn authorized(&self, cx: &App) -> bool {
        self.screen_binding()
            .is_none_or(|binding| crate::features::cloud::account::binding_is_current(cx, binding))
    }

    /// Only for painting. A retained frame is never a live stream, input target
    /// or screenshot source. A new stream may borrow the wall's existing still
    /// only for the same account generation, machine and selected display.
    fn display_surface(&self, cx: &App) -> Option<&ScreenSurface> {
        if !self.authorized(cx) {
            return None;
        }
        if self.surface.is_some() || self.phase != StreamPhase::Connecting || self.display_sleeping
        {
            return self.surface.as_ref();
        }
        let key = self.bound_machine()?;
        let Seen::Frame {
            surface,
            binding,
            display_id,
            ..
        } = self.seen.get(&key)?
        else {
            return None;
        };
        (self.screen_binding() == Some(binding) && self.display_id == *display_id)
            .then_some(surface)
    }

    fn forget_bound_frame(&mut self, cx: &mut App) {
        if let Some(key) = self.bound_machine() {
            self.forget(&key, cx);
        }
        self.last_frame_dims = None;
        self.live_display_rect.set(None);
    }

    fn select_display(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.personal.is_none()
            || self.display_id.as_deref() == Some(id)
            || !self
                .capabilities
                .as_ref()
                .is_some_and(|c| c.select(Some(id)).is_some())
        {
            return;
        }
        // Retire the old image before changing its identity. Never relabel it.
        let multi = self.previews.enabled;
        self.teardown_session(cx);
        self.forget_bound_frame(cx);
        self.previews.enabled = multi;
        self.display_id = Some(id.to_owned());
        self.capabilities = None;
        self.reconcile_stream(cx);
        cx.notify();
    }

    /// A small still of the frame that is going away, unless the person
    /// switched the display off. Only remote machines can be bound.
    fn remember_frame(&mut self, surface: &ScreenSurface, cx: &mut App) {
        let Some(key) = self.bound_machine() else {
            return;
        };
        let Some(binding) = self.screen_binding().cloned() else {
            return;
        };
        if self.display_sleeping
            || !self.streams(cx)
            || !self.authorized(cx)
            || !self.entry_available(cx)
        {
            return;
        }
        // Twice the widest place it is shown in, on a dense display.
        if let Some(still) = surface.still(640) {
            let at_ms = crate::clock::now_ms();
            if let Some(device) = stills::parts(&key) {
                self.stills
                    .save(device, &still, at_ms, self.display_id.clone());
            }
            if let Some(Seen::Frame { surface, .. }) = self.seen.insert(
                key,
                Seen::Frame {
                    surface: still,
                    at_ms,
                    binding,
                    display_id: self.display_id.clone(),
                },
            ) {
                surface.drop_gpu_resources(cx);
            }
        }
    }

    fn forget(&mut self, key: &po_client::application::computers::ConnectionTarget, cx: &mut App) {
        if let Some(device) = stills::parts(key) {
            self.stills.remove(device);
        }
        self.drop_still(key, cx);
    }

    fn drop_still(
        &mut self,
        key: &po_client::application::computers::ConnectionTarget,
        cx: &mut App,
    ) {
        if let Some(Seen::Frame { surface, .. }) = self.seen.remove(key) {
            surface.drop_gpu_resources(cx);
        }
    }

    /// A Cloud Computer reports whether it has a desktop at all.
    fn note_sandbox(&mut self, cx: &mut App) {
        use po_client::application::computers::ConnectionTarget;
        let Some(target) = &self.target else {
            return;
        };
        let key = ConnectionTarget::Cloud(target.project_id().to_owned());
        let none = matches!(
            self.sandbox.availability(),
            ScreenAvailability::PlanRequired | ScreenAvailability::Install { pending: false }
        );
        if none {
            self.forget(&key, cx);
            self.seen.insert(key, Seen::NoScreen);
        } else if !self.streams(cx) {
            self.forget(&key, cx);
        } else if matches!(self.seen.get(&key), Some(Seen::NoScreen)) {
            self.seen.remove(&key);
        }
    }

    /// What the overview may show for `target` without connecting to it: the
    /// bound live picture, its state, or what this window last saw of it.
    pub(crate) fn glance(
        &self,
        target: &po_client::application::computers::ConnectionTarget,
        radius: f32,
        cx: &App,
    ) -> Glance {
        if target.is_local() {
            return Glance::Here;
        }
        #[cfg(feature = "dev-capture")]
        if let Some(surface) = self.lab_screens.get(target) {
            return Glance::Live(
                surface
                    .paint_contained(radius)
                    .size_full()
                    .into_any_element(),
            );
        }
        if self.bound_machine().as_ref() == Some(target) {
            if self.live(cx)
                && let Some(surface) = &self.surface
            {
                return Glance::Live(
                    surface
                        .paint_contained(radius)
                        .size_full()
                        .into_any_element(),
                );
            }
            if self.display_sleeping {
                return Glance::Off;
            }
            if self.phase == StreamPhase::Connecting {
                return match self.display_surface(cx) {
                    Some(surface) => Glance::Connecting(
                        surface
                            .paint_contained(radius)
                            .size_full()
                            .into_any_element(),
                    ),
                    None => Glance::Starting,
                };
            }
            match self.state(cx) {
                ScreenState::Asleep => return Glance::Asleep,
                ScreenState::Provisioning => return Glance::Starting,
                _ => {}
            }
        }
        match self.seen.get(target) {
            Some(Seen::Frame {
                surface,
                at_ms,
                binding,
                ..
            }) if crate::features::cloud::account::binding_is_current(cx, binding) => Glance::Last(
                surface
                    .paint_contained(radius)
                    .size_full()
                    .into_any_element(),
                *at_ms,
            ),
            Some(Seen::NoScreen) => Glance::NoScreen,
            _ => Glance::Off,
        }
    }

    /// The newest picture this window has of `target`, and when it was seen
    /// (`None` while it is live). It fills its place and is cut, not framed.
    /// `faded` leaves out the colour, for a computer that cannot be reached.
    pub(crate) fn last_picture(
        &self,
        target: &po_client::application::computers::ConnectionTarget,
        radius: f32,
        faded: bool,
        cx: &App,
    ) -> Option<(Canvas<()>, Option<i64>)> {
        #[cfg(feature = "dev-capture")]
        if let Some(surface) = self.lab_screens.get(target) {
            return Some((surface.paint_filling(radius, faded), None));
        }
        if self.bound_machine().as_ref() == Some(target) {
            if self.display_sleeping {
                return None;
            }
            if self.live(cx)
                && let Some(surface) = &self.surface
            {
                return Some((surface.paint_filling(radius, faded), None));
            }
        }
        match self.seen.get(target)? {
            Seen::Frame {
                surface,
                at_ms,
                binding,
                ..
            } if crate::features::cloud::account::binding_is_current(cx, binding) => {
                Some((surface.paint_filling(radius, faded), Some(*at_ms)))
            }
            _ => None,
        }
    }

    /// Where the screen is this frame over the main area at `stage`.
    /// Samples the motion, so the window calls it once per frame.
    pub fn layout(&self, stage: Rect, animate: bool, cx: &App) -> ScreenLayout {
        let aspect = motion::aspect(self.frame_dims().or(self.last_frame_dims));
        let now = Instant::now();
        let ready = self.surface_ready(cx);
        // A templated viewport is measured and painted in the same GPUI
        // frame as its siblings. Only the lightbox remains a window overlay.
        let shown = if ready && (!self.inline() || self.expanded) {
            let place = if self.shown {
                Place::Stage
            } else {
                Place::Away
            };
            let target = if self.expanded {
                Pose::at_modal(place, self.primary_stage(stage), aspect)
            } else {
                Pose::at(place, self.primary_stage(stage), aspect)
            };
            Some(self.motion.borrow_mut().frame(place, target, animate, now))
        } else {
            self.motion.borrow_mut().forget();
            None
        };
        let shutter_running = self
            .shutter_flash
            .is_some_and(|s| now.saturating_duration_since(s) < Duration::from_millis(150));
        let transition_running = self
            .display_transition
            .is_some_and(|(_, s)| now.saturating_duration_since(s) < Duration::from_millis(280));
        let led_breathing = self.display_sleeping
            || self.is_connecting_cloud(cx)
            || self.operator.is_some()
            || matches!(self.phase, StreamPhase::Connecting | StreamPhase::Asleep)
            || matches!(
                self.local_screen(cx),
                Some(computer_mode::Screen::Asleep | computer_mode::Screen::Starting)
            );
        let effects_active = animate
            && ready
            && self.shown
            && (shutter_running || transition_running || led_breathing);
        ScreenLayout {
            stage,
            shown,
            effects_active,
        }
    }

    fn on_preferences_changed(&mut self, cx: &mut Context<Self>) {
        let enabled = if self.personal.is_some() {
            true
        } else if self.local.is_some() {
            flags::computer_mode_enabled(&self.preferences, cx)
        } else {
            flags::cloud_screen_enabled(&self.preferences, cx)
        };
        if !enabled {
            let was_shown = self.shown;
            self.shown = false;
            self.expanded = false;
            self.interactive = false;
            self.teardown_session(cx);
            if was_shown {
                cx.emit(ScreenEvent::VisibilityChanged);
            }
        } else {
            self.reconcile_stream(cx);
        }
        cx.notify();
    }

    fn reconcile_stream(&mut self, cx: &mut Context<Self>) {
        let wants_stream = (self.personal.is_none() || self.shown)
            && self.authorized(cx)
            && self.entry_available(cx)
            && self.streams(cx)
            && !self.display_sleeping;
        if !wants_stream {
            self.teardown_session(cx);
            return;
        }
        if matches!(self.phase, StreamPhase::Idle) {
            self.start_stream(cx);
        }
    }

    pub(crate) fn needs_hours(&self) -> bool {
        self.failure == Some(po_client::application::screen::ScreenFailure::HoursExhausted)
            || self.last_error == Some(SandboxError::HoursExhausted)
    }
    pub(crate) fn resume_paid_screen(
        &mut self,
        expected: &po_client::application::computers::ConnectionTarget,
        cx: &mut Context<Self>,
    ) {
        if self.bound_machine().as_ref() != Some(expected) {
            return;
        }
        if self.personal.is_some() {
            if self.shown {
                self.retry(cx);
            }
            return;
        }
        // A paid receipt is not permission to stream. Re-read the original
        // sandbox, and leave activation to the user if it needs installation.
        let Some(target) = self.target.clone() else {
            return;
        };
        let requested = target.clone();
        let task = cx.background_spawn(async move {
            requested.refresh(&po_client::cloud_access::account::Cancellation::default())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if !s
                    .target
                    .as_ref()
                    .is_some_and(|current| current.same_instance(&target))
                    || s.personal.is_some()
                    || s.local.is_some()
                {
                    return;
                }
                match result {
                    Ok(next) => {
                        s.last_error = None;
                        s.sync_sandbox(target.project_id(), next, cx);
                        s.show(cx);
                    }
                    Err(error) => {
                        s.last_error = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    pub(super) fn retry(&mut self, cx: &mut Context<Self>) {
        self.display_sleeping = false;
        self.sleep_teardown_task = None;
        self.display_transition = None;
        self.resolution_menu_open = false;
        self.teardown_session(cx);
        self.reconcile_stream(cx);
        cx.notify();
    }

    pub(super) fn wake(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.local.as_ref().map(|r| r.id.clone()) {
            computer_mode::global(&self.preferences, cx).update(cx, |c, cx| c.wake(&id, cx));
            return;
        }
        cx.emit(ScreenEvent::WakeWorkspace);
        self.retry(cx);
    }

    /// `Put to sleep` (the computer on this computer).
    pub(super) fn sleep_local(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.local.as_ref().map(|r| r.id.clone()) {
            self.close(cx);
            computer_mode::global(&self.preferences, cx).update(cx, |c, cx| c.sleep(&id, cx));
        }
    }

    /// `Start desktop screen` (the computer on this computer).
    fn start_local_desktop(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.local.as_ref().map(|r| r.id.clone()) {
            computer_mode::global(&self.preferences, cx)
                .update(cx, |c, cx| c.provision_desktop(&id, cx));
        }
    }

    /// The display's address: its loopback port on this computer.
    pub(super) fn local_port(&self, cx: &App) -> Option<u16> {
        match self.local_screen(cx)? {
            computer_mode::Screen::Desktop { port } => Some(port),
            _ => None,
        }
    }

    /// The open screen where the main area measured last (window
    /// coordinates).
    pub(super) fn screen_bounds(&self) -> Option<Rect> {
        if let Some(rect) = self.live_display_rect.get() {
            return Some(rect);
        }
        if self.inline() && !self.expanded {
            // No painted picture yet. Never map input to the previous layout.
            return None;
        }
        let stage = self.viewport_bounds?;
        let stage = Rect::new(
            f32::from(stage.origin.x),
            f32::from(stage.origin.y),
            f32::from(stage.size.width),
            f32::from(stage.size.height),
        );
        let aspect = motion::aspect(self.frame_dims().or(self.last_frame_dims));
        Some(if self.expanded {
            motion::on_stage_modal(self.primary_stage(stage), aspect)
        } else {
            motion::on_stage(self.primary_stage(stage), aspect)
        })
    }

    /// The desktop pixel under `position`; none in the margin around it.
    pub(crate) fn pointer_at(&self, position: Point<Pixels>) -> Option<(u16, u16)> {
        if self.phase != StreamPhase::Connected || self.display_sleeping {
            return None;
        }
        let screen = self.screen_bounds()?;
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        if x < screen.x || y < screen.y || x >= screen.right() || y >= screen.bottom() {
            return None;
        }
        let (fw, fh) = self.frame_dims()?;
        let bounds = Bounds {
            origin: point(px(screen.x), px(screen.y)),
            size: size(px(screen.w), px(screen.h)),
        };
        map_pointer(bounds, position, fw, fh)
    }

    fn render_notice(
        &self,
        t: crate::theme::Theme,
        message: &'static str,
        button: Option<AnyElement>,
    ) -> AnyElement {
        let meta = theme::ty().ui.meta;
        let mut view = v_flex()
            .id("cloud-screen-notice")
            .debug_selector(|| "cloud-screen-notice".into())
            .size_full()
            .p(px(24.))
            .gap(px(14.))
            .items_center()
            .justify_center()
            .bg(t.canvas)
            .child(glyph::screen_glyph(40., 32., t.subtle, false))
            .child(
                div()
                    .max_w(px(320.))
                    .text_size(px(meta))
                    .line_height(relative(1.45))
                    .text_color(t.subtle)
                    .text_center()
                    .child(message),
            );
        if let Some(button) = button {
            view = view.child(button);
        }
        view.into_any_element()
    }

    fn notice_button(
        &self,
        id: &'static str,
        label: &'static str,
        disabled: bool,
        t: crate::theme::Theme,
        on_click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let meta = theme::ty().ui.meta;
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .px(px(12.))
            .py(px(4.))
            .rounded(px(metric::CONTROL_RADIUS))
            .border_1()
            .border_color(t.border_subtle)
            .text_size(px(meta))
            .line_height(relative(1.45))
            .text_color(if disabled { t.text_disabled } else { t.text })
            .when(!disabled, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(on_click))
            })
            .child(label)
            .into_any_element()
    }

    /// What keeps the computer on this computer from showing its desktop
    /// (`LocalComputerScreenView`): asleep, starting, or no desktop yet.
    fn render_local_notice(
        &self,
        t: crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use computer_mode::Screen;
        let notice = match self.local_screen(cx)? {
            Screen::Desktop { .. } => return None,
            Screen::Asleep => {
                let btn = self.notice_button(
                    "local-screen-wake",
                    tr("onboarding.computerMode.screen.wakeAction"),
                    false,
                    t,
                    |s, _, _, cx| s.wake(cx),
                    cx,
                );
                self.render_notice(
                    t,
                    tr("onboarding.computerMode.screen.asleepNote"),
                    Some(btn),
                )
            }
            Screen::Starting => self.render_notice(
                t,
                tr("onboarding.computerMode.screen.provisioningNote"),
                None,
            ),
            Screen::Workspace { can_start } => {
                let btn = can_start.then(|| {
                    self.notice_button(
                        "local-screen-start-desktop",
                        tr("onboarding.computerMode.screen.startDesktopAction"),
                        false,
                        t,
                        |s, _, _, cx| s.start_local_desktop(cx),
                        cx,
                    )
                });
                self.render_notice(
                    t,
                    tr("onboarding.computerMode.screen.workspaceReadyNote"),
                    btn,
                )
            }
        };
        Some(notice)
    }

    /// The computer on this computer this screen shows, if it is one.
    pub(super) fn is_local(&self) -> bool {
        self.local.is_some()
    }

    #[cfg(test)]
    pub fn local_for_test(&self) -> Option<&Record> {
        self.local.as_ref()
    }

    #[cfg(test)]
    pub fn local_screen_for_test(&self, cx: &App) -> Option<computer_mode::Screen> {
        self.local_screen(cx)
    }

    #[cfg(test)]
    pub fn set_reconnect_delay_for_test(&mut self, delay: Duration) {
        self.reconnect_delay = delay;
    }

    #[cfg(any(test, feature = "dev-capture"))]
    pub fn has_live_frame(&self) -> bool {
        self.phase == StreamPhase::Connected && self.surface.is_some()
    }

    #[cfg(feature = "dev-capture")]
    pub fn open_for_lab(&mut self, cx: &mut Context<Self>) {
        self.show(cx);
    }

    /// The screen in view stays on its way.
    #[cfg(feature = "dev-capture")]
    pub fn connecting_for_lab(&mut self, cx: &mut Context<Self>) {
        self.session_task = None;
        self.failure = None;
        self.phase = StreamPhase::Connecting;
        cx.notify();
    }

    /// A still picture stands in for the stream of `target`.
    #[cfg(feature = "dev-capture")]
    pub fn show_for_lab(
        &mut self,
        target: po_client::application::computers::ConnectionTarget,
        png: &[u8],
        cx: &mut Context<Self>,
    ) {
        let Ok(picture) = image::load_from_memory(png) else {
            return;
        };
        let mut picture = picture.to_rgba8();
        let (width, height) = picture.dimensions();
        for pixel in picture.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        if let Some(surface) =
            ScreenSurface::from_bgra_frame(po_client::server_access::screen::stream::ScreenFrame {
                width,
                height,
                bgra: picture.into_raw(),
            })
        {
            self.lab_screens.insert(target, surface);
        }
        cx.notify();
    }

    /// The picture kept of `target` from three hours ago.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn lab_last(
        &mut self,
        target: po_client::application::computers::ConnectionTarget,
        png: &[u8],
        cx: &mut Context<Self>,
    ) {
        if let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx)
            && let Some(surface) = ScreenSurface::from_png(png)
        {
            self.seen.insert(
                target,
                Seen::Frame {
                    surface,
                    at_ms: crate::clock::now_ms() - 3 * 60 * 60 * 1_000,
                    binding,
                    display_id: None,
                },
            );
            cx.notify();
        }
    }

    #[cfg(feature = "dev-capture")]
    pub fn is_asleep_for_lab(&self) -> bool {
        self.phase == StreamPhase::Asleep
    }

    #[cfg(any(test, feature = "dev-capture"))]
    pub fn operator_for_lab(&self) -> Option<&SharedString> {
        self.operator.as_ref()
    }

    /// The screen is still on its way somewhere.
    #[cfg(feature = "dev-capture")]
    pub fn moving_for_lab(&self) -> bool {
        self.motion.borrow().moving()
    }

    #[cfg(test)]
    pub fn frame_dimensions(&self) -> Option<(u32, u32)> {
        self.frame_dims()
    }

    #[cfg(test)]
    pub fn availability_for_test(&self) -> ScreenAvailability {
        self.sandbox.availability()
    }

    #[cfg(test)]
    pub fn is_asleep_for_test(&self) -> bool {
        self.phase == StreamPhase::Asleep
    }

    #[cfg(test)]
    pub fn is_failed_for_test(&self) -> bool {
        self.phase == StreamPhase::Failed
    }
}

impl Render for MachineScreen {
    /// The main area while the screen is open: non-monitor setup notices
    /// (preview, plan required, install, unavailable), or the interactive stage
    /// surface over which `render_live` continuously paints the physical monitor
    /// bezel, screen states (live/connecting/asleep/off/disconnected), and
    /// persistent bottom hardware controls.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        if !self.surface_ready(cx) {
            if let Some(notice) = self.render_local_notice(t, cx) {
                return notice;
            }
            match self.sandbox.availability() {
                ScreenAvailability::Preview => {
                    return self.render_notice(t, tr("cloud.sandbox.screen.preview-note"), None);
                }
                ScreenAvailability::PlanRequired => {
                    return self.render_notice(t, tr("cloud.settings.computer.planRequired"), None);
                }
                ScreenAvailability::Install { pending: true } => {
                    return self.render_notice(t, tr("cloud.sandbox.screen.install-pending"), None);
                }
                ScreenAvailability::Install { pending: false } => {
                    let btn = self.notice_button(
                        "cloud-screen-install",
                        tr("cloud.sandbox.screen.install"),
                        self.saving,
                        t,
                        |s, _, _, cx| {
                            s.apply_setting(
                                SandboxSettings {
                                    desktop: Some(true),
                                    apply_now: Some(true),
                                    ..Default::default()
                                },
                                cx,
                            );
                        },
                        cx,
                    );
                    return self.render_notice(
                        t,
                        tr("cloud.sandbox.screen.not-installed"),
                        Some(btn),
                    );
                }
                ScreenAvailability::Unavailable => {
                    return self.render_notice(t, tr("cloud.sandbox.screen.unavailable"), None);
                }
                ScreenAvailability::Stream { .. } | ScreenAvailability::StreamOff => {}
            }
        }

        let entity = cx.entity();
        if self.expanded && self.inline() {
            // The modal owns focus and the only live toolbar while enlarged.
            return div().size_full().into_any_element();
        }
        let input = div()
            .id("cloud-screen-stage")
            .debug_selector(|| "cloud-screen-stage".into())
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .when(!self.inline(), |d| d.bg(t.auxiliary()))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_modifiers_changed(cx.listener(Self::on_modifiers));
        if self.inline() {
            let view = entity.clone();
            let picture =
                crate::ui::layout::with_bounds("screen-stage-measure", move |bounds, _, cx| {
                    let screen = view.read(cx);
                    screen.live_display_rect.set(None);
                    let stage = Rect::new(
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    );
                    screen
                        .render_inline(&view, stage, cx)
                        .unwrap_or_else(|| div().into_any_element())
                })
                .size_full();
            let separate = self.template_controls();
            let input = input
                .when(!self.in_home() && !separate, |d| {
                    d.p(px(Self::monitor_padding()))
                })
                .child(picture)
                .into_any_element();
            return if separate {
                self.drawer_page(&entity, input, cx)
            } else {
                input
            };
        }
        input
            .child(
                canvas(
                    move |bounds, _, cx| {
                        entity.update(cx, |s, cx| s.update_viewport_bounds(bounds, cx));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}
