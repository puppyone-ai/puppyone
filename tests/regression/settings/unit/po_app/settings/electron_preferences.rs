#[path = "electron_preference_parity_tests.rs"]
mod parity_tests;
use super::*;
use crate::features::settings::{ComputersPanel, DeviceWall};
use crate::platform::electron_import::Recent;
use core::prelude::v1::test;
use std::path::PathBuf;

fn data(storage: &[(&str, &str)]) -> ElectronData {
    ElectronData {
        recent: vec![
            Recent {
                path: PathBuf::from("/p/last"),
                name: "Last".into(),
                opened_at: 2,
            },
            Recent {
                path: PathBuf::from("/p/older"),
                name: "Older".into(),
                opened_at: 1,
            },
        ],
        language: Some("ja".into()),
        storage: storage
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

#[test]
fn the_product_appearance_document_and_layout_carry_over() {
    let p = import(&data(&[
        (
            keys::APPEARANCE,
            r#"{"schemaVersion":6,"activeRootThemeId":"default",
                   "shared":{"typography":{"version":11,"contentFont":{"mode":"follow-theme"},
                             "codeFontId":"builtin:geist-mono","terminalFontId":"builtin:terminal-system-mono","scale":"large"},
                             "pointerCursors":true,"showFileIcons":false,"loadingPlaceholderStyle":"dither",
                             "fileIconTheme":"default","sidebarNavigationLayout":"bottom-horizontal"},
                   "byRootTheme":{"default":{"requestedColorMode":"dark",
                      "requestedSubThemeIds":{"light":"builtin.pack.github","dark":"local.user.ocean"}}},
                   "bySurface":{}}"#,
        ),
        (keys::EXPLORER_WIDTH, "312"),
        (keys::SIDEBAR_COLLAPSED, "true"),
        (keys::RIGHT_SIDEBAR_WIDTH, "480"),
        (keys::GIT_SIDEBAR_LAYOUT, "dividers"),
        (keys::FIRST_RUN_SIGN_IN, "true"),
        (
            keys::TITLEBAR_ACTIONS,
            r#"{"enabled":{"changes":false},"order":["terminal","changes"]}"#,
        ),
    ]));
    assert_eq!(p.recent_projects[0].path, PathBuf::from("/p/last"));
    assert_eq!(p.recent_projects.len(), 2);
    assert_eq!(p.locale, "ja");
    assert_eq!(p.theme_mode, ThemeMode::Dark);
    assert_eq!(
        p.sub_theme_ids.light, "default.github",
        "retired ids are renamed"
    );
    assert_eq!(
        p.sub_theme_ids.dark, "local.user.ocean",
        "installed ids are kept"
    );
    assert_eq!(p.text_scale, crate::typography::Scale::Large);
    assert!(p.pointer_cursors);
    assert!(!p.show_file_icons);
    assert_eq!(
        (p.explorer_width, p.right_sidebar_width),
        (Some(312.), 480.)
    );
    assert!(p.sidebar_collapsed);
    assert_eq!(p.git_sidebar_layout, GitSidebarLayout::Dividers);
    assert!(p.first_run_sign_in_completed);
    assert!(!p.header_changes && p.header_terminal);
}

/// `appearance profile architecture`: every schema of the product's
/// Appearance document, the pre-document keys, and a document newer than
/// this release, as `readAppearancePreferences` resolves them for the
/// Default root theme.
#[test]
fn appearance_documents_of_every_schema_migrate_like_the_product() {
    let doc = |text: &str| import(&data(&[(keys::APPEARANCE, text)]));
    // Schema 2: the Default style's remembered Sub Theme and mode, even
    // while another style was active.
    let p = doc(r#"{"schemaVersion":2,"activeStyle":"windows-xp",
            "shared":{"sidebarNavigationLayout":"left-vertical","themeMode":"dark"},
            "byStyle":{"default":{"subThemeId":"builtin.pack.github","themeMode":"dark"},
                       "windows-xp":{"subThemeId":"windows-xp.luna-blue","themeMode":"light"}},
            "bySurface":{"markdown":{"headingScale":"large"}}}"#);
    assert_eq!(p.theme_mode, ThemeMode::Dark);
    assert_eq!(
        (
            p.sub_theme_ids.light.as_str(),
            p.sub_theme_ids.dark.as_str()
        ),
        ("default.github", "default.github")
    );
    // Schema 1 keeps everything at the top level.
    assert_eq!(
            doc(r#"{"schemaVersion":1,"style":"default","navigationLayout":"left-vertical","themeMode":"light"}"#)
                .theme_mode,
            ThemeMode::Light
        );
    // The retired content size becomes the typography scale before 6 ...
    let p = doc(r#"{"schemaVersion":5,"activeRootThemeId":"default",
            "shared":{"textSize":"large","typography":{"version":4,"contentFont":{"mode":"follow-theme"}}},
            "byRootTheme":{},"bySurface":{}}"#);
    assert_eq!(p.text_scale, crate::typography::Scale::Large);
    // ... and is ignored once a schema-6 document exists.
    let p = doc(r#"{"schemaVersion":6,"activeRootThemeId":"default",
            "shared":{"textSize":"large","typography":{"version":11,"scale":"medium"},
                      "pointerCursors":false,"fileIconTheme":"vscode"},
            "byRootTheme":{},"bySurface":{}}"#);
    assert_eq!(p.text_scale, crate::typography::Scale::Medium);
    // A retired file-icon theme id is migrated inside the document.
    assert_eq!(p.file_icon_theme, "default");
    // Legacy Light and Dark presets become independent memories.
    let p = import(&data(&[
        (keys::LIGHT_PRESET, "warm"),
        (keys::DARK_PRESET, "graphite"),
    ]));
    assert_eq!(
        (
            p.sub_theme_ids.light.as_str(),
            p.sub_theme_ids.dark.as_str()
        ),
        ("default.warm", "default.graphite")
    );
    // A document newer than this release is not read: the legacy keys
    // decide, and the Default style.
    let p = import(&data(&[
        (
            keys::APPEARANCE,
            r#"{"schemaVersion":99,"activeStyle":"future-style","shared":{}}"#,
        ),
        (keys::THEME, "dark"),
    ]));
    assert_eq!(p.theme_mode, ThemeMode::Dark);
    assert_eq!(p.sub_theme_ids.dark, crate::theme::DEFAULT_PACK);
    // The pre-canonical document, the legacy content size, and one Sub
    // Theme chosen for every surface.
    let p = import(&data(&[(
        keys::LEGACY_APPEARANCE,
        r#"{"schemaVersion":3,"shared":{"themeMode":"light","lightThemePreset":"graphite"}}"#,
    )]));
    assert_eq!(
        (p.theme_mode, p.sub_theme_ids.light.as_str()),
        (ThemeMode::Light, "default.graphite")
    );
    let p = import(&data(&[
        (keys::TEXT_SIZE, "small"),
        (
            keys::SURFACE_THEMES,
            r#"{"version":1,"application":"default.github","markdown":"builtin.pack.github","csv":"default.github"}"#,
        ),
    ]));
    assert_eq!(p.text_scale, crate::typography::Scale::Small);
    assert_eq!(
        (
            p.sub_theme_ids.light.as_str(),
            p.sub_theme_ids.dark.as_str()
        ),
        ("default.github", "default.github")
    );
}

#[test]
fn a_projects_pins_come_along() {
    let p = import(&data(&[
        (
            "puppyone.desktop.explorer-pins.v1:/p/notes",
            r#"{"files":[{"id":"plan.md","name":"plan.md","path":"plan.md","type":"file"},
                   {"id":"x","name":"x","path":"docs","type":"folder"}],"filesCollapsed":true}"#,
        ),
        (
            "puppyone.desktop.explorer-pins.v1:/a\u{1f}/b",
            r#"{"files":[]}"#,
        ),
    ]));
    let pins = &p.explorer_pins["/p/notes"];
    assert_eq!(pins.files.len(), 1);
    assert_eq!(pins.files[0].path, "plan.md");
    assert!(pins.files_collapsed);
    assert_eq!(p.explorer_pins.len(), 1);
}

