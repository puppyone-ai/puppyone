//! The source folder is distinct from the data-only community package folder.
use super::super::settings_workspace_surface::SettingsWorkspaceSurface;
use crate::{
    features::ui_templates::{self, AuthorStatus as Status},
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance as _,
        components::{Button, ButtonVariant, SettingRow, SettingsSubsection},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;

impl SettingsWorkspaceSurface {
    pub(super) fn template_settings(&self, cx: &mut App) -> SettingsSubsection {
        let templates = ui_templates::global(cx);
        let (status, error, running) = templates.read(cx).author_status();
        let hint = match status {
            Status::Idle => "hint",
            Status::Preparing => "preparing",
            Status::Building => "building",
            Status::Live => "live",
            Status::Failed => "failed",
            Status::Missing => "missing",
            Status::Installing => "installing",
        };
        let action = if running {
            "stop"
        } else if status == Status::Missing {
            "install"
        } else {
            "start"
        };
        let source = templates.clone();
        let start = templates.clone();
        let apply = templates.clone();
        let prefs = self.preferences.clone();
        let button = |name: &'static str| {
            Button::new(SharedString::from(format!("template-studio-{name}")))
                .variant(ButtonVariant::Outline)
                .label(tr(&format!("settings.templates.{name}")))
        };
        let controls = h_flex()
            .gap(px(6.))
            .when(status == Status::Live, |row| {
                row.child(
                    button("apply")
                        .variant(ButtonVariant::OutlinePrimary)
                        .on_click(move |_, _, cx| {
                            apply.update(cx, |s, cx| s.save_preview(&prefs, cx))
                        }),
                )
            })
            .child(button(action).on_click(move |_, _, cx| {
                start.update(cx, |s, cx| {
                    if running {
                        s.stop_preview(cx);
                    } else if status == Status::Missing {
                        s.install_tools(cx);
                    } else {
                        s.start_preview(cx);
                    }
                })
            }));
        let palette = cx.palette();
        let error = error.map(|msg| {
            msg.lines()
                .filter(|line| !line.trim().is_empty())
                .take(9)
                .collect::<Vec<_>>()
                .join("\n")
                .chars()
                .take(640)
                .collect::<String>()
        });
        let dest = templates.clone();
        SettingsSubsection::new()
            .title(tr("settings.templates.title"))
            .child(
                SettingRow::new(tr("settings.templates.source")).control(
                    h_flex()
                        .gap(px(6.))
                        .child(
                            button("open").on_click(move |_, _, cx| {
                                source.update(cx, |s, cx| s.open_source(cx))
                            }),
                        )
                        .child(button("packages").on_click(move |_, _, cx| {
                            dest.update(cx, |s, cx| s.open_directory(cx))
                        })),
                ),
            )
            .child(SettingRow::new(tr("settings.templates.preview")).control(controls))
            .child(
                div()
                    .debug_selector(|| "template-studio-status".into())
                    .w_full()
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(palette.muted)
                    .child(tr(&format!("settings.templates.{hint}"))),
            )
            .children(error.map(|msg| {
                div()
                    .w_full()
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(palette.danger)
                    .child(msg)
            }))
    }
}
