use super::*;
use core::prelude::v1::test;

fn with<'a>(installed: &'a [&'a str]) -> impl FnMut(&str) -> bool + 'a {
    move |family| installed.contains(&family)
}

#[test]
fn chat_system_spacing_only_applies_to_compatible_simplified_han_prose() {
    let installed = [
        "PingFang SC",
        "PingFang TC",
        "Hiragino Sans",
        "Apple Color Emoji",
    ];
    let mut active = resolve_with("en", &Selection::default(), &mut with(&installed));
    active.system_han = true;
    ACTIVE.with_borrow_mut(|a| *a = Some(active));
    let first = |language: &str, family: &str| {
        with_content_language(Some(&SharedString::from(language.to_owned())), || {
            chat_sans_fallbacks(family).fallback_list().first().cloned()
        })
    };
    assert_eq!(first("zh-Hans", SYSTEM_UI), first("en", SYSTEM_UI));
    assert_eq!(first("zh-Hant", SYSTEM_UI).as_deref(), Some("PingFang TC"));
    assert_eq!(first("ja", SYSTEM_UI).as_deref(), Some("Hiragino Sans"));
    assert_eq!(first("zh-Hans", "Custom").as_deref(), Some("PingFang SC"));
    ACTIVE.with_borrow_mut(|a| a.as_mut().unwrap().system_han = false);
    assert_eq!(first("zh-Hans", SYSTEM_UI).as_deref(), Some("PingFang SC"));
    ACTIVE.with_borrow_mut(|a| *a = None);
}

/// `markdownContentLanguage.test.ts` #0 and #2 through
/// `typography/locales.css`: text inside a content boundary takes its
/// language's script cascade (`:lang(...)`), whatever the interface's;
/// a language without one takes the generic cascade, and outside the
/// boundary the interface's applies again.
#[test]
fn content_text_takes_its_languages_script_cascade() {
    let installed = [
        "PingFang SC",
        "PingFang TC",
        "Hiragino Sans",
        "Apple SD Gothic Neo",
        "Apple Color Emoji",
    ];
    let active = resolve_with("en", &Selection::default(), &mut with(&installed));
    ACTIVE.with_borrow_mut(|a| *a = Some(active));
    let first = |category| fallbacks(category).fallback_list().first().cloned();
    let within = |language: &str| {
        with_content_language(Some(&SharedString::from(language.to_owned())), || {
            first(Category::Sans)
        })
    };
    let interface = first(Category::Sans);
    assert_ne!(interface.as_deref(), Some("PingFang TC"));
    assert_eq!(within("zh-Hant").as_deref(), Some("PingFang TC"));
    assert_eq!(within("zh-Hans").as_deref(), Some("PingFang SC"));
    assert_eq!(within("ja").as_deref(), Some("Hiragino Sans"));
    assert_eq!(within("ko").as_deref(), Some("Apple SD Gothic Neo"));
    assert_eq!(within("en-US"), interface, "the generic cascade");
    // The code font's cascade follows the language too.
    assert_eq!(
        with_content_language(Some(&"zh-Hant".into()), || first(Category::Monospace)).as_deref(),
        Some("PingFang TC")
    );
    // Boundaries nest and restore.
    with_content_language(Some(&"ja".into()), || {
        assert_eq!(within("zh-Hant").as_deref(), Some("PingFang TC"));
        assert_eq!(first(Category::Sans).as_deref(), Some("Hiragino Sans"));
    });
    assert_eq!(first(Category::Sans), interface);
    // A Chinese interface's own cascade outside any boundary.
    let active = resolve_with("zh-Hant", &Selection::default(), &mut with(&installed));
    ACTIVE.with_borrow_mut(|a| *a = Some(active));
    assert_eq!(first(Category::Sans).as_deref(), Some("PingFang TC"));
    assert_eq!(within("zh-Hans").as_deref(), Some("PingFang SC"));
    ACTIVE.with_borrow_mut(|a| *a = None);
}

#[test]
fn fallbacks_for_uses_explicit_language_and_ignores_ambient_scope() {
    let installed = [
        "PingFang SC",
        "PingFang TC",
        "Hiragino Sans",
        "Apple SD Gothic Neo",
        "Apple Color Emoji",
    ];
    let active = resolve_with("en", &Selection::default(), &mut with(&installed));
    ACTIVE.with_borrow_mut(|a| *a = Some(active));

    assert_eq!(content_language_key(None), None);
    assert_eq!(content_language_key(Some("en-US")), Some("und"));
    assert_eq!(content_language_key(Some("zh-Hans")), Some("zh-Hans"));
    assert_eq!(content_language_key(Some("zh-Hant")), Some("zh-Hant"));
    assert_eq!(content_language_key(Some("ja")), Some("ja"));
    assert_eq!(content_language_key(Some("ko-KR")), Some("ko"));

    let first_for = |category, lang| {
        fallbacks_for(category, lang)
            .fallback_list()
            .first()
            .cloned()
    };
    let interface = first_for(Category::Sans, None);
    assert_ne!(interface.as_deref(), Some("PingFang SC"));

    // Explicit language overrides any ambient thread-local content language.
    with_content_language(Some(&"ja".into()), || {
        assert_eq!(
            first_for(Category::Sans, Some("zh-Hans")).as_deref(),
            Some("PingFang SC")
        );
        assert_eq!(
            first_for(Category::Monospace, Some("zh-Hant")).as_deref(),
            Some("PingFang TC")
        );
        assert_eq!(first_for(Category::Sans, None), interface);
    });

    ACTIVE.with_borrow_mut(|a| *a = None);
}

#[test]
fn the_terminal_takes_the_first_installed_system_mono() {
    let entry = fonts::resolve(&Selection::default()).terminal;
    let css = fonts::stack(entry, "en");
    // Without SF Mono (Electron lands on Menlo too).
    let stack = walk(
        &css,
        Category::Monospace,
        &mut with(&["Menlo", "Monaco", "Apple Color Emoji"]),
    );
    assert_eq!(stack.family.as_ref(), "Menlo");
    // The locale stack's `ui-monospace` (SF Mono on macOS) cascades.
    let system: &[&str] = if UI_MONOSPACE.is_some() {
        &[crate::theme::mono()]
    } else {
        &[]
    };
    assert_eq!(
        stack.fallbacks,
        [&["Monaco"], system, &["Apple Color Emoji"]].concat()
    );
    let stack = walk(&css, Category::Monospace, &mut with(&["SF Mono", "Menlo"]));
    assert_eq!(stack.family.as_ref(), "SF Mono");
    assert_eq!(stack.fallbacks, [&["Menlo"], system].concat());
    // Nothing installed: the platform mono renders.
    let stack = walk(&css, Category::Monospace, &mut with(&[]));
    assert_eq!(stack.family.as_ref(), crate::theme::mono());
}

#[test]
fn code_is_the_platform_mono_over_the_locale_script_faces() {
    let entry = fonts::resolve(&Selection::default()).code;
    let installed = ["PingFang SC", "Hiragino Sans", "Apple Color Emoji", "Menlo"];
    let walk_in = |locale: &str| {
        walk(
            &fonts::stack(entry, locale),
            Category::Monospace,
            &mut with(&installed),
        )
    };
    // `ui-monospace` is SF Mono on macOS; elsewhere the first installed
    // family of the stack renders.
    let (face, mut cascade): (&str, Vec<&str>) = if UI_MONOSPACE.is_some() {
        (crate::theme::mono(), vec!["Menlo"])
    } else {
        ("Menlo", vec![])
    };
    let zh = walk_in("zh-Hans");
    assert_eq!(zh.family.as_ref(), face);
    cascade.extend(["PingFang SC", "Apple Color Emoji"]);
    assert_eq!(zh.fallbacks, cascade);
    assert_eq!(
        walk_in("ja")
            .fallbacks
            .iter()
            .rev()
            .nth(1)
            .map(String::as_str),
        Some("Hiragino Sans")
    );
}

#[test]
fn the_interface_is_the_system_face_and_keywords_never_enter_the_cascade() {
    let entry = fonts::resolve(&Selection::default()).ui;
    let en = walk(
        &fonts::stack(entry, "en"),
        Category::Sans,
        &mut with(&["Apple Color Emoji"]),
    );
    assert_eq!(en.family.as_ref(), SYSTEM_UI);
    assert_eq!(en.fallbacks, ["Apple Color Emoji", GENERIC_SANS]);
    let stack = walk(
        &fonts::stack(entry, "ko"),
        Category::Sans,
        &mut with(&["Apple SD Gothic Neo"]),
    );
    assert_eq!(stack.family.as_ref(), SYSTEM_UI);
    assert_eq!(stack.fallbacks, ["Apple SD Gothic Neo", GENERIC_SANS]);
}

#[gpui::test]
fn the_active_stacks_follow_the_locale_and_selection(cx: &mut gpui::TestAppContext) {
    // The test text system resolves every family to one face, so only
    // bundled faces count as installed here.
    let locale = || ACTIVE.with_borrow(|a| a.as_ref().map(|a| a.locale.clone()));
    cx.update(|cx| {
        let gen0 = generation();
        crate::localization::set_current("ja");
        assert_eq!(font(Role::Code, cx).family.as_ref(), crate::theme::mono());
        assert_eq!(locale().as_deref(), Some("ja"));
        let gen1 = generation();
        assert!(gen1 > gen0, "reinstalling fonts must bump generation");
        crate::localization::set_current("zh-Hans");
        assert_eq!(font(Role::Ui, cx).family.as_ref(), SYSTEM_UI);
        assert_eq!(locale().as_deref(), Some("zh-Hans"));
        let gen2 = generation();
        assert!(gen2 > gen1, "locale switch must bump generation");
        // The platform mono renders when nothing the terminal stack
        // lists is installed.
        assert_eq!(
            font(Role::Terminal, cx).family.as_ref(),
            crate::theme::mono()
        );
        let system = crate::typography::fonts::Selection {
            content_font: crate::typography::fonts::ContentFont::Explicit {
                font_id: crate::typography::fonts::ids::SYSTEM_SANS.into(),
            },
            ..Default::default()
        };
        super::super::appearance::Appearance::default()
            .with_fonts(system.clone())
            .apply(None, cx);
        assert_eq!(
            ACTIVE.with_borrow(|a| a.as_ref().map(|a| a.selection.clone())),
            Some(system)
        );
        crate::localization::set_current("en");
        super::super::appearance::Appearance::default().apply(None, cx);
    });
}
