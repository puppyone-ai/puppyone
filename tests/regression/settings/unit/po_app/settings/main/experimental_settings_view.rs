use super::groups;
use core::prelude::v1::test;

fn keys_in(group_id: &str, account: bool) -> Vec<&'static str> {
    groups(account)
        .into_iter()
        .find(|(id, _)| *id == group_id)
        .map(|(_, rows)| rows.into_iter().map(|row| row.key).collect())
        .unwrap()
}

/// Experimental holds only what is on trial; the view and the window's
/// options moved to Appearance.
#[test]
fn experimental_groups_list_only_supported_native_settings() {
    crate::localization::set_current("en");
    assert_eq!(
        groups(true).iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        ["markdown", "imports", "cloud"]
    );
    let prefs = crate::features::settings::Preferences::default();
    assert!(prefs.experimental.hide_home_view_controls);
    assert_eq!(
        prefs.experimental.left_sidebar_layout,
        crate::features::settings::LeftSidebarLayout::ComputerGrid
    );
    assert!(!prefs.experimental.left_sidebar_hide_computer_logo);
    assert!(prefs.experimental.left_sidebar_section_preview_cap);
    assert!(!prefs.experimental.left_sidebar_rail_two_line);
    assert!(!prefs.experimental.left_sidebar_grid_two_line);
    assert_eq!(
        prefs.experimental.left_sidebar_card_mark,
        crate::features::settings::LeftSidebarCardMark::Minimap
    );
    let serialized = serde_json::to_value(&prefs).unwrap();
    assert_eq!(
        serialized["experimental"]["left_sidebar_layout"],
        "computer_grid"
    );
    assert_eq!(
        serialized["experimental"]["left_sidebar_card_mark"],
        "minimap"
    );
    for (raw, expected) in [
        // Installs that kept the old default open on the grid.
        (
            "default",
            crate::features::settings::LeftSidebarLayout::ComputerGrid,
        ),
        ("arc", crate::features::settings::LeftSidebarLayout::Arc),
        ("tree", crate::features::settings::LeftSidebarLayout::Tree),
        (
            "computer_rail",
            crate::features::settings::LeftSidebarLayout::ComputerRail,
        ),
        (
            "computer_grid",
            crate::features::settings::LeftSidebarLayout::ComputerGrid,
        ),
        (
            "machine_sections",
            crate::features::settings::LeftSidebarLayout::MachineSections,
        ),
        (
            "two_line",
            crate::features::settings::LeftSidebarLayout::TwoLine,
        ),
        (
            "machine_devin",
            crate::features::settings::LeftSidebarLayout::TwoLine,
        ),
    ] {
        let mut json = serialized.clone();
        json["experimental"]["left_sidebar_layout"] = serde_json::json!(raw);
        let parsed: crate::features::settings::Preferences = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.experimental.left_sidebar_layout, expected);
    }
    let mut badge_json = serialized.clone();
    badge_json["experimental"]["left_sidebar_card_mark"] = serde_json::json!("badge");
    let parsed: crate::features::settings::Preferences =
        serde_json::from_value(badge_json).unwrap();
    assert_eq!(
        parsed.experimental.left_sidebar_card_mark,
        crate::features::settings::LeftSidebarCardMark::Badge
    );
    assert_eq!(keys_in("markdown", true), ["markdownBlockDrag"]);
    assert_eq!(
        keys_in("imports", true),
        ["otherAppImports", "startWithAgent"]
    );
}

#[test]
fn computer_access_is_not_an_experiment_and_payments_still_require_an_account() {
    assert_eq!(
        keys_in("cloud", true),
        [
            "cloudWorkspace",
            "cloudComputerScreen",
            "isolatedAgentSandboxes",
            "computerMode",
            "payments",
            "flowFiles"
        ]
    );
    assert_eq!(
        keys_in("cloud", false),
        [
            "cloudWorkspace",
            "cloudComputerScreen",
            "isolatedAgentSandboxes",
            "computerMode",
            "flowFiles"
        ]
    );
}

#[test]
fn iphone_mirroring_requires_an_explicit_opt_in_even_after_upgrade() {
    use crate::features::settings::Preferences;
    let mut prefs = Preferences::default();
    assert!(!prefs.experimental.iphone_mirroring);
    prefs.experimental.iphone_mirroring = true;
    let mut saved = serde_json::to_value(&prefs).unwrap();
    let restored: Preferences = serde_json::from_value(saved.clone()).unwrap();
    assert!(restored.experimental.iphone_mirroring);
    saved["experimental"]
        .as_object_mut()
        .unwrap()
        .remove("iphone_mirroring");
    let legacy: Preferences = serde_json::from_value(saved).unwrap();
    assert!(!legacy.experimental.iphone_mirroring);
}
