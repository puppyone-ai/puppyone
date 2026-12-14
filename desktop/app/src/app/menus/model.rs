//! Single source of truth for application and Dock menus across all platforms.
#[cfg(test)]
use crate::platform::os::Os;
use crate::{
    app::command::{
        About, CheckForUpdates, CloseWindow, ManageExecutions, Minimize, NewWindow, OpenHelp,
        OpenSettings, Quit, ToggleFullScreen, Zoom,
    },
    app::menus::keymap::{HideApp, HideOtherApps, ShowAllApps},
    localization::{t as tr, tf},
    platform::conventions::Conventions,
    ui,
};
use gpui::*;

/// The Dock menu (`createDockMenuTemplate`).
pub fn dock_menu() -> Vec<MenuItem> {
    vec![MenuItem::action(tr("native.dock.newWindow"), NewWindow)]
}

/// The application menu model for the host OS (`createApplicationMenuTemplate`).
pub fn app_menus() -> Vec<Menu> {
    app_menus_for_conventions(Conventions::current())
}

/// Builds the application menu model for `os`.
#[cfg(test)]
pub fn app_menus_for_os(os: Os) -> Vec<Menu> {
    app_menus_for_conventions(Conventions::for_os(os))
}

/// Builds the application menu model for `conventions`.
///
/// On macOS (`uses_system_menu_bar == true`) this includes the AppKit-standard
/// application menu (`Services`, `Hide`, `Hide Others`, `Show All`). On Windows
/// and Linux, those macOS-only items are omitted, `Settings` and `Quit` are
/// promoted to the top level of the compact title-bar menu (`app_menu.rs`)
/// rather than buried under `File`, and `Check for Updates`, `Feedback`, and
/// `About` live under `Help`.
pub fn app_menus_for_conventions(conventions: Conventions) -> Vec<Menu> {
    let app = crate::app::windows::application_name();

    if conventions.uses_system_menu_bar {
        return vec![
            Menu {
                disabled: false,
                name: app.into(),
                items: vec![
                    MenuItem::action(tf("native.menu.about", &[("app", app.into())]), About),
                    MenuItem::action(tr("native.menu.checkForUpdates"), CheckForUpdates),
                    MenuItem::separator(),
                    MenuItem::action(tr("native.menu.settings"), OpenSettings),
                    MenuItem::separator(),
                    MenuItem::os_submenu(tr("native.menu.services"), SystemMenuType::Services),
                    MenuItem::separator(),
                    MenuItem::action(tf("native.menu.hideApp", &[("app", app.into())]), HideApp),
                    MenuItem::action(tr("native.menu.hideOthers"), HideOtherApps),
                    MenuItem::action(tr("native.menu.showAll"), ShowAllApps),
                    MenuItem::separator(),
                    MenuItem::action(tf("native.menu.quit", &[("app", app.into())]), Quit),
                ],
            },
            Menu {
                disabled: false,
                name: tr("native.menu.file").into(),
                items: vec![
                    MenuItem::action(tr("native.dock.newWindow"), NewWindow),
                    MenuItem::separator(),
                    MenuItem::action(tr("native.execution.title"), ManageExecutions),
                    MenuItem::action(tr("native.menu.closeWindow"), CloseWindow),
                ],
            },
            ui::input::edit_menu(|key| tr(key).into()),
            Menu {
                disabled: false,
                name: tr("native.menu.view").into(),
                items: vec![MenuItem::action(
                    tr("native.menu.toggleFullScreen"),
                    ToggleFullScreen,
                )],
            },
            crate::features::sub_theme_catalog::theme_menu(|key| tr(key).into()),
            Menu {
                disabled: false,
                name: tr("native.menu.window").into(),
                items: vec![
                    MenuItem::action(tr("native.window.minimize"), Minimize),
                    MenuItem::action(tr("native.menu.zoom"), Zoom),
                ],
            },
            Menu {
                disabled: false,
                name: tr("native.menu.help").into(),
                items: vec![],
            },
        ];
    }

    vec![
        Menu {
            disabled: false,
            name: tr("native.menu.file").into(),
            items: vec![
                MenuItem::action(tr("native.dock.newWindow"), NewWindow),
                MenuItem::separator(),
                MenuItem::action(tr("native.execution.title"), ManageExecutions),
                MenuItem::action(tr("native.menu.closeWindow"), CloseWindow),
            ],
        },
        ui::input::edit_menu(|key| tr(key).into()),
        Menu {
            disabled: false,
            name: tr("native.menu.view").into(),
            items: vec![MenuItem::action(
                tr("native.menu.toggleFullScreen"),
                ToggleFullScreen,
            )],
        },
        crate::features::sub_theme_catalog::theme_menu(|key| tr(key).into()),
        Menu {
            disabled: false,
            name: tr("native.menu.window").into(),
            items: vec![
                MenuItem::action(tr("native.window.minimize"), Minimize),
                MenuItem::action(tr("native.window.maximize"), Zoom),
            ],
        },
        Menu {
            disabled: false,
            name: tr("native.menu.help").into(),
            items: vec![
                MenuItem::action(tr("native.menu.checkForUpdates"), CheckForUpdates),
                MenuItem::action(tr("shell.feedback.label"), OpenHelp),
                MenuItem::separator(),
                MenuItem::action(tf("native.menu.about", &[("app", app.into())]), About),
            ],
        },
    ]
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn windows_and_linux_menus_omit_macos_services_and_keep_settings_out_of_file() {
        let mac = app_menus_for_os(Os::Macos);
        let win = app_menus_for_os(Os::Windows);
        let linux = app_menus_for_os(Os::Linux);

        assert_eq!(mac.len(), 7);
        assert_eq!(win.len(), 6);
        assert_eq!(linux.len(), 6);

        let settings_label = tr("native.menu.settings");
        for menus in [&win, &linux] {
            for menu in menus {
                assert!(
                    menu.items
                        .iter()
                        .all(|item| !matches!(item, MenuItem::SystemMenu(_))),
                    "non-macOS menus must not include macOS SystemMenu items"
                );
            }
            let file_menu = &menus[0];
            assert!(
                file_menu.items.iter().all(|item| !matches!(
                    item,
                    MenuItem::Action { name, .. } if name.as_ref() == settings_label
                )),
                "Settings belongs at the top level of the compact app menu, not under File"
            );
            assert!(!menus.last().unwrap().items.is_empty());
        }
    }

    #[test]
    fn all_app_menu_labels_are_localized_across_all_supported_locales() {
        std::thread::spawn(|| {
            let collect_labels = |os: Os| -> Vec<String> {
                let mut labels = Vec::new();
                for menu in app_menus_for_os(os) {
                    labels.push(menu.name.to_string());
                    for item in menu.items {
                        match item {
                            MenuItem::Action { name, .. } => labels.push(name.to_string()),
                            MenuItem::Submenu(sub) => labels.push(sub.name.to_string()),
                            MenuItem::SystemMenu(sys) => labels.push(sys.name.to_string()),
                            MenuItem::Separator => {}
                        }
                    }
                }
                labels
            };

            crate::localization::set_current("en");
            let en_win = collect_labels(Os::Windows);
            let en_mac = collect_labels(Os::Macos);

            for (code, _) in crate::localization::Locale::choices() {
                crate::localization::set_current(code);
                for os in [Os::Windows, Os::Linux, Os::Macos] {
                    for label in collect_labels(os) {
                        assert!(!label.trim().is_empty(), "{code} ({os:?}) has empty label");
                        assert!(
                            !label.starts_with("native.") && !label.starts_with("shell."),
                            "{code} ({os:?}) exposed unresolved key: {label}"
                        );
                    }
                }
                if matches!(code, "zh-Hans" | "ja" | "ko") {
                    let win = collect_labels(Os::Windows);
                    assert_eq!(win.len(), en_win.len());
                    for (loc, en) in win.iter().zip(&en_win) {
                        assert_ne!(
                            loc, en,
                            "{code} Windows menu item stayed untranslated English: {en}"
                        );
                    }
                    let mac = collect_labels(Os::Macos);
                    assert_eq!(mac.len(), en_mac.len());
                    let app_name = crate::app::windows::application_name();
                    for (loc, en) in mac.iter().zip(&en_mac) {
                        if en == app_name {
                            continue;
                        }
                        assert_ne!(
                            loc, en,
                            "{code} macOS menu item stayed untranslated English: {en}"
                        );
                    }
                }
            }
        })
        .join()
        .unwrap();
    }
}
