//! Native `ExperimentalSettingsView`: the switches still on trial, backed by
//! native consumers. The workspace view and the ADE sidebar's and IDE
//! window's options live on Appearance (`workspace_view_settings_view`).
use super::super::{
    preference_types::Preferences, settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::Page;
use crate::{
    localization::t as tr,
    ui::components::{
        Segment, SegmentedControl, SettingRow, SettingsSection, SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};

type Get = fn(&Preferences) -> bool;
type Set = fn(&mut Preferences, bool);
struct Setting {
    key: &'static str,
    title_key: Option<&'static str>,
    get: Get,
    set: Set,
    /// `(false label, true label)` for segment rows.
    choices: Option<(&'static str, &'static str)>,
}
macro_rules! setting {
    ($key:literal, $($field:ident).+) => {
        Setting { key: $key, title_key: None, get: |p| p.$($field).+, set: |p, v| p.$($field).+ = v, choices: None }
    };
    ($key:literal, $($field:ident).+, $off:literal, $on:literal) => {
        Setting { key: $key, title_key: None, get: |p| p.$($field).+, set: |p, v| p.$($field).+ = v, choices: Some(($off, $on)) }
    };
}
/// Supported experimental groups. `hostDevices` shows only while Other
/// computers passes its release gate; `payments` only while accounts are
/// available.
fn groups(
    account_available: bool,
    host_devices_available: bool,
) -> Vec<(&'static str, Vec<Setting>)> {
    let mut cloud = vec![
        setting!("cloudWorkspace", experimental.cloud_workspace),
        setting!("cloudComputerScreen", experimental.cloud_computer_screen),
        setting!(
            "isolatedAgentSandboxes",
            experimental.isolated_agent_sandboxes
        ),
        setting!("computerMode", experimental.computer_mode),
    ];
    if host_devices_available {
        // `useHostDevicesAvailable`: the owner's other computers.
        cloud.push(setting!("hostDevices", experimental.host_devices));
    }
    if account_available {
        cloud.push(setting!("payments", experimental.payments));
    }
    cloud.push(setting!("flowFiles", experimental.puppy_flow_files));
    vec![
        (
            "markdown",
            vec![setting!(
                "markdownBlockDrag",
                experimental.markdown_block_drag
            )],
        ),
        (
            "imports",
            vec![
                setting!("otherAppImports", experimental.other_app_imports),
                setting!("startWithAgent", experimental.start_with_agent),
            ],
        ),
        ("cloud", cloud),
    ]
}
impl SettingsWorkspaceSurface {
    pub(super) fn experimental(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.preferences.read(cx).state.clone();
        let mut content = SettingsSection::new(tr(Page::Experimental.title()));
        let account = crate::features::flags::account_available(cx);
        let hosts = crate::features::flags::host_devices_available(cx);
        for (group, settings) in groups(account, hosts) {
            let mut rows = Vec::with_capacity(settings.len());
            rows.extend(settings.into_iter().map(|setting| {
                let label = match setting.title_key {
                    Some(k) => tr(k),
                    None => tr(&format!("settings.experimental.{}.title", setting.key)),
                };
                let value = (setting.get)(&state);
                let control: AnyElement = match setting.choices {
                    Some((off, on)) => {
                        let segments =
                            [(false, off), (true, on)].into_iter().map(|(choice, key)| {
                                let prefs = self.preferences.clone();
                                let set = setting.set;
                                Segment::new(tr(&format!(
                                    "settings.experimental.{}.{key}",
                                    setting.key
                                )))
                                .selected(value == choice)
                                .on_select(move |_, cx| {
                                    prefs.update(cx, |p, cx| p.change(|p| set(p, choice), cx))
                                })
                            });
                        SegmentedControl::new(setting.key)
                            .segments(segments)
                            .into_any_element()
                    }
                    None => {
                        let prefs = self.preferences.clone();
                        let set = setting.set;
                        let key = setting.key;
                        div()
                            .debug_selector(move || format!("experimental-switch-{key}"))
                            .child(
                                Switch::new(SharedString::from(key), label)
                                    .checked(value)
                                    .on_change(move |on, _, cx| {
                                        prefs.update(cx, |p, cx| p.change(|p| set(p, on), cx))
                                    }),
                            )
                            .into_any_element()
                    }
                };
                SettingRow::new(label).control(control)
            }));
            content = content.child(
                SettingsSubsection::new()
                    .title(tr(&format!("settings.experimental.groups.{group}")))
                    .children(rows),
            );
        }
        content.into_any_element()
    }
}

#[cfg(test)]
mod unit_tests {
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
            let parsed: crate::features::settings::Preferences =
                serde_json::from_value(json).unwrap();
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
}
