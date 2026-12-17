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
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/menus/model.rs"]
mod unit_tests;
