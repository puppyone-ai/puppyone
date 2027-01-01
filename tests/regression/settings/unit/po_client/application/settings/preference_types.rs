#[test]
fn cloud_machines_default_on_without_overriding_a_saved_opt_out() {
    use super::Preferences;
    use serde_json::json;
    for p in [
        Preferences::default(),
        Preferences::from_stored(json!({})).unwrap(),
        Preferences::from_stored(json!({"experimental": {"payments": false}})).unwrap(),
    ] {
        assert!(p.experimental.cloud_workspace);
        assert!(!p.experimental.computer_mode);
        assert!(!p.experimental.cloud_computer_screen);
        assert!(!p.experimental.isolated_agent_sandboxes);
    }
    for enabled in [false, true] {
        let saved = json!({"experimental": {"cloud_workspace": enabled, "payments": false}});
        let p = Preferences::from_stored(saved).unwrap();
        let reloaded = Preferences::from_stored(serde_json::to_value(p).unwrap()).unwrap();
        assert_eq!(reloaded.experimental.cloud_workspace, enabled);
        assert!(!reloaded.experimental.payments);
    }
}

/// `shows detected Agents in Terminal by default and persists only
/// hidden launchers`; `keeps hidden launcher ids stable and sorted`.
#[test]
fn launchers_show_by_default_and_only_sorted_hidden_ids_persist() {
    let mut p = super::Preferences::default();
    assert!(p.agent_visible("codex"));
    p.local_agents.set_agent_visible("codex", false);
    assert_eq!(p.local_agents.hidden_agent_ids, ["codex"]);
    assert!(!p.agent_visible("codex"));
    assert!(!p.local_agents.chat_history_discovery);
    p.local_agents.set_agent_visible("codex", true);
    assert!(p.local_agents.hidden_agent_ids.is_empty());
    p.local_agents.chat_history_discovery = true;
    p.local_agents.set_agent_visible("opencode", false);
    p.local_agents.set_agent_visible("claude", false);
    assert_eq!(p.local_agents.hidden_agent_ids, ["claude", "opencode"]);
    assert!(p.local_agents.chat_history_discovery);
}

#[test]
fn loading_material_migrates_without_discarding_other_preferences() {
    for value in [
        serde_json::json!({"loading_animation":"ikun", "locale":"ja", "file_icon_theme":"classic"}),
        serde_json::json!({"loading_style":"retired", "locale":"ja", "file_icon_theme":"classic"}),
        serde_json::json!({"loading_style":"dither", "locale":"ja", "file_icon_theme":"classic"}),
    ] {
        let p = super::Preferences::from_stored(value).unwrap();
        assert_eq!(p.locale, "ja");
        assert_eq!(p.file_icon_theme, "default");
        assert!(
            serde_json::to_value(&p)
                .unwrap()
                .get("loading_style")
                .is_none()
        );
    }
}
use super::*;
#[test]
fn a_renamed_project_keeps_its_name_when_opened_again() {
    let mut p = Preferences::default();
    let path = std::path::Path::new("/p/notes");
    p.remember_project(path, 1);
    assert_eq!(p.recent_projects[0].name, "notes");
    p.rename_project(path, "  Field notes ");
    assert_eq!(p.recent_projects[0].name, "Field notes");
    p.remember_project(path, 2);
    assert_eq!(p.recent_projects[0].name, "Field notes");
    assert_eq!(p.recent_projects[0].opened_at, 2);
    p.rename_project(path, "   ");
    assert_eq!(p.recent_projects[0].name, "Field notes");
    p.rename_project(path, "bad\u{0}name");
    p.rename_project(path, "tab\tname");
    assert_eq!(p.recent_projects[0].name, "Field notes");
}

