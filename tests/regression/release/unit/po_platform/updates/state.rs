use super::*;
use core::prelude::v1::test;

fn state(status: Status, available: Option<&str>) -> UpdateState {
    UpdateState {
        status,
        available_version: available.map(str::to_owned),
        ..UpdateState::new(Channel::Stable, "0.4.4".into(), None, true)
    }
}

/// `desktopUpdateTitlebarModel.test.ts` and the service's monotonic guard.
#[test]
fn only_a_newer_same_channel_version_is_ever_offered() {
    let newer = state(Status::Downloaded, Some("0.4.5")).enforce_monotonic();
    assert_eq!(newer.status, Status::Downloaded);
    let same = state(Status::Available, Some("0.4.4")).enforce_monotonic();
    assert_eq!((same.status, same.error), (Status::NotAvailable, None));
    let cross = state(Status::Available, Some("0.4.5-internal.1")).enforce_monotonic();
    assert_eq!(cross.status, Status::Error);
    assert_eq!(cross.error.as_deref(), Some(INVALID_CANDIDATE));
    assert_eq!(cross.available_version, None);
    let idle = state(Status::Idle, None).enforce_monotonic();
    assert_eq!(idle.status, Status::Idle);
}

#[test]
fn the_titlebar_shows_only_what_it_can_act_on() {
    assert_eq!(titlebar(&state(Status::Available, Some("0.4.5"))), None);
    let manual = UpdateState {
        automatically_download: false,
        ..state(Status::Available, Some("0.4.5"))
    };
    assert_eq!(titlebar(&manual), Some(Titlebar::Available));
    assert_eq!(
        titlebar(&state(Status::Downloaded, Some("0.4.5"))),
        Some(Titlebar::Ready)
    );
    assert_eq!(
        titlebar(&state(Status::Installing, Some("0.4.5"))),
        Some(Titlebar::Installing)
    );
    assert_eq!(titlebar(&state(Status::Downloading, Some("0.4.5"))), None);
    let initial = UpdateState::new(Channel::Dev, "0.1.0".into(), Some("off".into()), true);
    assert_eq!(initial.status, Status::Disabled);
}

#[test]
fn titlebar_hides_nonactionable_states_even_when_a_candidate_is_present() {
    for status in [
        Status::Disabled,
        Status::Idle,
        Status::Checking,
        Status::NotAvailable,
        Status::Available,
        Status::Downloading,
        Status::Error,
    ] {
        assert_eq!(titlebar(&state(status, Some("0.4.5"))), None, "{status:?}");
    }
}

#[test]
fn titlebar_refuses_stale_cross_channel_and_malformed_candidates_in_every_actionable_state() {
    for status in [Status::Available, Status::Downloaded, Status::Installing] {
        for candidate in [
            Some("0.4.4"),
            Some("0.4.3"),
            Some("0.4.5-internal.1"),
            None,
            Some("v0.4.5"),
            Some("0.4.5+build"),
        ] {
            let mut offered = state(status, candidate);
            offered.automatically_download = false;
            assert_eq!(titlebar(&offered), None, "{status:?} {candidate:?}");
        }
        let mut internal = state(status, Some("0.4.4-internal.81"));
        internal.channel = Channel::Internal;
        internal.current_version = "0.4.4-internal.80".into();
        internal.automatically_download = false;
        assert!(titlebar(&internal).is_some());
        internal.available_version = Some("0.4.4-internal.79".into());
        assert_eq!(titlebar(&internal), None);
    }
}
