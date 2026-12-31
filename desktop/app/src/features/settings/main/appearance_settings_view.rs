//! Appearance follows the other settings lists. Each chooser uses the existing
//! dialog stack, while Creative Mode opens the standalone editor.
use super::super::{
    preference_types::{ComputersPanel, DeviceWall, ThemeMode, WorkspaceView},
    settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface},
};
use super::Page;
use crate::{
    features::{flags, sub_theme_catalog, ui_templates},
    localization::t as tr,
    theme::{self, Theme},
    ui::appearance::ActiveAppearance,
    ui::components::{
        Button, ButtonVariant, Dialog, Icon, Segment, SegmentLayout, SegmentedControl, SettingRow,
        SettingsList, SettingsSection, SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};

use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features::settings) enum AppearancePicker {
    Styles,
    Sidebar,
    Workspace,
    Preview,
}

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
        let developer = !ui_templates::can_select_style();
        let mut section = SettingsSection::new(tr(Page::Appearance.title())).child(
            SettingsList::new()
                .lead(true)
                .child(
                    SettingRow::new(tr("settings.appearance.theme.title")).control(
                        SegmentedControl::new("theme-mode")
                            .layout(SegmentLayout::MinWidth(64.))
                            .segments(modes),
                    ),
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

        if !developer {
            section = section
                .action(
                    Button::new("appearance-preview")
                        .variant(ButtonVariant::Ghost)
                        .icon("eye")
                        .label(tr("puppytwo.inspector.preview"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.show_appearance_picker(AppearancePicker::Preview, cx)
                        })),
                )
                .child(self.creative_entry(t));
        }
        section = match state.workspace_view {
            WorkspaceView::Agent if developer => section,
            WorkspaceView::Agent => section.child(self.style_section(&state, t, cx)),
            WorkspaceView::Files => section
                .child(self.ide_colors(&state, t, cx))
                .child(self.ide_window(&state, t)),
        };
        let (view, icon) = match state.workspace_view {
            WorkspaceView::Agent => ("puppytwo.view.ade", "layout-grid"),
            WorkspaceView::Files => ("puppytwo.view.ide", "folder"),
        };
        let expanded = developer || self.style_tools_expanded;
        let footer = SettingsList::new()
            .child(
                SettingRow::new(tr("settings.appearance.workspaceView")).control(
                    Button::new("appearance-workspace")
                        .variant(ButtonVariant::Ghost)
                        .icon(icon)
                        .label(tr(view))
                        .trailing(Icon::new("chevron-right"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.show_appearance_picker(AppearancePicker::Workspace, cx)
                        })),
                ),
            )
            .children((!developer).then(|| {
                gpui_kit::base::Button::new("advanced-style-tools")
                    .debug_selector(|| "advanced-style-tools".into())
                    .accessibility_label(tr("settings.appearance.advanced"))
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(42.))
                    .px(px(10.))
                    .cursor(theme::clickable_cursor())
                    .rounded(px(6.))
                    .hover(move |h| h.bg(t.hover))
                    .text_size(px(theme::ty().ui.label))
                    .text_color(t.muted)
                    .child(tr("settings.appearance.advanced"))
                    .child(
                        Icon::new(if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .with_size(px(15.))
                        .color(t.muted),
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.style_tools_expanded = !s.style_tools_expanded;
                        cx.notify()
                    }))
            }));
        section = section.child(
            div()
                .w_full()
                .border_t_1()
                .border_color(t.divider)
                .pt(px(8.))
                .child(footer),
        );
        if expanded {
            if !developer {
                section = section.child(
                    SettingRow::new(tr("creative.title")).control(
                        Button::new("resume-creative-mode")
                            .label(tr("creative.enter"))
                            .on_click(|_, window, cx| {
                                window
                                    .dispatch_action(Box::new(sub_theme_catalog::OpenCreative), cx)
                            }),
                    ),
                );
            }
            if state.workspace_view == WorkspaceView::Agent {
                let default_style = ui_templates::global(cx).read(cx).uses_default_style(&state);
                section = section.child(
                    SettingsSubsection::new()
                        .title(tr(Page::Experimental.title()))
                        .child(self.appearance_switch(
                            "sidebarComputers",
                            tr("settings.experimental.sidebarComputers.title").into(),
                            state.experimental.sidebar_computers,
                            |p, on| p.experimental.sidebar_computers = on,
                        ))
                        .children(
                            state.experimental.sidebar_computers.then(|| {
                                self.computers_panel_row(state.experimental.computers_panel)
                            }),
                        )
                        .children(
                            (state.experimental.sidebar_computers
                                && state.experimental.computers_panel == ComputersPanel::TwoLevels)
                                .then(|| self.device_wall_row(state.experimental.device_wall)),
                        )
                        .children(default_style.then(|| {
                            self.appearance_switch(
                                "hideSidebarSessionIcons",
                                tr("settings.experimental.hideSidebarSessionIcons.title").into(),
                                state.experimental.hide_sidebar_session_icons,
                                |p, on| p.experimental.hide_sidebar_session_icons = on,
                            )
                        }))
                        .children(flags::iphone_mirroring_available(cx).then(|| {
                            self.appearance_switch(
                                "iphoneMirroring",
                                tr("settings.experimental.iphoneMirroring.title").into(),
                                state.experimental.iphone_mirroring,
                                |p, on| p.experimental.iphone_mirroring = on,
                            )
                        }))
                        .child(
                            h_flex().px(px(10.)).child(
                                Button::new("replay-onboarding")
                                    .icon("rotate-ccw")
                                    .label(tr("settings.experimental.replayOnboarding"))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(SettingsEvent::ReplayOnboarding)
                                    })),
                            ),
                        ),
                );
            }
            section = section.child(self.template_settings(cx));
        }
        section.into_any_element()
    }

    /// Follows the switch above it: without the computers in the sidebar the
    /// right side keeps its ordinary drawer and there is nothing to choose.
    fn computers_panel_row(&self, current: ComputersPanel) -> SettingRow {
        let segments = [
            (ComputersPanel::OnePage, "onePage"),
            (ComputersPanel::TwoLevels, "twoLevels"),
        ]
        .map(|(choice, key)| {
            let prefs = self.preferences.clone();
            Segment::new(tr(&format!("settings.experimental.computersPanel.{key}")))
                .selector(format!("computers-panel-{key}"))
                .selected(current == choice)
                .on_select(move |_, cx| {
                    prefs.update(cx, |p, cx| {
                        p.change(|p| p.experimental.computers_panel = choice, cx)
                    })
                })
        });
        SettingRow::new(tr("settings.experimental.computersPanel.title"))
            .control(SegmentedControl::new("computers-panel").segments(segments))
    }

    /// Only two levels have a page with every device.
    fn device_wall_row(&self, current: DeviceWall) -> SettingRow {
        let segments = [
            (DeviceWall::Pictures, "pictures"),
            (DeviceWall::Rows, "rows"),
            (DeviceWall::Overlay, "overlay"),
        ]
        .map(|(choice, key)| {
            let prefs = self.preferences.clone();
            Segment::new(tr(&format!("settings.experimental.deviceWall.{key}")))
                .selector(format!("device-wall-{key}"))
                .selected(current == choice)
                .on_select(move |_, cx| {
                    prefs.update(cx, |p, cx| {
                        p.change(|p| p.experimental.device_wall = choice, cx)
                    })
                })
        });
        SettingRow::new(tr("settings.experimental.deviceWall.title"))
            .control(SegmentedControl::new("device-wall").segments(segments))
    }

    /// One button, including the illustration and trailing action. The existing
    /// NewCreative path owns draft creation, editor focus and preview handoff.
    fn creative_entry(&self, t: Theme) -> Div {
        let title = tr("creative.title");
        let action = tr("settings.appearance.createStyle");
        let row = gpui_kit::base::Button::new("enter-creative-mode")
            .debug_selector(|| "enter-creative-mode".into())
            .accessibility_label(format!("{title} · {action}"))
            .flex()
            .w_full()
            .min_w_0()
            .min_h(px(76.))
            .items_center()
            .gap(px(14.))
            .pl(px(9.))
            .pr(px(16.))
            .rounded(px(10.))
            .bg(t.control)
            .border_1()
            .border_color(t.border_subtle)
            .cursor(theme::clickable_cursor())
            .hover(move |h| h.bg(t.selected).border_color(t.border))
            .child(
                img(SharedString::from("brand/creative-mode.svg"))
                    .w(px(104.))
                    .h(px(70.))
                    .object_fit(ObjectFit::Contain)
                    .flex_shrink_0(),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .py(px(10.))
                    .child(
                        div()
                            .text_size(px(theme::ty().ui.body_large))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(theme::ty().ui.meta))
                            .line_height(relative(1.4))
                            .text_color(t.muted)
                            .child(tr("settings.appearance.creativeHint")),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(31.))
                    .px(px(11.))
                    .gap(px(5.))
                    .rounded(px(7.))
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(t.text_inverse)
                    .font_weight(FontWeight::MEDIUM)
                    .bg(t.text)
                    .child(action)
                    .child(
                        Icon::new("arrow-up-right")
                            .with_size(px(15.))
                            .color(t.text_inverse),
                    ),
            )
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(sub_theme_catalog::NewCreative), cx)
            });
        div().w_full().px(px(10.)).child(row)
    }

    pub(super) fn show_appearance_picker(
        &mut self,
        picker: AppearancePicker,
        cx: &mut Context<Self>,
    ) {
        self.appearance_picker = Some((picker, cx.focus_handle()));
        cx.emit(SettingsEvent::AppearancePicker(true));
        cx.notify();
    }

    pub(crate) fn dismiss_appearance_picker(&mut self, cx: &mut Context<Self>) {
        if self.appearance_picker.take().is_some() {
            cx.emit(SettingsEvent::AppearancePicker(false));
            cx.notify();
        }
    }

    pub(crate) fn appearance_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((picker, focus)) = self.appearance_picker.clone() else {
            return Empty.into_any_element();
        };
        if !focus.contains_focused(window, cx) {
            focus.focus(window, cx);
        }
        let t = cx.palette();
        let state = self.preferences.read(cx).state.clone();
        let (title, width) = match picker {
            AppearancePicker::Workspace => ("settings.appearance.workspaceView", 436.),
            AppearancePicker::Styles => ("settings.appearance.style.title", 808.),
            AppearancePicker::Sidebar => ("settings.experimental.leftSidebarLayout.title", 540.),
            AppearancePicker::Preview => ("puppytwo.inspector.preview", 824.),
        };
        let weak = cx.weak_entity();
        let dialog = Dialog::new("appearance-picker")
            .width(width)
            .title(tr(title))
            .focus_handle(focus)
            .on_close(move |_, cx| {
                let _ = weak.update(cx, |s, cx| s.dismiss_appearance_picker(cx));
            });
        match picker {
            AppearancePicker::Workspace => dialog.child(self.workspace_choices(&state, t, cx)),
            AppearancePicker::Styles => dialog.child(self.style_gallery(&state, t, cx)),
            AppearancePicker::Sidebar => dialog.child(self.sidebar_choices(&state, t, cx)).footer(
                Button::new("appearance-done")
                    .label(tr("creative.done"))
                    .on_click(cx.listener(|s, _, _, cx| s.dismiss_appearance_picker(cx))),
            ),
            AppearancePicker::Preview => {
                let w = f32::from(window.viewport_size().width).min(width);
                dialog.child(self.style_preview(&state, ((w - 60.) * 0.6).max(120.), t, cx))
            }
        }
        .into_any_element()
    }
}
