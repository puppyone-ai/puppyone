use super::*;
use crate::workspace::cloud::services::ProjectAppearance;
use core::prelude::v1::test;

fn entry(id: &str, can_rename: bool, color: Option<u32>) -> CloudEntry {
    CloudEntry {
        id: id.into(),
        name: id.into(),
        can_rename,
        appearance: color.map(|c| ProjectAppearance {
            version: 1,
            shape: Some("macpro13".into()),
            color: Some(format!("#{c:06X}")),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn sync_and_resolve_identities_respect_unsynced_and_assign_distinct_defaults() {
    let mut own = HashMap::new();
    let mut unsynced = BTreeSet::new();
    let mut defaults = HashMap::new();

    own.insert(
        "mine".into(),
        normalize_identity(ComputerIdentity {
            name: Some("  Studio  ".into()),
            color: COMPUTER_COLORS[5],
            ..ComputerIdentity::cloud_deterministic("mine")
        }),
    );
    assert_eq!(own["mine"].name.as_deref(), Some("Studio"));
    unsynced.insert("mine".into());

    let entries = vec![
        entry("mine", true, Some(COMPUTER_COLORS[3])),
        entry("saved", true, Some(COMPUTER_COLORS[4])),
        entry("fresh-a", true, None),
        entry("fresh-b", true, None),
    ];

    assert!(sync_cloud_appearances(
        &mut own,
        &mut unsynced,
        &mut defaults,
        &entries
    ));
    // Unsynced local choice is preserved even when the server still has an older color.
    assert_eq!(own["mine"].color, COMPUTER_COLORS[5]);
    assert_eq!(own["saved"].color, COMPUTER_COLORS[4]);
    assert_eq!(own["saved"].shape, ComputerShape::MacPro13);

    let resolved = resolve_identities(&own, &defaults, &["mine", "saved", "fresh-a", "fresh-b"]);
    assert!(resolved.contains_key("local"));
    assert_eq!(resolved["mine"].color, COMPUTER_COLORS[5]);
    assert_ne!(resolved["fresh-a"].color, resolved["fresh-b"].color);

    // Stateless helper resolves saved appearances and collision-free defaults identically.
    let stateless = resolve_cloud_entries(&entries);
    assert!(!stateless.contains_key("local"));
    assert_eq!(stateless["mine"].color, COMPUTER_COLORS[3]);
    assert_eq!(stateless["saved"].color, COMPUTER_COLORS[4]);
    assert_ne!(stateless["fresh-a"].color, stateless["fresh-b"].color);
}
