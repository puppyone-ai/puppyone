use super::groups;
use core::prelude::v1::test;

fn keys_in(group_id: &str, account: bool, hosts: bool) -> Vec<&'static str> {
    groups(account, hosts)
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
        groups(true, true)
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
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
    assert_eq!(keys_in("markdown", true, true), ["markdownBlockDrag"]);
    assert_eq!(
        keys_in("imports", true, true),
        ["otherAppImports", "startWithAgent"]
    );
}

/// HX-1: the Other computers switch follows the release gate, not the
/// account; paid compute follows the account.
#[test]
fn the_other_computers_switch_shows_only_past_the_release_gate() {
    assert_eq!(
        keys_in("cloud", true, false),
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
        keys_in("cloud", true, true),
        [
            "cloudWorkspace",
            "cloudComputerScreen",
            "isolatedAgentSandboxes",
            "computerMode",
            "hostDevices",
            "payments",
            "flowFiles"
        ]
    );
    assert_eq!(
        keys_in("cloud", false, false),
        [
            "cloudWorkspace",
            "cloudComputerScreen",
            "isolatedAgentSandboxes",
            "computerMode",
            "flowFiles"
        ]
    );
}
