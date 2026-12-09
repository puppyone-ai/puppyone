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
    /// Remote host tools (`HostTools`).
    HostTools,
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

/// What the host should do with the Cloud Computer's Compute Plane.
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
mod unit_tests {
    use super::*;

    fn sleeping() -> ComputePlaneSnapshot {
        ComputePlaneSnapshot::default()
    }

    #[test]
    fn read_only_browsing_never_wakes_sleeping_compute() {
        let decision = decide_wake(None, sleeping());
        assert_eq!(decision, WakeDecision::DoNotWake);
        assert!(!decision.wakes_compute());

        // Read-only surfaces map to None and stay asleep when compute is cold.
        for surface in [
            ComputeSurface::ChatHistory,
            ComputeSurface::ScreenGlance,
            ComputeSurface::Browser,
            ComputeSurface::Git,
            ComputeSurface::Settings,
            ComputeSurface::HostTools,
        ] {
            assert!(!surface.requires_compute(), "{surface:?}");
            assert_eq!(surface.wake_reason(), None, "{surface:?}");
            assert!(!surface_needs_compute(true, surface), "{surface:?}");
            assert_eq!(
                decide_wake(surface.wake_reason(), sleeping()),
                WakeDecision::DoNotWake,
                "{surface:?}"
            );
        }
    }

    #[test]
    fn read_only_browsing_attaches_only_when_warm_drawer_visible_or_files_primary() {
        assert_eq!(
            decide_wake(
                None,
                ComputePlaneSnapshot {
                    workspace_warm: true,
                    ..sleeping()
                }
            ),
            WakeDecision::OpenWorkspace
        );
        assert_eq!(
            decide_wake(
                None,
                ComputePlaneSnapshot {
                    compute_surface_visible: true,
                    ..sleeping()
                }
            ),
            WakeDecision::OpenWorkspace
        );
        assert_eq!(
            decide_wake(
                None,
                ComputePlaneSnapshot {
                    files_primary: true,
                    ..sleeping()
                }
            ),
            WakeDecision::OpenWorkspace
        );
        // Live compute alone without a warm handle or compute surface still does not force open.
        assert_eq!(
            decide_wake(
                None,
                ComputePlaneSnapshot {
                    compute_live: true,
                    ..sleeping()
                }
            ),
            WakeDecision::DoNotWake
        );
    }

    #[test]
    fn compute_surfaces_imply_compute_surface_visible_reason() {
        for surface in [
            ComputeSurface::Files,
            ComputeSurface::Preview,
            ComputeSurface::Screen,
            ComputeSurface::CloudHistory,
        ] {
            assert!(surface.requires_compute(), "{surface:?}");
            assert_eq!(
                surface.wake_reason(),
                Some(WakeReason::ComputeSurfaceVisible),
                "{surface:?}"
            );
            assert!(surface_needs_compute(true, surface), "{surface:?}");
            assert!(!surface_needs_compute(false, surface), "{surface:?}");
            assert_eq!(
                decide_wake(surface.wake_reason(), sleeping()),
                WakeDecision::OpenWorkspace,
                "{surface:?}"
            );
        }
    }

    #[test]
    fn four_explicit_wake_reasons_follow_tiered_intent_matrix() {
        // 1. NewChat always opens workspace.
        assert_eq!(
            decide_wake(Some(WakeReason::NewChat), sleeping()),
            WakeDecision::OpenWorkspace
        );

        // 2. ComputeSurfaceVisible always opens workspace.
        assert_eq!(
            decide_wake(Some(WakeReason::ComputeSurfaceVisible), sleeping()),
            WakeDecision::OpenWorkspace
        );

        // 3. TypingIntent pre-warms in background when sleeping and drawer closed,
        //    opens workspace when a compute surface is visible, and is a no-op when live.
        assert_eq!(
            decide_wake(Some(WakeReason::TypingIntent), sleeping()),
            WakeDecision::PrewarmBackground
        );
        assert_eq!(
            decide_wake(
                Some(WakeReason::TypingIntent),
                ComputePlaneSnapshot {
                    compute_surface_visible: true,
                    ..sleeping()
                }
            ),
            WakeDecision::OpenWorkspace
        );
        assert_eq!(
            decide_wake(
                Some(WakeReason::TypingIntent),
                ComputePlaneSnapshot {
                    compute_live: true,
                    ..sleeping()
                }
            ),
            WakeDecision::DoNotWake
        );

        // 4. Submit follows the same tiered contract as TypingIntent.
        assert_eq!(
            decide_wake(Some(WakeReason::Submit), sleeping()),
            WakeDecision::PrewarmBackground
        );
        assert_eq!(
            decide_wake(
                Some(WakeReason::Submit),
                ComputePlaneSnapshot {
                    compute_surface_visible: true,
                    ..sleeping()
                }
            ),
            WakeDecision::OpenWorkspace
        );
        assert_eq!(
            decide_wake(
                Some(WakeReason::Submit),
                ComputePlaneSnapshot {
                    compute_live: true,
                    ..sleeping()
                }
            ),
            WakeDecision::DoNotWake
        );
    }
}
