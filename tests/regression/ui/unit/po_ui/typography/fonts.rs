use super::*;
use core::prelude::v1::test;

#[test]
fn the_product_defaults_are_the_platform_faces() {
    let r = resolve(&Selection::default());
    assert_eq!(r.ui.id, ids::SYSTEM_SANS);
    assert_eq!(r.content.id, ids::SYSTEM_SANS);
    assert_eq!(r.code.id, ids::SYSTEM_MONO);
    assert_eq!(r.code.family[0], "ui-monospace");
    assert!(catalog().iter().all(|e| e.source == Source::System));
    assert_eq!(
        r.terminal.family[..3],
        ["SF Mono", "SFMono-Regular", "Menlo"]
    );
    assert_eq!(r.editor_content_override, None);
    assert_eq!(r.editor_content_source, ContentSource::Theme);
    assert_eq!(entries(Role::Content).count(), 2);
    assert_eq!(entries(Role::Terminal).count(), 1);
}

#[test]
fn the_catalog_families_and_bundled_files_come_from_fonts_json() {
    let faces = crate::platform::fonts::faces();
    let r = resolve(&Selection::default());
    assert_eq!(r.ui.family, &faces.sans.stack[..]);
    assert_eq!(r.code.family, &faces.mono.stack[..]);
    assert_eq!(r.terminal.family, &faces.terminal.stack[..]);
    for file in faces.files() {
        assert!(
            crate::assets::embedded(file).is_some(),
            "{file} is not embedded: run python3 tools/generate-assets-rs.py"
        );
    }
}

#[test]
fn unknown_or_wrong_role_fonts_fall_back_to_the_product_font_for_that_role() {
    let selection = Selection {
        content_font: ContentFont::Explicit {
            font_id: "imported:gone".into(),
        },
        // A content font cannot serve code.
        code_font_id: ids::SYSTEM_SERIF.into(),
        terminal_font_id: "imported:gone".into(),
    };
    let r = resolve(&selection);
    assert_eq!(r.code.id, ids::SYSTEM_MONO);
    assert_eq!(r.terminal.id, ids::TERMINAL_SYSTEM_MONO);
    assert_eq!(r.editor_content_override.unwrap().id, ids::SYSTEM_SANS);
    assert_eq!(r.editor_content_source, ContentSource::Fallback);
    let serif = resolve(&Selection {
        content_font: ContentFont::Explicit {
            font_id: ids::SYSTEM_SERIF.into(),
        },
        ..Selection::default()
    });
    assert_eq!(serif.editor_content_override.unwrap().id, ids::SYSTEM_SERIF);
    assert_eq!(serif.editor_content_source, ContentSource::User);
}

#[test]
fn font_ids_follow_the_catalog_pattern() {
    for id in ["builtin:geist-sans", "imported:My_Font.v2", "a:b"] {
        assert!(valid_font_id(id), "{id}");
    }
    let long_scheme = format!("{}:x", "a".repeat(33));
    let long_name = format!("a:{}", "b".repeat(129));
    for id in [
        "",
        "builtin",
        "Builtin:x",
        "1a:x",
        "a:-x",
        "a:x y",
        "a:x;",
        long_scheme.as_str(),
        long_name.as_str(),
    ] {
        assert!(!valid_font_id(id), "{id}");
    }
}

