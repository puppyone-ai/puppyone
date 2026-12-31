use super::*;
use crate::cloud_access::projects::ProjectAppearance;
use core::prelude::v1::test;

#[test]
fn creation_picker_prefers_unused_retro_shapes_and_non_neutral_colors_without_repeats() {
    let shapes = ComputerShape::CLOUD_PICKER_ORDER;
    let colors = COMPUTER_COLORS;
    let first = CloudAppearancePool::new(&HashSet::new(), &HashSet::new(), None);
    assert_eq!(first.shapes, shapes);
    assert_eq!(first.colors, colors[1..]);
    let previous = Some((shapes[0], colors[1]));
    let remaining = CloudAppearancePool::new(
        &shapes[1..].iter().copied().collect(),
        &colors[2..].iter().copied().collect(),
        previous,
    );
    assert_eq!(remaining.shapes, [shapes[0]]);
    assert_eq!(remaining.colors, [colors[1]]);
    let full = CloudAppearancePool::new(
        &shapes.into_iter().collect(),
        &colors.into_iter().collect(),
        previous,
    );
    assert_eq!(full.shapes, shapes[1..]);
    assert_eq!(full.colors.len(), colors.len() - 1);
    assert!(!full.colors.contains(&colors[1]));
    assert_eq!(full.colors[0], colors[0]);
}

#[test]
fn creation_name_comparison_trims_and_folds_the_visible_catalog() {
    let names = CloudNames::from_visible([" BONDI ", "bondi 2", "Bondi 4", "apple"]);
    assert_eq!(names.suggest("Bondi"), "Bondi 3");
    assert_eq!(names.suggest("Cube"), "Cube");
}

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