/// `readInitialRightSidebarSurface`: Chat unless History or Changes was
/// stored; anything else (a retired `terminal`) is Chat.
#[test]
fn the_right_sidebar_starts_on_chat_unless_a_git_surface_was_stored() {
    assert_eq!(
        import(&data(&[])).right_sidebar_surface,
        RightSidebarSurface::Chat
    );
    for (stored, surface) in [
        ("history", RightSidebarSurface::History),
        ("changes", RightSidebarSurface::Changes),
        ("terminal", RightSidebarSurface::Chat),
    ] {
        assert_eq!(
            import(&data(&[(keys::RIGHT_SIDEBAR_SURFACE, stored)])).right_sidebar_surface,
            surface,
            "{stored}"
        );
    }
}

#[test]
fn legacy_keys_flags_and_unknown_values_follow_the_product_parsers() {
    let p = import(&data(&[
        (keys::THEME, "light"),
        (keys::LIGHT_PRESET, "warm"),
        (keys::DARK_PRESET, "graphite"),
        (
            keys::TYPOGRAPHY,
            r#"{"version":8,"scales":{"editor":"small"}}"#,
        ),
        (keys::POINTER_CURSORS, "true"),
        (
            keys::EXPERIMENTAL,
            r#"{"enableCloudWorkspace":true,"enableCloudComputerScreen":true,"enablePayments":false,"enableGitAutoCommit":true,
                    "enableViewerPlugins":true,"enableNotionImport":true,"enableProjectSwitcherRail":true}"#,
        ),
        (
            keys::FILES,
            r#"{"showHiddenFiles":true,"excludePatterns":[" **/.git ","**/.git",""]}"#,
        ),
        (
            keys::LOCAL_AGENTS,
            r#"{"hiddenTerminalAgentIds":["pi","codex","pi"],"enabledAgentIds":["claude"],
                    "chatHistoryDiscoveryEnabled":true,"setupSuggestions":{"enabled":false,
                    "dismissedSetupIds":["codex","nope","codex"],"snoozedUntil":{"cursor":5,"x":1,"pi":-1}}}"#,
        ),
        (keys::AGENT_FILE_ACTIVITY, "true"),
        (keys::HEADER_COACHMARKS, r#"{"agent":true,"changes":"yes"}"#),
        (keys::EXPLORER_WIDTH, "wide"),
    ]));
    assert_eq!(p.theme_mode, ThemeMode::Light);
    // `createLegacyRequestedSubThemeIds`: the legacy presets choose the
    // Sub Themes the first window paints.
    assert_eq!(
        (
            p.sub_theme_ids.light.as_str(),
            p.sub_theme_ids.dark.as_str()
        ),
        ("default.warm", "default.graphite")
    );
    assert_eq!(p.text_scale, crate::typography::Scale::Small);
    assert!(p.pointer_cursors);
    assert!(
        p.experimental.cloud_workspace
            && p.experimental.cloud_computer_screen
            && p.experimental.other_app_imports
    );
    assert!(!p.experimental.payments);
    assert!(p.experimental.sidebar_computers);
    assert_eq!(p.experimental.computers_panel, ComputersPanel::TwoLevels);
    assert_eq!(p.experimental.device_wall, DeviceWall::Pictures);
    assert!(p.experimental.hide_sidebar_session_icons);
    assert!(p.experimental.iphone_mirroring);
    assert!(p.project_switcher_rail);
    assert!(p.files.show_hidden_files);
    assert_eq!(p.files.exclude_patterns, ["**/.git"]);
    assert_eq!(p.local_agents.hidden_agent_ids, ["pi", "codex"]);
    assert!(p.local_agents.chat_history_discovery);
    let setup = &p.local_agents.setup_suggestions;
    assert!(!setup.enabled);
    assert_eq!(setup.dismissed_setup_ids, ["codex"]);
    assert_eq!(setup.snoozed_until, [("cursor".to_owned(), 5)].into());
    assert!(p.agent_file_activity_indicators);
    assert_eq!(
        (p.header_coachmarks.agent, p.header_coachmarks.changes),
        (true, false)
    );
    assert_eq!(
        p.explorer_width,
        Preferences::default().explorer_width,
        "an unreadable width keeps the default"
    );
    // Nothing stored: the native defaults, an unknown language included.
    let empty = import(&ElectronData {
        language: Some("xx".into()),
        ..Default::default()
    });
    assert_eq!(empty, Preferences::default());
}