/// `workspace registry lifecycle`: interleaved remembering and
/// forgetting, a folder that is gone, and folders that moved.
#[test]
fn the_project_list_follows_moved_folders_and_never_resurrects_a_removed_one() {
    let path = |name: &str| std::path::PathBuf::from(format!("/p/{name}"));
    let mut p = Preferences::default();
    for i in 0..8 {
        p.remember_project(&path(&format!("original-{i}")), i);
    }
    for i in 0..8 {
        if i < 4 {
            p.forget_project(&path(&format!("original-{i}")));
        }
        p.remember_project(&path(&format!("added-{i}")), 10 + i);
    }
    let listed: std::collections::HashSet<_> =
        p.recent_projects.iter().map(|r| r.path.clone()).collect();
    assert_eq!(listed.len(), 12);
    assert!((0..4).all(|i| !listed.contains(&path(&format!("original-{i}")))));
    assert!((4..8).all(|i| listed.contains(&path(&format!("original-{i}")))));
    // A project whose folder is gone is still removed by its path.
    p.forget_project(&path("original-4"));
    assert_eq!(p.recent_projects.len(), 11);

    // Moved: who it is stays (its name and when it was opened), its
    // sharing does not; a folder's own name follows the folder.
    let mut p = Preferences::default();
    p.remember_project(&path("kept"), 1);
    p.remember_project(&path("moved"), 2);
    p.rename_project(&path("moved"), "Ambassadors");
    p.mark_shared(
        &path("moved"),
        Some("11111111-1111-4111-8111-111111111111".into()),
    );
    assert!(p.relocate_project(&path("moved"), &path("moved-here")));
    let moved = &p.recent_projects[0];
    assert_eq!(
        (
            moved.path.clone(),
            moved.name.as_str(),
            moved.opened_at,
            moved.shared_folder_id.clone()
        ),
        (path("moved-here"), "Ambassadors", 2, None)
    );
    assert!(
        !p.relocate_project(&path("kept"), &path("kept-2")),
        "it was not shared"
    );
    assert_eq!(p.recent_projects[1].name, "kept-2");
    // The new place already listed: one entry, never two.
    p.remember_project(&path("existing"), 3);
    p.relocate_project(&path("moved-here"), &path("existing"));
    assert_eq!(
        p.recent_projects
            .iter()
            .filter(|r| r.path == path("existing"))
            .count(),
        1
    );

    // Opened again at its new place, a folder is known by its identity.
    let mut p = Preferences::default();
    p.remember_found_project(&path("before"), Some("fs:1:99".into()), 1, |_| false);
    p.remember_found_project(&path("after"), Some("fs:1:99".into()), 2, |p| {
        p.ends_with("before")
    });
    assert_eq!(p.recent_projects.len(), 1);
    assert_eq!(p.recent_projects[0].path, path("after"));
    assert_eq!(p.recent_projects[0].fs_identity.as_deref(), Some("fs:1:99"));
    // The same identity at a folder that is still there is another copy.
    p.remember_found_project(&path("copy"), Some("fs:1:99".into()), 3, |_| false);
    assert_eq!(p.recent_projects.len(), 2);
}
#[test]
fn legacy_theme_flag_becomes_an_explicit_mode_and_new_fields_default() {
    let p = Preferences::from_stored(serde_json::json!({"version":1,"dark":false})).unwrap();
    assert_eq!(p.theme_mode, ThemeMode::Light);
    assert_eq!(p.files.exclude_patterns.len(), 6);
    let fresh = Preferences::from_stored(serde_json::json!({})).unwrap();
    assert_eq!(fresh.theme_mode, ThemeMode::System);
    assert!(fresh.show_file_icons);
    assert_eq!(
        normalize_patterns(" /a\\b \n#c\n**/x, **/x\n"),
        vec!["a/b".to_string(), "**/x".to_string()]
    );
}
#[test]
fn fresh_and_missing_appearance_settings_use_the_same_defaults() {
    for p in [
        Preferences::default(),
        Preferences::from_stored(serde_json::json!({})).unwrap(),
        Preferences::from_stored(serde_json::json!({"experimental": {}})).unwrap(),
    ] {
        let e = p.experimental;
        assert!(e.sidebar_computers);
        assert_eq!(e.computers_panel, ComputersPanel::TwoLevels);
        assert_eq!(e.device_wall, DeviceWall::Pictures);
        assert!(e.hide_sidebar_session_icons);
        assert!(e.iphone_mirroring);
    }
}

#[test]
fn saved_appearance_choices_survive_reload_and_missing_fields_are_independent() {
    let partial = Preferences::from_stored(serde_json::json!({
        "experimental": {"sidebar_computers": false}
    }))
    .unwrap();
    assert!(!partial.experimental.sidebar_computers);
    assert!(partial.experimental.hide_sidebar_session_icons);

    let saved = Preferences::from_stored(serde_json::json!({
        "experimental": {
            "sidebar_computers": false,
            "computers_panel": "one-page",
            "device_wall": "rows",
            "hide_sidebar_session_icons": false,
            "iphone_mirroring": false
        }
    }))
    .unwrap();
    let restored = Preferences::from_stored(serde_json::to_value(saved).unwrap()).unwrap();
    let e = restored.experimental;
    assert!(!e.sidebar_computers);
    assert_eq!(e.computers_panel, ComputersPanel::OnePage);
    assert_eq!(e.device_wall, DeviceWall::Rows);
    assert!(!e.hide_sidebar_session_icons);
    assert!(!e.iphone_mirroring);
}

#[test]
fn hidden_file_icons_survive_preference_reload() {
    let p = Preferences::from_stored(serde_json::json!({
        "show_file_icons": false,
        "file_icon_theme": "default",
        "locale": "zh-Hans"
    }))
    .unwrap();
    let restored = Preferences::from_stored(serde_json::to_value(p).unwrap()).unwrap();
    assert!(!restored.show_file_icons);
    assert_eq!(restored.file_icon_theme, "default");
    assert_eq!(restored.locale, "zh-Hans");
}
#[test]
fn project_history_is_most_recent_first_and_keeps_every_project() {
    let mut p = Preferences::default();
    for i in 0..25 {
        p.remember_project(std::path::Path::new(&format!("/p/{i}")), i);
    }
    p.remember_project(std::path::Path::new("/p/10"), 99);
    // a4e796b01: the list keeps every project, not the latest twenty.
    assert_eq!(p.recent_projects.len(), 25);
    assert_eq!(p.recent_projects[0].name, "10");
    assert_eq!(
        p.recent_projects.iter().filter(|r| r.name == "10").count(),
        1
    );
}

