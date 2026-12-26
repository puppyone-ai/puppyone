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
        ComputeSurface::ComputerTools,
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
