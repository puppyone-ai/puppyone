use super::*;
use crate::color::Color;

#[test]
fn every_built_in_theme_gives_every_key_a_colour() {
    let registry = Registry::builtin();
    assert_eq!(
        registry
            .builtins()
            .iter()
            .map(|f| f.id.as_str())
            .collect::<Vec<_>>(),
        [
            "default.neutral",
            "default.warm",
            "default.graphite",
            "default.github",
            "default.newspaper"
        ]
    );
    for family in registry.builtins() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let neutral = registry.family(NEUTRAL).unwrap().theme(appearance).unwrap();
            let own = family.theme(appearance).expect("both appearances");
            let (_, missing) = resolve::resolve_all(&[neutral, own], appearance);
            assert!(
                missing.is_empty(),
                "{} {}: {missing:?}",
                family.id,
                appearance.name()
            );
        }
    }
}

fn family(
    id: &str,
    parent: &str,
    appearance: Appearance,
    apply: fn(&mut crate::Overrides<Color>),
) -> Family {
    let mut o = crate::Overrides::default();
    apply(&mut o);
    let mut t = o.into_entry(appearance, std::convert::identity);
    t.inherits = Some(parent.to_owned());
    Family {
        id: id.into(),
        name: id.into(),
        author: None,
        themes: vec![t],
    }
}

#[test]
fn a_theme_builds_on_what_it_inherits_and_derives_the_rest_from_its_own_colours() {
    let registry = Registry::with_installed(vec![
        family("user.base", "default.warm", Appearance::Dark, |o| {
            o.style.surface_chrome = Some(Color::from_packed(0x102030ff));
        }),
        family("user.top", "user.base", Appearance::Dark, |o| {
            o.style.text = Some(Color::from_packed(0xffffffff));
        }),
    ]);
    let warm = registry.resolve("default.warm", Appearance::Dark).0.style;
    let (top, diagnostics) = registry.resolve("user.top", Appearance::Dark);
    let top = top.style;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(top.text, Color::parse_hex("#ffffff").unwrap());
    assert_eq!(top.surface_chrome, Color::parse_hex("#102030").unwrap());
    // Warm states its own sidebar: inherited as a value.
    assert_eq!(top.sidebar, warm.sidebar);
    // Nobody states the shell divider: it follows the new text colour.
    assert_eq!(
        top.shell_divider,
        Color::mix(top.text, 0.10, Color::TRANSPARENT, 0.90)
    );
    // Neutral's own colours fill everything else.
    assert_eq!(top.danger, warm.danger);
}

#[test]
fn broken_inheritance_is_reported_and_skipped() {
    let registry = Registry::with_installed(vec![
        family("user.a", "user.b", Appearance::Light, |o| {
            o.style.text = Some(Color::from_packed(0x010101ff));
        }),
        family("user.b", "user.a", Appearance::Light, |_| {}),
        family("user.c", "user.nope", Appearance::Light, |_| {}),
        family("default.warm", "default.neutral", Appearance::Light, |_| {}),
    ]);
    let (a, diagnostics) = registry.resolve("user.a", Appearance::Light);
    assert_eq!(a.style.text, Color::parse_hex("#010101").unwrap());
    assert!(matches!(
        diagnostics[..],
        [Diagnostic {
            problem: Problem::InheritsLoop(_),
            ..
        }]
    ));
    let (_, diagnostics) = registry.resolve("user.c", Appearance::Light);
    assert!(matches!(
        diagnostics[..],
        [Diagnostic {
            problem: Problem::UnknownInherits(_),
            ..
        }]
    ));
    // A built-in id cannot be taken over.
    assert_eq!(registry.family("default.warm").unwrap().name, "Warm");
    // No dark theme: Neutral's.
    let (dark, _) = registry.resolve("user.a", Appearance::Dark);
    assert_eq!(dark, registry.resolve(NEUTRAL, Appearance::Dark).0);
    // What Settings lists for a family: each problem once.
    assert_eq!(
        registry.problems("user.c"),
        [Diagnostic {
            path: "themes[0].inherits".into(),
            problem: Problem::UnknownInherits("user.nope".into()),
        }]
    );
    assert!(registry.problems("default.warm").is_empty());
    assert!(registry.problems("user.missing").is_empty());
}
