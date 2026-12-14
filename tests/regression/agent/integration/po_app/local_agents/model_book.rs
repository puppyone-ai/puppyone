use super::component_tests::ready_with;
use super::*;

#[test]
fn cached_models_from_another_runtime_are_discarded_on_startup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let mut book = ModelBook::open(Some(path.clone()));
    let mut wrong = ready_with("foreign");
    wrong.selected_runtime_id = Some("codex".into());
    book.entries.insert(
        "cursor".into(),
        classify(wrong, None, crate::clock::now_ms()),
    );
    book.entries
        .insert("codex".into(), classify(ready_with("own"), None, 1));
    book.save();
    let loaded = ModelBook::open(Some(path));
    assert!(loaded.models("cursor").is_none());
    assert!(loaded.wants_check("cursor", crate::clock::now_ms()));
    assert_eq!(loaded.models("codex").unwrap().models[0].id, "own");
}

#[test]
fn the_book_survives_a_restart_and_ignores_other_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let mut book = ModelBook::open(Some(path.clone()));
    let entry = classify(ready_with("auto"), None, 42);
    book.entries.insert("cursor".into(), entry);
    book.entries.insert(
        "codex".into(),
        Entry {
            access: Access::NeedsSignIn,
            message: "Sign in to ChatGPT.".into(),
            checked_at: 42,
            inspection: None,
        },
    );
    book.save();
    let reopened = ModelBook::open(Some(path.clone()));
    assert_eq!(reopened.models("cursor").unwrap().models[0].id, "auto");
    assert!(reopened.needs_sign_in("codex"));
    assert!(!path.with_extension("json.partial").exists());

    std::fs::write(&path, br#"{"version":99,"agents":{}}"#).unwrap();
    assert!(ModelBook::open(Some(path)).access("cursor").is_none());
}
