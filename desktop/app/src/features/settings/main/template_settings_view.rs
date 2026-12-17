//! Authoring a local UI never replaces the application’s built-in selection.
use super::super::settings_workspace_surface::SettingsEvent;
use super::super::settings_workspace_surface::SettingsWorkspaceSurface;
use crate::{
    features::ui_templates::{self, AuthorStatus as Status},
    localization::{t as tr, tf},
    theme,
    ui::{
        appearance::ActiveAppearance as _,
        components::{
            Button, ButtonVariant, Icon, Menu, MenuItem, PopoverMenu, SettingRow,
            SettingsSubsection,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};

impl SettingsWorkspaceSurface {
    pub(super) fn creative_settings(&self, cx: &mut Context<Self>) -> SettingsSubsection {
        SettingsSubsection::new().title(tr("creative.title")).child(
            SettingRow::new(tr("creative.description")).control(
                h_flex()
                    .gap(px(4.))
                    .child(
                        Button::new("enter-creative-mode")
                            .variant(ButtonVariant::Outline)
                            .label(tr("creative.enter"))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(
                                    Box::new(crate::features::sub_theme_catalog::OpenCreative),
                                    cx,
                                )
                            }),
                    )
                    .child(
                        Button::new("advanced-style-tools")
                            .label("•••")
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.style_tools_expanded = !s.style_tools_expanded;
                                cx.notify()
                            })),
                    ),
            ),
        )
    }
    pub(super) fn template_settings(&self, cx: &mut Context<Self>) -> SettingsSubsection {
        let templates = ui_templates::global(cx);
        let store = templates.read(cx);
        let id = store
            .author_id(&self.preferences.read(cx).state)
            .to_string();
        if ui_templates::developer_mode() {
            return SettingsSubsection::new()
                .title(tr("settings.templates.preview"))
                .child(div().child(tf("settings.templates.child", &[("name", id.into())])));
        }
        let path = ui_templates::TemplateStore::author_path(&id);
        let prompt = tf(
            "settings.templates.prompt",
            &[("folder", path.display().to_string().into())],
        )
        .to_string();
        let mut ids = store.source_ids().cloned().collect::<Vec<_>>();
        if !ids.contains(&id) {
            ids.push(id.clone());
        }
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
        let start = templates.clone();
        let button = |name: &'static str| {
            Button::new(SharedString::from(format!("template-studio-{name}")))
                .variant(ButtonVariant::Outline)
                .label(tr(&format!("settings.templates.{name}")))
        };
        let choose = templates.clone();
        let current = id.clone();
        let picker = PopoverMenu::new("style-source-picker")
            .trigger(
                Button::new("style-source")
                    .variant(ButtonVariant::Outline)
                    .label(id.clone())
                    .trailing(Icon::new("chevron-down").with_size(px(12.))),
            )
            .menu(move |menu, _, _| {
                menu.items(ids.into_iter().map(|name| {
                    let choose = choose.clone();
                    MenuItem::new(name.clone())
                        .selected(name == current)
                        .on_click(move |_, cx| {
                            choose.update(cx, |s, cx| s.select_author(Some(name.clone()), cx))
                        })
                }))
            });
        let folder = templates.clone();
        let colours = templates.clone();
        let restore = templates.clone();
        let selected_id = id.clone();
        let more = PopoverMenu::new("style-project-actions")
            .trigger(
                Button::new("style-options")
                    .variant(ButtonVariant::Outline)
                    .label("•••"),
            )
            .menu(move |menu, _, _| {
                menu.item(
                    MenuItem::new(tr("settings.appearance.style.showTheme")).on_click(
                        move |_, cx| {
                            colours.update(cx, |s, cx| {
                                s.open_theme(&selected_id, cx);
                            })
                        },
                    ),
                )
                .item(
                    MenuItem::new(tr("settings.appearance.style.folder"))
                        .on_click(move |_, cx| folder.update(cx, |s, cx| s.open_directory(cx))),
                )
                .separator()
                .item(
                    MenuItem::new(tr("settings.templates.restore")).submenu(move |_, _| {
                        Menu::new("style-restore").items(
                            ui_templates::TemplateStore::bundled_ids().map(|name| {
                                let restore = restore.clone();
                                MenuItem::new(name).on_click(move |_, cx| {
                                    restore.update(cx, |s, cx| s.restore_style(name.into(), cx))
                                })
                            }),
                        )
                    }),
                )
            });
        let open = templates.clone();
        let selected_id = id.clone();
        let copy = prompt.clone();
        let editor = h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(6.))
            .child(picker)
            .child(
                button("ai")
                    .variant(ButtonVariant::OutlinePrimary)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SettingsEvent::DesignStyle(path.clone(), prompt.clone()))
                    })),
            )
            .child(button("open").on_click(move |_, _, cx| {
                open.update(cx, |s, cx| {
                    s.open_style(&selected_id, cx);
                })
            }))
            .child(
                button("copy")
                    .label(if self.is_copied("style") {
                        tr("agent.message.copied")
                    } else {
                        tr("settings.templates.copy")
                    })
                    .on_click(
                        cx.listener(move |s, _, _, cx| s.copy("style".into(), copy.clone(), cx)),
                    ),
            )
            .child(more);
        let hint_text = if status == Status::Live {
            tf("settings.templates.live", &[("name", id.clone().into())]).to_string()
        } else {
            tr(&format!("settings.templates.{hint}")).to_string()
        };
        let controls = h_flex()
            .gap(px(6.))
            .child(button(action).on_click(move |_, window, cx| {
                if running {
                    start.update(cx, |s, cx| s.stop_preview(cx));
                } else if status == Status::Missing {
                    start.update(cx, |s, cx| s.install_tools(cx));
                } else {
                    // Trust is scoped to this directory and this preview session.
                    // Never infer permission from selecting or installing a style.
                    let folder = ui_templates::TemplateStore::author_path(&id);
                    let detail =
                        format!("{}\n\n{}", folder.display(), tr("settings.templates.trust"));
                    let answer = window.prompt(
                        PromptLevel::Warning,
                        tr("settings.templates.preview"),
                        Some(&detail),
                        &[tr("common.action.cancel"), tr("settings.templates.start")],
                        cx,
                    );
                    let store = start.downgrade();
                    let selected = id.clone();
                    cx.spawn(async move |cx| {
                        if answer.await == Ok(1) {
                            let _ = store.update(cx, |s, cx| {
                                s.select_author(Some(selected), cx);
                                s.start_preview(cx);
                            });
                        }
                    })
                    .detach();
                }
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
        SettingsSubsection::new()
            .title(tr("settings.templates.title"))
            .child(editor)
            .child(SettingRow::new(tr("settings.templates.preview")).control(controls))
            .child(
                div()
                    .debug_selector(|| "template-studio-status".into())
                    .w_full()
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(palette.muted)
                    .child(hint_text),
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
