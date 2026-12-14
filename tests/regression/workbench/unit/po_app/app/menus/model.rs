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
