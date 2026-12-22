//! Settings › Appearance: Workspace view (ADE default vs IDE) at the top,
//! shared appearance and Creative Mode, then mode-specific controls.
use super::super::{
    preference_types::{ThemeMode, WorkspaceView},
    settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::Page;
use crate::{
    features::ui_templates,
    localization::t as tr,
    theme::Theme,
    ui::components::{
        Segment, SegmentLayout, SegmentedControl, SettingRow, SettingsList, SettingsSection,
        SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};

impl SettingsWorkspaceSurface {
    pub(super) fn appearance(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let state = self.preferences.read(cx).state.clone();
        let prefs = self.preferences.clone();

        let modes = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark].map(|mode| {
            let prefs = prefs.clone();
            Segment::new(tr(mode.label_key()))
                .selector(format!("theme-mode-{mode:?}"))
                .selected(state.theme_mode == mode)
                .on_select(move |_, cx| {
                    prefs.update(cx, |p, cx| {
                        p.change(
                            |p| {
                                p.theme_mode = mode;
                                if mode != ThemeMode::System {
                                    p.dark = mode == ThemeMode::Dark;
                                }
                            },
                            cx,
                        )
                    })
                })
        });
        let pointer_prefs = prefs.clone();
        let section = SettingsSection::new(tr(Page::Appearance.title())).child(
            SettingsList::new()
                .lead(true)
                .child(self.workspace_view(&state, t, cx))
                .child(
                    SettingRow::new(tr("settings.appearance.theme.title"))
                        .control(
                            SegmentedControl::new("theme-mode")
                                .layout(SegmentLayout::MinWidth(64.))
                                .segments(modes),
                        )
                        .mt(px(4.)),
                )
                .child(self.text_size_row(cx))
                .child(
                    SettingRow::new(tr("settings.appearance.pointerCursors.title")).control(
                        Switch::new(
                            "pointer-cursors",
                            tr("settings.appearance.pointerCursors.title"),
                        )
                        .checked(state.pointer_cursors)
                        .on_change(move |on, _, cx| {
                            pointer_prefs
                                .update(cx, |p, cx| p.change(|p| p.pointer_cursors = on, cx))
                        }),
                    ),
                ),
        );

        let developer = !ui_templates::can_select_style();
        let section = section
            .when(!developer, |s| s.child(self.creative_settings(cx)))
            .when(developer || self.style_tools_expanded, |s| {
                // Keep ADE experiments behind Creative Mode's ••• disclosure.
                s.when(state.workspace_view == WorkspaceView::Agent, |s| {
                    s.child(
                        SettingsSubsection::new()
                            .title(tr(Page::Experimental.title()))
                            .child(self.appearance_switch(
                                "alwaysOnboarding",
                                tr("settings.experimental.alwaysOnboarding.title").into(),
                                state.experimental.always_onboarding,
                                |p, on| p.experimental.always_onboarding = on,
                            )),
                    )
                })
                .child(self.template_settings(cx))
            });
        let section = match state.workspace_view {
            WorkspaceView::Agent if developer => section,
            WorkspaceView::Agent => section
                .child(self.style_section(&state, t, cx))
                .child(self.ade_sidebar(&state, cx)),
            WorkspaceView::Files => section
                .child(self.ide_colors(&state, t, cx))
                .child(self.ide_window(&state, t)),
        };
        section.into_any_element()
    }
}
