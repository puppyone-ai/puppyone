//! Native `ExperimentalSettingsView`: the workspace view (IDE or ADE) first,
//! then the groups, switches and choice segments backed by native consumers.
use super::super::{
    preference_types::{
        HomeSpaceLayout, LeftSidebarCardMark, LeftSidebarLayout, Preferences, WorkspaceView,
    },
    settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::Page;
use super::choice_card::{choice_card, picture_frame};
use crate::{
    localization::t as tr,
    theme::{self, Theme},
    ui::appearance::ActiveAppearance as _,
    ui::components::{
        Segment, SegmentedControl, SettingRow, SettingsSection, SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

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
            "header",
            vec![
                setting!(
                    "projectSwitcherRail",
                    project_switcher_rail,
                    "menu",
                    "sidebar"
                ),
                setting!(
                    "alwaysShowOnboardingCoachmarks",
                    experimental.always_show_onboarding_coachmarks,
                    "once",
                    "repeat"
                ),
                setting!(
                    "editorTabsInHeader",
                    experimental.editor_tabs_in_header,
                    "panes",
                    "header"
                ),
                Setting {
                    key: "showHeader",
                    title_key: Some("native.experimental.showHeader.title"),
                    get: |p| !p.experimental.hidden_header,
                    set: |p, v| p.experimental.hidden_header = !v,
                    choices: None,
                },
            ],
        ),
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
/// The workspace views, each named and pictured.
const VIEWS: [(WorkspaceView, &str, &str); 2] = [
    (WorkspaceView::Files, "puppytwo.view.ide", "folder"),
    (WorkspaceView::Agent, "puppytwo.view.ade", "bot"),
];

/// A view's picture: a miniature window in the active palette. IDE: the
/// Header over a file tree and a document. ADE: a sidebar of chats beside
/// a conversation over its composer.
fn view_picture(view: WorkspaceView, pack: &str, dark: bool, t: Theme) -> Div {
    let p = theme::pack_theme(pack, dark).with_agent_stage(view == WorkspaceView::Agent);
    let bar = |width: f32, ink: Rgba| div().w(relative(width)).h(px(3.)).rounded_full().bg(ink);
    let line = theme::alpha(p.muted, 0.28);
    let sidebar = |rows: Div| {
        rows.w(relative(0.32))
            .h_full()
            .gap(px(4.))
            .px(px(5.))
            .py(px(6.))
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.divider)
    };
    let body = match view {
        WorkspaceView::Files => h_flex()
            .flex_1()
            .w_full()
            .items_stretch()
            .child(sidebar(
                v_flex()
                    .child(bar(0.8, line))
                    .child(bar(0.6, line))
                    .child(bar(0.7, line))
                    .child(bar(0.5, line)),
            ))
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(4.))
                    .px(px(8.))
                    .py(px(7.))
                    .child(bar(0.45, theme::alpha(p.text, 0.55)))
                    .child(bar(0.9, line))
                    .child(bar(0.8, line))
                    .child(bar(0.65, line)),
            ),
        WorkspaceView::Agent => {
            let chat = |width: f32| {
                h_flex()
                    .gap(px(3.))
                    .items_center()
                    .child(
                        div()
                            .size(px(4.))
                            .rounded(px(1.))
                            .bg(theme::alpha(p.muted, 0.5)),
                    )
                    .child(bar(width, line))
            };
            h_flex()
                .flex_1()
                .w_full()
                .items_stretch()
                .child(sidebar(
                    v_flex()
                        .child(chat(0.7))
                        .child(chat(0.55))
                        .child(chat(0.65)),
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .gap(px(4.))
                        .px(px(8.))
                        .py(px(6.))
                        .child(h_flex().justify_end().child(bar(0.4, p.hover)))
                        .child(bar(0.75, line))
                        .child(bar(0.55, line))
                        .child(
                            div()
                                .mt_auto()
                                .h(px(11.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.panel_raised),
                        ),
                )
        }
    };
    let header = (view == WorkspaceView::Files).then(|| {
        div()
            .w_full()
            .h(px(7.))
            .flex_shrink_0()
            .bg(p.header)
            .border_b_1()
            .border_color(p.divider)
    });
    picture_frame(64., t).child(
        v_flex()
            .size_full()
            .bg(p.canvas)
            .children(header)
            .child(body),
    )
}

impl SettingsWorkspaceSurface {
    /// The workspace view, a picture choice like Appearance's colour modes.
    fn workspace_view(&self, state: &Preferences, t: Theme, cx: &App) -> SettingsSubsection {
        let dark = cx.is_dark();
        let pack =
            crate::features::sub_theme_catalog::effective(state.sub_theme_ids.get(dark), dark, cx);
        let cards = VIEWS.into_iter().map(|(view, label, icon)| {
            let prefs = self.preferences.clone();
            choice_card(
                format!("workspace-view-{view:?}"),
                tr(label).into(),
                icon,
                state.workspace_view == view,
                148.,
                view_picture(view, &pack, dark, t),
                t,
                move |_, _, cx| prefs.update(cx, |p, cx| p.change(|p| p.workspace_view = view, cx)),
            )
        });
        SettingsSubsection::new()
            .title(tr("settings.experimental.groups.view"))
            .lead(true)
            .child(
                SettingRow::new(tr("puppytwo.experimental.view.title"))
                    .control(h_flex().gap(px(6.)).justify_end().children(cards))
                    .items_start()
                    .py(px(7.)),
            )
    }

    /// Dedicated experimental section for ADE View's left sidebar features.
    fn left_sidebar(&self, state: &Preferences) -> SettingsSubsection {
        let current_layout = state.experimental.left_sidebar_layout;
        let layout_segments = [
            (LeftSidebarLayout::Default, "default", "default"),
            (LeftSidebarLayout::ComputerRail, "computerRail", "computer-rail"),
            (LeftSidebarLayout::ComputerGrid, "computerGrid", "computer-grid"),
            (
                LeftSidebarLayout::MachineSections,
                "machineSections",
                "machine-sections",
            ),
            (LeftSidebarLayout::TwoLine, "twoLine", "two-line"),
        ]
        .into_iter()
        .map(|(choice, key, slug)| {
            let prefs = self.preferences.clone();
            Segment::new(tr(&format!(
                "settings.experimental.leftSidebarLayout.{key}"
            )))
            .selector(format!("experimental-left-sidebar-layout-{slug}"))
            .selected(current_layout == choice)
            .on_select(move |_, cx| {
                prefs.update(cx, |p, cx| {
                    p.change(|p| p.experimental.left_sidebar_layout = choice, cx)
                })
            })
        });
        let layout_control = SegmentedControl::new("leftSidebarLayout")
            .segments(layout_segments)
            .into_any_element();

        let mut section = SettingsSubsection::new()
            .title(tr("settings.experimental.groups.leftSidebar"))
            .child(
                SettingRow::new(tr("settings.experimental.leftSidebarLayout.title"))
                    .control(layout_control),
            );

        // Per-layout experimental sub-options shown contextually beneath the
        // selected sidebar layout.
        match current_layout {
            LeftSidebarLayout::MachineSections | LeftSidebarLayout::TwoLine => {
                let hide_logo = state.experimental.left_sidebar_hide_computer_logo;
                let logo_segments = [(false, "show"), (true, "hide")].into_iter().map(
                    |(choice, slug)| {
                        let prefs = self.preferences.clone();
                        Segment::new(tr(&format!(
                            "settings.experimental.leftSidebarComputerLogo.{slug}"
                        )))
                        .selector(format!("experimental-left-sidebar-computer-logo-{slug}"))
                        .selected(hide_logo == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(|p| p.experimental.left_sidebar_hide_computer_logo = choice, cx)
                            })
                        })
                    },
                );
                let cap_enabled = state.experimental.left_sidebar_section_preview_cap;
                let cap_segments = [(true, "preview"), (false, "all")].into_iter().map(
                    |(choice, slug)| {
                        let prefs = self.preferences.clone();
                        Segment::new(tr(&format!(
                            "settings.experimental.leftSidebarSectionCap.{slug}"
                        )))
                        .selector(format!("experimental-left-sidebar-section-cap-{slug}"))
                        .selected(cap_enabled == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(
                                    |p| p.experimental.left_sidebar_section_preview_cap = choice,
                                    cx,
                                )
                            })
                        })
                    },
                );
                section = section
                    .child(
                        SettingRow::new(tr("settings.experimental.leftSidebarComputerLogo.title"))
                            .control(
                                SegmentedControl::new("leftSidebarComputerLogo")
                                    .segments(logo_segments)
                                    .into_any_element(),
                            ),
                    )
                    .child(
                        SettingRow::new(tr("settings.experimental.leftSidebarSectionCap.title"))
                            .control(
                                SegmentedControl::new("leftSidebarSectionCap")
                                    .segments(cap_segments)
                                    .into_any_element(),
                            ),
                    );
            }
            LeftSidebarLayout::ComputerRail => {
                let rail_two_line = state.experimental.left_sidebar_rail_two_line;
                let rail_row_segments = [(false, "single", "single"), (true, "twoLine", "two-line")]
                    .into_iter()
                    .map(|(choice, key, slug)| {
                        let prefs = self.preferences.clone();
                        Segment::new(tr(&format!(
                            "settings.experimental.leftSidebarRailRowStyle.{key}"
                        )))
                        .selector(format!("experimental-left-sidebar-rail-row-{slug}"))
                        .selected(rail_two_line == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(|p| p.experimental.left_sidebar_rail_two_line = choice, cx)
                            })
                        })
                    });
                section = section.child(
                    SettingRow::new(tr("settings.experimental.leftSidebarRailRowStyle.title"))
                        .control(
                            SegmentedControl::new("leftSidebarRailRowStyle")
                                .segments(rail_row_segments)
                                .into_any_element(),
                        ),
                );
            }
            LeftSidebarLayout::ComputerGrid => {
                let grid_two_line = state.experimental.left_sidebar_grid_two_line;
                let grid_row_segments = [(false, "single", "single"), (true, "twoLine", "two-line")]
                    .into_iter()
                    .map(|(choice, key, slug)| {
                        let prefs = self.preferences.clone();
                        Segment::new(tr(&format!(
                            "settings.experimental.leftSidebarRailRowStyle.{key}"
                        )))
                        .selector(format!("experimental-left-sidebar-grid-row-{slug}"))
                        .selected(grid_two_line == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(|p| p.experimental.left_sidebar_grid_two_line = choice, cx)
                            })
                        })
                    });
                section = section.child(
                    SettingRow::new(tr("settings.experimental.leftSidebarRailRowStyle.title"))
                        .control(
                            SegmentedControl::new("leftSidebarGridRowStyle")
                                .segments(grid_row_segments)
                                .into_any_element(),
                        ),
                );
            }
            LeftSidebarLayout::Default => {}
        }

        let current_mark = state.experimental.left_sidebar_card_mark;
        let mark_segments = [
            (LeftSidebarCardMark::Minimap, "minimap"),
            (LeftSidebarCardMark::Badge, "badge"),
        ]
        .into_iter()
        .map(|(choice, key)| {
            let prefs = self.preferences.clone();
            Segment::new(tr(&format!(
                "settings.experimental.leftSidebarCardMark.{key}"
            )))
            .selector(format!("experimental-left-sidebar-card-mark-{key}"))
            .selected(current_mark == choice)
            .on_select(move |_, cx| {
                prefs.update(cx, |p, cx| {
                    p.change(|p| p.experimental.left_sidebar_card_mark = choice, cx)
                })
            })
        });
        let mark_control = SegmentedControl::new("leftSidebarCardMark")
            .segments(mark_segments)
            .into_any_element();
        section.child(
            SettingRow::new(tr("settings.experimental.leftSidebarCardMark.title"))
                .control(mark_control),
        )
    }

    pub(super) fn experimental(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let state = self.preferences.read(cx).state.clone();
        let mut content = SettingsSection::new(tr(Page::Experimental.title()))
            .child(self.workspace_view(&state, t, cx))
            .child(self.left_sidebar(&state));
        let account = crate::features::flags::account_available(cx);
        let hosts = crate::features::flags::host_devices_available(cx);
        for (group, settings) in groups(account, hosts) {
            let mut rows = Vec::with_capacity(settings.len() + 1);
            if group == "header" {
                let current = state.experimental.home_space_layout;
                let segments = [
                    (HomeSpaceLayout::Arc, "arc"),
                    (HomeSpaceLayout::Tabs, "tabs"),
                    (HomeSpaceLayout::Classic, "classic"),
                ]
                .into_iter()
                .map(|(choice, key)| {
                    let prefs = self.preferences.clone();
                    Segment::new(tr(&format!("settings.experimental.homeSpaceLayout.{key}")))
                        .selected(current == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(|p| p.experimental.home_space_layout = choice, cx)
                            })
                        })
                });
                let control = SegmentedControl::new("homeSpaceLayout")
                    .segments(segments)
                    .into_any_element();
                rows.push(
                    SettingRow::new(tr("settings.experimental.homeSpaceLayout.title"))
                        .control(control),
                );
                let show_view = !state.experimental.hide_home_view_controls;
                let prefs = self.preferences.clone();
                let show_label = tr("native.experimental.showHomeViewControls.title");
                rows.push(
                    SettingRow::new(show_label).control(
                        Switch::new("showHomeViewControls", show_label)
                            .checked(show_view)
                            .on_change(move |on, _, cx| {
                                prefs.update(cx, |p, cx| {
                                    p.change(|p| p.experimental.hide_home_view_controls = !on, cx)
                                })
                            })
                            .into_any_element(),
                    ),
                );
            }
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

    #[test]
    fn experimental_groups_list_only_supported_native_settings() {
        crate::localization::set_current("en");
        assert_eq!(
            keys_in("header", true, true),
            [
                "projectSwitcherRail",
                "alwaysShowOnboardingCoachmarks",
                "editorTabsInHeader",
                "showHeader",
            ]
        );
        // Positive-phrased toggles default to OFF while keeping the clean
        // headerless / quiet-Home defaults underneath.
        let mut prefs = super::Preferences::default();
        let header = groups(true, true)
            .into_iter()
            .find(|(id, _)| *id == "header")
            .unwrap()
            .1;
        let show_header = header.iter().find(|s| s.key == "showHeader").unwrap();
        assert!(!(show_header.get)(&prefs));
        assert!(prefs.experimental.hide_home_view_controls);
        (show_header.set)(&mut prefs, true);
        assert!(!prefs.experimental.hidden_header);
        assert!((show_header.get)(&prefs));
        // The workspace view is no switch: it heads the page as a choice of
        // two named views, IDE (the default) and ADE.
        assert_eq!(prefs.workspace_view, super::WorkspaceView::Files);
        assert_eq!(
            super::VIEWS.map(|(view, label, _)| (view, crate::localization::t(label))),
            [
                (super::WorkspaceView::Files, "IDE View"),
                (super::WorkspaceView::Agent, "ADE View"),
            ]
        );
        assert_eq!(
            prefs.experimental.left_sidebar_layout,
            super::LeftSidebarLayout::Default
        );
        assert!(!prefs.experimental.left_sidebar_hide_computer_logo);
        assert!(prefs.experimental.left_sidebar_section_preview_cap);
        assert!(!prefs.experimental.left_sidebar_rail_two_line);
        assert!(!prefs.experimental.left_sidebar_grid_two_line);
        assert_eq!(
            prefs.experimental.left_sidebar_card_mark,
            super::LeftSidebarCardMark::Minimap
        );
        let serialized = serde_json::to_value(&prefs).unwrap();
        assert_eq!(
            serialized["experimental"]["left_sidebar_layout"],
            "default"
        );
        assert_eq!(
            serialized["experimental"]["left_sidebar_card_mark"],
            "minimap"
        );
        for (raw, expected) in [
            ("computer_rail", super::LeftSidebarLayout::ComputerRail),
            ("computer_grid", super::LeftSidebarLayout::ComputerGrid),
            ("machine_sections", super::LeftSidebarLayout::MachineSections),
            ("two_line", super::LeftSidebarLayout::TwoLine),
            ("machine_devin", super::LeftSidebarLayout::TwoLine),
        ] {
            let mut json = serialized.clone();
            json["experimental"]["left_sidebar_layout"] = serde_json::json!(raw);
            let parsed: super::Preferences = serde_json::from_value(json).unwrap();
            assert_eq!(parsed.experimental.left_sidebar_layout, expected);
        }
        let mut badge_json = serialized.clone();
        badge_json["experimental"]["left_sidebar_card_mark"] = serde_json::json!("badge");
        let parsed: super::Preferences = serde_json::from_value(badge_json).unwrap();
        assert_eq!(
            parsed.experimental.left_sidebar_card_mark,
            super::LeftSidebarCardMark::Badge
        );
        assert_eq!(
            crate::localization::t("settings.experimental.groups.leftSidebar"),
            "Left Sidebar Features"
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
