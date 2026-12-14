use super::*;
use core::prelude::v1::test;

#[test]
fn a_folder_reaches_beyond_this_computer_only_through_devices_or_a_copy() {
    let mut audience = ProjectAudience::default();
    assert!(!audience.any());
    assert!(audience.only_this_computer());
    audience.team = Some(Team {
        copy: Some(CloudCopy {
            open: Some(AudienceAction::OpenCloud("p".into())),
            ..Default::default()
        }),
    });
    assert!(audience.any());
    assert!(!audience.only_this_computer());
    let devices = ProjectAudience {
        devices: Some(Devices {
            on: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    assert!(!devices.only_this_computer());
}

/// `OtherComputersLabel`: the general words before any computer is
/// known, then the one, then the first and how many others; paused
/// sharing says so.
#[test]
fn the_other_computers_are_named_as_a_person_says_them() {
    crate::localization::set_current("en");
    let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(other_computers(&[], false), "Your other computers");
    assert_eq!(
        other_computers(&names(&["Studio Mac"]), false),
        "Studio Mac"
    );
    assert_eq!(
        other_computers(&names(&["Studio Mac", "Office PC"]), false),
        "Studio Mac and 1 other"
    );
    assert_eq!(
        other_computers(&names(&["Studio Mac", "Office PC", "Mini"]), true),
        "Studio Mac and 2 others · Paused"
    );
}

#[test]
fn nothing_to_say_is_no_audience() {
    assert!(!ProjectAudience::default().any());
    let devices = ProjectAudience {
        devices: Some(Devices::default()),
        ..Default::default()
    };
    assert!(devices.any());
    assert!(devices.only_this_computer());
}
