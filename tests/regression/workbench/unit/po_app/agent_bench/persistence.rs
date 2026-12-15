use super::*;
use serde_json::json;

#[test]
fn stored_layout_rejects_orphan_tabs() {
    let mut layout = Layout::default();
    layout.add(0);
    let mut state = StoredProject {
        version: 1,
        layout,
        items: BTreeMap::new(),
    };
    assert!(!state.validate());
    state.items.insert(
        1,
        RetainedItem::Terminal {
            title: "shell".into(),
            runtime: None,
        },
    );
    assert!(state.validate());
}

#[test]
fn stored_project_serialization_is_deterministic_across_multiple_items() {
    let mut layout = Layout::default();
    let a = layout.add(0);
    let b = layout.add(0);
    let c = layout.add(0);
    let build = || StoredProject {
        version: 1,
        layout: layout.clone(),
        items: BTreeMap::from([
            (c, RetainedItem::Launcher),
            (
                a,
                RetainedItem::Terminal {
                    title: "t0".into(),
                    runtime: None,
                },
            ),
            (
                b,
                RetainedItem::Terminal {
                    title: "t1".into(),
                    runtime: None,
                },
            ),
        ]),
    };
    let first = build().to_saved().unwrap().to_string();
    let second = build().to_saved().unwrap().to_string();
    assert_eq!(first, second);
}

#[test]
fn legacy_enum_layout_fixtures_load_to_canonical_provider_ids() {
    let cases = [
        ("PuppyOne", "puppyone-agent"),
        ("Codex", "codex"),
        ("Claude", "claude"),
        ("Cursor", "cursor"),
        ("Hermes", "hermes"),
        ("OpenCode", "opencode"),
        ("Pi", "pi"),
        ("WorkBuddy", "workbuddy"),
        ("Copilot", "github-copilot"),
    ];
    for (legacy_enum, canonical_id) in cases {
        let mut layout = Layout::default();
        let tab = layout.add(0);
        let saved = json!({
            "version": 1,
            "layout": layout,
            "items": {
                tab.to_string(): {
                    "Chat": {
                        "runtime": legacy_enum,
                        "thread": null,
                        "title": format!("Legacy {legacy_enum}"),
                        "runtime_id": null
                    }
                }
            }
        });
        let loaded = StoredProject::read(saved)
            .unwrap_or_else(|| panic!("legacy fixture for {legacy_enum} failed to load"));
        match loaded.items.get(&tab).unwrap() {
            RetainedItem::Chat { runtime, .. } => {
                assert_eq!(runtime.as_str(), canonical_id, "{legacy_enum}");
            }
            other => panic!("expected Chat for {legacy_enum}, got {other:?}"),
        }
        // Re-saving persists canonical string IDs rather than legacy enum names.
        let resaved = loaded.to_saved().unwrap();
        assert_eq!(
            resaved["items"][tab.to_string()]["Chat"]["runtime"],
            json!(canonical_id)
        );
    }
}

#[test]
fn unknown_provider_id_loads_without_error_and_marks_removed_agent() {
    let mut layout = Layout::default();
    let tab = layout.add(0);
    let saved = json!({
        "version": 1,
        "layout": layout,
        "items": {
            tab.to_string(): {
                "Chat": {
                    "runtime": "RetiredAgent",
                    "thread": "t-1",
                    "title": "",
                    "runtime_id": "retired-agent"
                }
            }
        }
    });
    let loaded = StoredProject::read(saved).expect("unknown provider layout must load");
    let item = loaded.items.get(&tab).unwrap();
    assert!(item.is_removed_provider());
    assert_eq!(item.title(), crate::localization::t("native.agent.removed"));
}
