//! Intent-based Cloud Compute wake policy (`IntentWakeRouter`).
//!
//! Control-plane reads (listing sessions, reading transcripts, viewing saved
//! versions, glancing at a sleeping computer) must never wake a sleeping Cloud
//! sandbox. Only explicit compute intents ([`WakeReason`]) or visible
//! compute-dependent surfaces ([`ComputeSurface::requires_compute`]) wake or
//! attach the Compute / Sandbox Plane.

/// Explicit user compute intents accepted by the wake router. Read-only
/// history browsing never wakes a sleeping Cloud sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeReason {
    /// User started a new chat or selected a Cloud Machine in the Place picker.
    NewChat,
    /// User typed non-empty draft text in a Cloud Chat composer (400ms debounced).
    TypingIntent,
    /// User opened or switched to a compute-dependent surface (`Files`,
    /// `Preview`, `Screen`, `CloudHistory`) while viewing a Cloud card.
    ComputeSurfaceVisible,
    /// User submitted a prompt while the Compute Plane was not yet `Live`.
    Submit,
}

/// A UI surface that a desktop drawer or mobile screen can display for a Cloud
/// Computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeSurface {
    /// Read-only chat transcript, session list, or saved-version list.
    ChatHistory,
    /// Compact ambient screen thumbnail / island glance (never wakes).
    ScreenGlance,
    /// Live Cloud file explorer (`Files`).
    Files,
    /// Opened document preview / editor (`Preview`).
    Preview,
    /// Interactive live Cloud Computer desktop (`Screen`).
    Screen,
    /// Live Cloud workspace history sidebar (`CloudHistory`).
    CloudHistory,
    /// Embedded web browser preview (`Browser`).
    Browser,
    /// Local Git changes view (`Git`).
    Git,
    /// Computer overview / appearance / settings (`Settings`).
    Settings,
    /// Remote Server tools (`ComputerTools`).
    ComputerTools,
}

impl ComputeSurface {
    /// Whether displaying this surface requires a live Cloud sandbox/workspace.
    pub const fn requires_compute(self) -> bool {
        matches!(
            self,
            Self::Files | Self::Preview | Self::Screen | Self::CloudHistory
        )
    }

    /// The [`WakeReason`] implied by explicitly opening this surface, or `None`
    /// for read-only surfaces that must never wake a sleeping machine.
    pub const fn wake_reason(self) -> Option<WakeReason> {
        if self.requires_compute() {
            Some(WakeReason::ComputeSurfaceVisible)
        } else {
            None
        }
    }
}

/// Snapshot of a Cloud Computer's current Compute Plane and visible UI context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComputePlaneSnapshot {
    /// Whether the machine's Compute Plane is already known to be live.
    pub compute_live: bool,
    /// Whether a warm workspace handle is already open for this machine (`0ms` hit).
    pub workspace_warm: bool,
    /// Whether a compute-dependent surface (`Files`, `Preview`, `Screen`,
    /// `CloudHistory`) is currently visible.
    pub compute_surface_visible: bool,
    /// Whether the active outer shell treats Files as the primary surface
    /// (desktop IDE / Files view). Always `false` in Agent view and on mobile.
    pub files_primary: bool,
}

/// What the Server should do with the Cloud Computer's Compute Plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeDecision {
    /// Leave the Compute Plane untouched (either read-only browsing while
    /// sleeping, or compute is already live with no workspace attach needed).
    DoNotWake,
    /// Silently pre-warm the sandbox in the background without switching or
    /// attaching the full workspace UI.
    PrewarmBackground,
    /// Open or attach the Cloud workspace (waking the sandbox if needed).
    OpenWorkspace,
}

impl WakeDecision {
    /// Whether this decision triggers compute wake or workspace attachment.
    pub const fn wakes_compute(self) -> bool {
        !matches!(self, Self::DoNotWake)
    }
}

/// Whether a surface that is (`visible`) showing `surface` requires Cloud compute.
pub const fn surface_needs_compute(visible: bool, surface: ComputeSurface) -> bool {
    visible && surface.requires_compute()
}

/// Pure wake decision for a Cloud Computer given an optional explicit intent
/// (`None` = read-only browsing) and the current Compute Plane snapshot.
pub const fn decide_wake(reason: Option<WakeReason>, state: ComputePlaneSnapshot) -> WakeDecision {
    match reason {
        Some(WakeReason::ComputeSurfaceVisible | WakeReason::NewChat) => {
            WakeDecision::OpenWorkspace
        }
        Some(WakeReason::TypingIntent | WakeReason::Submit) => {
            if state.compute_surface_visible {
                WakeDecision::OpenWorkspace
            } else if !state.compute_live {
                WakeDecision::PrewarmBackground
            } else {
                WakeDecision::DoNotWake
            }
        }
        None => {
            if state.files_primary || state.workspace_warm || state.compute_surface_visible {
                WakeDecision::OpenWorkspace
            } else {
                WakeDecision::DoNotWake
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/application/account/wake_policy.rs"]
mod unit_tests;
