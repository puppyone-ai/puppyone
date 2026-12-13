//! Appearance's view rows (`settings-ade-first/v1.2.html`): the workspace
//! view (IDE or ADE) as a picture choice heading the page, then the ADE
//! sidebar's options and the IDE window's. Both groups always show: choosing
//! a view changes the window, never Settings.
use super::super::{
    preference_types::{
        HomeSpaceLayout, LeftSidebarCardMark, LeftSidebarLayout, Preferences, WorkspaceView,
    },
    settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::choice_card::{choice_card, picture_frame};
use crate::{
    localization::t as tr,
    theme::{self, Theme},
    ui::appearance::ActiveAppearance as _,
    ui::components::{
        Icon, IconButton, Segment, SegmentedControl, Select, SelectOption, SettingRow,
        SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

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
    /// The workspace view, a picture choice like the colour modes under it.
    pub(super) fn workspace_view(&self, state: &Preferences, t: Theme, cx: &App) -> SettingRow {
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
        SettingRow::new(tr("puppytwo.experimental.view.title"))
            .control(h_flex().gap(px(6.)).justify_end().children(cards))
            .items_start()
            .py(px(7.))
    }

    /// The ADE View's left sidebar: its layout, the options each layout
    /// brings, and how a card of several chats is marked.
    pub(super) fn ade_sidebar(&self, state: &Preferences, cx: &mut App) -> SettingsSubsection {
        let templates = crate::features::ui_templates::global(cx);
        let current_layout = templates.read(cx).settings_layout(state);
        let selected = state.experimental.left_sidebar_template.clone();
        let layout_segments = [
            (
                LeftSidebarLayout::ComputerGrid,
                "computerGrid",
                "computer-grid",
            ),
            (LeftSidebarLayout::Tree, "tree", "tree"),
            (
                LeftSidebarLayout::ComputerRail,
                "computerRail",
                "computer-rail",
            ),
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
            .selected(selected.is_none() && current_layout == choice)
            .on_select(move |_, cx| {
                prefs.update(cx, |p, cx| {
                    p.change(
                        |p| {
                            p.experimental.left_sidebar_layout = choice;
                            p.experimental.left_sidebar_template = None;
                        },
                        cx,
                    )
                })
            })
        });
        let layout_control = SegmentedControl::new("leftSidebarLayout")
            .segments(layout_segments)
            .into_any_element();

        let mut section = SettingsSubsection::new()
            .title(tr("settings.appearance.adeSidebar"))
            .child(
                SettingRow::new(tr("settings.experimental.leftSidebarLayout.title"))
                    .control(layout_control),
            );

        // Per-layout experimental sub-options shown contextually beneath the
        // selected sidebar layout.
        match current_layout {
            LeftSidebarLayout::MachineSections | LeftSidebarLayout::TwoLine => {
                let hide_logo = state.experimental.left_sidebar_hide_computer_logo;
                let logo_segments =
                    [(false, "show"), (true, "hide")]
                        .into_iter()
                        .map(|(choice, slug)| {
                            let prefs = self.preferences.clone();
                            Segment::new(tr(&format!(
                                "settings.experimental.leftSidebarComputerLogo.{slug}"
                            )))
                            .selector(format!("experimental-left-sidebar-computer-logo-{slug}"))
                            .selected(hide_logo == choice)
                            .on_select(move |_, cx| {
                                prefs.update(cx, |p, cx| {
                                    p.change(
                                        |p| p.experimental.left_sidebar_hide_computer_logo = choice,
                                        cx,
                                    )
                                })
                            })
                        });
                let cap_enabled = state.experimental.left_sidebar_section_preview_cap;
                let cap_segments =
                    [(true, "preview"), (false, "all")]
                        .into_iter()
                        .map(|(choice, slug)| {
                            let prefs = self.preferences.clone();
                            Segment::new(tr(&format!(
                                "settings.experimental.leftSidebarSectionCap.{slug}"
                            )))
                            .selector(format!("experimental-left-sidebar-section-cap-{slug}"))
                            .selected(cap_enabled == choice)
                            .on_select(move |_, cx| {
                                prefs.update(cx, |p, cx| {
                                    p.change(
                                        |p| {
                                            p.experimental.left_sidebar_section_preview_cap = choice
                                        },
                                        cx,
                                    )
                                })
                            })
                        });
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
                let rail_row_segments =
                    [(false, "single", "single"), (true, "twoLine", "two-line")]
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
                                    p.change(
                                        |p| p.experimental.left_sidebar_rail_two_line = choice,
                                        cx,
                                    )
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
                let grid_row_segments =
                    [(false, "single", "single"), (true, "twoLine", "two-line")]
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
                                    p.change(
                                        |p| p.experimental.left_sidebar_grid_two_line = choice,
                                        cx,
                                    )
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
            LeftSidebarLayout::Tree => {}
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
        let choices = templates.read(cx).choices();
        let missing = selected.as_ref().is_some_and(|key| !choices.contains(key));
        let error = templates
            .read(cx)
            .diagnostic()
            .map(str::to_string)
            .or_else(|| {
                missing.then(|| tr("settings.appearance.sidebarTemplate.missing").to_string())
            });
        let label = |choice: &Option<(String, String)>| match choice {
            None => tr("settings.appearance.sidebarTemplate.official").to_string(),
            Some((pack, view)) => format!("{pack} / {view}"),
        };
        let prefs = self.preferences.clone();
        let select = Select::new("sidebar-template", label(&selected), move |_| {
            std::iter::once(None)
                .chain(choices.iter().cloned().map(Some))
                .map(|choice| {
                    let prefs = prefs.clone();
                    SelectOption::new(label(&choice))
                        .selected(selected == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(
                                    |p| p.experimental.left_sidebar_template = choice.clone(),
                                    cx,
                                )
                            })
                        })
                })
                .collect()
        })
        .width_range(144., 238.);
        let themes = templates.read(cx).workbenches();
        let current = state.experimental.workbench_template.clone();
        let error = error.or_else(|| {
            current
                .as_ref()
                .filter(|id| !themes.contains(id))
                .map(|_| tr("settings.appearance.sidebarTemplate.missing").to_owned())
        });
        let prefs = self.preferences.clone();
        let workbench = Select::new(
            "workbench-template",
            current
                .clone()
                .unwrap_or_else(|| tr("settings.appearance.sidebarTemplate.official").to_string()),
            move |_| {
                std::iter::once(None)
                    .chain(themes.iter().cloned().map(Some))
                    .map(|choice| {
                        let prefs = prefs.clone();
                        SelectOption::new(choice.clone().unwrap_or_else(|| {
                            tr("settings.appearance.sidebarTemplate.official").to_string()
                        }))
                        .selected(current == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| {
                                p.change(|p| p.experimental.workbench_template = choice.clone(), cx)
                            })
                        })
                    })
                    .collect()
            },
        )
        .width_range(144., 238.);
        let open = IconButton::new(
            "sidebar-template-folder",
            Icon::product(crate::ui::components::ProductIcon::Folder).small(),
        )
        .label(tr("settings.appearance.sidebarTemplate.folder"))
        .on_click(move |_, _, cx| templates.update(cx, |s, cx| s.open_directory(cx)));
        section
            .child(
                SettingRow::new(tr("settings.experimental.leftSidebarCardMark.title"))
                    .control(mark_control),
            )
            .child(
                SettingRow::new(tr("settings.appearance.sidebarTemplate.title"))
                    .control(h_flex().gap(px(4.)).child(select).child(open)),
            )
            .child(
                SettingRow::new(tr("settings.appearance.workbenchTemplate.title"))
                    .control(workbench),
            )
            .children(error.map(|error| {
                div()
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(cx.palette().danger)
                    .child(error)
            }))
    }

    /// The IDE View's window: its Header and what it carries, how files
    /// open, where the project switcher sits, and Home.
    pub(super) fn ide_window(&self, state: &Preferences, t: Theme) -> SettingsSubsection {
        let prefs = &self.preferences;
        let two_way = |key: &'static str,
                       title: SharedString,
                       value: bool,
                       (off, on): (&'static str, &'static str),
                       set: fn(&mut Preferences, bool)| {
            let segments = [(false, off), (true, on)]
                .into_iter()
                .map(|(choice, label)| {
                    let prefs = prefs.clone();
                    Segment::new(tr(&format!("settings.experimental.{key}.{label}")))
                        .selected(value == choice)
                        .on_select(move |_, cx| {
                            prefs.update(cx, |p, cx| p.change(|p| set(p, choice), cx))
                        })
                });
            SettingRow::new(title).control(
                SegmentedControl::new(key)
                    .segments(segments)
                    .into_any_element(),
            )
        };
        let switch = |key: &'static str,
                      title: SharedString,
                      value: bool,
                      set: fn(&mut Preferences, bool)| {
            let prefs = prefs.clone();
            SettingRow::new(title.clone()).control(
                div()
                    .debug_selector(move || format!("experimental-switch-{key}"))
                    .child(
                        Switch::new(SharedString::from(key), title)
                            .checked(value)
                            .on_change(move |on, _, cx| {
                                prefs.update(cx, |p, cx| p.change(|p| set(p, on), cx))
                            }),
                    )
                    .into_any_element(),
            )
        };

        // Header elements (`HeaderElementsSetting`, `.desktop-settings-tool-list`):
        // 32px items, 8px start padding, a 14px subtle glyph 7px before the
        // 13px label, the switch 8px after it.
        let mut tools = v_flex().gap(px(2.));
        for (id, icon, enabled) in [
            ("changes", "version-control", state.header_changes),
            ("terminal", "agent-entry", state.header_terminal),
        ] {
            let prefs = prefs.clone();
            let label = tr(&format!("settings.appearance.headerElements.{id}"));
            tools = tools.child(
                h_flex()
                    .h(px(theme::control()))
                    .pl(px(8.))
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .gap(px(7.))
                            .text_size(px(theme::ty().ui.meta))
                            .line_height(px(17.))
                            .text_color(t.muted)
                            .child(Icon::new(icon).small().color(t.subtle))
                            .child(label),
                    )
                    .child(
                        Switch::new(SharedString::from(format!("header-{id}")), label)
                            .checked(enabled)
                            .on_change(move |on, _, cx| {
                                prefs.update(cx, |p, cx| {
                                    p.change(
                                        |p| {
                                            if id == "changes" {
                                                p.header_changes = on
                                            } else {
                                                p.header_terminal = on
                                            }
                                        },
                                        cx,
                                    )
                                })
                            }),
                    ),
            );
        }

        let home = state.experimental.home_space_layout;
        let home_segments = [
            (HomeSpaceLayout::Arc, "arc"),
            (HomeSpaceLayout::Tabs, "tabs"),
            (HomeSpaceLayout::Classic, "classic"),
        ]
        .into_iter()
        .map(|(choice, key)| {
            let prefs = prefs.clone();
            Segment::new(tr(&format!("settings.experimental.homeSpaceLayout.{key}")))
                .selected(home == choice)
                .on_select(move |_, cx| {
                    prefs.update(cx, |p, cx| {
                        p.change(|p| p.experimental.home_space_layout = choice, cx)
                    })
                })
        });

        SettingsSubsection::new()
            .title(tr("settings.appearance.ideWindow"))
            .child(switch(
                "showHeader",
                tr("native.experimental.showHeader.title").into(),
                !state.experimental.hidden_header,
                |p, on| p.experimental.hidden_header = !on,
            ))
            // `.desktop-settings-tools-row`: top-aligned, 5px block padding.
            .child(
                SettingRow::new(tr("settings.appearance.headerElements.title"))
                    .control(tools)
                    .items_start()
                    .py(px(5.)),
            )
            .child(two_way(
                "editorTabsInHeader",
                tr("settings.experimental.editorTabsInHeader.title").into(),
                state.experimental.editor_tabs_in_header,
                ("panes", "header"),
                |p, v| p.experimental.editor_tabs_in_header = v,
            ))
            .child(two_way(
                "projectSwitcherRail",
                tr("settings.experimental.projectSwitcherRail.title").into(),
                state.project_switcher_rail,
                ("menu", "sidebar"),
                |p, v| p.project_switcher_rail = v,
            ))
            .child(two_way(
                "alwaysShowOnboardingCoachmarks",
                tr("settings.experimental.alwaysShowOnboardingCoachmarks.title").into(),
                state.experimental.always_show_onboarding_coachmarks,
                ("once", "repeat"),
                |p, v| p.experimental.always_show_onboarding_coachmarks = v,
            ))
            .child(
                SettingRow::new(tr("settings.experimental.homeSpaceLayout.title")).control(
                    SegmentedControl::new("homeSpaceLayout")
                        .segments(home_segments)
                        .into_any_element(),
                ),
            )
            .child(switch(
                "showHomeViewControls",
                tr("native.experimental.showHomeViewControls.title").into(),
                !state.experimental.hide_home_view_controls,
                |p, on| p.experimental.hide_home_view_controls = !on,
            ))
    }
}

#[cfg(test)]
mod unit_tests {
    use core::prelude::v1::test;

    /// The workspace view is no switch: it heads Appearance as a choice of
    /// two named views, IDE (the default) and ADE.
    #[test]
    fn the_workspace_view_is_a_choice_of_two_named_views() {
        crate::localization::set_current("en");
        let prefs = super::Preferences::default();
        assert_eq!(prefs.workspace_view, super::WorkspaceView::Files);
        assert_eq!(
            super::VIEWS.map(|(view, label, _)| (view, crate::localization::t(label))),
            [
                (super::WorkspaceView::Files, "IDE View"),
                (super::WorkspaceView::Agent, "ADE View"),
            ]
        );
        assert_eq!(
            crate::localization::t("settings.appearance.adeSidebar"),
            "ADE sidebar"
        );
        assert_eq!(
            crate::localization::t("settings.appearance.ideWindow"),
            "IDE window"
        );
    }
}
