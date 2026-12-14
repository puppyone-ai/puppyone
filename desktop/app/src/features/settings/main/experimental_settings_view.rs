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
#[path = "../../../../../../tests/regression/settings/unit/po_app/settings/main/experimental_settings_view.rs"]
mod unit_tests;
