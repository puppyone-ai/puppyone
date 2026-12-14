//! A window uses the selected Rust style's palette, or an Official colour
//! variant. Only the template store owns package discovery and refresh.
use super::{settings::Preferences, ui_templates};
use gpui::{Action, App, Menu, MenuItem, actions};

actions!(themes, [OpenThemesFolder]);
/// Theme → Visual Variant → a theme (`theme.pack.<id>`).
#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub struct SelectSubTheme {
    pub id: String,
}

thread_local! {
    /// What the menu bar's Theme menu shows: selectable themes, checked id.
    static MENU: std::cell::RefCell<(Vec<(String, String)>, String)> =
        std::cell::RefCell::new((Vec::new(), crate::theme::DEFAULT_PACK.to_owned()));
}

pub fn style_id(package: &str) -> String {
    format!("style:{package}")
}

pub fn effective(requested: &str) -> String {
    if crate::theme::pack_choices().any(|(id, _)| id == requested) {
        requested.to_owned()
    } else {
        crate::theme::DEFAULT_PACK.to_owned()
    }
}
pub fn worn(prefs: &Preferences, dark: bool, cx: &App) -> String {
    ui_templates::selected_theme(prefs, cx)
        .unwrap_or_else(|| effective(prefs.sub_theme_ids.get(dark)))
}
pub fn open_directory(cx: &mut App) {
    ui_templates::global(cx).update(cx, |t, cx| t.open_directory(cx));
}
pub fn sync_menu(prefs: &Preferences, dark: bool, cx: &App) -> bool {
    let state = (
        crate::theme::pack_choices()
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .collect(),
        worn(prefs, dark, cx),
    );
    MENU.with(|m| {
        let changed = *m.borrow() != state;
        *m.borrow_mut() = state;
        changed
    })
}
pub fn theme_menu(label: impl Fn(&str) -> gpui::SharedString) -> Menu {
    let mut title = label("native.menu.theme.pack");
    let (items, custom) = MENU.with(|menu| {
        let (themes, pack) = &*menu.borrow();
        if let Some(id) = pack.strip_prefix("style:") {
            // The disabled submenu cannot be opened on macOS. Name the
            // active package on the visible row as well as inside it.
            title = format!("{title} · {id}").into();
            return (
                vec![
                    MenuItem::action(id.to_owned(), SelectSubTheme { id: pack.clone() })
                        .checked(true),
                ],
                true,
            );
        }
        let items = themes
            .iter()
            .map(|(id, name)| {
                MenuItem::action(name.clone(), SelectSubTheme { id: id.clone() })
                    .checked(id == pack)
            })
            .collect();
        (items, false)
    });
    Menu {
        name: label("native.menu.theme"),
        disabled: false,
        items: vec![
            MenuItem::submenu(Menu {
                name: title,
                // A package that supplies colours owns them as a unit.
                disabled: custom,
                items,
            }),
            MenuItem::separator(),
            MenuItem::action(
                label("settings.appearance.style.openSource"),
                OpenThemesFolder,
            ),
        ],
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn builtin_ids_are_distinct_from_installed_styles() {
        assert_eq!(effective("default.warm"), "default.warm");
        assert_eq!(effective("unknown"), "default.neutral");
        assert_eq!(effective(&style_id("warm")), "default.neutral");
        assert_eq!(style_id("warm"), "style:warm");
    }
}

#[cfg(test)]
#[path = "sub_theme_catalog_tests.rs"]
mod component_tests;
