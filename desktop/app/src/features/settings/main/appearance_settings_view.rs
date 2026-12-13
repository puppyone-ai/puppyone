//! Settings › Appearance (`appearance-redesign/v1.1.html`): the Style (one
//! package, one whole look, its own variants beneath it), Light or Dark,
//! the workspace view, pointer cursors, then the ADE sidebar's and the IDE
//! window's options and the template authoring tools.
use super::super::{
    preference_types::ThemeMode, settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::Page;
use crate::{
    localization::t as tr,
    theme::Theme,
    ui::components::{
        Segment, SegmentLayout, SegmentedControl, SettingRow, SettingsList, SettingsSection,
        Switch,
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
        SettingsSection::new(tr(Page::Appearance.title()))
            .child(
                SettingsList::new()
                    .lead(true)
                    .child(self.style_row(&state, t, cx))
                    .child(
                        SettingRow::new(tr("settings.appearance.theme.title"))
                            .control(
                                SegmentedControl::new("theme-mode")
                                    .layout(SegmentLayout::MinWidth(64.))
                                    .segments(modes),
                            )
                            .mt(px(8.)),
                    )
                    .child(self.workspace_view(&state, t, cx).mt(px(4.)))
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
            )
            .child(self.ade_sidebar(&state, cx))
            .child(self.ide_window(&state, t))
            .child(self.template_settings(cx))
            .into_any_element()
    }
}
