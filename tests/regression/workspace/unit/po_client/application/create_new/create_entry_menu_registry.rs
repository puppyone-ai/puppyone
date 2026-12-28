use super::*;
#[test]
fn a_context_map_is_created_empty_in_its_own_folder() {
    assert!(Entry::ContextMap.available());
    let map: serde_json::Value = serde_json::from_str(Entry::ContextMap.initial_text()).unwrap();
    assert_eq!(
        map,
        serde_json::json!({"version": 1, "scope": ".", "layout": {"expanded": [], "offsets": {}}})
    );
    assert_eq!(
        super::super::create_entry_draft::normalize_name(Entry::ContextMap, "Map").unwrap(),
        "Map.contextmap"
    );
}

#[test]
fn move_preserves_exactly_one_owner_and_fixed_entries() {
    let mut m = MenuSettings::default();
    m.move_entry(Entry::Text, Placement::Main, 0);
    assert_eq!(m.main[0], Entry::Text);
    assert!(!m.hidden.contains(&Entry::Text));
    m.move_entry(Entry::CustomFiles, Placement::Hidden, 0);
    assert!(m.main.contains(&Entry::CustomFiles));
    m.main.push(Entry::Text);
    m.submenu.push(Entry::Folder);
    m.normalize();
    let all = m
        .main
        .iter()
        .chain(&m.submenu)
        .chain(&m.hidden)
        .collect::<Vec<_>>();
    assert_eq!(all.len(), 11);
    assert!(!all.contains(&&Entry::Folder));
}
#[test]
fn a_layout_saved_before_the_whiteboard_offers_it_before_custom_files() {
    let mut saved: MenuSettings = serde_json::from_str(
        r#"{"main":["markdown","customFiles"],"submenu":[],"hidden":["csv"]}"#,
    )
    .unwrap();
    saved.normalize();
    assert_eq!(
        saved.main,
        [Entry::Markdown, Entry::Whiteboard, Entry::CustomFiles]
    );
    assert!(saved.hidden.contains(&Entry::Html));
    assert_eq!(MenuSettings::default().main[3], Entry::Whiteboard);
    // The empty board the product writes.
    let board: serde_json::Value = serde_json::from_str(Entry::Whiteboard.initial_text()).unwrap();
    assert_eq!(board["type"], "excalidraw");
    assert_eq!(board["version"], 2);
    assert_eq!(board["elements"], serde_json::json!([]));
    assert_eq!(board["files"], serde_json::json!({}));
    assert!(board["appState"]["viewBackgroundColor"].is_string());
}

mod whiteboard_migration_tests {
    use super::*;
    use crate::application::settings::Preferences;

    #[test]
    fn stored_menu_migration_adds_whiteboard_once_and_preserves_an_explicit_hidden_choice() {
        let old = serde_json::json!({"version":5,"main":["html","customFiles","markdown"],"submenu":["csv"],"hidden":["json"]});
        let upgraded = Preferences::from_stored(serde_json::json!({"create_new":old})).unwrap();
        assert_eq!(
            upgraded.create_new.main,
            [
                Entry::Html,
                Entry::Whiteboard,
                Entry::CustomFiles,
                Entry::Markdown
            ]
        );
        let persisted = serde_json::to_value(&upgraded).unwrap();
        let again = Preferences::from_stored(persisted).unwrap();
        assert_eq!(again.create_new, upgraded.create_new);
        assert_eq!(
            again
                .create_new
                .main
                .iter()
                .filter(|e| **e == Entry::Whiteboard)
                .count(),
            1
        );
        let mut hidden = old;
        hidden["hidden"] = serde_json::json!(["json", "whiteboard"]);
        let hidden = Preferences::from_stored(serde_json::json!({"create_new":hidden})).unwrap();
        assert_eq!(
            hidden.create_new.main,
            [Entry::Html, Entry::CustomFiles, Entry::Markdown]
        );
        assert_eq!(
            hidden
                .create_new
                .hidden
                .iter()
                .filter(|e| **e == Entry::Whiteboard)
                .count(),
            1
        );
        assert!(!hidden.create_new.submenu.contains(&Entry::Whiteboard));
        let persisted = serde_json::to_value(&hidden).unwrap();
        assert_eq!(
            Preferences::from_stored(persisted).unwrap().create_new,
            hidden.create_new
        );
    }
}
