//! Catalog resolution and palette registration.
use super::*;
use core::prelude::v1::test;

fn installed(json: &str) -> Installed {
    let (family, problems) = po_theme::file::parse(json).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    Installed {
        file: format!("{}.json", family.id),
        family,
    }
}

#[test]
fn installed_themes_resolve_per_mode_and_paint() {
    let catalog = Catalog::with(folder::Snapshot {
        installed: vec![
            installed(
                r##"{"id": "user.both", "name": "Both", "themes": [
                    {"appearance": "light", "style": {"accent": "#123456"}},
                    {"appearance": "dark", "style": {"accent": "#abcdef"}}]}"##,
            ),
            installed(
                r##"{"id": "user.light", "name": "Light", "themes": [{"appearance": "light"}]}"##,
            ),
            installed(
                r##"{"id": "user.orphan", "name": "Orphan", "themes": [{"appearance": "light", "inherits": "user.gone"}]}"##,
            ),
        ],
        diagnostics: vec![Diagnostic {
            source: "old.css".into(),
            message: Message::Converted("old.json".into()),
        }],
    });
    assert_eq!(catalog.effective("user.both", true), "user.both");
    assert_eq!(catalog.effective("user.light", false), "user.light");
    assert_eq!(catalog.effective("user.light", true), "default.neutral");
    assert_eq!(catalog.effective("user.gone", false), "default.neutral");
    let light: Vec<String> = catalog
        .selectable(false)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(&light[5..], ["user.both", "user.light", "user.orphan"]);
    let dark: Vec<String> = catalog
        .selectable(true)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(&dark[5..], ["user.both"]);
    assert!(catalog.contains("user.light") && !catalog.contains("user.gone"));
    // A conversion is said first; a broken `inherits` names its file.
    let diagnostics = catalog.diagnostics();
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    assert!(matches!(&diagnostics[0].message, Message::Converted(_)));
    assert_eq!(diagnostics[1].source, "user.orphan.json");
    assert!(matches!(
        &diagnostics[1].message,
        Message::Theme(d) if d.problem == po_theme::Problem::UnknownInherits("user.gone".into())
    ));
    assert!(describe(&diagnostics[1].message).contains("user.gone"));
    let accent = |id: &str, dark: bool| crate::theme::pack_theme(id, dark).accent;
    assert_eq!(accent("user.both", false), gpui::rgb(0x123456));
    assert_eq!(accent("user.both", true), gpui::rgb(0xabcdef));
    assert_eq!(
        accent("user.light", true),
        accent("default.neutral", true),
        "a missing mode keeps the Neutral palette"
    );
    crate::theme::set_pack("user.both");
    assert_eq!(crate::theme::pack_id(), "user.both");
    crate::theme::set_installed(vec![]);
    crate::theme::set_pack("user.both");
    assert_eq!(crate::theme::pack_id(), "default.neutral");
}

#[test]
fn every_problem_reads_as_a_sentence() {
    let problems = [
        Problem::NotJson("expected value".into()),
        Problem::Required("themes"),
        Problem::UnknownField,
        Problem::UnknownKey,
        Problem::BadValue(Kind::Color, "\"#zz\"".into()),
        Problem::BadAppearance("dusk".into()),
        Problem::DuplicateAppearance,
        Problem::UnknownInherits("user.gone".into()),
        Problem::InheritsLoop("user.a".into()),
    ];
    for problem in problems {
        let text = describe(&Message::Theme(po_theme::Diagnostic {
            path: "themes[0].style.accent".into(),
            problem,
        }));
        assert!(
            text.starts_with("themes[0].style.accent: ") && !text.contains('{'),
            "{text}"
        );
    }
    let bad = describe(&Message::Theme(po_theme::Diagnostic {
        path: String::new(),
        problem: Problem::BadValue(Kind::Length, "true".into()),
    }));
    assert!(bad.contains("true") && bad.contains("px"), "{bad}");
    for message in [
        Message::Unreadable("too large".into()),
        Message::DuplicateId("user.a".into()),
        Message::BuiltinId("default.warm".into()),
        Message::Converted("old.json".into()),
        Message::NotConverted("bad CSS".into()),
        Message::NameTaken("old.json".into()),
    ] {
        let text = describe(&message);
        assert!(
            !text.is_empty() && !text.contains('{') && !text.contains("settings."),
            "{text}"
        );
    }
    assert!(describe(&Message::Converted("old.json".into())).contains("css-backup"));
}

#[gpui::test]
fn the_theme_menu_lists_the_mode_and_checks_the_effective_theme(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        assert!(
            sync_menu("local.user.gone", false, cx),
            "first sync builds the menu"
        );
        assert!(
            !sync_menu("local.user.gone", false, cx),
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
            gpui::MenuItem::Action { name, .. } if name.as_ref() == "native.menu.theme.openFolder"
        ));
        assert!(sync_menu("default.warm", false, cx));
    });
}
