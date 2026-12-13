use super::*;
#[test]
fn builtin_ids_are_distinct_from_installed_styles() {
    assert_eq!(effective("default.warm"), "default.warm");
    assert_eq!(effective("unknown"), "default.neutral");
    assert_eq!(effective(&style_id("warm")), "default.neutral");
    assert_eq!(style_id("warm"), "style:warm");
}

#[gpui::test]
fn the_theme_menu_lists_the_mode_and_checks_the_effective_theme(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let mut prefs = Preferences::default();
        prefs.sub_theme_ids.light = "local.user.gone".into();
        prefs.sub_theme_ids.dark = "default.warm".into();
        assert!(
            sync_menu(&prefs, false, cx),
            "first sync builds the menu"
        );
        assert!(
            !sync_menu(&prefs, false, cx),
            "unchanged state keeps it"
        );
        let menu = theme_menu(|key| key.to_owned().into());
        assert_eq!(menu.name.as_ref(), "native.menu.theme");
        let gpui::MenuItem::Submenu(pack) = &menu.items[0] else {
            panic!("Visual Variant submenu")
        };
        let checked: Vec<(String, bool)> = pack
            .items
            .iter()
            .filter_map(|item| match item {
                gpui::MenuItem::Action { name, checked, .. } => Some((name.to_string(), *checked)),
                _ => None,
            })
            .collect();
        assert_eq!(checked.len(), 5);
        assert_eq!(
            checked[0],
            ("Neutral".to_owned(), true),
            "a missing id checks Neutral"
        );
        assert!(matches!(
            &menu.items[2],
            gpui::MenuItem::Action { name, .. } if name.as_ref() == "settings.appearance.style.openSource"
        ));
        assert!(!pack.disabled);
        assert!(sync_menu(&prefs, true, cx));
        assert_eq!(MENU.with(|m| m.borrow().1.clone()), "default.warm");
    });
}