#[test]
fn stored_preferences_migrate_every_legacy_shape() {
    let parse = |v: &str| parse_preferences(Some(v));
    assert_eq!(
        parse_preferences(None),
        (Selection::default(), Scale::Medium)
    );
    assert_eq!(parse("not json"), (Selection::default(), Scale::Medium));
    assert_eq!(parse("[1]"), (Selection::default(), Scale::Medium));
    // Current shape.
    let (s, scale) = parse(
        r#"{"version":11,"contentFont":{"mode":"explicit","fontId":" builtin:system-serif "},
                "codeFontId":"imported:Fira","terminalFontId":"bad id","scale":"large"}"#,
    );
    assert_eq!(
        s.content_font,
        ContentFont::Explicit {
            font_id: ids::SYSTEM_SERIF.into()
        }
    );
    assert_eq!(s.code_font_id, "imported:Fira");
    assert_eq!(s.terminal_font_id, ids::TERMINAL_SYSTEM_MONO);
    assert_eq!(scale, Scale::Large);
    // An invalid explicit id follows the theme.
    let (s, _) = parse(r#"{"version":9,"contentFont":{"mode":"explicit","fontId":"x"}}"#);
    assert_eq!(s.content_font, ContentFont::FollowTheme);
    // Versions 6–10: the editor scale is the migration source.
    let (_, scale) =
        parse(r#"{"version":8,"scales":{"editor":"small","ui":"large"},"contentFont":{}}"#);
    assert_eq!(scale, Scale::Small);
    // Versions 1–3: `contentFontId`, Geist meant "the theme" before v3;
    // the retired Geist ids read as the system faces in every version.
    let (s, _) = parse(r#"{"version":2,"contentFontId":"builtin:geist-sans"}"#);
    assert_eq!(s.content_font, ContentFont::FollowTheme);
    let (s, _) = parse(r#"{"version":3,"contentFontId":"builtin:geist-sans"}"#);
    assert_eq!(s.content_font, ContentFont::FollowTheme);
    let (s, _) = parse(
        r#"{"version":11,"contentFont":{"mode":"explicit","fontId":"builtin:geist-sans"},
                "codeFontId":"builtin:geist-mono"}"#,
    );
    assert_eq!(s.content_font, ContentFont::FollowTheme);
    assert_eq!(s.code_font_id, ids::SYSTEM_MONO);
    let (s, _) = parse(r#"{"version":3,"contentFontId":"builtin:system-serif"}"#);
    assert_eq!(
        s.content_font,
        ContentFont::Explicit {
            font_id: ids::SYSTEM_SERIF.into()
        }
    );
    let (s, _) = parse(r#"{"contentFontId":"theme"}"#);
    assert_eq!(s.content_font, ContentFont::FollowTheme);
    // Legacy explicit pixel sizes map to the nearest preset.
    for (px, expected) in [
        (12., Scale::Small),
        (14.5, Scale::Small),
        (15.4, Scale::Medium),
        (15.5, Scale::Medium),
        (19., Scale::Large),
    ] {
        let json =
            format!(r#"{{"version":3,"sizes":{{"content":{{"mode":"explicit","sizePx":{px}}}}}}}"#);
        assert_eq!(parse(&json).1, expected, "{px}");
    }
    let (_, scale) = parse(r#"{"version":3,"sizes":{"content":{"mode":"auto","sizePx":16}}}"#);
    assert_eq!(scale, Scale::Medium);
    // `typographyArchitecture`: every retired scale shape becomes the one
    // application scale.
    for (json, expected) in [
        (
            r#"{"version":5,"sizes":{"content":{"mode":"explicit","sizePx":18},
                    "conversation":{"mode":"explicit","sizePx":13}}}"#,
            Scale::Large,
        ),
        (
            r#"{"version":10,"scales":{"leftSidebar":"large","header":"small","editor":"custom"}}"#,
            Scale::Medium,
        ),
        (
            r#"{"version":9,"scales":{"leftSidebar":"large","editor":"small","rightSidebar":"large"}}"#,
            Scale::Small,
        ),
        (
            r#"{"version":7,"scales":{"appChrome":"large","editor":"small"}}"#,
            Scale::Small,
        ),
        (
            r#"{"version":8,"scales":{"leftSidebar":"small","editor":"large"}}"#,
            Scale::Large,
        ),
        (r#"{"version":11,"scale":"custom"}"#, Scale::Medium),
    ] {
        assert_eq!(parse(json).1, expected, "{json}");
    }
}

#[test]
fn stored_selections_normalize_like_the_product() {
    let stored = Selection {
        content_font: ContentFont::Explicit {
            font_id: "not an id".into(),
        },
        code_font_id: " imported:Fira ".into(),
        terminal_font_id: "".into(),
    };
    assert_eq!(
        stored.normalized(),
        Selection {
            content_font: ContentFont::FollowTheme,
            code_font_id: "imported:Fira".into(),
            terminal_font_id: ids::TERMINAL_SYSTEM_MONO.into(),
        }
    );
}

#[test]
fn the_selection_round_trips_in_the_product_shape() {
    let selection = Selection {
        content_font: ContentFont::Explicit {
            font_id: ids::SYSTEM_SANS.into(),
        },
        ..Selection::default()
    };
    let json = serde_json::to_value(&selection).unwrap();
    assert_eq!(
        json["content_font"],
        serde_json::json!({"mode": "explicit", "fontId": "builtin:system-sans"})
    );
    assert_eq!(
        serde_json::from_value::<Selection>(json).unwrap(),
        selection
    );
    assert_eq!(
        serde_json::from_str::<Selection>("{}").unwrap(),
        Selection::default()
    );
}

#[test]
fn locale_matching_respects_case_and_subtag_boundaries() {
    assert!(lang_matches("ZH-hAnS-cn", "zh-Hans"));
    assert!(lang_matches("JA", "ja"));
    assert!(!lang_matches("java", "ja"));
    assert!(!lang_matches("zh", "zh-Hans"));
    assert!(!lang_matches("中文", "zh"));
}

#[test]
fn script_fallbacks_follow_the_content_language() {
    assert_eq!(locale_stack("zh-Hans", Category::Sans)[0], "PingFang SC");
    assert_eq!(
        locale_stack("zh-hans-CN", Category::Monospace)[0],
        "PingFang SC"
    );
    assert_eq!(locale_stack("zh-Hant", Category::Serif)[0], "Songti TC");
    assert_eq!(locale_stack("ja", Category::Sans)[0], "Hiragino Sans");
    assert_eq!(
        locale_stack("ja-JP", Category::Monospace)[0],
        "Hiragino Sans"
    );
    assert_eq!(locale_stack("ko", Category::Serif)[0], "AppleMyungjo");
    // `zh-CN` is not `:lang(zh-Hans)`; `jav` is not `ja`.
    assert_eq!(locale_stack("zh-CN", Category::Sans)[0], "ui-sans-serif");
    assert_eq!(locale_stack("jav", Category::Sans)[0], "ui-sans-serif");
    let code = stack(resolve(&Selection::default()).code, "ja");
    assert_eq!(
        code[code.len() - 6..],
        [
            "Hiragino Sans",
            "Yu Gothic",
            "Noto Sans Mono CJK JP",
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Noto Color Emoji"
        ]
    );
    assert_eq!(code[0], "ui-monospace");
}