#[test]
fn stored_pane_widths_are_whole_pixels_within_the_minimum() {
    let p = Preferences::from_stored(serde_json::json!({
        "explorer_width": 251.6,
        "right_sidebar_width": 100.0,
        "sidebar_collapsed": true,
    }))
    .unwrap();
    assert_eq!(
        (p.explorer_width, p.right_sidebar_width),
        (Some(252.), 320.)
    );
    assert!(p.sidebar_collapsed);
    // Large preferences stay for the live layout to bound.
    let wide = Preferences::from_stored(serde_json::json!({
        "explorer_width": 900.0,
        "right_sidebar_width": 1400.0,
    }))
    .unwrap();
    assert_eq!(
        (wide.explorer_width, wide.right_sidebar_width),
        (Some(900.), 1400.)
    );
    let fresh = Preferences::from_stored(serde_json::json!({ "version": 2 })).unwrap();
    assert_eq!(
        (
            fresh.explorer_width,
            fresh.sidebar_collapsed,
            fresh.right_sidebar_width
        ),
        (None, false, 560.)
    );
}

#[test]
fn ade_drawer_inherits_old_user_resizes_but_not_the_ide_default() {
    let load = |v| Preferences::from_stored(v).unwrap().ade_drawer_width;
    assert_eq!(load(serde_json::json!({"right_sidebar_width": 560})), None);
    assert_eq!(
        load(serde_json::json!({"right_sidebar_width": 442})),
        Some(442.)
    );
    assert_eq!(
        load(serde_json::json!({"right_sidebar_width": 442, "ade_drawer_width": null})),
        None
    );
    assert_eq!(
        load(serde_json::json!({"ade_drawer_width": 186})),
        Some(320.)
    );
    assert_eq!(
        load(serde_json::json!({"ade_drawer_width": 560})),
        Some(560.)
    );
}

#[test]
fn retired_experimental_fields_in_stored_preferences_are_ignored() {
    let p = Preferences::from_stored(serde_json::json!({
        "version": 2,
        "experimental": {
            "cloud_workspace": true,
            "git_auto_commit": true,
            "viewer_plugins": true,
            "markdown_heading_outline": true,
            "multi_root_workspaces": true,
            "workbench_tabs_in_header": true,
            "project_reach": true
        }
    }))
    .unwrap();
    assert!(p.experimental.cloud_workspace);
    let serialized = serde_json::to_value(&p.experimental).unwrap();
    for retired in [
        "git_auto_commit",
        "viewer_plugins",
        "markdown_heading_outline",
        "multi_root_workspaces",
        "workbench_tabs_in_header",
        "project_reach",
    ] {
        assert!(
            serialized.get(retired).is_none(),
            "{retired} should be omitted"
        );
    }
}

#[test]
fn an_explicit_explorer_width_survives_migration_and_round_trips() {
    use serde_json::{json, to_value};
    for legacy in [
        json!({}),
        json!({"version": 1, "explorer_width": 320.}),
        json!({"version": 2, "explorer_width": 320.}),
    ] {
        let prefs = Preferences::from_stored(legacy).unwrap();
        assert_eq!(prefs.explorer_width, None);
        assert_eq!(prefs.version, 3);
    }
    let old = Preferences::from_stored(json!({"version": 2, "explorer_width": 290.})).unwrap();
    assert_eq!(old.explorer_width, Some(290.));
    for width in [None, Some(290.), Some(320.), Some(481.)] {
        let p = Preferences {
            explorer_width: width,
            ..Default::default()
        };
        let loaded = Preferences::from_stored(to_value(&p).unwrap()).unwrap();
        assert_eq!(loaded.explorer_width, width);
    }
}

#[test]
fn inbound_access_migrates_from_legacy_opt_out_without_becoming_a_discovery_setting() {
    use super::Preferences;
    use serde_json::json;
    for previous in [json!(true), json!(false), json!("true"), json!(null)] {
        let migrated =
            Preferences::from_stored(json!({"experimental":{"host_devices": previous}})).unwrap();
        assert_eq!(migrated.automatic_computer_access, previous == true);
        let saved = serde_json::to_value(&migrated).unwrap();
        assert!(saved["experimental"].get("host_devices").is_none());
        assert_eq!(
            Preferences::from_stored(saved)
                .unwrap()
                .automatic_computer_access,
            previous == true
        );
    }
    let explicit = Preferences::from_stored(json!({
        "experimental":{"host_devices":true},"automatic_computer_access":false
    }))
    .unwrap();
    assert!(!explicit.automatic_computer_access);
}

#[test]
fn shared_folder_id_round_trips_existing_recent_projects() {
    let stored = serde_json::json!({
        "path": "notes", "name": "Notes", "opened_at": 12, "host_folder": "folder-17"
    });
    let project: RecentProject = serde_json::from_value(stored.clone()).unwrap();
    assert_eq!(project.shared_folder_id.as_deref(), Some("folder-17"));
    assert_eq!(serde_json::to_value(project).unwrap(), stored);
}
